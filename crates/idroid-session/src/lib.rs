// SPDX-License-Identifier: GPL-3.0-or-later

//! The systems the app runs, each as a session the UI drives:
//!
//! - [`ios`]: iOS 27.2.1 on `ikernel` (the Rust port of iDroid's XNU stand-in), natively on the
//!   phone's arm64 cores, its screen and touches over the panel link.
//! - [`mac`]: macOS on Hayate (an arm64-to-arm64 translator and Apple's vmapple board), its GPU
//!   frames delivered to the app.
//! - [`linux`]: Linux programs as clients of the app's own Wayland compositor.
//!
//! [`checks`] is the setup guide's device check; [`paths`] says where everything lives.

pub mod checks;
pub mod ios;
pub mod linux;
pub mod mac;
pub mod paths;
pub mod progress;

pub use paths::Paths;

/// A guest picture handed to the renderer: tightly packed rows.
#[derive(Clone, Debug)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub pixels: std::sync::Arc<Vec<u8>>,
    /// RGBA (true) or BGRA (false).
    pub rgba: bool,
    pub generation: u64,
}
