// SPDX-License-Identifier: GPL-3.0-or-later

//! The launcher (egui) and the session view.

use egui::{Color32, RichText, Ui};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use idroid_session::checks::{self, Verdict};
use idroid_session::progress::{Phase, Status};
use idroid_session::{ios, mac};

use crate::{App, Guest, ViewGeom};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Systems,
    Device,
    Settings,
    Logs,
    About,
}

#[derive(Default)]
pub struct UiState {
    pub tab: Tab,
    /// The guest shown full screen, if any.
    pub viewing: Option<Guest>,
    pub checks: Option<Vec<checks::Check>>,
    pub message: Option<String>,
    pub linux_window: Option<u64>,
    pub keyboard: bool,
    pub stop_install: Arc<AtomicBool>,
}

/// What the session view draws: the root texture, its size, the Wayland window, and the other layers.
type Shown = (egui::TextureId, (u32, u32), u64, Vec<(egui::TextureId, egui::Rect)>);

const ACCENT: Color32 = Color32::from_rgb(61, 220, 132);

pub fn draw(app: &mut App, ui: &mut Ui) {
    if let Some(g) = app.ui.viewing {
        return session_view(app, ui, g);
    }
    app.view = None;
    egui::Panel::top("tabs").show(ui, |ui| {
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("iDroid-rs").strong().size(20.0).color(ACCENT));
            ui.separator();
            for (t, name) in [
                (Tab::Systems, "Systems"),
                (Tab::Device, "Device check"),
                (Tab::Settings, "Settings"),
                (Tab::Logs, "Logs"),
                (Tab::About, "About"),
            ] {
                ui.selectable_value(&mut app.ui.tab, t, name);
            }
        });
        ui.add_space(4.0);
    });
    egui::CentralPanel::default().show(ui, |ui| {
        if let Some(m) = app.ui.message.clone() {
            ui.horizontal(|ui| {
                ui.colored_label(Color32::from_rgb(255, 180, 80), m);
                if ui.small_button("x").clicked() {
                    app.ui.message = None;
                }
            });
        }
        egui::ScrollArea::vertical().show(ui, |ui| match app.ui.tab {
            Tab::Systems => systems(app, ui),
            Tab::Device => device(app, ui),
            Tab::Settings => settings(app, ui),
            Tab::Logs => logs(app, ui),
            Tab::About => about(ui),
        });
    });
}

fn progress(ui: &mut Ui, s: &Status) {
    match &s.phase {
        Phase::Running => {
            let text = if s.total > 0 {
                format!("{}: {:.1} / {:.1} GB", s.step, s.done as f64 / 1e9, s.total as f64 / 1e9)
            } else {
                s.step.clone()
            };
            ui.add(egui::ProgressBar::new(s.fraction()).text(text).animate(s.total == 0));
        }
        Phase::Failed(e) => {
            ui.colored_label(Color32::from_rgb(255, 90, 90), e);
        }
        Phase::Done => {
            ui.colored_label(ACCENT, "done");
        }
        Phase::Idle => {}
    }
}

fn card(ui: &mut Ui, title: &str, subtitle: &str, add: impl FnOnce(&mut Ui)) {
    egui::Frame::group(ui.style()).inner_margin(12.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(title).strong().size(18.0));
        ui.label(RichText::new(subtitle).weak());
        ui.add_space(6.0);
        add(ui);
    });
    ui.add_space(8.0);
}

