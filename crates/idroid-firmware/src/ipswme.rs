// SPDX-License-Identifier: GPL-3.0-or-later

//! The public ipsw.me catalog of Apple's restore images (links to Apple's own CDN).

use serde::Deserialize;

pub const API: &str = "https://api.ipsw.me/v4";

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Firmware {
    pub identifier: String,
    pub version: String,
    pub buildid: String,
    pub url: String,
    #[serde(default)]
    pub sha1sum: Option<String>,
    #[serde(default)]
    pub filesize: u64,
    #[serde(default)]
    pub signed: bool,
    #[serde(default)]
    pub releasedate: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Device {
    firmwares: Vec<Firmware>,
}

pub fn parse_device(json: &str) -> crate::Result<Vec<Firmware>> {
    let d: Device = serde_json::from_str(json).map_err(|e| crate::Error::Msg(format!("ipsw.me answer: {e}")))?;
    Ok(d.firmwares)
}

/// Every restore image ipsw.me lists for a product, newest first.
pub fn firmwares(identifier: &str) -> crate::Result<Vec<Firmware>> {
    let url = format!("{API}/device/{identifier}?type=ipsw");
    let body = ureq::get(&url).call()?.into_string()?;
    parse_device(&body)
}

/// The newest image Apple still signs, else the newest.
pub fn newest(list: &[Firmware]) -> Option<&Firmware> {
    list.iter().find(|f| f.signed).or_else(|| list.first())
}

/// Only images on Apple's own servers are used.
pub fn is_apple_url(url: &str) -> bool {
    url.starts_with("https://updates.cdn-apple.com/") || url.starts_with("https://appldnld.apple.com/")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"name":"Apple Virtual Machine 1","identifier":"VirtualMac2,1","firmwares":[
      {"identifier":"VirtualMac2,1","version":"27.2","buildid":"26C100","url":"https://updates.cdn-apple.com/x/UniversalMac_27.2_26C100_Restore.ipsw","filesize":19000000000,"signed":true},
      {"identifier":"VirtualMac2,1","version":"27.1","buildid":"26B50","url":"https://updates.cdn-apple.com/y.ipsw","filesize":1,"signed":false}]}"#;

    #[test]
    fn parses_and_picks_signed() {
        let l = parse_device(SAMPLE).unwrap();
        assert_eq!(l.len(), 2);
        let n = newest(&l).unwrap();
        assert_eq!(n.version, "27.2");
        assert!(is_apple_url(&n.url));
        assert!(!is_apple_url("http://example.com/a.ipsw"));
    }
}
