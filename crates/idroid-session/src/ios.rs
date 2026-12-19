// SPDX-License-Identifier: GPL-3.0-or-later

//! iOS 27.2.1 on ikernel. Setup downloads the firmware's three members from Apple and has
//! `fwprep` make the root ikernel boots; a boot starts `libikernel.so ... /sbin/launchd` as a child
//! of the app (every iOS process is a Linux process in the app's sandbox) and connects to its
//! panel, speaker and battery links.

use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use idroid_firmware::IOS_IPHONE14_7 as TARGET;
use idroid_panel::{audio::AudioStream, battery::Battery, ClientMsg, PanelClient, PanelSender, ServerMsg};

use crate::progress::{Phase, Shared};
use crate::{Frame, Paths};

/// fwprep's steps with their weights in the whole (iDroid's `Device.PHONE.installWeights`).
const STEPS: [(&str, u64); 5] = [
    ("system", 14_487_942_246),
    ("cryptex", 6_388_701_698),
    ("cache", 10_000_000),
    ("registry", 10_000_000),
    ("data", 300_000_000),
];

pub fn installed(p: &Paths) -> bool {
    p.ios_root().join("sbin/launchd").exists()
}

/// Downloads the firmware (resuming) and prepares the root. Runs on the caller's thread.
pub fn install(p: &Paths, status: &Shared, stop: &AtomicBool) {
    status.update(|s| {
        s.phase = Phase::Running;
        s.step = "download".into();
        s.done = 0;
        s.total = 0;
    });
    let dir = p.ios_firmware();
    status.line(format!("downloading {} {} ({}) from Apple", TARGET.os, TARGET.version, TARGET.build));
    let url = TARGET.url.expect("the iOS build is pinned");
    let mut last = Instant::now();
    let r = idroid_firmware::download_members(&TARGET, url, &dir, &mut |done, total| {
        if last.elapsed() > Duration::from_millis(250) || done == total {
            last = Instant::now();
            status.update(|s| {
                s.done = done;
                s.total = total;
            });
        }
    });
    if let Err(e) = r {
        return status.fail(format!("download: {e}"));
    }
    if stop.load(Ordering::Relaxed) {
        return status.update(|s| s.phase = Phase::Idle);
    }
    status.line("preparing the firmware (fwprep)");
    if let Err(e) = prepare(p, status) {
        let _ = std::fs::remove_dir_all(p.ios_staging());
        return status.fail(e);
    }
    status.line("iOS is installed");
    status.update(|s| {
        s.phase = Phase::Done;
        s.done = s.total;
    });
}

/// `fwprep install`, its progress lines (`step NAME`, `progress A T`, `error MSG`) read as iDroid's
/// FirmwareInstall does; the staging becomes the root once it says `step done`.
fn prepare(p: &Paths, status: &Shared) -> Result<(), String> {
    let staging = p.ios_staging();
    let _ = std::fs::remove_dir_all(&staging);
    let log = std::fs::File::create(p.log("fwprep")).map_err(|e| e.to_string())?;
    let mut child = Command::new(p.fwprep())
        .arg("install")
        .arg("-firmware")
        .arg(p.ios_firmware())
        .arg("-root")
        .arg(&staging)
        .arg("-ikernel")
        .arg(p.ikernel())
        .arg("-device")
        .arg(TARGET.identifier)
        .current_dir(p.ios_home())
        .stdout(Stdio::piped())
        .stderr(log)
        .spawn()
        .map_err(|e| format!("cannot start fwprep: {e}"))?;
    let total: u64 = STEPS.iter().map(|s| s.1).sum();
    status.update(|s| {
        s.step = "prepare".into();
        s.done = 0;
        s.total = total;
    });
    let (mut base, mut step, mut finished, mut last_error) = (0u64, None::<usize>, false, None);
    for line in BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok) {
        let w: Vec<&str> = line.splitn(3, ' ').collect();
        match w.as_slice() {
            ["step", name, ..] => {
                if let Some(i) = step {
                    base += STEPS[i].1;
                }
                step = STEPS.iter().position(|s| s.0 == *name);
                finished |= *name == "done";
                status.update(|s| {
                    s.step = name.to_string();
                    s.done = base;
                });
            }
            ["progress", a, t] => {
                if let (Some(i), Ok(a), Ok(t)) =
                    (step, a.parse::<u64>(), t.split(' ').next().unwrap_or("0").parse::<u64>())
                {
                    let weight = STEPS[i].1;
                    let part = if i <= 1 {
                        a.min(weight)
                    } else if t > 0 {
                        (weight as f64 * a as f64 / t as f64) as u64
                    } else {
                        0
                    };
                    status.update(|s| s.done = base + part);
                }
            }
            ["error", ..] => last_error = Some(line[6..].to_string()),
            _ => {}
        }
    }
    let exit = child.wait().map_err(|e| e.to_string())?;
    if !exit.success() || !finished {
        return Err(last_error.unwrap_or_else(|| format!("fwprep exited with {exit} (files/fwprep.log)")));
    }
    let root = p.ios_root();
    if root.exists() {
        std::fs::remove_dir_all(&root).map_err(|e| format!("cannot remove the old root: {e}"))?;
    }
    std::fs::rename(&staging, &root).map_err(|e| format!("cannot rename the staging: {e}"))
}