fn systems(app: &mut App, ui: &mut Ui) {
    let paths = app.platform.paths.clone();

    // iOS
    let t = idroid_firmware::IOS_IPHONE14_7;
    card(
        ui,
        &format!("{} {} ({})", t.os, t.version, t.build),
        "iPhone 14 firmware, run natively on ikernel (Rust) - no emulation, no root",
        |ui| {
            let installed = ios::installed(&paths);
            let st = app.ios_install.get();
            ui.horizontal_wrapped(|ui| {
                if let Some(s) = &app.ios {
                    let state = match s.exited() {
                        Some(e) => format!("ended: {e}"),
                        None if s.connected() => "running".into(),
                        None => "booting...".into(),
                    };
                    ui.label(state);
                    if ui.button("Show").clicked() {
                        app.ui.viewing = Some(Guest::Ios);
                    }
                    if ui.button("Home").clicked() {
                        s.home();
                    }
                    if ui.button("Shut down").clicked() {
                        s.stop();
                        app.ios = None;
                    }
                } else if installed {
                    if ui.button(RichText::new("Boot iOS").strong()).clicked() {
                        let o = ios::Options {
                            refresh_hz: app.settings.ios_refresh_hz,
                            extra: app
                                .settings
                                .ios_extra
                                .lines()
                                .map(str::trim)
                                .filter(|l| !l.is_empty())
                                .map(String::from)
                                .collect(),
                        };
                        match ios::IosSession::boot(&paths, &o, app.audio.clone()) {
                            Ok(s) => {
                                app.ios = Some(s);
                                app.ui.viewing = Some(Guest::Ios);
                            }
                            Err(e) => app.ui.message = Some(format!("iOS: {e}")),
                        }
                    }
                    if st.phase != Phase::Running && ui.button("Reinstall").clicked() {
                        start_ios_install(app);
                    }
                } else if st.phase != Phase::Running {
                    if ui.button(RichText::new("Download and install (~11 GB from Apple)").strong()).clicked() {
                        start_ios_install(app);
                    }
                } else if ui.button("Stop").clicked() {
                    app.ui.stop_install.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            });
            progress(ui, &st);
        },
    );

    // macOS
    card(ui, "macOS (latest)", "Apple's virtual Mac (VirtualMac2,1) on Hayate's arm64 translator", |ui| {
        let machines = mac::machines(&paths, app.platform.external.as_deref());
        if let Some(m) = &app.mac {
            ui.horizontal_wrapped(|ui| {
                ui.label("running");
                if ui.button("Show").clicked() {
                    app.ui.viewing = Some(Guest::Mac);
                }
                if ui.button("Power button").clicked() {
                    m.power_button();
                }
            });
            progress(ui, &m.status.get());
        } else if machines.is_empty() {
            ui.label(format!(
                "No Mac yet. Put a machine folder ({}, {}, {}, {}) in {}{}.",
                mac::ROM,
                mac::AUX,
                mac::DISK,
                mac::MACHINE,
                paths.mac_home().display(),
                app.platform.external.as_ref().map(|e| format!(" or {}", e.join("mac").display())).unwrap_or_default()
            ));
        }
        if app.mac.is_none() {
            for m in machines {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&m.name).strong());
                    let missing = m.missing();
                    if !missing.is_empty() {
                        ui.colored_label(Color32::from_rgb(255, 180, 80), format!("missing {}", missing.join(", ")));
                    } else if ui.button("Start").clicked() {
                        match mac::MacSession::start(
                            &paths,
                            &m,
                            app.settings.mac_ram_mb,
                            app.settings.mac_width,
                            app.settings.mac_height,
                        ) {
                            Ok(s) => {
                                app.mac = Some(s);
                                app.ui.viewing = Some(Guest::Mac);
                            }
                            Err(e) => app.ui.message = Some(format!("macOS: {e}")),
                        }
                    }
                });
            }
        }
        let st = app.mac_download.get();
        if st.phase != Phase::Running && ui.button("Download the newest macOS restore image from Apple").clicked() {
            let (p, s) = (paths.clone(), app.mac_download.clone());
            std::thread::spawn(move || mac::download_restore_image(&p, &s));
        }
        progress(ui, &st);
    });

    // Linux / Wayland
    card(ui, "Linux apps (Wayland)", "A Rust Wayland compositor inside the app; clients draw through wgpu", |ui| {
        ui.horizontal_wrapped(|ui| {
            if app.linux.is_none() {
                if ui.button(RichText::new("Start compositor").strong()).clicked() {
                    if let Err(e) = app.start_linux() {
                        app.ui.message = Some(format!("Wayland: {e}"));
                    }
                }
            } else {
                if ui.button("Show").clicked() {
                    app.ui.viewing = Some(Guest::Linux);
                }
                if ui.button("Run").clicked() {
                    let cmd = app.settings.linux_command.clone();
                    if let Some(l) = &mut app.linux {
                        if let Err(e) = l.launch(&cmd) {
                            app.ui.message = Some(format!("{cmd}: {e}"));
                        } else {
                            app.ui.viewing = Some(Guest::Linux);
                        }
                    }
                }
                if ui.button("Stop all").clicked() {
                    app.linux = None;
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("Command:");
            if ui.text_edit_singleline(&mut app.settings.linux_command).lost_focus() {
                app.save_settings();
            }
        });
        if let Some(l) = &app.linux {
            ui.label(
                RichText::new(format!("WAYLAND_DISPLAY={}", l.compositor.socket_path().display())).monospace().weak(),
            );
            for w in l.compositor.windows() {
                ui.label(format!("window {}: {} ({})", w.id, w.title, w.app_id));
            }
        }
    });
}

fn start_ios_install(app: &mut App) {
    let (p, s, stop) = (app.platform.paths.clone(), app.ios_install.clone(), app.ui.stop_install.clone());
    stop.store(false, std::sync::atomic::Ordering::Relaxed);
    std::thread::Builder::new().name("ios-install".into()).spawn(move || ios::install(&p, &s, &stop)).ok();
}

fn device(app: &mut App, ui: &mut Ui) {
    if ui.button("Check this device").clicked() || app.ui.checks.is_none() {
        app.ui.checks = Some(checks::run(&app.platform.paths.files, app.gpu_info.clone()));
    }
    if let Some(c) = &app.ui.checks {
        egui::Grid::new("checks").striped(true).num_columns(3).show(ui, |ui| {
            for c in c {
                ui.label(c.name);
                ui.label(&c.value);
                match &c.verdict {
                    Verdict::Ok => ui.colored_label(ACCENT, "ok"),
                    Verdict::Warn(w) => ui.colored_label(Color32::from_rgb(255, 180, 80), w),
                    Verdict::Fail(f) => ui.colored_label(Color32::from_rgb(255, 90, 90), f),
                };
                ui.end_row();
            }
        });
    }
    ui.add_space(8.0);
    ui.label(
        "Android 12 and later stop apps with more than 32 child processes. iOS runs each of its \
         processes as one: turn off \"Disable child process restrictions\" in Developer options \
         (Android 13+), or on Android 12: adb shell device_config put activity_manager max_phantom_processes 2147483647",
    );
}

fn settings(app: &mut App, ui: &mut Ui) {
    let before = app.settings.clone();
    egui::Grid::new("settings").num_columns(2).show(ui, |ui| {
        ui.label("iOS refresh rate (Hz)");
        ui.add(egui::Slider::new(&mut app.settings.ios_refresh_hz, 30..=144));
        ui.end_row();
        ui.label("ikernel options (one per line)");
        ui.text_edit_multiline(&mut app.settings.ios_extra);
        ui.end_row();
        ui.label("Mac memory (MB)");
        ui.add(egui::Slider::new(&mut app.settings.mac_ram_mb, 2048..=12288).step_by(512.0));
        ui.end_row();
        ui.label("Mac display");
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut app.settings.mac_width).range(640..=3840));
            ui.label("x");
            ui.add(egui::DragValue::new(&mut app.settings.mac_height).range(480..=2160));
        });
        ui.end_row();
        ui.label("Mac touch input");
        ui.horizontal(|ui| {
            ui.radio_value(&mut app.settings.mac_trackpad, false, "Touch screen");
            ui.radio_value(&mut app.settings.mac_trackpad, true, "Trackpad");
        });
        ui.end_row();
        ui.label("Interface scale");
        ui.add(egui::Slider::new(&mut app.settings.ui_scale, 0.5..=3.0));
        ui.end_row();
    });
    if app.settings != before {
        ui.ctx().set_zoom_factor(app.settings.ui_scale.clamp(0.5, 3.0));
        app.save_settings();
    }
}

