// SPDX-License-Identifier: GPL-3.0-or-later

//! A Wayland client that draws an animated gradient into an shm buffer, sized as the compositor
//! configures it, and marks where it is touched or clicked. It ships in the APK so the Wayland
//! session shows a real client without a Linux distribution, and it is the compositor's test.

use std::os::fd::{AsFd, FromRawFd, OwnedFd};

use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer::{self, WlBuffer},
    wl_callback::{self, WlCallback},
    wl_compositor::WlCompositor,
    wl_pointer::{self, WlPointer},
    wl_registry::WlRegistry,
    wl_seat::{self, WlSeat},
    wl_shm::{self, WlShm},
    wl_shm_pool::WlShmPool,
    wl_surface::WlSurface,
    wl_touch::{self, WlTouch},
};
use wayland_client::{delegate_noop, Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

struct App {
    surface: WlSurface,
    shm: WlShm,
    xdg_surface: xdg_surface::XdgSurface,
    size: (i32, i32),
    configured: bool,
    frame_pending: bool,
    frames: u32,
    closed: bool,
    marks: Vec<(f64, f64)>,
    buffer: Option<(WlBuffer, memmap2::MmapMut, (i32, i32))>,
    pointer: Option<WlPointer>,
    touch: Option<WlTouch>,
    pointer_pos: (f64, f64),
}

impl App {
    fn draw(&mut self, qh: &QueueHandle<App>) -> std::io::Result<()> {
        let (w, h) = (self.size.0.max(1), self.size.1.max(1));
        if self.buffer.as_ref().map(|b| b.2) != Some((w, h)) {
            if let Some((b, _, _)) = self.buffer.take() {
                b.destroy();
            }
            let len = (w * h * 4) as usize;
            // SAFETY: an anonymous memfd owned from here.
            let raw = unsafe { libc::memfd_create(c"idroid-demo".as_ptr(), libc::MFD_CLOEXEC) };
            if raw < 0 {
                return Err(std::io::Error::last_os_error());
            }
            let fd = unsafe { OwnedFd::from_raw_fd(raw) };
            let file = std::fs::File::from(fd);
            file.set_len(len as u64)?;
            // SAFETY: our own memfd, shared with the compositor read-only.
            let map = unsafe { memmap2::MmapMut::map_mut(&file)? };
            let pool: WlShmPool = self.shm.create_pool(file.as_fd(), len as i32, qh, ());
            let buffer = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Argb8888, qh, ());
            pool.destroy();
            self.buffer = Some((buffer, map, (w, h)));
        }
        let t = self.frames;
        let (buffer, map, _) = self.buffer.as_mut().unwrap();
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                let r = (x * 255 / w) as u8;
                let g = (y * 255 / h) as u8;
                let b = ((t * 2) % 256) as u8;
                map[i..i + 4].copy_from_slice(&[b, g, r, 255]);
            }
        }
        for &(mx, my) in &self.marks {
            for dy in -12i32..=12 {
                for dx in -12i32..=12 {
                    let (x, y) = (mx as i32 + dx, my as i32 + dy);
                    if dx * dx + dy * dy <= 144 && x >= 0 && y >= 0 && x < w && y < h {
                        let i = ((y * w + x) * 4) as usize;
                        map[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
                    }
                }
            }
        }
        self.surface.attach(Some(buffer), 0, 0);
        self.surface.damage_buffer(0, 0, w, h);
        self.surface.frame(qh, ());
        self.frame_pending = true;
        self.surface.commit();
        self.frames += 1;
        Ok(())
    }
}

/// Connects to `$WAYLAND_DISPLAY`, maps a window and draws until it is closed, or for
/// `max_frames` frames.
pub fn run(max_frames: Option<u32>) -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::connect_to_env()?;
    run_on(conn, max_frames)
}

