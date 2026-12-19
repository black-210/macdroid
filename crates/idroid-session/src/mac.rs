// SPDX-License-Identifier: GPL-3.0-or-later

//! macOS on Hayate: Apple's vmapple virtual Mac (`VirtualMac2,1`, booted by AVPBooter), its CPUs
//! translated arm64 to arm64 (Android gives apps no hypervisor), its GPU frames handed to the app.
//!
//! A machine is a folder: `AVPBooter.vmapple2.bin`, `auxiliary.bin`, `disk.img` and
//! `machine.json` (`{"ecid": N}`), as a restore leaves them (Hamachi's, or a Mac's
//! Virtualization.framework bundle). The newest restore image itself comes from Apple's servers.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::progress::{Phase, Shared};
use crate::{Frame, Paths};

pub const ROM: &str = "AVPBooter.vmapple2.bin";
pub const AUX: &str = "auxiliary.bin";
pub const DISK: &str = "disk.img";
pub const MACHINE: &str = "machine.json";

#[derive(Clone, Debug, PartialEq)]
pub struct Machine {
    pub name: String,
    pub dir: PathBuf,
    pub ecid: u64,
}

impl Machine {
    pub fn missing(&self) -> Vec<&'static str> {
        [ROM, AUX, DISK].into_iter().filter(|f| !self.dir.join(f).exists()).collect()
    }
}

pub fn parse_ecid(json: &str) -> u64 {
    serde_json::from_str::<serde_json::Value>(json)
        .ok()
        .and_then(|v| v.get("ecid").and_then(|e| e.as_u64().or_else(|| e.as_str().and_then(|s| s.parse().ok()))))
        .unwrap_or(0)
}