fn tail(path: &std::path::Path, lines: usize) -> String {
    let s = std::fs::read_to_string(path).unwrap_or_default();
    let v: Vec<&str> = s.lines().collect();
    v[v.len().saturating_sub(lines)..].join("\n")
}

fn logs(app: &mut App, ui: &mut Ui) {
    let p = &app.platform.paths;
    for (name, lines) in [
        ("install", app.ios_install.get().log),
        ("iOS", app.ios.as_ref().map(|s| s.status.get().log).unwrap_or_default()),
        ("macOS", app.mac.as_ref().map(|s| s.serial.lock().unwrap().clone()).unwrap_or_default()),
    ] {
        egui::CollapsingHeader::new(name).default_open(!lines.is_empty()).show(ui, |ui| {
            ui.label(RichText::new(lines.join("\n")).monospace().size(11.0));
        });
    }
    for f in ["ikernel", "fwprep", "linux"] {
        egui::CollapsingHeader::new(format!("files/{f}.log")).show(ui, |ui| {
            ui.label(RichText::new(tail(&p.log(f), 80)).monospace().size(11.0));
        });
    }
}

fn about(ui: &mut Ui) {
    ui.label(RichText::new("iDroid-rs").strong().size(18.0));
    ui.label("iOS and macOS on Android, in Rust, drawn with wgpu. GPL-3.0-or-later.");
    ui.add_space(6.0);
    ui.label("Built on: iDroid (tiann, GPL-3.0) - ikernel and fwprep in Rust by OneiOS (akshaynexus) - Hayate/Hamachi (ushiushim0, GPL-3.0) - wgpu, egui, winit, wayland-rs.");
    ui.label("Nothing of Apple's is in this app: firmware comes straight from Apple's servers. Apple's software is under Apple's license; complying with it is up to you.");
}

