// SPDX-License-Identifier: GPL-3.0-or-later

//! Where the app keeps things: everything under its private files directory, the programs it
//! runs in its native library directory (Android only executes files from there).

use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Paths {
    /// The app's private files directory (`Context.getFilesDir()`).
    pub files: PathBuf,
    /// `ApplicationInfo.nativeLibraryDir`: libikernel.so, libfwprep.so.
    pub native_libs: PathBuf,
}

impl Paths {
    pub fn new(files: impl Into<PathBuf>, native_libs: impl Into<PathBuf>) -> Self {
        Paths { files: files.into(), native_libs: native_libs.into() }
    }

    pub fn ios_home(&self) -> PathBuf {
        self.files.join("ios")
    }
    pub fn ios_root(&self) -> PathBuf {
        self.ios_home().join("root")
    }
    pub fn ios_staging(&self) -> PathBuf {
        self.ios_home().join("staging")
    }
    pub fn ios_firmware(&self) -> PathBuf {
        self.ios_home().join("firmware")
    }
    pub fn panel_socket(&self) -> PathBuf {
        self.ios_home().join("panel.sock")
    }
    pub fn audio_socket(&self) -> PathBuf {
        self.ios_home().join("audio.sock")
    }
    pub fn battery_socket(&self) -> PathBuf {
        self.ios_home().join("battery.sock")
    }
    pub fn ikernel(&self) -> PathBuf {
        self.native_libs.join("libikernel.so")
    }
    pub fn fwprep(&self) -> PathBuf {
        self.native_libs.join("libfwprep.so")
    }
    pub fn mac_home(&self) -> PathBuf {
        self.files.join("mac")
    }
    pub fn wayland_socket(&self) -> PathBuf {
        self.files.join("wayland-0")
    }
    pub fn linux_home(&self) -> PathBuf {
        self.files.join("linux")
    }
    pub fn settings(&self) -> PathBuf {
        self.files.join("settings.json")
    }
    pub fn log(&self, name: &str) -> PathBuf {
        self.files.join(format!("{name}.log"))
    }
}

/// The directory of the shared library this code is in (the app's native library directory
/// on Android), found from the dynamic loader.
pub fn own_library_dir() -> Option<PathBuf> {
    let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
    // SAFETY: dladdr only reads the loader's tables for an address inside this library.
    let ok = unsafe { libc::dladdr(own_library_dir as *const libc::c_void, &mut info) };
    if ok == 0 || info.dli_fname.is_null() {
        return None;
    }
    // SAFETY: dli_fname is a NUL-terminated path owned by the loader.
    let name = unsafe { std::ffi::CStr::from_ptr(info.dli_fname) }.to_string_lossy().into_owned();
    Path::new(&name).parent().map(Path::to_path_buf)
}
