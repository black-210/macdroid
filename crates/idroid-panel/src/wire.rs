// SPDX-License-Identifier: GPL-3.0-or-later

//! The panel link's records (iDroid `kernel/hostlink.h`).

use std::io::{self, Read};

pub const fn magic(m: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*m)
}

pub const FRAME: u32 = magic(b"IDFB");
pub const POWER: u32 = magic(b"IDPW");
pub const SENSOR_RATE: u32 = magic(b"IDSR");
pub const CURSOR_IMAGE: u32 = magic(b"IDCB");
pub const CURSOR_POS: u32 = magic(b"IDCP");

pub const TOUCH: u32 = magic(b"IDTC");
pub const TRACKPAD: u32 = magic(b"IDTP");
pub const TOUCH_TIME: u32 = magic(b"IDTM");
pub const KEY: u32 = magic(b"IDKY");
pub const PENCIL_POSE: u32 = magic(b"IDPA");
pub const PENCIL: u32 = magic(b"IDPN");
pub const POINTER: u32 = magic(b"IDPT");
pub const WHEEL: u32 = magic(b"IDCR");
pub const SENSOR: u32 = magic(b"IDSN");
pub const DEVICE_MOTION: u32 = magic(b"IDDM");
pub const NO_PICTURES: u32 = magic(b"IDNP");
pub const CURSOR_OPT_IN: u32 = magic(b"IDCU");

