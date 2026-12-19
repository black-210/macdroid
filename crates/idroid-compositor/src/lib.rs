// SPDX-License-Identifier: GPL-3.0-or-later

//! A Wayland compositor that lives inside the Android app. It speaks the protocol in pure Rust
//! (wayland-server's Rust backend: no libwayland, no libxkbcommon), takes clients on a socket in
//! the app's private directory, copies their shm buffers into images the app's wgpu renderer
//! uploads, and carries Android's touch, pointer and keys to them.
//!
//! Every toplevel is shown maximized at the output's size; popups and subsurfaces are drawn as
//! layers over their window.

mod keymap;
mod protocol;
mod shm;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use wayland_protocols::xdg::shell::server::{xdg_popup::XdgPopup, xdg_surface::XdgSurface, xdg_toplevel::XdgToplevel};
use wayland_server::backend::{ClientData, ClientId, DisconnectReason, ObjectId};
use wayland_server::protocol::{
    wl_callback::WlCallback, wl_keyboard::WlKeyboard, wl_output::WlOutput, wl_pointer::WlPointer,
    wl_surface::WlSurface, wl_touch::WlTouch,
};
use wayland_server::{Display, ListeningSocket, Resource};

/// A copied picture: BGRA8 rows, `width * 4` bytes each (wl_shm's ARGB8888 in memory order).
#[derive(Clone, Debug)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub bgra: Arc<Vec<u8>>,
    /// Changes whenever the pixels do.
    pub generation: u64,
}

/// One drawn piece of a window, in window-local pixels.
#[derive(Clone, Debug)]
pub struct Layer {
    pub x: i32,
    pub y: i32,
    pub image: Image,
}

/// A toplevel as the app shows it.
#[derive(Clone, Debug)]
pub struct WindowInfo {
    pub id: u64,
    pub title: String,
    pub app_id: String,
    /// Bottom to top: the window's surface, its subsurfaces, its popups.
    pub layers: Vec<Layer>,
}

#[derive(Default)]
pub(crate) enum Role {
    #[default]
    None,
    Toplevel {
        xdg: XdgSurface,
        toplevel: XdgToplevel,
    },
    Popup {
        _xdg: XdgSurface,
        _popup: XdgPopup,
        parent: ObjectId,
        x: i32,
        y: i32,
    },
    Subsurface {
        parent: ObjectId,
        x: i32,
        y: i32,
    },
}

#[derive(Default)]
pub(crate) struct Pending {
    pub buffer: Option<Option<wayland_server::protocol::wl_buffer::WlBuffer>>,
    pub frames: Vec<WlCallback>,
    pub sub_pos: Option<(i32, i32)>,
}

pub(crate) struct SurfaceState {
    pub wl: WlSurface,
    pub id: u64,
    pub pending: Pending,
    pub frames: Vec<WlCallback>,
    pub image: Option<Image>,
    pub role: Role,
    pub title: String,
    pub app_id: String,
    pub configured: bool,
    pub mapped_order: u64,
}

pub(crate) struct ClientState;

impl ClientData for ClientState {
    fn initialized(&self, _client_id: ClientId) {}
    fn disconnected(&self, _client_id: ClientId, _reason: DisconnectReason) {}
}

/// Everything the protocol handlers share.
pub struct State {
    pub(crate) surfaces: HashMap<ObjectId, SurfaceState>,
    pub(crate) pointers: Vec<WlPointer>,
    pub(crate) keyboards: Vec<WlKeyboard>,
    pub(crate) touches: Vec<WlTouch>,
    pub(crate) outputs: Vec<WlOutput>,
    pub(crate) output_size: (i32, i32),
    pub(crate) serial: u32,
    pub(crate) next_id: u64,
    pub(crate) generation: u64,
    pub(crate) start: Instant,
    pub(crate) pointer_focus: Option<ObjectId>,
    pub(crate) keyboard_focus: Option<ObjectId>,
    pub(crate) touch_focus: HashMap<i32, ObjectId>,
    pub(crate) keymap: keymap::Keymap,
    /// Something changed that the app should draw.
    pub(crate) dirty: bool,
}

impl State {
    pub(crate) fn next_serial(&mut self) -> u32 {
        self.serial = self.serial.wrapping_add(1);
        self.serial
    }

    pub(crate) fn time_ms(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }

    fn root_of(&self, mut id: ObjectId) -> ObjectId {
        for _ in 0..32 {
            match self.surfaces.get(&id).map(|s| &s.role) {
                Some(Role::Popup { parent, .. }) | Some(Role::Subsurface { parent, .. }) => id = parent.clone(),
                _ => break,
            }
        }
        id
    }

