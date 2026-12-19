// SPDX-License-Identifier: GPL-3.0-or-later

//! The firmware iDroid-rs boots, fetched straight from Apple's CDN. Nothing of Apple's is in the
//! app: the IPSW's members are read with HTTP byte ranges (only the members the system needs, not
//! the whole archive), resumable, and checked against the archive's CRC-32s.

pub mod ipswme;
pub mod remotezip;
pub mod targets;

use std::path::{Path, PathBuf};

pub use remotezip::{Entry, RemoteZip};
pub use targets::{Target, IOS_IPHONE14_7, MACOS_VIRTUALMAC};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("HTTP: {0}")]
    Http(String),
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("ZIP: {0}")]
    Zip(String),
    #[error("{0}")]
    Msg(String),
}

impl From<ureq::Error> for Error {
    fn from(e: ureq::Error) -> Self {
        Error::Http(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Progress of a download: bytes done and bytes in all.
pub type Progress<'a> = &'a mut dyn FnMut(u64, u64);

/// Downloads a target's members into `dir` (resuming what is there), each under its base name.
/// Returns the paths in the target's order.
pub fn download_members(target: &Target, url: &str, dir: &Path, progress: Progress) -> Result<Vec<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let zip = RemoteZip::open(url)?;
    let mut wanted = Vec::new();
    for name in target.members {
        let e = zip.entry(name).ok_or_else(|| Error::Zip(format!("{url} has no {name}")))?;
        wanted.push(e.clone());
    }
    let total: u64 = wanted.iter().map(|e| e.uncompressed_size).sum();
    let mut before = 0u64;
    let mut out = Vec::new();
    for e in &wanted {
        let dest = dir.join(e.base_name());
        zip.fetch(e, &dest, &mut |done, _| progress(before + done, total))?;
        before += e.uncompressed_size;
        out.push(dest);
    }
    progress(total, total);
    Ok(out)
}

/// Downloads a whole file (a full restore image), resuming `<dest>.part` with a range request.
pub fn download_file(url: &str, dest: &Path, progress: Progress) -> Result<()> {
    use remotezip::RangeSource;
    use std::io::{Read, Write};
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let src = remotezip::Http::open(url)?;
    let total = src.len();
    if std::fs::metadata(dest).map(|m| m.len()).ok() == Some(total) {
        progress(total, total);
        return Ok(());
    }
    let mut part = dest.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let mut done = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0).min(total);
    let mut f = std::fs::OpenOptions::new().create(true).write(true).truncate(false).open(&part)?;
    f.set_len(done)?;
    std::io::Seek::seek(&mut f, std::io::SeekFrom::Start(done))?;
    let mut r = src.read_range(done, total - done)?;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        f.write_all(&buf[..n])?;
        done += n as u64;
        progress(done, total);
    }
    f.flush()?;
    if done != total {
        return Err(Error::Http(format!("{url}: {done} of {total} bytes")));
    }
    std::fs::rename(&part, dest)?;
    Ok(())
}