fn session_view(app: &mut App, ui: &mut Ui, g: Guest) {
    egui::Panel::top("session-bar").show(ui, |ui| {
        ui.horizontal(|ui| {
            if ui.button("< Launcher").clicked() {
                app.ui.viewing = None;
            }
            match g {
                Guest::Ios => {
                    if ui.button("Home").clicked() {
                        if let Some(s) = &app.ios {
                            s.home();
                        }
                    }
                }
                Guest::Mac => {
                    if ui.button("Power").clicked() {
                        if let Some(m) = &app.mac {
                            m.power_button();
                        }
                    }
                }
                Guest::Linux => {
                    if let Some(l) = &app.linux {
                        for w in l.compositor.windows() {
                            let title = if w.title.is_empty() { format!("window {}", w.id) } else { w.title.clone() };
                            if ui.selectable_label(app.ui.linux_window == Some(w.id), title).clicked() {
                                app.ui.linux_window = Some(w.id);
                            }
                        }
                    }
                }
            }
            if ui.button(if app.ui.keyboard { "Hide keyboard" } else { "Keyboard" }).clicked() {
                app.ui.keyboard = !app.ui.keyboard;
                app.platform.show_keyboard(app.ui.keyboard);
            }
        });
    });
    egui::CentralPanel::default().frame(egui::Frame::NONE.fill(Color32::BLACK)).show(ui, |ui| {
        let area = ui.available_rect_before_wrap();
        let shown: Option<Shown> = match g {
            Guest::Ios => app.ios_tex.id.map(|id| (id, app.ios_tex.stream.size(), 0, vec![])),
            Guest::Mac => app.mac_tex.id.map(|id| (id, app.mac_tex.stream.size(), 0, vec![])),
            Guest::Linux => linux_layers(app),
        };
        match shown {
            Some((id, (w, h), window, layers)) => {
                let (x, y, dw, dh) = idroid_render::fit(w as f32, h as f32, area.width(), area.height());
                let rect = egui::Rect::from_min_size(area.min + egui::vec2(x, y), egui::vec2(dw, dh));
                let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                ui.painter().image(id, rect, uv, Color32::WHITE);
                let s = dw / w.max(1) as f32;
                for (lid, lr) in layers {
                    let r = egui::Rect::from_min_size(rect.min + lr.min.to_vec2() * s, lr.size() * s);
                    ui.painter().image(lid, r, uv, Color32::WHITE);
                }
                app.view = Some(ViewGeom { rect, src: (w, h), window });
            }
            None => {
                app.view = None;
                ui.centered_and_justified(|ui| {
                    let text = match g {
                        Guest::Ios => match &app.ios {
                            Some(s) => s
                                .exited()
                                .map(|e| format!("iOS ended: {e} (see Logs)"))
                                .unwrap_or_else(|| "iOS is starting...".into()),
                            None => "iOS is not running".into(),
                        },
                        Guest::Mac => "Waiting for the Mac's display...".into(),
                        Guest::Linux => "No Wayland window yet - Run a client from the launcher".into(),
                    };
                    ui.label(RichText::new(text).color(Color32::GRAY).size(18.0));
                });
            }
        }
    });
}

/// The shown Wayland window's root texture and its other layers (in window pixels).
fn linux_layers(app: &mut App) -> Option<Shown> {
    let l = app.linux.as_ref()?;
    let wins = l.compositor.windows();
    let w = match app.ui.linux_window.and_then(|id| wins.iter().find(|w| w.id == id)) {
        Some(w) => w,
        None => {
            let w = wins.last()?;
            app.ui.linux_window = Some(w.id);
            w
        }
    };
    let root = app.wl_tex.get(&(w.id, 0))?;
    let mut layers = Vec::new();
    for (i, layer) in w.layers.iter().enumerate().skip(1) {
        if let Some(id) = app.wl_tex.get(&(w.id, i)).and_then(|t| t.id) {
            layers.push((
                id,
                egui::Rect::from_min_size(
                    egui::pos2(layer.x as f32, layer.y as f32),
                    egui::vec2(layer.image.width as f32, layer.image.height as f32),
                ),
            ));
        }
    }
    Some((root.id?, root.stream.size(), w.id, layers))
}
