// SPDX-License-Identifier: GPL-3.0-or-later

//! iDroid-rs: a NativeActivity drawn entirely with wgpu (egui for the launcher), running iOS on
//! ikernel, macOS on Hayate and Linux programs on its own Wayland compositor.

#[cfg(target_os = "android")]
mod audio;
mod gfx;
mod keys;
mod settings;
mod ui;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::PhysicalKey;
use winit::window::{Window, WindowId};

use idroid_panel::{ClientMsg, Phase};
use idroid_session::progress::Shared;
use idroid_session::{ios::IosSession, linux::LinuxSession, mac::MacSession, Paths};

pub use settings::Settings;

/// Which guest the session view shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guest {
    Ios,
    Mac,
    Linux,
}

/// What the platform gives the app.
pub struct Platform {
    pub paths: Paths,
    /// A folder the user can reach over USB (the app's external files directory).
    pub external: Option<PathBuf>,
    #[cfg(target_os = "android")]
    pub android: winit::platform::android::activity::AndroidApp,
}

impl Platform {
    pub fn show_keyboard(&self, show: bool) {
        #[cfg(target_os = "android")]
        {
            if show {
                self.android.show_soft_input(true);
            } else {
                self.android.hide_soft_input(true);
            }
        }
        let _ = show;
    }
}

impl Default for ViewGeom {
    fn default() -> Self {
        ViewGeom { rect: egui::Rect::NOTHING, src: (1, 1), window: 0 }
    }
}

/// The view rectangle of the guest's picture, in egui points, and the picture's size in pixels.
#[derive(Clone, Copy, Debug)]
pub struct ViewGeom {
    pub rect: egui::Rect,
    pub src: (u32, u32),
    /// The Wayland window shown.
    pub window: u64,
}

pub struct App {
    pub platform: Platform,
    pub settings: Settings,
    window: Option<Arc<Window>>,
    gfx: Option<gfx::Gfx>,
    egui_ctx: egui::Context,
    egui_state: Option<egui_winit::State>,
    pub ui: ui::UiState,
    pub ios: Option<IosSession>,
    pub mac: Option<MacSession>,
    pub linux: Option<LinuxSession>,
    pub ios_install: Shared,
    pub mac_download: Shared,
    pub ios_tex: gfx::Tex,
    pub mac_tex: gfx::Tex,
    pub wl_tex: HashMap<(u64, usize), gfx::Tex>,
    pub view: Option<ViewGeom>,
    /// winit touch id -> finger number.
    fingers: HashMap<u64, u32>,
    /// Trackpad mode: the last position of each finger, in pixels.
    last_touch: HashMap<u64, (f64, f64, Instant)>,
    cursor: (f64, f64),
    pub gpu_info: Option<(String, bool)>,
    pub audio: Option<Arc<dyn idroid_session::ios::AudioOut>>,
}

impl App {
    pub fn new(platform: Platform) -> App {
        let _ = std::fs::create_dir_all(&platform.paths.files);
        let _ = std::fs::create_dir_all(platform.paths.ios_home());
        let settings = Settings::load(&platform.paths.settings());
        #[cfg(target_os = "android")]
        let audio: Option<Arc<dyn idroid_session::ios::AudioOut>> = Some(Arc::new(audio::AAudioOut::default()));
        #[cfg(not(target_os = "android"))]
        let audio = None;
        App {
            platform,
            settings,
            window: None,
            gfx: None,
            egui_ctx: egui::Context::default(),
            egui_state: None,
            ui: ui::UiState::default(),
            ios: None,
            mac: None,
            linux: None,
            ios_install: Shared::default(),
            mac_download: Shared::default(),
            ios_tex: gfx::Tex::new("ios", idroid_render::PixelOrder::Rgba),
            mac_tex: gfx::Tex::new("mac", idroid_render::PixelOrder::Bgra),
            wl_tex: HashMap::new(),
            view: None,
            fingers: HashMap::new(),
            last_touch: HashMap::new(),
            cursor: (0.0, 0.0),
            gpu_info: None,
            audio,
        }
    }

