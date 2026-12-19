// SPDX-License-Identifier: GPL-3.0-or-later

//! The protocol's globals and requests: wl_compositor, wl_subcompositor, wl_shm, wl_seat,
//! wl_output, wl_data_device_manager (no clipboard yet) and xdg_wm_base.

use std::sync::{Arc, Mutex};

use wayland_protocols::xdg::shell::server::{
    xdg_popup::{self, XdgPopup},
    xdg_positioner::{self, XdgPositioner},
    xdg_surface::{self, XdgSurface},
    xdg_toplevel::{self, XdgToplevel},
    xdg_wm_base::{self, XdgWmBase},
};
use wayland_server::backend::{ClientId, ObjectId};
use wayland_server::protocol::{
    wl_buffer::{self, WlBuffer},
    wl_callback::WlCallback,
    wl_compositor::{self, WlCompositor},
    wl_data_device::{self, WlDataDevice},
    wl_data_device_manager::{self, WlDataDeviceManager},
    wl_data_source::{self, WlDataSource},
    wl_keyboard::{self, WlKeyboard},
    wl_output::{self, WlOutput},
    wl_pointer::{self, WlPointer},
    wl_region::{self, WlRegion},
    wl_seat::{self, WlSeat},
    wl_shm::{self, WlShm},
    wl_shm_pool::{self, WlShmPool},
    wl_subcompositor::{self, WlSubcompositor},
    wl_subsurface::{self, WlSubsurface},
    wl_surface::{self, WlSurface},
    wl_touch::{self, WlTouch},
};
use wayland_server::{Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum};

use crate::shm::{BufferData, Pool};
use crate::{Image, Pending, Role, State, SurfaceState};

pub fn create_globals(dh: &DisplayHandle) {
    dh.create_global::<State, WlCompositor, ()>(6, ());
    dh.create_global::<State, WlSubcompositor, ()>(1, ());
    dh.create_global::<State, WlShm, ()>(1, ());
    dh.create_global::<State, WlSeat, ()>(7, ());
    dh.create_global::<State, WlOutput, ()>(4, ());
    dh.create_global::<State, WlDataDeviceManager, ()>(3, ());
    dh.create_global::<State, XdgWmBase, ()>(5, ());
}

macro_rules! simple_global {
    ($iface:ty) => {
        impl GlobalDispatch<$iface, ()> for State {
            fn bind(
                _: &mut State,
                _: &DisplayHandle,
                _: &Client,
                r: New<$iface>,
                _: &(),
                init: &mut DataInit<'_, State>,
            ) {
                init.init(r, ());
            }
        }
    };
}

simple_global!(WlCompositor);
simple_global!(WlSubcompositor);
simple_global!(WlDataDeviceManager);
simple_global!(XdgWmBase);

impl GlobalDispatch<WlShm, ()> for State {
    fn bind(_: &mut State, _: &DisplayHandle, _: &Client, r: New<WlShm>, _: &(), init: &mut DataInit<'_, State>) {
        let shm = init.init(r, ());
        shm.format(wl_shm::Format::Argb8888);
        shm.format(wl_shm::Format::Xrgb8888);
    }
}

impl GlobalDispatch<WlSeat, ()> for State {
    fn bind(_: &mut State, _: &DisplayHandle, _: &Client, r: New<WlSeat>, _: &(), init: &mut DataInit<'_, State>) {
        let seat = init.init(r, ());
        seat.capabilities(wl_seat::Capability::Pointer | wl_seat::Capability::Keyboard | wl_seat::Capability::Touch);
        if seat.version() >= 2 {
            seat.name("seat0".into());
        }
    }
}

impl GlobalDispatch<WlOutput, ()> for State {
    fn bind(
        state: &mut State,
        _: &DisplayHandle,
        _: &Client,
        r: New<WlOutput>,
        _: &(),
        init: &mut DataInit<'_, State>,
    ) {
        let out = init.init(r, ());
        send_output(state, &out);
        state.outputs.push(out);
    }
}