/// Where iOS's sound goes (AAudio on the phone).
pub trait AudioOut: Send + Sync {
    fn start(&self, sample_rate: u32, channels: u32, bits: u32);
    fn write(&self, pcm: &[u8]);
    fn stop(&self);
}

#[derive(Clone, Debug)]
pub struct Options {
    /// The panel's refresh rate in Hz (0: ikernel's default).
    pub refresh_hz: u32,
    /// More ikernel options, before the program.
    pub extra: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Options { refresh_hz: 60, extra: Vec::new() }
    }
}

/// The ikernel command line of a boot (iDroid `Kernel.java`), without the program path.
pub fn command_line(p: &Paths, o: &Options) -> Vec<String> {
    let s = |x: &Path| x.to_string_lossy().into_owned();
    let mut cmd = vec![
        "--root".into(),
        s(&p.ios_root()),
        "--panel-port".into(),
        "0".into(),
        "--panel-socket".into(),
        s(&p.panel_socket()),
        "--audio-socket".into(),
        s(&p.audio_socket()),
        "--battery-socket".into(),
        s(&p.battery_socket()),
        // Drawn on the CPU, Core Animation's asynchronous layers can abort backboardd (iDroid).
        "--system-env".into(),
        "CA_DISABLE_ASYNCHRONOUS=1".into(),
    ];
    if o.refresh_hz >= 10 {
        cmd.push("--refresh".into());
        cmd.push(o.refresh_hz.to_string());
    }
    cmd.extend(o.extra.iter().cloned());
    cmd.push("/sbin/launchd".into());
    cmd
}

#[derive(Default)]
struct Shared2 {
    frame: Mutex<Option<Frame>>,
    sender: Mutex<Option<PanelSender>>,
    power_on: AtomicBool,
    refresh_hz: AtomicU64,
    stopping: AtomicBool,
    generation: AtomicU64,
}

pub struct IosSession {
    child: Mutex<Option<Child>>,
    shared: Arc<Shared2>,
    pub status: Shared,
}

