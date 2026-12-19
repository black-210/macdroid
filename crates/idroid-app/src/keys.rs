// SPDX-License-Identifier: GPL-3.0-or-later

//! Android's keys (as winit names them) in the guests' terms: HID usages for iOS's panel link,
//! Linux input codes for the Mac's USB keyboard and for Wayland clients.

use winit::keyboard::KeyCode as K;

/// (HID usage page, usage) of a key, for iOS.
pub fn hid(k: K) -> Option<(u32, u32)> {
    if let Some(u) = keyboard_usage(k) {
        return Some((0x07, u));
    }
    Some(match k {
        K::AudioVolumeUp => (0x0c, 0xe9),
        K::AudioVolumeDown => (0x0c, 0xea),
        K::AudioVolumeMute => (0x0c, 0xe2),
        K::MediaPlayPause => (0x0c, 0xcd),
        K::MediaTrackNext => (0x0c, 0xb5),
        K::MediaTrackPrevious => (0x0c, 0xb6),
        K::Power => (0x0c, 0x30),
        _ => return None,
    })
}

/// The keyboard page (0x07) usage.
fn keyboard_usage(k: K) -> Option<u32> {
    let letters = [
        K::KeyA,
        K::KeyB,
        K::KeyC,
        K::KeyD,
        K::KeyE,
        K::KeyF,
        K::KeyG,
        K::KeyH,
        K::KeyI,
        K::KeyJ,
        K::KeyK,
        K::KeyL,
        K::KeyM,
        K::KeyN,
        K::KeyO,
        K::KeyP,
        K::KeyQ,
        K::KeyR,
        K::KeyS,
        K::KeyT,
        K::KeyU,
        K::KeyV,
        K::KeyW,
        K::KeyX,
        K::KeyY,
        K::KeyZ,
    ];
    if let Some(i) = letters.iter().position(|&l| l == k) {
        return Some(0x04 + i as u32);
    }
    let digits =
        [K::Digit1, K::Digit2, K::Digit3, K::Digit4, K::Digit5, K::Digit6, K::Digit7, K::Digit8, K::Digit9, K::Digit0];
    if let Some(i) = digits.iter().position(|&d| d == k) {
        return Some(0x1e + i as u32);
    }
    let f = [K::F1, K::F2, K::F3, K::F4, K::F5, K::F6, K::F7, K::F8, K::F9, K::F10, K::F11, K::F12];
    if let Some(i) = f.iter().position(|&d| d == k) {
        return Some(0x3a + i as u32);
    }
    Some(match k {
        K::Enter | K::NumpadEnter => 0x28,
        K::Escape => 0x29,
        K::Backspace => 0x2a,
        K::Tab => 0x2b,
        K::Space => 0x2c,
        K::Minus => 0x2d,
        K::Equal => 0x2e,
        K::BracketLeft => 0x2f,
        K::BracketRight => 0x30,
        K::Backslash => 0x31,
        K::Semicolon => 0x33,
        K::Quote => 0x34,
        K::Backquote => 0x35,
        K::Comma => 0x36,
        K::Period => 0x37,
        K::Slash => 0x38,
        K::CapsLock => 0x39,
        K::Insert => 0x49,
        K::Home => 0x4a,
        K::PageUp => 0x4b,
        K::Delete => 0x4c,
        K::End => 0x4d,
        K::PageDown => 0x4e,
        K::ArrowRight => 0x4f,
        K::ArrowLeft => 0x50,
        K::ArrowDown => 0x51,
        K::ArrowUp => 0x52,
        K::ControlLeft => 0xe0,
        K::ShiftLeft => 0xe1,
        K::AltLeft => 0xe2,
        K::SuperLeft => 0xe3,
        K::ControlRight => 0xe4,
        K::ShiftRight => 0xe5,
        K::AltRight => 0xe6,
        K::SuperRight => 0xe7,
        _ => return None,
    })
}

/// The Linux input code (linux/input-event-codes.h) of a key.
pub fn evdev(k: K) -> Option<u16> {
    const ROW_Q: [K; 10] = [K::KeyQ, K::KeyW, K::KeyE, K::KeyR, K::KeyT, K::KeyY, K::KeyU, K::KeyI, K::KeyO, K::KeyP];
    const ROW_A: [K; 9] = [K::KeyA, K::KeyS, K::KeyD, K::KeyF, K::KeyG, K::KeyH, K::KeyJ, K::KeyK, K::KeyL];
    const ROW_Z: [K; 7] = [K::KeyZ, K::KeyX, K::KeyC, K::KeyV, K::KeyB, K::KeyN, K::KeyM];
    const DIGITS: [K; 10] =
        [K::Digit1, K::Digit2, K::Digit3, K::Digit4, K::Digit5, K::Digit6, K::Digit7, K::Digit8, K::Digit9, K::Digit0];
    const F: [K; 10] = [K::F1, K::F2, K::F3, K::F4, K::F5, K::F6, K::F7, K::F8, K::F9, K::F10];
    for (row, base) in [(&ROW_Q[..], 16u16), (&ROW_A[..], 30), (&ROW_Z[..], 44), (&DIGITS[..], 2), (&F[..], 59)] {
        if let Some(i) = row.iter().position(|&x| x == k) {
            return Some(base + i as u16);
        }
    }
    Some(match k {
        K::Escape => 1,
        K::Minus => 12,
        K::Equal => 13,
        K::Backspace => 14,
        K::Tab => 15,
        K::BracketLeft => 26,
        K::BracketRight => 27,
        K::Enter => 28,
        K::ControlLeft => 29,
        K::Semicolon => 39,
        K::Quote => 40,
        K::Backquote => 41,
        K::ShiftLeft => 42,
        K::Backslash => 43,
        K::Comma => 51,
        K::Period => 52,
        K::Slash => 53,
        K::ShiftRight => 54,
        K::AltLeft => 56,
        K::Space => 57,
        K::CapsLock => 58,
        K::F11 => 87,
        K::F12 => 88,
        K::NumpadEnter => 96,
        K::ControlRight => 97,
        K::AltRight => 100,
        K::Home => 102,
        K::ArrowUp => 103,
        K::PageUp => 104,
        K::ArrowLeft => 105,
        K::ArrowRight => 106,
        K::End => 107,
        K::ArrowDown => 108,
        K::PageDown => 109,
        K::Insert => 110,
        K::Delete => 111,
        K::AudioVolumeMute => 113,
        K::AudioVolumeDown => 114,
        K::AudioVolumeUp => 115,
        K::Power => 116,
        K::SuperLeft => 125,
        K::SuperRight => 126,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usages() {
        assert_eq!(hid(K::KeyA), Some((7, 0x04)));
        assert_eq!(hid(K::Digit0), Some((7, 0x27)));
        assert_eq!(hid(K::AudioVolumeUp), Some((0x0c, 0xe9)));
        assert_eq!(evdev(K::KeyA), Some(30));
        assert_eq!(evdev(K::KeyQ), Some(16));
        assert_eq!(evdev(K::KeyM), Some(50));
        assert_eq!(evdev(K::Digit0), Some(11));
        assert_eq!(evdev(K::Enter), Some(28));
    }
}