fn send_output(state: &State, out: &WlOutput) {
    let (w, h) = state.output_size;
    out.geometry(
        0,
        0,
        0,
        0,
        wl_output::Subpixel::Unknown,
        "Android".into(),
        "iDroid-rs".into(),
        wl_output::Transform::Normal,
    );
    out.mode(wl_output::Mode::Current | wl_output::Mode::Preferred, w, h, 60_000);
    if out.version() >= 2 {
        out.scale(1);
    }
    if out.version() >= 4 {
        out.name("ANDROID-1".into());
        out.description("The Android app's window".into());
    }
    if out.version() >= 2 {
        out.done();
    }
}

pub fn send_output_modes(state: &mut State) {
    for out in state.outputs.clone() {
        send_output(state, &out);
    }
}

pub fn configure_toplevel(state: &mut State, id: &ObjectId) {
    let (w, h) = state.output_size;
    let serial = state.next_serial();
    let Some(s) = state.surfaces.get(id) else { return };
    if let Role::Toplevel { xdg, toplevel } = &s.role {
        // maximized (1) and activated (4), as u32s.
        let states: Vec<u8> = [1u32, 4].iter().flat_map(|v| v.to_ne_bytes()).collect();
        toplevel.configure(w, h, states);
        xdg.configure(serial);
    }
}

// ------------------------------------------------------------------ compositor and surfaces

impl Dispatch<WlCompositor, ()> for State {
    fn request(
        state: &mut State,
        _: &Client,
        _: &WlCompositor,
        req: wl_compositor::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, State>,
    ) {
        match req {
            wl_compositor::Request::CreateSurface { id } => {
                let wl = init.init(id, ());
                let sid = state.next_id;
                state.next_id += 1;
                state.surfaces.insert(
                    wl.id(),
                    SurfaceState {
                        wl,
                        id: sid,
                        pending: Pending::default(),
                        frames: Vec::new(),
                        image: None,
                        role: Role::None,
                        title: String::new(),
                        app_id: String::new(),
                        configured: false,
                        mapped_order: 0,
                    },
                );
            }
            wl_compositor::Request::CreateRegion { id } => {
                init.init(id, ());
            }
            _ => {}
        }
    }
}

impl Dispatch<WlRegion, ()> for State {
    fn request(
        _: &mut State,
        _: &Client,
        _: &WlRegion,
        _: wl_region::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
    }
}

impl Dispatch<WlCallback, ()> for State {
    fn request(
        _: &mut State,
        _: &Client,
        _: &WlCallback,
        _: wayland_server::protocol::wl_callback::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
    }
}

impl Dispatch<WlSurface, ()> for State {
    fn request(
        state: &mut State,
        _: &Client,
        surface: &WlSurface,
        req: wl_surface::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, State>,
    ) {
        let id = surface.id();
        match req {
            wl_surface::Request::Attach { buffer, .. } => {
                if let Some(s) = state.surfaces.get_mut(&id) {
                    s.pending.buffer = Some(buffer);
                }
            }
            wl_surface::Request::Frame { callback } => {
                let cb = init.init(callback, ());
                if let Some(s) = state.surfaces.get_mut(&id) {
                    s.pending.frames.push(cb);
                }
            }
            wl_surface::Request::Commit => commit(state, &id),
            wl_surface::Request::Destroy => {}
            _ => {}
        }
    }

    fn destroyed(state: &mut State, _: ClientId, surface: &WlSurface, _: &()) {
        let id = surface.id();
        state.surfaces.remove(&id);
        if state.pointer_focus.as_ref() == Some(&id) {
            state.pointer_focus = None;
        }
        if state.keyboard_focus.as_ref() == Some(&id) {
            state.keyboard_focus = None;
        }
        state.touch_focus.retain(|_, v| *v != id);
        state.dirty = true;
    }
}

fn commit(state: &mut State, id: &ObjectId) {
    let needs_configure = {
        let Some(s) = state.surfaces.get_mut(id) else { return };
        let frames = std::mem::take(&mut s.pending.frames);
        s.frames.extend(frames);
        if let Some((x, y)) = s.pending.sub_pos.take() {
            if let Role::Subsurface { x: sx, y: sy, .. } = &mut s.role {
                *sx = x;
                *sy = y;
            }
        }
        if let Some(buffer) = s.pending.buffer.take() {
            match buffer {
                Some(b) => {
                    if let Some(data) = b.data::<BufferData>() {
                        if let Some(bgra) = data.copy_bgra() {
                            state.generation += 1;
                            let first = s.image.is_none();
                            s.image = Some(Image {
                                width: data.width as u32,
                                height: data.height as u32,
                                bgra: Arc::new(bgra),
                                generation: state.generation,
                            });
                            if first {
                                s.mapped_order = state.generation;
                            }
                        }
                    }
                    // The pixels are copied: the client may draw into the buffer again.
                    b.release();
                }
                None => s.image = None,
            }
            state.dirty = true;
        }
        matches!(s.role, Role::Toplevel { .. }) && !s.configured
    };
    if needs_configure {
        if let Some(s) = state.surfaces.get_mut(id) {
            s.configured = true;
        }
        configure_toplevel(state, id);
    }
}

