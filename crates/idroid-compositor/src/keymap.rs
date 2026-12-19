// SPDX-License-Identifier: GPL-3.0-or-later

//! The keyboard's keymap. Clients compile it with their own libxkbcommon, so the compositor sends
//! an xkb_keymap made of includes (evdev keycodes, a US layout) that every distribution's
//! xkeyboard-config resolves, and tracks the modifiers itself.

use std::io::{Seek, SeekFrom, Write};
use std::os::fd::{AsFd, BorrowedFd, FromRawFd, OwnedFd};

pub const KEYMAP: &str = "xkb_keymap {\n\
xkb_keycodes { include \"evdev+aliases(qwerty)\" };\n\
xkb_types { include \"complete\" };\n\
xkb_compat { include \"complete\" };\n\
xkb_symbols { include \"pc+us+inet(evdev)\" };\n\
xkb_geometry { include \"pc(pc105)\" };\n\
};\n";

// evdev codes of the modifier keys.
const KEY_LEFTCTRL: u32 = 29;
const KEY_LEFTSHIFT: u32 = 42;
const KEY_RIGHTSHIFT: u32 = 54;
const KEY_LEFTALT: u32 = 56;
const KEY_CAPSLOCK: u32 = 58;
const KEY_RIGHTCTRL: u32 = 97;
const KEY_RIGHTALT: u32 = 100;
const KEY_LEFTMETA: u32 = 125;
const KEY_RIGHTMETA: u32 = 126;

// Modifier masks of the keymap above (xkb's real modifiers in their usual order).
const SHIFT: u32 = 1 << 0;
const LOCK: u32 = 1 << 1;
const CONTROL: u32 = 1 << 2;
const MOD1: u32 = 1 << 3;
const MOD4: u32 = 1 << 6;

pub struct Keymap {
    fd: OwnedFd,
    size: u32,
    depressed: u32,
    locked: u32,
}

impl Keymap {
    pub fn new() -> std::io::Result<Keymap> {
        // SAFETY: memfd_create with a NUL-terminated name; the fd is owned from here.
        let raw = unsafe { libc::memfd_create(c"idroid-keymap".as_ptr(), libc::MFD_CLOEXEC) };
        if raw < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: raw is a fresh descriptor nobody else owns.
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        let mut f = std::fs::File::from(fd.try_clone()?);
        f.write_all(KEYMAP.as_bytes())?;
        f.write_all(&[0])?;
        f.seek(SeekFrom::Start(0))?;
        Ok(Keymap { fd, size: KEYMAP.len() as u32 + 1, depressed: 0, locked: 0 })
    }

    pub fn fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }

    pub fn size(&self) -> u32 {
        self.size
    }

    /// The key changed; Some((depressed, latched, locked)) when the modifiers did.
    pub fn update(&mut self, key: u32, pressed: bool) -> Option<(u32, u32, u32)> {
        let mask = match key {
            KEY_LEFTSHIFT | KEY_RIGHTSHIFT => SHIFT,
            KEY_LEFTCTRL | KEY_RIGHTCTRL => CONTROL,
            KEY_LEFTALT | KEY_RIGHTALT => MOD1,
            KEY_LEFTMETA | KEY_RIGHTMETA => MOD4,
            KEY_CAPSLOCK => {
                if pressed {
                    self.locked ^= LOCK;
                    return Some((self.depressed, 0, self.locked));
                }
                return None;
            }
            _ => return None,
        };
        if pressed {
            self.depressed |= mask;
        } else {
            self.depressed &= !mask;
        }
        Some((self.depressed, 0, self.locked))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers() {
        let mut k = Keymap::new().unwrap();
        assert_eq!(k.update(30, true), None);
        assert_eq!(k.update(KEY_LEFTSHIFT, true), Some((SHIFT, 0, 0)));
        assert_eq!(k.update(KEY_LEFTCTRL, true), Some((SHIFT | CONTROL, 0, 0)));
        assert_eq!(k.update(KEY_LEFTSHIFT, false), Some((CONTROL, 0, 0)));
        assert_eq!(k.update(KEY_CAPSLOCK, true), Some((CONTROL, 0, LOCK)));
        assert_eq!(k.update(KEY_CAPSLOCK, false), None);
        assert!(k.size() as usize > KEYMAP.len());
    }
}