/// Largest frame accepted (8K x 8K); a bigger header means the stream is out of step.
const MAX_PIXELS: u64 = 8192 * 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Phase {
    Down = 0,
    Move = 1,
    Up = 2,
    Cancel = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Sensor {
    Accelerometer = 1,
    Gyro = 2,
    Magnetometer = 3,
    DeviceMotion = 4,
    Orientation = 5,
}

impl Sensor {
    pub fn from_u32(v: u32) -> Option<Sensor> {
        Some(match v {
            1 => Sensor::Accelerometer,
            2 => Sensor::Gyro,
            3 => Sensor::Magnetometer,
            4 => Sensor::DeviceMotion,
            5 => Sensor::Orientation,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum StylusPhase {
    HoverEnter = 0,
    HoverMove = 1,
    HoverExit = 2,
    Down = 3,
    Move = 4,
    Up = 5,
    Cancel = 6,
}

/// What iOS sends.
#[derive(Clone, Debug, PartialEq)]
pub enum ServerMsg {
    /// RGBA8, `width * height * 4` bytes.
    Frame {
        width: u32,
        height: u32,
        sequence: u32,
        rgba: Vec<u8>,
    },
    /// The panel's power; `refresh_hz` 0: not said; `slider` None: brightness unavailable.
    Power {
        on: bool,
        refresh_hz: u32,
        slider: Option<u32>,
    },
    /// How often iOS wants a sensor's samples; 0: off.
    SensorRate {
        sensor: u32,
        interval_us: u32,
    },
    CursorImage {
        width: u32,
        height: u32,
        sequence: u32,
        rgba: Vec<u8>,
    },
    CursorPos {
        x: i16,
        y: i16,
        w: u16,
        h: u16,
        visible: bool,
        panel_w: u16,
        panel_h: u16,
    },
    /// A record this client does not know (its 16 bytes are consumed).
    Unknown {
        magic: u32,
    },
    /// The link closed.
    Disconnected,
}

/// What the host sends.
#[derive(Clone, Debug, PartialEq)]
pub enum ClientMsg {
    /// `x`, `y` 0..1 across the panel, origin top left.
    Touch {
        finger: u32,
        phase: Phase,
        x: f32,
        y: f32,
    },
    Trackpad {
        finger: u32,
        phase: Phase,
        x: f32,
        y: f32,
    },
    /// When the following touch and sensor records happened (CLOCK_MONOTONIC ns).
    TouchTime {
        ns: u64,
    },
    /// A HID usage page / usage.
    Key {
        page: u32,
        usage: u32,
        down: bool,
    },
    PencilPose {
        pressure: f32,
        tilt: f32,
        azimuth: f32,
        flags: u32,
    },
    Pencil {
        phase: StylusPhase,
        flags: u32,
        x: f32,
        y: f32,
    },
    /// `absolute`: x, y 0..1 across the panel; else relative panel pixels.
    Pointer {
        buttons: u32,
        absolute: bool,
        x: f32,
        y: f32,
    },
    Wheel {
        dy: f32,
        dx: f32,
    },
    Sensor {
        sensor: Sensor,
        x: f32,
        y: f32,
        z: f32,
    },
    /// attitude quaternion (x, y, z, w), rotation rate (x, y, z), user acceleration (x, y, z).
    DeviceMotion {
        attitude: [f32; 4],
        rotation: [f32; 3],
        acceleration: [f32; 3],
    },
    /// true: skip pictures the GPU host shows itself.
    NoPictures(bool),
    Cursor(bool),
}

impl ClientMsg {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(48);
        let mut put = |v: u32| out.extend_from_slice(&v.to_le_bytes());
        match *self {
            ClientMsg::Touch { finger, phase, x, y } => {
                for v in [TOUCH, finger, phase as u32, x.to_bits(), y.to_bits()] {
                    put(v)
                }
            }
            ClientMsg::Trackpad { finger, phase, x, y } => {
                for v in [TRACKPAD, finger, phase as u32, x.to_bits(), y.to_bits()] {
                    put(v)
                }
            }
            ClientMsg::TouchTime { ns } => {
                for v in [TOUCH_TIME, ns as u32, (ns >> 32) as u32, 0, 0] {
                    put(v)
                }
            }
            ClientMsg::Key { page, usage, down } => {
                for v in [KEY, page, usage, down as u32, 0] {
                    put(v)
                }
            }
            ClientMsg::PencilPose { pressure, tilt, azimuth, flags } => {
                for v in [PENCIL_POSE, pressure.to_bits(), tilt.to_bits(), azimuth.to_bits(), flags] {
                    put(v)
                }
            }
            ClientMsg::Pencil { phase, flags, x, y } => {
                for v in [PENCIL, phase as u32, flags, x.to_bits(), y.to_bits()] {
                    put(v)
                }
            }
            ClientMsg::Pointer { buttons, absolute, x, y } => {
                for v in [POINTER, buttons, absolute as u32, x.to_bits(), y.to_bits()] {
                    put(v)
                }
            }
            ClientMsg::Wheel { dy, dx } => {
                for v in [WHEEL, dy.to_bits(), dx.to_bits(), 0, 0] {
                    put(v)
                }
            }
            ClientMsg::Sensor { sensor, x, y, z } => {
                for v in [SENSOR, sensor as u32, x.to_bits(), y.to_bits(), z.to_bits()] {
                    put(v)
                }
            }
            ClientMsg::DeviceMotion { attitude, rotation, acceleration } => {
                put(DEVICE_MOTION);
                for v in attitude.iter().chain(rotation.iter()).chain(acceleration.iter()) {
                    put(v.to_bits())
                }
                put(0);
            }
            ClientMsg::NoPictures(on) => {
                for v in [NO_PICTURES, on as u32, 0, 0, 0] {
                    put(v)
                }
            }
            ClientMsg::Cursor(on) => {
                for v in [CURSOR_OPT_IN, on as u32, 0, 0, 0] {
                    put(v)
                }
            }
        }
        out
    }
}

fn pixels(r: &mut impl Read, width: u32, height: u32) -> io::Result<Vec<u8>> {
    let n = width as u64 * height as u64;
    if n > MAX_PIXELS {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("a {width}x{height} picture")));
    }
    let mut buf = vec![0u8; (n * 4) as usize];
    r.read_exact(&mut buf)?;
    Ok(buf)
}

/// Reads one record of the server's.
pub fn read_server(r: &mut impl Read) -> io::Result<ServerMsg> {
    let mut h = [0u8; 16];
    r.read_exact(&mut h)?;
    let w = |i: usize| u32::from_le_bytes(h[i * 4..i * 4 + 4].try_into().unwrap());
    let (m, a, b, c) = (w(0), w(1), w(2), w(3));
    Ok(match m {
        FRAME => ServerMsg::Frame { width: a, height: b, sequence: c, rgba: pixels(r, a, b)? },
        CURSOR_IMAGE => ServerMsg::CursorImage { width: a, height: b, sequence: c, rgba: pixels(r, a, b)? },
        POWER => ServerMsg::Power { on: a != 0, refresh_hz: b, slider: c.checked_sub(1) },
        SENSOR_RATE => ServerMsg::SensorRate { sensor: a, interval_us: b },
        CURSOR_POS => ServerMsg::CursorPos {
            x: a as u16 as i16,
            y: (a >> 16) as u16 as i16,
            w: b as u16,
            h: (b >> 16) as u16,
            visible: c & 0x8000_0000 != 0,
            panel_w: c as u16,
            panel_h: ((c >> 16) & 0x7fff) as u16,
        },
        other => ServerMsg::Unknown { magic: other },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magic_is_ascii_little_endian() {
        assert_eq!(FRAME, 0x4246_4449);
        assert_eq!(&TOUCH.to_le_bytes(), b"IDTC");
    }

    #[test]
    fn client_records_are_20_bytes_but_device_motion() {
        let all = [
            ClientMsg::Touch { finger: 1, phase: Phase::Down, x: 0.5, y: 0.25 },
            ClientMsg::TouchTime { ns: 0x1_0000_0002 },
            ClientMsg::Key { page: 0x0c, usage: 0xe9, down: true },
            ClientMsg::Pointer { buttons: 1, absolute: true, x: 0.0, y: 1.0 },
            ClientMsg::Wheel { dy: 1.0, dx: 0.0 },
            ClientMsg::Sensor { sensor: Sensor::Gyro, x: 1.0, y: 2.0, z: 3.0 },
            ClientMsg::NoPictures(true),
            ClientMsg::Cursor(false),
        ];
        for m in all {
            assert_eq!(m.encode().len(), 20, "{m:?}");
        }
        let dm = ClientMsg::DeviceMotion { attitude: [0.0; 4], rotation: [0.0; 3], acceleration: [0.0; 3] };
        assert_eq!(dm.encode().len(), 48);
    }

    #[test]
    fn touch_layout() {
        let b = ClientMsg::Touch { finger: 3, phase: Phase::Up, x: 0.5, y: 1.0 }.encode();
        assert_eq!(&b[0..4], b"IDTC");
        assert_eq!(u32::from_le_bytes(b[4..8].try_into().unwrap()), 3);
        assert_eq!(u32::from_le_bytes(b[8..12].try_into().unwrap()), 2);
        assert_eq!(f32::from_le_bytes(b[12..16].try_into().unwrap()), 0.5);
        assert_eq!(f32::from_le_bytes(b[16..20].try_into().unwrap()), 1.0);
    }

    #[test]
    fn touch_time_splits_u64() {
        let b = ClientMsg::TouchTime { ns: 0x1122_3344_5566_7788 }.encode();
        assert_eq!(u64::from_le_bytes(b[4..12].try_into().unwrap()), 0x1122_3344_5566_7788);
    }

    fn header(m: u32, a: u32, b: u32, c: u32) -> Vec<u8> {
        [m, a, b, c].iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    #[test]
    fn reads_frame_power_cursor() {
        let mut s = header(FRAME, 2, 1, 7);
        s.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        s.extend(header(POWER, 1, 120, 0));
        s.extend(header(
            CURSOR_POS,
            (5u32) | ((-3i16 as u16 as u32) << 16),
            16 | (24 << 16),
            0x8000_0000 | 100 | (200 << 16),
        ));
        s.extend(header(magic(b"ZZZZ"), 0, 0, 0));
        let mut r = &s[..];
        assert_eq!(
            read_server(&mut r).unwrap(),
            ServerMsg::Frame { width: 2, height: 1, sequence: 7, rgba: vec![1, 2, 3, 4, 5, 6, 7, 8] }
        );
        assert_eq!(read_server(&mut r).unwrap(), ServerMsg::Power { on: true, refresh_hz: 120, slider: None });
        assert_eq!(
            read_server(&mut r).unwrap(),
            ServerMsg::CursorPos { x: 5, y: -3, w: 16, h: 24, visible: true, panel_w: 100, panel_h: 200 }
        );
        assert_eq!(read_server(&mut r).unwrap(), ServerMsg::Unknown { magic: magic(b"ZZZZ") });
    }

    #[test]
    fn rejects_huge_frame() {
        let s = header(FRAME, 100_000, 100_000, 0);
        assert!(read_server(&mut &s[..]).is_err());
    }
}