// ------------------------------------------------------------------ subsurfaces

impl Dispatch<WlSubcompositor, ()> for State {
    fn request(
        state: &mut State,
        _: &Client,
        _: &WlSubcompositor,
        req: wl_subcompositor::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, State>,
    ) {
        if let wl_subcompositor::Request::GetSubsurface { id, surface, parent } = req {
            init.init(id, surface.id());
            if let Some(s) = state.surfaces.get_mut(&surface.id()) {
                s.role = Role::Subsurface { parent: parent.id(), x: 0, y: 0 };
            }
        }
    }
}

impl Dispatch<WlSubsurface, ObjectId> for State {
    fn request(
        state: &mut State,
        _: &Client,
        _: &WlSubsurface,
        req: wl_subsurface::Request,
        surface: &ObjectId,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
        match req {
            wl_subsurface::Request::SetPosition { x, y } => {
                if let Some(s) = state.surfaces.get_mut(surface) {
                    s.pending.sub_pos = Some((x, y));
                }
            }
            wl_subsurface::Request::Destroy => {
                if let Some(s) = state.surfaces.get_mut(surface) {
                    s.role = Role::None;
                    s.image = None;
                }
                state.dirty = true;
            }
            _ => {}
        }
    }
}

// ------------------------------------------------------------------ shm

impl Dispatch<WlShm, ()> for State {
    fn request(
        _: &mut State,
        _: &Client,
        shm: &WlShm,
        req: wl_shm::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, State>,
    ) {
        if let wl_shm::Request::CreatePool { id, fd, size } = req {
            match Pool::new(fd, size) {
                Some(pool) => {
                    init.init(id, pool);
                }
                None => shm.post_error(wl_shm::Error::InvalidFd, "the pool cannot be mapped"),
            }
        }
    }
}

impl Dispatch<WlShmPool, Arc<Mutex<Pool>>> for State {
    fn request(
        _: &mut State,
        _: &Client,
        pool_res: &WlShmPool,
        req: wl_shm_pool::Request,
        pool: &Arc<Mutex<Pool>>,
        _: &DisplayHandle,
        init: &mut DataInit<'_, State>,
    ) {
        match req {
            wl_shm_pool::Request::CreateBuffer { id, offset, width, height, stride, format } => {
                let format = match format {
                    WEnum::Value(f @ (wl_shm::Format::Argb8888 | wl_shm::Format::Xrgb8888)) => f,
                    _ => {
                        pool_res.post_error(wl_shm::Error::InvalidFormat, "only ARGB8888 and XRGB8888");
                        return;
                    }
                };
                init.init(id, BufferData { pool: pool.clone(), offset, width, height, stride, format });
            }
            wl_shm_pool::Request::Resize { size } if !pool.lock().unwrap().resize(size) => {
                pool_res.post_error(wl_shm::Error::InvalidFd, "the pool cannot be resized");
            }
            _ => {}
        }
    }
}

impl Dispatch<WlBuffer, BufferData> for State {
    fn request(
        _: &mut State,
        _: &Client,
        _: &WlBuffer,
        _: wl_buffer::Request,
        _: &BufferData,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
    }
}

// ------------------------------------------------------------------ seat

