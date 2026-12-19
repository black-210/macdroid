// SPDX-License-Identifier: GPL-3.0-or-later

//! The systems iDroid-rs boots. The iOS build is the one ikernel and fwprep are made for
//! (iDroid's `Device.PHONE`): iOS 27.2.1 (24B156) for iPhone 14 (`iPhone14,7`, board d27ap).
//! macOS is Apple's virtual Mac (`VirtualMac2,1`), whose newest restore image is found in the
//! ipsw.me catalog at run time.

#[derive(Clone, Copy, Debug)]
pub struct Target {
    /// The product identifier, as ipsw.me and the BuildManifest name it.
    pub identifier: &'static str,
    pub os: &'static str,
    pub version: &'static str,
    pub build: &'static str,
    /// Apple's URL of the restore image, when the build is pinned.
    pub url: Option<&'static str>,
    /// The IPSW members the system needs (empty: the whole image).
    pub members: &'static [&'static str],
    /// Bytes of free storage the installed system needs.
    pub storage: u64,
    /// RAM the guest wants, in MB.
    pub ram_mb: u64,
}

pub const IOS_IPHONE14_7: Target = Target {
    identifier: "iPhone14,7",
    os: "iOS",
    version: "27.2.1",
    build: "24B156",
    url: Some(
        "https://updates.cdn-apple.com/2026FallFCS/c88fcdd7-5c0b-4f57-81f3-42fc081327fc/iPhone14,7_27.2.1_24B156_Restore.ipsw",
    ),
    // The device tree, the System volume and the OS cryptex (iDroid tools/fwprep/install.go).
    members: &["Firmware/all_flash/DeviceTree.d27ap.im4p", "141-09773-235.dmg.aea", "141-10327-223.dmg.aea"],
    storage: 50_000_000_000,
    ram_mb: 6144,
};

pub const MACOS_VIRTUALMAC: Target = Target {
    identifier: "VirtualMac2,1",
    os: "macOS",
    version: "latest",
    build: "latest",
    url: None,
    members: &[],
    storage: 45_000_000_000,
    ram_mb: 4096,
};