    pub fn save_settings(&self) {
        self.settings.save(&self.platform.paths.settings());
    }

    /// The window's size in physical pixels.
    pub fn window_size(&self) -> (u32, u32) {
        self.window.as_ref().map(|w| (w.inner_size().width, w.inner_size().height)).unwrap_or((1280, 720))
    }

    pub fn pixels_per_point(&self) -> f32 {
        self.egui_ctx.pixels_per_point()
    }

    pub fn start_linux(&mut self) -> Result<(), String> {
        if self.linux.is_none() {
            let (w, h) = self.window_size();
            let s =
                LinuxSession::new(&self.platform.paths, w as i32, (h as i32 - 48).max(1)).map_err(|e| e.to_string())?;
            self.linux = Some(s);
        }
        Ok(())
    }

    /// Pulls new guest frames into their textures. True if anything changed on screen.
    fn update_frames(&mut self) -> bool {
        let Some(g) = self.gfx.as_mut() else { return false };
        let mut changed = false;
        if let Some(ios) = &self.ios {
            if let Some(f) = ios.frame_after(self.ios_tex.stream.generation) {
                g.upload(&mut self.ios_tex, f.width, f.height, &f.pixels, f.generation);
                changed = true;
            }
        }
        if let Some(mac) = &self.mac {
            if let Some(f) = mac.frame_after(self.mac_tex.stream.generation) {
                g.upload(&mut self.mac_tex, f.width, f.height, &f.pixels, f.generation);
                changed = true;
            }
        }
        if let Some(linux) = &mut self.linux {
            linux.tick();
            if linux.compositor.take_dirty() {
                changed = true;
            }
            let mut live = std::collections::HashSet::new();
            for w in linux.compositor.windows() {
                for (i, l) in w.layers.iter().enumerate() {
                    live.insert((w.id, i));
                    let t = self
                        .wl_tex
                        .entry((w.id, i))
                        .or_insert_with(|| gfx::Tex::new("wayland", idroid_render::PixelOrder::Bgra));
                    if t.stream.generation != l.image.generation {
                        g.upload(t, l.image.width, l.image.height, &l.image.bgra, l.image.generation);
                        changed = true;
                    }
                }
            }
            let gone: Vec<_> = self.wl_tex.keys().filter(|k| !live.contains(k)).cloned().collect();
            for k in gone {
                if let Some(t) = self.wl_tex.remove(&k) {
                    g.free(t);
                }
            }
        }
        changed
    }

    fn any_session(&self) -> bool {
        self.ios.is_some() || self.mac.is_some() || self.linux.is_some()
    }

    // ------------------------------------------------------------------ input to the guests

    /// A physical-pixel position as (normalized x, y) in the view, if inside it.
    fn to_view(&self, x: f64, y: f64) -> Option<(f32, f32)> {
        let v = self.view?;
        let ppp = self.pixels_per_point();
        let (px, py) = (x as f32 / ppp, y as f32 / ppp);
        if !v.rect.contains(egui::pos2(px, py)) {
            return None;
        }
        Some(((px - v.rect.min.x) / v.rect.width(), (py - v.rect.min.y) / v.rect.height()))
    }

    fn finger(&mut self, id: u64) -> u32 {
        if let Some(f) = self.fingers.get(&id) {
            return *f;
        }
        let used: Vec<u32> = self.fingers.values().cloned().collect();
        let f = (0..32).find(|n| !used.contains(n)).unwrap_or(0);
        self.fingers.insert(id, f);
        f
    }

