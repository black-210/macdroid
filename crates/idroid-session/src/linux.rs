// SPDX-License-Identifier: GPL-3.0-or-later

//! Linux programs as Wayland clients of the app's compositor. A program started here gets
//! `WAYLAND_DISPLAY` (the socket's absolute path) and its own `XDG_RUNTIME_DIR`; its windows
//! show up in the app, drawn with wgpu, and get the phone's touches, pointer and keys.

use std::process::{Child, Command, Stdio};

use idroid_compositor::Compositor;

use crate::Paths;

pub struct LinuxSession {
    pub compositor: Compositor,
    children: Vec<(String, Child)>,
    paths: Paths,
}

impl LinuxSession {
    pub fn new(p: &Paths, width: i32, height: i32) -> std::io::Result<LinuxSession> {
        let run = p.linux_home().join("run");
        std::fs::create_dir_all(&run)?;
        // SAFETY: a path we own; XDG_RUNTIME_DIR must be private to the user.
        let c = std::ffi::CString::new(run.as_os_str().as_encoded_bytes()).unwrap();
        unsafe { libc::chmod(c.as_ptr(), 0o700) };
        let compositor = Compositor::new(&p.wayland_socket(), width, height)?;
        Ok(LinuxSession { compositor, children: Vec::new(), paths: p.clone() })
    }

    /// Runs `command` with `sh -c`, as a client of the compositor.
    pub fn launch(&mut self, command: &str) -> std::io::Result<u32> {
        let log = std::fs::OpenOptions::new().create(true).append(true).open(self.paths.log("linux"))?;
        let shell = if std::path::Path::new("/system/bin/sh").exists() { "/system/bin/sh" } else { "/bin/sh" };
        let child = Command::new(shell)
            .arg("-c")
            .arg(command)
            .env("WAYLAND_DISPLAY", self.compositor.socket_path())
            .env("XDG_RUNTIME_DIR", self.paths.linux_home().join("run"))
            .env("HOME", self.paths.linux_home())
            .env("IDROID_LIBS", &self.paths.native_libs)
            .current_dir(self.paths.linux_home())
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?;
        let pid = child.id();
        log::info!("linux: started {command:?} (pid {pid})");
        self.children.push((command.to_string(), child));
        Ok(pid)
    }

    /// Runs the compositor's queued work and reaps programs that ended.
    pub fn tick(&mut self) {
        self.compositor.dispatch();
        self.children.retain_mut(|(cmd, c)| match c.try_wait() {
            Ok(Some(st)) => {
                log::info!("linux: {cmd:?} ended: {st}");
                false
            }
            _ => true,
        });
    }

    pub fn running(&self) -> Vec<String> {
        self.children.iter().map(|(c, _)| c.clone()).collect()
    }

    pub fn stop_all(&mut self) {
        for (_, c) in &mut self.children {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.children.clear();
    }
}

impl Drop for LinuxSession {
    fn drop(&mut self) {
        self.stop_all();
    }
}