impl Dispatch<WlSeat, ()> for State {
    fn request(
        state: &mut State,
        _: &Client,
        _: &WlSeat,
        req: wl_seat::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, State>,
    ) {
        match req {
            wl_seat::Request::GetPointer { id } => {
                let p = init.init(id, ());
                state.pointers.push(p);
            }
            wl_seat::Request::GetKeyboard { id } => {
                let k = init.init(id, ());
                k.keymap(wl_keyboard::KeymapFormat::XkbV1, state.keymap.fd(), state.keymap.size());
                if k.version() >= 4 {
                    k.repeat_info(30, 400);
                }
                state.keyboards.push(k);
            }
            wl_seat::Request::GetTouch { id } => {
                let t = init.init(id, ());
                state.touches.push(t);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn request(
        _: &mut State,
        _: &Client,
        _: &WlPointer,
        _: wl_pointer::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
    }
    fn destroyed(state: &mut State, _: ClientId, r: &WlPointer, _: &()) {
        state.pointers.retain(|p| p.id() != r.id());
    }
}

impl Dispatch<WlKeyboard, ()> for State {
    fn request(
        _: &mut State,
        _: &Client,
        _: &WlKeyboard,
        _: wl_keyboard::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
    }
    fn destroyed(state: &mut State, _: ClientId, r: &WlKeyboard, _: &()) {
        state.keyboards.retain(|k| k.id() != r.id());
    }
}

impl Dispatch<WlTouch, ()> for State {
    fn request(
        _: &mut State,
        _: &Client,
        _: &WlTouch,
        _: wl_touch::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
    }
    fn destroyed(state: &mut State, _: ClientId, r: &WlTouch, _: &()) {
        state.touches.retain(|t| t.id() != r.id());
    }
}

impl Dispatch<WlOutput, ()> for State {
    fn request(
        _: &mut State,
        _: &Client,
        _: &WlOutput,
        _: wl_output::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
    }
    fn destroyed(state: &mut State, _: ClientId, r: &WlOutput, _: &()) {
        state.outputs.retain(|o| o.id() != r.id());
    }
}

// ------------------------------------------------------------------ data device (no clipboard yet)

impl Dispatch<WlDataDeviceManager, ()> for State {
    fn request(
        _: &mut State,
        _: &Client,
        _: &WlDataDeviceManager,
        req: wl_data_device_manager::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, State>,
    ) {
        match req {
            wl_data_device_manager::Request::CreateDataSource { id } => {
                init.init(id, ());
            }
            wl_data_device_manager::Request::GetDataDevice { id, .. } => {
                init.init(id, ());
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataSource, ()> for State {
    fn request(
        _: &mut State,
        _: &Client,
        _: &WlDataSource,
        _: wl_data_source::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    fn request(
        _: &mut State,
        _: &Client,
        _: &WlDataDevice,
        _: wl_data_device::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
    }
}

// ------------------------------------------------------------------ xdg-shell

impl Dispatch<XdgWmBase, ()> for State {
    fn request(
        _: &mut State,
        _: &Client,
        _: &XdgWmBase,
        req: xdg_wm_base::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, State>,
    ) {
        match req {
            xdg_wm_base::Request::CreatePositioner { id } => {
                init.init(id, Mutex::new(Positioner::default()));
            }
            xdg_wm_base::Request::GetXdgSurface { id, surface } => {
                let _ = surface;
                init.init(id, surface.id());
            }
            _ => {}
        }
    }
}

#[derive(Default, Clone, Copy)]
pub struct Positioner {
    size: (i32, i32),
    anchor_rect: (i32, i32, i32, i32),
    anchor: u32,
    gravity: u32,
    offset: (i32, i32),
}

impl Positioner {
    /// The popup's position relative to its parent, from the anchor point and gravity.
    fn place(&self) -> (i32, i32, i32, i32) {
        let (ax, ay, aw, ah) = self.anchor_rect;
        let (w, h) = self.size;
        // xdg_positioner anchor/gravity: 0 none, 1 top, 2 bottom, 3 left, 4 right, 5 top_left,
        // 6 bottom_left, 7 top_right, 8 bottom_right.
        let px = match self.anchor {
            3 | 5 | 6 => ax,
            4 | 7 | 8 => ax + aw,
            _ => ax + aw / 2,
        };
        let py = match self.anchor {
            1 | 5 | 7 => ay,
            2 | 6 | 8 => ay + ah,
            _ => ay + ah / 2,
        };
        let x = match self.gravity {
            3 | 5 | 6 => px - w,
            4 | 7 | 8 => px,
            _ => px - w / 2,
        };
        let y = match self.gravity {
            1 | 5 | 7 => py - h,
            2 | 6 | 8 => py,
            _ => py - h / 2,
        };
        (x + self.offset.0, y + self.offset.1, w, h)
    }
}

impl Dispatch<XdgPositioner, Mutex<Positioner>> for State {
    fn request(
        _: &mut State,
        _: &Client,
        _: &XdgPositioner,
        req: xdg_positioner::Request,
        p: &Mutex<Positioner>,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
        let mut p = p.lock().unwrap();
        match req {
            xdg_positioner::Request::SetSize { width, height } => p.size = (width, height),
            xdg_positioner::Request::SetAnchorRect { x, y, width, height } => p.anchor_rect = (x, y, width, height),
            xdg_positioner::Request::SetAnchor { anchor } => {
                p.anchor = anchor.into_result().map(|a| a as u32).unwrap_or(0)
            }
            xdg_positioner::Request::SetGravity { gravity } => {
                p.gravity = gravity.into_result().map(|g| g as u32).unwrap_or(0)
            }
            xdg_positioner::Request::SetOffset { x, y } => p.offset = (x, y),
            _ => {}
        }
    }
}

impl Dispatch<XdgSurface, ObjectId> for State {
    fn request(
        state: &mut State,
        _: &Client,
        xdg: &XdgSurface,
        req: xdg_surface::Request,
        surface: &ObjectId,
        _: &DisplayHandle,
        init: &mut DataInit<'_, State>,
    ) {
        match req {
            xdg_surface::Request::GetToplevel { id } => {
                let toplevel = init.init(id, surface.clone());
                if let Some(s) = state.surfaces.get_mut(surface) {
                    s.role = Role::Toplevel { xdg: xdg.clone(), toplevel };
                    s.configured = false;
                }
            }
            xdg_surface::Request::GetPopup { id, parent, positioner } => {
                let popup = init.init(id, surface.clone());
                let place =
                    positioner.data::<Mutex<Positioner>>().map(|p| p.lock().unwrap().place()).unwrap_or_default();
                let parent_surface = parent.as_ref().and_then(|p| p.data::<ObjectId>().cloned());
                let Some(parent_surface) = parent_surface else { return };
                if let Some(s) = state.surfaces.get_mut(surface) {
                    s.role = Role::Popup {
                        _xdg: xdg.clone(),
                        _popup: popup.clone(),
                        parent: parent_surface,
                        x: place.0,
                        y: place.1,
                    };
                }
                popup.configure(place.0, place.1, place.2, place.3);
                let serial = state.next_serial();
                xdg.configure(serial);
            }
            xdg_surface::Request::AckConfigure { .. } | xdg_surface::Request::SetWindowGeometry { .. } => {}
            xdg_surface::Request::Destroy => {}
            _ => {}
        }
    }
}

impl Dispatch<XdgToplevel, ObjectId> for State {
    fn request(
        state: &mut State,
        _: &Client,
        _: &XdgToplevel,
        req: xdg_toplevel::Request,
        surface: &ObjectId,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
        match req {
            xdg_toplevel::Request::SetTitle { title } => {
                if let Some(s) = state.surfaces.get_mut(surface) {
                    s.title = title;
                }
                state.dirty = true;
            }
            xdg_toplevel::Request::SetAppId { app_id } => {
                if let Some(s) = state.surfaces.get_mut(surface) {
                    s.app_id = app_id;
                }
            }
            xdg_toplevel::Request::Destroy => {
                if let Some(s) = state.surfaces.get_mut(surface) {
                    s.role = Role::None;
                    s.image = None;
                }
                state.dirty = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<XdgPopup, ObjectId> for State {
    fn request(
        state: &mut State,
        _: &Client,
        _: &XdgPopup,
        req: xdg_popup::Request,
        surface: &ObjectId,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
        if let xdg_popup::Request::Destroy = req {
            if let Some(s) = state.surfaces.get_mut(surface) {
                s.role = Role::None;
                s.image = None;
            }
            state.dirty = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Positioner;

    #[test]
    fn popup_below_its_anchor() {
        // A menu under a button at (10, 20) 30x10: anchor bottom_left, gravity bottom_right.
        let p = Positioner { size: (100, 50), anchor_rect: (10, 20, 30, 10), anchor: 6, gravity: 8, offset: (0, 2) };
        assert_eq!(p.place(), (10, 32, 100, 50));
    }
}