    /// The position of a surface inside its root window.
    fn offset_of(&self, mut id: ObjectId) -> (i32, i32) {
        let (mut x, mut y) = (0, 0);
        for _ in 0..32 {
            match self.surfaces.get(&id).map(|s| &s.role) {
                Some(Role::Popup { parent, x: px, y: py, .. }) | Some(Role::Subsurface { parent, x: px, y: py }) => {
                    x += px;
                    y += py;
                    id = parent.clone();
                }
                _ => break,
            }
        }
        (x, y)
    }

    fn toplevels(&self) -> Vec<&SurfaceState> {
        let mut v: Vec<&SurfaceState> =
            self.surfaces.values().filter(|s| matches!(s.role, Role::Toplevel { .. }) && s.image.is_some()).collect();
        v.sort_by_key(|s| s.mapped_order);
        v
    }

    /// The window's surfaces bottom to top, with their offsets.
    fn stack_of(&self, root: &ObjectId) -> Vec<(ObjectId, i32, i32)> {
        let mut out = vec![(root.clone(), 0, 0)];
        let mut children: Vec<(&ObjectId, &SurfaceState)> =
            self.surfaces.iter().filter(|(id, _)| *id != root && self.root_of((*id).clone()) == *root).collect();
        // Subsurfaces under popups; older first.
        children.sort_by_key(|(_, s)| (matches!(s.role, Role::Popup { .. }), s.mapped_order));
        for (id, s) in children {
            if s.image.is_some() {
                let (x, y) = self.offset_of(id.clone());
                out.push((id.clone(), x, y));
            }
        }
        out
    }

    fn window_by_id(&self, id: u64) -> Option<ObjectId> {
        self.surfaces
            .iter()
            .find(|(_, s)| s.id == id && matches!(s.role, Role::Toplevel { .. }))
            .map(|(k, _)| k.clone())
    }

    /// The topmost surface of a window under a point, and the point in its own coordinates.
    fn hit(&self, window: u64, x: f64, y: f64) -> Option<(ObjectId, f64, f64)> {
        let root = self.window_by_id(window)?;
        for (id, ox, oy) in self.stack_of(&root).into_iter().rev() {
            let s = &self.surfaces[&id];
            let img = s.image.as_ref()?;
            let (lx, ly) = (x - ox as f64, y - oy as f64);
            if lx >= 0.0 && ly >= 0.0 && lx < img.width as f64 && ly < img.height as f64 {
                return Some((id, lx, ly));
            }
        }
        Some((root, x, y))
    }
}

/// The compositor: a listening socket and the clients on it.
pub struct Compositor {
    display: Display<State>,
    socket: ListeningSocket,
    socket_path: PathBuf,
    pub state: State,
}