    /// A touch on the session view. Returns true if a guest took it.
    fn touch(&mut self, id: u64, phase: TouchPhase, x: f64, y: f64) -> bool {
        let Some(guest) = self.ui.viewing else { return false };
        let inside = self.to_view(x, y);
        let began = phase == TouchPhase::Started;
        if began && inside.is_none() {
            return false;
        }
        if !began && !self.fingers.contains_key(&id) {
            return false;
        }
        let (nx, ny) = inside.unwrap_or_else(|| {
            let v = self.view.unwrap_or_default();
            let ppp = self.pixels_per_point();
            (
                ((x as f32 / ppp - v.rect.min.x) / v.rect.width()).clamp(0.0, 1.0),
                ((y as f32 / ppp - v.rect.min.y) / v.rect.height()).clamp(0.0, 1.0),
            )
        });
        let finger = self.finger(id);
        let ended = matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled);
        let src = self.view.map(|v| v.src).unwrap_or((1, 1));
        match guest {
            Guest::Ios => {
                if let Some(ios) = &self.ios {
                    let p = match phase {
                        TouchPhase::Started => Phase::Down,
                        TouchPhase::Moved => Phase::Move,
                        TouchPhase::Ended => Phase::Up,
                        TouchPhase::Cancelled => Phase::Cancel,
                    };
                    ios.send(&ClientMsg::Touch { finger, phase: p, x: nx, y: ny });
                }
            }
            Guest::Mac => {
                if let Some(mac) = &self.mac {
                    let (w, h) = mac.screen();
                    let (mx, my) = ((nx * w as f32) as i32, (ny * h as f32) as i32);
                    if self.settings.mac_trackpad {
                        let now = Instant::now();
                        match phase {
                            TouchPhase::Started => {
                                self.last_touch.insert(id, (x, y, now));
                            }
                            TouchPhase::Moved => {
                                if let Some((lx, ly, t0)) = self.last_touch.get(&id).cloned() {
                                    if finger == 0 {
                                        mac.pointer_by((x - lx) as i32, (y - ly) as i32);
                                    } else {
                                        mac.wheel(((ly - y) / 20.0) as i32, ((x - lx) / 20.0) as i32);
                                    }
                                    self.last_touch.insert(id, (x, y, t0));
                                }
                            }
                            _ => {
                                if let Some((_, _, t0)) = self.last_touch.remove(&id) {
                                    if t0.elapsed() < Duration::from_millis(200) {
                                        mac.button(if finger == 1 { 1 } else { 0 }, true);
                                        mac.button(if finger == 1 { 1 } else { 0 }, false);
                                    }
                                }
                            }
                        }
                    } else if finger == 0 {
                        mac.pointer_to(mx, my);
                        match phase {
                            TouchPhase::Started => mac.button(0, true),
                            TouchPhase::Ended | TouchPhase::Cancelled => mac.button(0, false),
                            _ => {}
                        }
                    }
                }
            }
            Guest::Linux => {
                if let (Some(linux), Some(v)) = (&mut self.linux, self.view) {
                    let (wx, wy) = (nx as f64 * src.0 as f64, ny as f64 * src.1 as f64);
                    let c = &mut linux.compositor;
                    match phase {
                        TouchPhase::Started => c.touch_down(v.window, finger as i32, wx, wy),
                        TouchPhase::Moved => c.touch_motion(v.window, finger as i32, wx, wy),
                        TouchPhase::Ended => c.touch_up(finger as i32),
                        TouchPhase::Cancelled => c.touch_cancel(),
                    }
                }
            }
        }
        if ended {
            self.fingers.remove(&id);
        }
        true
    }

    fn mouse_moved(&mut self, x: f64, y: f64) -> bool {
        self.cursor = (x, y);
        let (Some(guest), Some((nx, ny))) = (self.ui.viewing, self.to_view(x, y)) else { return false };
        let src = self.view.map(|v| v.src).unwrap_or((1, 1));
        match guest {
            Guest::Ios => {
                if let Some(ios) = &self.ios {
                    ios.send(&ClientMsg::Pointer { buttons: 0, absolute: true, x: nx, y: ny });
                }
            }
            Guest::Mac => {
                if let Some(mac) = &self.mac {
                    let (w, h) = mac.screen();
                    mac.pointer_to((nx * w as f32) as i32, (ny * h as f32) as i32);
                }
            }
            Guest::Linux => {
                if let (Some(l), Some(v)) = (&mut self.linux, self.view) {
                    l.compositor.pointer_motion(v.window, nx as f64 * src.0 as f64, ny as f64 * src.1 as f64);
                }
            }
        }
        true
    }

    fn mouse_button(&mut self, button: MouseButton, pressed: bool) -> bool {
        let Some(guest) = self.ui.viewing else { return false };
        let Some((nx, ny)) = self.to_view(self.cursor.0, self.cursor.1) else { return false };
        let b = match button {
            MouseButton::Left => 0u8,
            MouseButton::Right => 1,
            MouseButton::Middle => 2,
            _ => return false,
        };
        match guest {
            Guest::Ios => {
                if let Some(ios) = &self.ios {
                    let buttons = if pressed { 1u32 << b } else { 0 };
                    ios.send(&ClientMsg::Pointer { buttons, absolute: true, x: nx, y: ny });
                }
            }
            Guest::Mac => {
                if let Some(mac) = &self.mac {
                    mac.button(b, pressed);
                }
            }
            Guest::Linux => {
                if let Some(l) = &mut self.linux {
                    l.compositor.pointer_button(0x110 + b as u32, pressed);
                }
            }
        }
        true
    }

    fn wheel(&mut self, dx: f32, dy: f32) -> bool {
        let Some(guest) = self.ui.viewing else { return false };
        if self.to_view(self.cursor.0, self.cursor.1).is_none() {
            return false;
        }
        match guest {
            Guest::Ios => {
                if let Some(ios) = &self.ios {
                    ios.send(&ClientMsg::Wheel { dy, dx });
                }
            }
            Guest::Mac => {
                if let Some(mac) = &self.mac {
                    mac.wheel(dy.round() as i32, dx.round() as i32);
                }
            }
            Guest::Linux => {
                if let Some(l) = &mut self.linux {
                    l.compositor.pointer_axis(-dx as f64 * 10.0, -dy as f64 * 10.0);
                }
            }
        }
        true
    }

    fn key(&mut self, code: winit::keyboard::KeyCode, pressed: bool) -> bool {
        let Some(guest) = self.ui.viewing else { return false };
        match guest {
            Guest::Ios => {
                let (Some(ios), Some((page, usage))) = (&self.ios, keys::hid(code)) else { return false };
                ios.send(&ClientMsg::Key { page, usage, down: pressed });
            }
            Guest::Mac => {
                let (Some(mac), Some(k)) = (&self.mac, keys::evdev(code)) else { return false };
                mac.key(k, pressed);
            }
            Guest::Linux => {
                let (Some(l), Some(k)) = (&mut self.linux, keys::evdev(code)) else { return false };
                l.compositor.key(k as u32, pressed);
            }
        }
        true
    }

    fn redraw(&mut self) {
        let changed = self.update_frames();
        let (Some(window), Some(state)) = (self.window.clone(), self.egui_state.as_mut()) else { return };
        let raw = state.take_egui_input(&window);
        let ctx = self.egui_ctx.clone();
        let out = ctx.run_ui(raw, |ui| ui::draw(self, ui));
        if let Some(state) = self.egui_state.as_mut() {
            state.handle_platform_output(&window, out.platform_output.clone());
        }
        let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
        if let Some(g) = self.gfx.as_mut() {
            g.paint(&out.textures_delta, &prims, out.pixels_per_point);
        }
        if let Some(l) = &mut self.linux {
            l.compositor.frame_done();
        }
        let repaint = out.viewport_output.values().any(|v| v.repaint_delay.is_zero());
        if repaint || changed || self.ui.viewing.is_some() || self.busy() {
            window.request_redraw();
        }
    }

    fn busy(&self) -> bool {
        use idroid_session::progress::Phase as P;
        self.any_session() || self.ios_install.get().phase == P::Running || self.mac_download.get().phase == P::Running
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        let window = match &self.window {
            Some(w) => w.clone(),
            None => {
                let attrs = Window::default_attributes().with_title("iDroid-rs");
                match el.create_window(attrs) {
                    Ok(w) => Arc::new(w),
                    Err(e) => {
                        log::error!("window: {e}");
                        return;
                    }
                }
            }
        };
        self.window = Some(window.clone());
        match gfx::Gfx::new(window.clone()) {
            Ok(g) => {
                let info = g.adapter_info();
                self.gpu_info =
                    Some((format!("{} ({:?})", info.name, info.backend), info.backend == wgpu::Backend::Vulkan));
                // Every texture is registered again with the new renderer.
                self.ios_tex.id = None;
                self.mac_tex.id = None;
                self.ios_tex.stream.generation = 0;
                self.mac_tex.stream.generation = 0;
                self.wl_tex.clear();
                self.gfx = Some(g);
            }
            Err(e) => log::error!("wgpu: {e}"),
        }
        self.egui_ctx.set_zoom_factor(self.settings.ui_scale.clamp(0.5, 3.0));
        self.egui_state = Some(egui_winit::State::new(
            self.egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            self.gfx.as_ref().map(|g| g.max_texture_side()),
        ));
        window.request_redraw();
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        // Android takes the surface away; the guests keep running.
        self.gfx = None;
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let guest_took = match &event {
            WindowEvent::Touch(t) => self.touch(t.id, t.phase, t.location.x, t.location.y),
            WindowEvent::CursorMoved { position, .. } => self.mouse_moved(position.x, position.y),
            WindowEvent::MouseInput { state, button, .. } => {
                self.mouse_button(*button, *state == ElementState::Pressed)
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (*x, *y),
                    MouseScrollDelta::PixelDelta(p) => (p.x as f32 / 20.0, p.y as f32 / 20.0),
                };
                self.wheel(dx, dy)
            }
            WindowEvent::KeyboardInput { event, .. } => match event.physical_key {
                PhysicalKey::Code(code) => {
                    // Android's back leaves the session view.
                    if code == winit::keyboard::KeyCode::BrowserBack && event.state == ElementState::Pressed {
                        if self.ui.viewing == Some(Guest::Ios) {
                            if let Some(ios) = &self.ios {
                                ios.home();
                            }
                        } else {
                            self.ui.viewing = None;
                        }
                        true
                    } else {
                        self.key(code, event.state == ElementState::Pressed)
                    }
                }
                _ => false,
            },
            _ => false,
        };
        if !guest_took {
            if let (Some(state), Some(w)) = (self.egui_state.as_mut(), self.window.as_ref()) {
                let r = state.on_window_event(w, &event);
                if r.repaint {
                    w.request_redraw();
                }
            }
        }
        match event {
            WindowEvent::CloseRequested => {
                if let Some(ios) = &self.ios {
                    ios.stop();
                }
                el.exit();
            }
            WindowEvent::Resized(size) => {
                if let Some(g) = self.gfx.as_mut() {
                    g.resize(size.width, size.height);
                }
                if let Some(l) = &mut self.linux {
                    l.compositor.resize(size.width as i32, (size.height as i32 - 48).max(1));
                }
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => self.redraw(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if self.busy() {
            // Guests draw on their own clock; look for new frames at the display's rate.
            el.set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(8)));
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        } else {
            el.set_control_flow(ControlFlow::Wait);
        }
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    android_logger::init_once(
        android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("idroid"),
    );
    let files = app.internal_data_path().unwrap_or_else(|| PathBuf::from("/data/local/tmp/idroid"));
    let libs = idroid_session::paths::own_library_dir().unwrap_or_else(|| files.clone());
    let external = app.external_data_path();
    log::info!("files {}, libraries {}", files.display(), libs.display());
    let event_loop = EventLoop::builder().with_android_app(app.clone()).build().expect("event loop");
    let mut state = App::new(Platform { paths: Paths::new(files, libs), external, android: app });
    if let Err(e) = event_loop.run_app(&mut state) {
        log::error!("event loop: {e}");
    }
}

#[cfg(not(target_os = "android"))]
pub fn desktop_main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let files = std::env::current_dir().unwrap().join("idroid-data");
    let libs =
        std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())).unwrap_or_else(|| files.clone());
    let event_loop = EventLoop::new().expect("event loop");
    let mut state = App::new(Platform { paths: Paths::new(files, libs), external: None });
    event_loop.run_app(&mut state).expect("event loop");
}

#[cfg(target_os = "android")]
pub fn desktop_main() {}
