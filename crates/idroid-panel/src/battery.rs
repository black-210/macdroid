// SPDX-License-Identifier: GPL-3.0-or-later

//! The battery link: the host writes a 40-byte `IDBT` record whenever Android's battery changes.

pub const BATTERY: u32 = crate::wire::magic(b"IDBT");

/// Android's BatteryManager readings; -1: not known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub percent: i32,
    /// BatteryManager.BATTERY_STATUS_*
    pub status: i32,
    /// BatteryManager.BATTERY_PLUGGED_* bits
    pub plugged: i32,
    pub present: i32,
    /// 0.1 degrees Celsius
    pub temperature: i32,
    pub millivolts: i32,
    /// into the battery: negative while discharging
    pub milliamps: i32,
    pub charge_mah: i32,
    pub cycles: i32,
}

impl Battery {
    pub fn encode(&self) -> [u8; 40] {
        let mut out = [0u8; 40];
        let v = [
            BATTERY as i32,
            self.percent,
            self.status,
            self.plugged,
            self.present,
            self.temperature,
            self.millivolts,
            self.milliamps,
            self.charge_mah,
            self.cycles,
        ];
        for (i, x) in v.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&x.to_le_bytes());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_layout() {
        let b = Battery {
            percent: 80,
            status: 2,
            plugged: 1,
            present: 1,
            temperature: 301,
            millivolts: 4100,
            milliamps: 500,
            charge_mah: -1,
            cycles: -1,
        }
        .encode();
        assert_eq!(&b[0..4], b"IDBT");
        assert_eq!(i32::from_le_bytes(b[4..8].try_into().unwrap()), 80);
        assert_eq!(i32::from_le_bytes(b[36..40].try_into().unwrap()), -1);
    }
}