impl Compositor {
    /// Listens on `socket` (e.g. `<files>/wayland-0`); clients connect with
    /// `WAYLAND_DISPLAY=<that path>`.
    pub fn new(socket: &Path, width: i32, height: i32) -> std::io::Result<Compositor> {
        let _ = std::fs::remove_file(socket);
        let display: Display<State> = Display::new().map_err(|e| std::io::Error::other(e.to_string()))?;
        let listener =
            ListeningSocket::bind_absolute(socket.to_path_buf()).map_err(|e| std::io::Error::other(e.to_string()))?;
        protocol::create_globals(&display.handle());
        Ok(Compositor {
            display,
            socket: listener,
            socket_path: socket.to_path_buf(),
            state: State {
                surfaces: HashMap::new(),
                pointers: Vec::new(),
                keyboards: Vec::new(),
                touches: Vec::new(),
                outputs: Vec::new(),
                output_size: (width.max(1), height.max(1)),
                serial: 0,
                next_id: 1,
                generation: 0,
                start: Instant::now(),
                pointer_focus: None,
                keyboard_focus: None,
                touch_focus: HashMap::new(),
                keymap: keymap::Keymap::new()?,
                dirty: true,
            },
        })
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    /// Accepts new clients, runs their requests and sends what is queued. Call once a frame (or
    /// when the display's fd is readable).
    pub fn dispatch(&mut self) {
        loop {
            match self.socket.accept() {
                Ok(Some(stream)) => {
                    if let Err(e) = self.display.handle().insert_client(stream, Arc::new(ClientState)) {
                        log::warn!("wayland: a client could not be added: {e}");
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    log::warn!("wayland: accept: {e}");
                    break;
                }
            }
        }
        if let Err(e) = self.display.dispatch_clients(&mut self.state) {
            log::warn!("wayland: dispatch: {e}");
        }
        let _ = self.display.flush_clients();
    }

    /// The display's fd, readable when a client sent something.
    pub fn poll_fd(&mut self) -> std::os::fd::RawFd {
        use std::os::fd::AsRawFd;
        self.display.backend().poll_fd().as_raw_fd()
    }

    /// True once since the last call if something changed on screen.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.state.dirty)
    }

    pub fn windows(&self) -> Vec<WindowInfo> {
        self.state
            .toplevels()
            .into_iter()
            .map(|s| {
                let root = s.wl.id();
                let layers = self
                    .state
                    .stack_of(&root)
                    .into_iter()
                    .filter_map(|(id, x, y)| self.state.surfaces[&id].image.clone().map(|image| Layer { x, y, image }))
                    .collect();
                WindowInfo { id: s.id, title: s.title.clone(), app_id: s.app_id.clone(), layers }
            })
            .collect()
    }

    /// The output's size changed: every toplevel is configured to it again.
    pub fn resize(&mut self, width: i32, height: i32) {
        self.state.output_size = (width.max(1), height.max(1));
        protocol::send_output_modes(&mut self.state);
        let ids: Vec<ObjectId> = self.state.surfaces.keys().cloned().collect();
        for id in ids {
            protocol::configure_toplevel(&mut self.state, &id);
        }
        let _ = self.display.flush_clients();
    }

    /// Tells clients the frame they drew is on screen (wl_surface.frame).
    pub fn frame_done(&mut self) {
        let t = self.state.time_ms();
        for s in self.state.surfaces.values_mut() {
            for cb in s.frames.drain(..) {
                cb.done(t);
            }
        }
        let _ = self.display.flush_clients();
    }

    pub fn close_window(&mut self, window: u64) {
        if let Some(id) = self.state.window_by_id(window) {
            if let Some(Role::Toplevel { toplevel, .. }) = self.state.surfaces.get(&id).map(|s| &s.role) {
                toplevel.close();
            }
        }
        let _ = self.display.flush_clients();
    }

    // ------------------------------------------------------------------ input

    pub fn touch_down(&mut self, window: u64, finger: i32, x: f64, y: f64) {
        let Some((id, lx, ly)) = self.state.hit(window, x, y) else { return };
        self.focus_keyboard(&id);
        let serial = self.state.next_serial();
        let t = self.state.time_ms();
        let surface = self.state.surfaces[&id].wl.clone();
        for touch in self.state.touches.iter().filter(|r| r.id().same_client_as(&surface.id())) {
            touch.down(serial, t, &surface, finger, lx, ly);
            touch.frame();
        }
        self.state.touch_focus.insert(finger, id);
        let _ = self.display.flush_clients();
    }

    pub fn touch_motion(&mut self, window: u64, finger: i32, x: f64, y: f64) {
        let Some(id) = self.state.touch_focus.get(&finger).cloned() else { return };
        let Some(s) = self.state.surfaces.get(&id) else { return };
        let _ = window;
        let (ox, oy) = self.state.offset_of(id.clone());
        let t = self.state.time_ms();
        for touch in self.state.touches.iter().filter(|r| r.id().same_client_as(&s.wl.id())) {
            touch.motion(t, finger, x - ox as f64, y - oy as f64);
            touch.frame();
        }
        let _ = self.display.flush_clients();
    }

    pub fn touch_up(&mut self, finger: i32) {
        let Some(id) = self.state.touch_focus.remove(&finger) else { return };
        let serial = self.state.next_serial();
        let t = self.state.time_ms();
        if let Some(s) = self.state.surfaces.get(&id) {
            for touch in self.state.touches.iter().filter(|r| r.id().same_client_as(&s.wl.id())) {
                touch.up(serial, t, finger);
                touch.frame();
            }
        }
        let _ = self.display.flush_clients();
    }

    pub fn touch_cancel(&mut self) {
        for touch in &self.state.touches {
            touch.cancel();
        }
        self.state.touch_focus.clear();
        let _ = self.display.flush_clients();
    }

    pub fn pointer_motion(&mut self, window: u64, x: f64, y: f64) {
        let Some((id, lx, ly)) = self.state.hit(window, x, y) else { return };
        let t = self.state.time_ms();
        if self.state.pointer_focus.as_ref() != Some(&id) {
            if let Some(old) = self.state.pointer_focus.take() {
                if let Some(s) = self.state.surfaces.get(&old) {
                    let serial = self.state.serial.wrapping_add(1);
                    self.state.serial = serial;
                    for p in self.state.pointers.iter().filter(|r| r.id().same_client_as(&s.wl.id())) {
                        p.leave(serial, &s.wl);
                        if p.version() >= 5 {
                            p.frame();
                        }
                    }
                }
            }
            let serial = self.state.next_serial();
            let surface = self.state.surfaces[&id].wl.clone();
            for p in self.state.pointers.iter().filter(|r| r.id().same_client_as(&surface.id())) {
                p.enter(serial, &surface, lx, ly);
            }
            self.state.pointer_focus = Some(id.clone());
        }
        let surface = self.state.surfaces[&id].wl.clone();
        for p in self.state.pointers.iter().filter(|r| r.id().same_client_as(&surface.id())) {
            p.motion(t, lx, ly);
            if p.version() >= 5 {
                p.frame();
            }
        }
        let _ = self.display.flush_clients();
    }

    /// `button`: evdev code (BTN_LEFT 0x110, BTN_RIGHT 0x111, BTN_MIDDLE 0x112).
    pub fn pointer_button(&mut self, button: u32, pressed: bool) {
        use wayland_server::protocol::wl_pointer::ButtonState;
        let Some(id) = self.state.pointer_focus.clone() else { return };
        if pressed {
            self.focus_keyboard(&id);
        }
        let serial = self.state.next_serial();
        let t = self.state.time_ms();
        let surface = self.state.surfaces[&id].wl.clone();
        let st = if pressed { ButtonState::Pressed } else { ButtonState::Released };
        for p in self.state.pointers.iter().filter(|r| r.id().same_client_as(&surface.id())) {
            p.button(serial, t, button, st);
            if p.version() >= 5 {
                p.frame();
            }
        }
        let _ = self.display.flush_clients();
    }

    pub fn pointer_axis(&mut self, dx: f64, dy: f64) {
        use wayland_server::protocol::wl_pointer::Axis;
        let Some(id) = self.state.pointer_focus.clone() else { return };
        let t = self.state.time_ms();
        let surface = self.state.surfaces[&id].wl.clone();
        for p in self.state.pointers.iter().filter(|r| r.id().same_client_as(&surface.id())) {
            if dy != 0.0 {
                p.axis(t, Axis::VerticalScroll, dy);
            }
            if dx != 0.0 {
                p.axis(t, Axis::HorizontalScroll, dx);
            }
            if p.version() >= 5 {
                p.frame();
            }
        }
        let _ = self.display.flush_clients();
    }

    /// `key`: a Linux evdev key code (KEY_A = 30, ...).
    pub fn key(&mut self, key: u32, pressed: bool) {
        use wayland_server::protocol::wl_keyboard::KeyState;
        let Some(id) = self.state.keyboard_focus.clone() else { return };
        let Some(s) = self.state.surfaces.get(&id) else { return };
        let wl = s.wl.clone();
        let mods = self.state.keymap.update(key, pressed);
        let serial = self.state.next_serial();
        let t = self.state.time_ms();
        let st = if pressed { KeyState::Pressed } else { KeyState::Released };
        for k in self.state.keyboards.iter().filter(|r| r.id().same_client_as(&wl.id())) {
            k.key(serial, t, key, st);
            if let Some((depressed, latched, locked)) = mods {
                k.modifiers(serial, depressed, latched, locked, 0);
            }
        }
        let _ = self.display.flush_clients();
    }

    fn focus_keyboard(&mut self, id: &ObjectId) {
        let root = self.state.root_of(id.clone());
        if self.state.keyboard_focus.as_ref() == Some(&root) {
            return;
        }
        if let Some(old) = self.state.keyboard_focus.take() {
            if let Some(s) = self.state.surfaces.get(&old) {
                let serial = self.state.serial.wrapping_add(1);
                self.state.serial = serial;
                for k in self.state.keyboards.iter().filter(|r| r.id().same_client_as(&s.wl.id())) {
                    k.leave(serial, &s.wl);
                }
            }
        }
        if let Some(s) = self.state.surfaces.get(&root) {
            let wl = s.wl.clone();
            let serial = self.state.next_serial();
            for k in self.state.keyboards.iter().filter(|r| r.id().same_client_as(&wl.id())) {
                k.enter(serial, &wl, Vec::new());
                k.modifiers(serial, 0, 0, 0, 0);
            }
            self.state.keyboard_focus = Some(root);
        }
    }

    /// Raise a window and give it the keyboard.
    pub fn activate(&mut self, window: u64) {
        if let Some(id) = self.state.window_by_id(window) {
            self.state.generation += 1;
            let order = self.state.generation;
            if let Some(s) = self.state.surfaces.get_mut(&id) {
                s.mapped_order = order;
            }
            self.focus_keyboard(&id);
            let _ = self.display.flush_clients();
        }
    }
}