pub fn run_on(conn: Connection, max_frames: Option<u32>) -> Result<(), Box<dyn std::error::Error>> {
    let (globals, mut queue) = registry_queue_init::<App>(&conn)?;
    let qh = queue.handle();
    let compositor: WlCompositor = globals.bind(&qh, 1..=6, ())?;
    let shm: WlShm = globals.bind(&qh, 1..=1, ())?;
    let wm: xdg_wm_base::XdgWmBase = globals.bind(&qh, 1..=5, ())?;
    let seat: Option<WlSeat> = globals.bind(&qh, 1..=7, ()).ok();
    let surface = compositor.create_surface(&qh, ());
    let xdg_surface = wm.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg_surface.get_toplevel(&qh, ());
    toplevel.set_title("iDroid-rs Wayland demo".into());
    toplevel.set_app_id("dev.idroid.wayland-demo".into());
    surface.commit();
    let _ = seat;
    let mut app = App {
        surface,
        shm,
        xdg_surface,
        size: (640, 480),
        configured: false,
        frame_pending: false,
        frames: 0,
        closed: false,
        marks: Vec::new(),
        buffer: None,
        pointer: None,
        touch: None,
        pointer_pos: (0.0, 0.0),
    };
    while !app.closed && max_frames.is_none_or(|m| app.frames < m) {
        queue.blocking_dispatch(&mut app)?;
        if app.configured && !app.frame_pending {
            app.draw(&qh)?;
        }
    }
    Ok(())
}

impl Dispatch<WlRegistry, GlobalListContents> for App {
    fn event(
        _: &mut App,
        _: &WlRegistry,
        _: wayland_client::protocol::wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
    }
}

delegate_noop!(App: WlCompositor);
delegate_noop!(App: ignore WlShm);
delegate_noop!(App: WlShmPool);
delegate_noop!(App: ignore WlSurface);

impl Dispatch<WlBuffer, ()> for App {
    fn event(_: &mut App, _: &WlBuffer, _: wl_buffer::Event, _: &(), _: &Connection, _: &QueueHandle<App>) {}
}

impl Dispatch<WlCallback, ()> for App {
    fn event(app: &mut App, _: &WlCallback, e: wl_callback::Event, _: &(), _: &Connection, _: &QueueHandle<App>) {
        if let wl_callback::Event::Done { .. } = e {
            app.frame_pending = false;
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for App {
    fn event(
        _: &mut App,
        wm: &xdg_wm_base::XdgWmBase,
        e: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = e {
            wm.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for App {
    fn event(
        app: &mut App,
        s: &xdg_surface::XdgSurface,
        e: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        if let xdg_surface::Event::Configure { serial } = e {
            s.ack_configure(serial);
            app.configured = true;
            let _ = &app.xdg_surface;
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for App {
    fn event(
        app: &mut App,
        _: &xdg_toplevel::XdgToplevel,
        e: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        match e {
            xdg_toplevel::Event::Configure { width, height, .. } if width > 0 && height > 0 => {
                app.size = (width, height)
            }
            xdg_toplevel::Event::Close => app.closed = true,
            _ => {}
        }
    }
}

impl Dispatch<WlSeat, ()> for App {
    fn event(app: &mut App, seat: &WlSeat, e: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<App>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(c) } = e {
            if c.contains(wl_seat::Capability::Pointer) && app.pointer.is_none() {
                app.pointer = Some(seat.get_pointer(qh, ()));
            }
            if c.contains(wl_seat::Capability::Touch) && app.touch.is_none() {
                app.touch = Some(seat.get_touch(qh, ()));
            }
        }
    }
}

impl Dispatch<WlPointer, ()> for App {
    fn event(app: &mut App, _: &WlPointer, e: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<App>) {
        match e {
            wl_pointer::Event::Enter { surface_x, surface_y, .. }
            | wl_pointer::Event::Motion { surface_x, surface_y, .. } => app.pointer_pos = (surface_x, surface_y),
            wl_pointer::Event::Button { state: WEnum::Value(wl_pointer::ButtonState::Pressed), .. } => {
                app.marks.push(app.pointer_pos)
            }
            _ => {}
        }
    }
}

impl Dispatch<WlTouch, ()> for App {
    fn event(app: &mut App, _: &WlTouch, e: wl_touch::Event, _: &(), _: &Connection, _: &QueueHandle<App>) {
        match e {
            wl_touch::Event::Down { x, y, .. } | wl_touch::Event::Motion { x, y, .. } => app.marks.push((x, y)),
            _ => {}
        }
    }
}