/// Waits for a Unix socket ikernel serves, connecting as soon as it is there.
fn wait_connect(path: &Path, stop: &AtomicBool, timeout: Duration) -> Option<std::os::unix::net::UnixStream> {
    let start = Instant::now();
    while !stop.load(Ordering::Relaxed) && start.elapsed() < timeout {
        if let Ok(s) = std::os::unix::net::UnixStream::connect(path) {
            return Some(s);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    None
}

/// Android's battery as sysfs shows it (BatteryManager's source).
pub fn read_battery() -> Battery {
    let r = |n: &str| -> i32 {
        std::fs::read_to_string(format!("/sys/class/power_supply/battery/{n}"))
            .ok()
            .and_then(|s| s.trim().parse::<i64>().ok())
            .map(|v| v as i32)
            .unwrap_or(-1)
    };
    let status = match std::fs::read_to_string("/sys/class/power_supply/battery/status").unwrap_or_default().trim() {
        "Charging" => 2,
        "Discharging" => 3,
        "Not charging" => 4,
        "Full" => 5,
        _ => 1,
    };
    let percent = r("capacity");
    Battery {
        percent: if percent < 0 { 100 } else { percent },
        status,
        plugged: if status == 2 || status == 5 { 1 } else { 0 },
        present: 1,
        temperature: r("temp"),
        millivolts: r("voltage_now").max(-1) / 1000,
        milliamps: r("current_now").max(-1) / 1000,
        charge_mah: r("charge_counter").max(-1) / 1000,
        cycles: r("cycle_count"),
    }
}

impl IosSession {
    pub fn boot(p: &Paths, o: &Options, audio: Option<Arc<dyn AudioOut>>) -> std::io::Result<IosSession> {
        for s in [p.panel_socket(), p.audio_socket(), p.battery_socket()] {
            let _ = std::fs::remove_file(s);
        }
        let log = std::fs::File::create(p.log("ikernel"))?;
        let child = Command::new(p.ikernel())
            .args(command_line(p, o))
            .current_dir(p.ios_home())
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .process_group(0)
            .spawn()?;
        let status = Shared::default();
        status.line(format!("ikernel started (pid {})", child.id()));
        status.update(|s| s.phase = Phase::Running);
        let shared = Arc::new(Shared2::default());
        shared.power_on.store(true, Ordering::Relaxed);

        // The battery: ikernel waits up to two seconds for the first reading.
        let (sh, path) = (shared.clone(), p.battery_socket());
        std::thread::Builder::new().name("ios-battery".into()).spawn(move || {
            use std::io::Write;
            let Some(mut s) = wait_connect(&path, &sh.stopping, Duration::from_secs(60)) else { return };
            let mut last = None;
            while !sh.stopping.load(Ordering::Relaxed) {
                let b = read_battery();
                if last != Some(b) {
                    if s.write_all(&b.encode()).is_err() {
                        break;
                    }
                    last = Some(b);
                }
                std::thread::sleep(Duration::from_secs(10));
            }
        })?;

        // The panel: frames in, input out.
        let (sh, path, st) = (shared.clone(), p.panel_socket(), status.clone());
        std::thread::Builder::new().name("ios-panel".into()).spawn(move || {
            let Some(stream) = wait_connect(&path, &sh.stopping, Duration::from_secs(600)) else {
                if !sh.stopping.load(Ordering::Relaxed) {
                    st.fail("the panel link never came up (files/ikernel.log)");
                }
                return;
            };
            let client = match PanelClient::from_stream(stream) {
                Ok(c) => c,
                Err(e) => return st.fail(format!("panel link: {e}")),
            };
            st.line("panel link connected");
            *sh.sender.lock().unwrap() = Some(client.sender());
            for msg in client.events.iter() {
                match msg {
                    ServerMsg::Frame { width, height, rgba, .. } => {
                        let generation = sh.generation.fetch_add(1, Ordering::Relaxed) + 1;
                        *sh.frame.lock().unwrap() =
                            Some(Frame { width, height, pixels: Arc::new(rgba), rgba: true, generation });
                    }
                    ServerMsg::Power { on, refresh_hz, .. } => {
                        sh.power_on.store(on, Ordering::Relaxed);
                        sh.refresh_hz.store(refresh_hz as u64, Ordering::Relaxed);
                    }
                    ServerMsg::Disconnected => break,
                    _ => {}
                }
            }
            *sh.sender.lock().unwrap() = None;
            st.line("panel link closed");
        })?;

        // The speaker.
        if let Some(out) = audio {
            let (sh, path) = (shared.clone(), p.audio_socket());
            std::thread::Builder::new().name("ios-audio".into()).spawn(move || {
                while !sh.stopping.load(Ordering::Relaxed) {
                    let Some(s) = wait_connect(&path, &sh.stopping, Duration::from_secs(600)) else { return };
                    let Ok(mut a) = AudioStream::new(s) else { continue };
                    out.start(a.format.sample_rate, a.format.channels, a.format.bits);
                    let mut buf = vec![0u8; 16 * 1024];
                    while let Ok(n) = a.read(&mut buf) {
                        if n == 0 {
                            break;
                        }
                        out.write(&buf[..n]);
                    }
                    out.stop();
                }
            })?;
        }
        Ok(IosSession { child: Mutex::new(Some(child)), shared, status })
    }

    /// The newest frame, if newer than `generation`.
    pub fn frame_after(&self, generation: u64) -> Option<Frame> {
        let f = self.shared.frame.lock().unwrap();
        f.as_ref().filter(|f| f.generation > generation).cloned()
    }

    pub fn screen_on(&self) -> bool {
        self.shared.power_on.load(Ordering::Relaxed)
    }

    pub fn refresh_hz(&self) -> u32 {
        self.shared.refresh_hz.load(Ordering::Relaxed) as u32
    }

    pub fn connected(&self) -> bool {
        self.shared.sender.lock().unwrap().is_some()
    }

    pub fn send(&self, msg: &ClientMsg) {
        if let Some(s) = self.shared.sender.lock().unwrap().as_ref() {
            let _ = s.send(msg);
        }
    }

    /// Home: the HID consumer page's Menu button, down and up.
    pub fn home(&self) {
        self.send(&ClientMsg::Key { page: 0x0c, usage: 0x40, down: true });
        self.send(&ClientMsg::Key { page: 0x0c, usage: 0x40, down: false });
    }

    /// None while running, else its exit status.
    pub fn exited(&self) -> Option<String> {
        let mut c = self.child.lock().unwrap();
        match c.as_mut().map(|c| c.try_wait()) {
            Some(Ok(Some(st))) => Some(st.to_string()),
            Some(Ok(None)) => None,
            Some(Err(e)) => Some(e.to_string()),
            None => Some("stopped".into()),
        }
    }

    /// Ends the whole system: SIGTERM to ikernel's process group, SIGKILL after five seconds.
    pub fn stop(&self) {
        self.shared.stopping.store(true, Ordering::Relaxed);
        let Some(mut child) = self.child.lock().unwrap().take() else { return };
        let pgid = child.id() as i32;
        // SAFETY: signals to the process group this session started.
        unsafe { libc::kill(-pgid, libc::SIGTERM) };
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if let Ok(Some(_)) = child.try_wait() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        unsafe { libc::kill(-pgid, libc::SIGKILL) };
        let _ = child.wait();
        self.status.line("iOS stopped");
        self.status.update(|s| s.phase = Phase::Idle);
    }
}

impl Drop for IosSession {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_line_matches_idroid() {
        let p = Paths::new("/data/user/0/dev.idroid.rs/files", "/data/app/lib/arm64");
        let c = command_line(&p, &Options::default());
        assert_eq!(c[0], "--root");
        assert_eq!(c[1], "/data/user/0/dev.idroid.rs/files/ios/root");
        assert!(c.windows(2).any(|w| w == ["--panel-port", "0"]));
        assert!(c.windows(2).any(|w| w[0] == "--panel-socket" && w[1].ends_with("ios/panel.sock")));
        assert!(c.windows(2).any(|w| w == ["--refresh", "60"]));
        assert_eq!(c.last().unwrap(), "/sbin/launchd");
    }

    #[test]
    fn boots_a_fake_ikernel_and_reads_its_panel() {
        // A stand-in ikernel: serves the panel socket with one 1x1 frame, as backboardd would.
        let dir = std::env::temp_dir().join(format!("idroid-ios-{}", std::process::id()));
        let libs = dir.join("lib");
        std::fs::create_dir_all(&libs).unwrap();
        std::fs::create_dir_all(dir.join("files/ios")).unwrap();
        let script = libs.join("libikernel.so");
        let frame_hex =
            "\\x49\\x44\\x46\\x42\\x01\\x00\\x00\\x00\\x01\\x00\\x00\\x00\\x01\\x00\\x00\\x00\\x0a\\x0b\\x0c\\xff";
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nwhile [ \"$1\" != \"--panel-socket\" ]; do shift; done\nexec python3 -c \"\nimport socket,sys,time\ns=socket.socket(socket.AF_UNIX);s.bind(sys.argv[1]);s.listen(1)\nc,_=s.accept();c.sendall(b'{frame_hex}');time.sleep(30)\n\" \"$2\"\n"
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let p = Paths::new(dir.join("files"), &libs);
        let s = IosSession::boot(&p, &Options::default(), None).unwrap();
        let start = Instant::now();
        let mut got = None;
        while start.elapsed() < Duration::from_secs(20) && got.is_none() {
            got = s.frame_after(0);
            std::thread::sleep(Duration::from_millis(50));
        }
        let f = got.expect("a frame");
        assert_eq!((f.width, f.height, f.pixels.as_slice()), (1, 1, &[0x0a, 0x0b, 0x0c, 0xff][..]));
        assert!(s.connected());
        s.stop();
        assert!(s.exited().is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
