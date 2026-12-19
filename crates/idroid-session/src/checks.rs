// SPDX-License-Identifier: GPL-3.0-or-later

//! The setup guide's device check: what iOS on ikernel and macOS on Hayate need of the phone.

use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Ok,
    Warn(String),
    Fail(String),
}

#[derive(Clone, Debug)]
pub struct Check {
    pub name: &'static str,
    pub value: String,
    pub verdict: Verdict,
}

/// `Features` of /proc/cpuinfo (the first CPU's).
pub fn cpu_features(cpuinfo: &str) -> Vec<String> {
    cpuinfo
        .lines()
        .find(|l| l.starts_with("Features"))
        .and_then(|l| l.split_once(':'))
        .map(|(_, f)| f.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default()
}

/// MemTotal of /proc/meminfo in bytes.
pub fn mem_total(meminfo: &str) -> Option<u64> {
    meminfo
        .lines()
        .find(|l| l.starts_with("MemTotal:"))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|kb| kb.parse::<u64>().ok())
        .map(|kb| kb * 1024)
}

/// Free bytes on the filesystem holding `path`.
pub fn free_space(path: &Path) -> Option<u64> {
    let c = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: statvfs fills the struct for a NUL-terminated path.
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    Some(s.f_bavail as u64 * s.f_frsize as u64)
}

/// (major, minor) of the running Linux kernel.
pub fn kernel_version() -> Option<(u32, u32)> {
    let mut u: libc::utsname = unsafe { std::mem::zeroed() };
    // SAFETY: uname fills the struct.
    if unsafe { libc::uname(&mut u) } != 0 {
        return None;
    }
    let rel = unsafe { std::ffi::CStr::from_ptr(u.release.as_ptr()) }.to_string_lossy().into_owned();
    parse_kernel(&rel)
}

pub fn parse_kernel(release: &str) -> Option<(u32, u32)> {
    let mut it = release.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty());
    Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
}

fn gb(b: u64) -> String {
    format!("{:.1} GB", b as f64 / 1e9)
}

/// Every check, given what the GPU adapter reported (`gpu`: name and whether it is Vulkan).
pub fn run(files: &Path, gpu: Option<(String, bool)>) -> Vec<Check> {
    let mut out = Vec::new();
    let arch = std::env::consts::ARCH;
    out.push(Check {
        name: "Processor",
        value: arch.into(),
        verdict: if arch == "aarch64" {
            Verdict::Ok
        } else {
            Verdict::Fail("iOS and macOS need an arm64 phone".into())
        },
    });
    let feats = cpu_features(&std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default());
    let lse = feats.iter().any(|f| f == "atomics");
    let pac = feats.iter().any(|f| f == "paca" || f == "pacg");
    out.push(Check {
        name: "LSE atomics",
        value: if lse { "yes".into() } else { "no".into() },
        verdict: if lse { Verdict::Ok } else { Verdict::Fail("ikernel needs ARMv8.1 LSE atomics".into()) },
    });
    let kernel = kernel_version();
    out.push(Check {
        name: "Linux kernel",
        value: kernel.map(|(a, b)| format!("{a}.{b}{}", if pac { " (PAC)" } else { "" })).unwrap_or_else(|| "?".into()),
        verdict: match kernel {
            Some(k) if k < (4, 19) => Verdict::Fail("Linux 4.19 or later".into()),
            Some(k) if pac && k < (5, 10) => {
                Verdict::Warn("pointer authentication needs PAC key control (5.13+, or a 5.10 GKI backport)".into())
            }
            Some(_) => Verdict::Ok,
            None => Verdict::Warn("unknown".into()),
        },
    });
    let mem = mem_total(&std::fs::read_to_string("/proc/meminfo").unwrap_or_default());
    out.push(Check {
        name: "Memory",
        value: mem.map(gb).unwrap_or_else(|| "?".into()),
        verdict: match mem {
            Some(m) if m < 5_500_000_000 => {
                Verdict::Warn("6 GB for iOS (8 GB recommended); 4 GB is experimental".into())
            }
            Some(m) if m < 7_500_000_000 => Verdict::Warn("8 GB recommended".into()),
            Some(_) => Verdict::Ok,
            None => Verdict::Warn("unknown".into()),
        },
    });
    let free = free_space(files);
    out.push(Check {
        name: "Free storage",
        value: free.map(gb).unwrap_or_else(|| "?".into()),
        verdict: match free {
            Some(f) if f < 45_000_000_000 => Verdict::Warn("iOS needs about 50 GB, macOS about 45 GB".into()),
            Some(_) => Verdict::Ok,
            None => Verdict::Warn("unknown".into()),
        },
    });
    out.push(match gpu {
        Some((name, true)) => Check { name: "GPU (Vulkan)", value: name, verdict: Verdict::Ok },
        Some((name, false)) => Check {
            name: "GPU (Vulkan)",
            value: name,
            verdict: Verdict::Warn("no Vulkan: Metal acceleration is unavailable, CPU rendering is slow".into()),
        },
        None => Check { name: "GPU (Vulkan)", value: "none".into(), verdict: Verdict::Fail("no GPU adapter".into()) },
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc() {
        let cpu = "processor\t: 0\nFeatures\t: fp asimd evtstrm aes pmull sha1 sha2 crc32 atomics fphp\n";
        assert!(cpu_features(cpu).contains(&"atomics".to_string()));
        assert_eq!(mem_total("MemTotal:       11811160 kB\nMemFree: 1 kB\n"), Some(11811160 * 1024));
        assert_eq!(parse_kernel("5.10.198-android12-9-g1234"), Some((5, 10)));
        assert_eq!(parse_kernel("6.1.0"), Some((6, 1)));
    }

    #[test]
    fn runs_on_host() {
        let c = run(Path::new("/"), Some(("test".into(), true)));
        assert_eq!(c.len(), 6);
    }
}
