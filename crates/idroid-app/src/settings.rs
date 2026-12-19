// SPDX-License-Identifier: GPL-3.0-or-later

//! The app's settings, kept as JSON in its files directory.

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// iOS's panel refresh rate.
    pub ios_refresh_hz: u32,
    /// More ikernel options, one per line.
    pub ios_extra: String,
    pub mac_ram_mb: u64,
    pub mac_width: u32,
    pub mac_height: u32,
    /// Touch moves the Mac's pointer like a trackpad (else it points where the finger is).
    pub mac_trackpad: bool,
    /// What the Wayland session starts.
    pub linux_command: String,
    /// The launcher's scale (egui points per pixel multiplier).
    pub ui_scale: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            ios_refresh_hz: 60,
            ios_extra: String::new(),
            mac_ram_mb: 4096,
            mac_width: 1920,
            mac_height: 1080,
            mac_trackpad: false,
            linux_command: "\"$IDROID_LIBS/libwldemo.so\"".into(),
            ui_scale: 1.0,
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Settings {
        std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(tmp, path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_defaults() {
        let p = std::env::temp_dir().join(format!("idroid-settings-{}.json", std::process::id()));
        let s = Settings { mac_ram_mb: 6144, ..Default::default() };
        s.save(&p);
        assert_eq!(Settings::load(&p), s);
        std::fs::write(&p, r#"{"ios_refresh_hz": 120}"#).unwrap();
        let l = Settings::load(&p);
        assert_eq!(l.ios_refresh_hz, 120);
        assert_eq!(l.mac_ram_mb, 4096);
        std::fs::remove_file(&p).unwrap();
    }
}