/// The machines under the app's files and under `extra` (e.g. the app's external files folder,
/// where a machine can be copied over USB).
pub fn machines(p: &Paths, extra: Option<&Path>) -> Vec<Machine> {
    let mut out = Vec::new();
    for base in [Some(p.mac_home()), extra.map(|e| e.join("mac"))].into_iter().flatten() {
        let Ok(rd) = std::fs::read_dir(&base) else { continue };
        for e in rd.flatten() {
            let dir = e.path();
            if dir.join(DISK).exists() || dir.join(ROM).exists() {
                let ecid = parse_ecid(&std::fs::read_to_string(dir.join(MACHINE)).unwrap_or_default());
                out.push(Machine { name: e.file_name().to_string_lossy().into_owned(), dir, ecid });
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Finds the newest `VirtualMac2,1` restore image Apple signs and downloads it into
/// `<mac>/restore/` (resumable), for the restore step.
pub fn download_restore_image(p: &Paths, status: &Shared) {
    status.update(|s| {
        s.phase = Phase::Running;
        s.step = "catalog".into();
    });
    let list = match idroid_firmware::ipswme::firmwares(idroid_firmware::MACOS_VIRTUALMAC.identifier) {
        Ok(l) => l,
        Err(e) => return status.fail(format!("ipsw.me: {e}")),
    };
    let Some(fw) = idroid_firmware::ipswme::newest(&list).cloned() else {
        return status.fail("no VirtualMac2,1 restore image listed");
    };
    if !idroid_firmware::ipswme::is_apple_url(&fw.url) {
        return status.fail(format!("{} is not on Apple's servers", fw.url));
    }
    status.line(format!("macOS {} ({}) from {}", fw.version, fw.buildid, fw.url));
    let dir = p.mac_home().join("restore");
    let name = fw.url.rsplit('/').next().unwrap_or("restore.ipsw").to_string();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return status.fail(e.to_string());
    }
    status.update(|s| s.step = "download".into());
    let r = idroid_firmware::download_file(&fw.url, &dir.join(&name), &mut |d, t| {
        status.update(|s| {
            s.done = d;
            s.total = t;
        })
    });
    match r {
        Ok(()) => {
            status.line(format!("downloaded {name}"));
            status.update(|s| s.phase = Phase::Done);
        }
        Err(e) => status.fail(e.to_string()),
    }
}

/// What the Mac's frames and input go through.
pub struct MacSession {
    frame: Arc<Mutex<Option<Frame>>>,
    pub status: Shared,
    pub serial: Arc<Mutex<Vec<String>>>,
    screen: (u32, u32),
}

impl MacSession {
    pub fn frame_after(&self, generation: u64) -> Option<Frame> {
        self.frame.lock().unwrap().as_ref().filter(|f| f.generation > generation).cloned()
    }

    pub fn screen(&self) -> (u32, u32) {
        self.screen
    }
}

#[cfg(all(target_os = "android", target_arch = "aarch64"))]
mod engine {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    impl MacSession {
        /// Starts the Mac on its own thread. `width`/`height`: the display mode macOS is offered.
        pub fn start(p: &Paths, m: &Machine, ram_mb: u64, width: u32, height: u32) -> Result<MacSession, String> {
            let missing = m.missing();
            if !missing.is_empty() {
                return Err(format!("{} is missing {}", m.dir.display(), missing.join(", ")));
            }
            hayate_vm::pvg::set_display(width, height, 0, 0);
            hayate_vm::input::set_screen(width, height);
            let frame = Arc::new(Mutex::new(None::<Frame>));
            let serial = Arc::new(Mutex::new(Vec::<String>::new()));
            let status = Shared::default();
            let s = |f: &str| m.dir.join(f).to_string_lossy().into_owned();
            let mut o = hayate_vm::Options::default();
            o.rom = Some(s(ROM));
            o.aux = Some(s(AUX));
            o.disk = Some(s(DISK));
            o.writable_disks = true;
            o.ecid = m.ecid;
            o.ram_mb = ram_mb.max(1024);
            let gpu = p.native_libs.join("libreims_vgpu.so");
            o.gpu_lib = gpu.exists().then(|| gpu.to_string_lossy().into_owned());
            let gen = Arc::new(AtomicU64::new(0));
            let (fr, g) = (frame.clone(), gen.clone());
            o.frame_sink = Some(Box::new(move |px: &[u8], w: u32, h: u32| {
                let generation = g.fetch_add(1, Ordering::Relaxed) + 1;
                *fr.lock().unwrap() =
                    Some(Frame { width: w, height: h, pixels: Arc::new(px.to_vec()), rgba: false, generation });
            }));
            let line = Arc::new(Mutex::new(Vec::<u8>::new()));
            let ser = serial.clone();
            o.serial = Some(Box::new(move |b: u8| {
                let mut l = line.lock().unwrap();
                if b == b'\n' {
                    let text = String::from_utf8_lossy(&l).into_owned();
                    log::info!("mac: {text}");
                    let mut s = ser.lock().unwrap();
                    s.push(text);
                    if s.len() > 200 {
                        s.remove(0);
                    }
                    l.clear();
                } else {
                    l.push(b);
                }
            }));
            status.line(format!("starting {} ({} MB)", m.name, o.ram_mb));
            status.update(|s| s.phase = Phase::Running);
            let st = status.clone();
            std::thread::Builder::new()
                .name("hayate-vcpu".into())
                .stack_size(16 << 20)
                .spawn(move || {
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| hayate_vm::run(o)));
                    // hayate_vm::run never returns: only a panic ends it.
                    let Err(e) = r;
                    {
                        let m = e
                            .downcast_ref::<String>()
                            .cloned()
                            .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                            .unwrap_or_default();
                        st.fail(format!("the engine stopped: {m}"));
                    }
                })
                .map_err(|e| e.to_string())?;
            Ok(MacSession { frame, status, serial, screen: (width, height) })
        }

        pub fn pointer_to(&self, x: i32, y: i32) {
            if let Some(i) = hayate_vm::INPUT.get() {
                i.pointer_to(x, y)
            }
        }
        pub fn pointer_by(&self, dx: i32, dy: i32) {
            if let Some(i) = hayate_vm::INPUT.get() {
                i.pointer_by(dx, dy)
            }
        }
        /// 0 left, 1 right, 2 middle.
        pub fn button(&self, b: u8, down: bool) {
            if let Some(i) = hayate_vm::INPUT.get() {
                i.button(b, down)
            }
        }
        pub fn wheel(&self, v: i32, h: i32) {
            if let Some(i) = hayate_vm::INPUT.get() {
                i.wheel(v, h)
            }
        }
        /// A Linux key code (KEY_A = 30).
        pub fn key(&self, code: u16, down: bool) {
            if let Some(i) = hayate_vm::INPUT.get() {
                i.key(code, down)
            }
        }
        pub fn power_button(&self) {
            if let Some(g) = hayate_vm::GPIO.get() {
                g.pulse_power_button();
            }
        }
    }
}

#[cfg(not(all(target_os = "android", target_arch = "aarch64")))]
impl MacSession {
    pub fn start(_: &Paths, _: &Machine, _: u64, _: u32, _: u32) -> Result<MacSession, String> {
        Err("macOS runs on arm64 Android only".into())
    }
    pub fn pointer_to(&self, _: i32, _: i32) {}
    pub fn pointer_by(&self, _: i32, _: i32) {}
    pub fn button(&self, _: u8, _: bool) {}
    pub fn wheel(&self, _: i32, _: i32) {}
    pub fn key(&self, _: u16, _: bool) {}
    pub fn power_button(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ecid_and_machines() {
        assert_eq!(parse_ecid(r#"{"ecid": 12345}"#), 12345);
        assert_eq!(parse_ecid(r#"{"ecid": "777"}"#), 777);
        assert_eq!(parse_ecid("nope"), 0);
        let dir = std::env::temp_dir().join(format!("idroid-mac-{}", std::process::id()));
        let m = dir.join("files/mac/Sequoia");
        std::fs::create_dir_all(&m).unwrap();
        std::fs::write(m.join(DISK), b"").unwrap();
        std::fs::write(m.join(MACHINE), br#"{"ecid": 42}"#).unwrap();
        let p = Paths::new(dir.join("files"), dir.join("lib"));
        let l = machines(&p, None);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].ecid, 42);
        assert_eq!(l[0].missing(), vec![ROM, AUX]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
