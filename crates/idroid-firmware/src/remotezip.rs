// SPDX-License-Identifier: GPL-3.0-or-later

//! A ZIP archive on an HTTP server, read with byte ranges: the central directory (ZIP64 too), then
//! only the members asked for. Stored members resume where a partial file ends; every member is
//! checked against its CRC-32.

use crate::{Error, Result};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    /// 0 stored, 8 deflated.
    pub method: u16,
    pub crc32: u32,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub local_header_offset: u64,
}

impl Entry {
    pub fn base_name(&self) -> &str {
        self.name.rsplit('/').next().unwrap_or(&self.name)
    }
}

/// Where bytes come from: HTTP ranges, or a local file (a local IPSW, and the tests).
pub trait RangeSource: Send + Sync {
    fn len(&self) -> u64;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn read_range(&self, start: u64, len: u64) -> Result<Box<dyn Read + '_>>;
}

pub struct Http {
    url: String,
    len: u64,
    agent: ureq::Agent,
}

impl Http {
    pub fn open(url: &str) -> Result<Http> {
        let agent = ureq::AgentBuilder::new().timeout_connect(std::time::Duration::from_secs(20)).build();
        let r = agent.head(url).call()?;
        let len = r
            .header("content-length")
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| Error::Http(format!("{url}: no Content-Length")))?;
        Ok(Http { url: url.to_string(), len, agent })
    }
}

impl RangeSource for Http {
    fn len(&self) -> u64 {
        self.len
    }
    fn read_range(&self, start: u64, len: u64) -> Result<Box<dyn Read + '_>> {
        if len == 0 {
            return Ok(Box::new(std::io::empty()));
        }
        let r = self.agent.get(&self.url).set("Range", &format!("bytes={}-{}", start, start + len - 1)).call()?;
        if r.status() != 206 {
            return Err(Error::Http(format!("{}: range request answered {}", self.url, r.status())));
        }
        Ok(Box::new(r.into_reader().take(len)))
    }
}

pub struct LocalFile {
    file: File,
    len: u64,
}

impl LocalFile {
    pub fn open(path: &Path) -> Result<LocalFile> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        Ok(LocalFile { file, len })
    }
}

impl RangeSource for LocalFile {
    fn len(&self) -> u64 {
        self.len
    }
    fn read_range(&self, start: u64, len: u64) -> Result<Box<dyn Read + '_>> {
        let mut f = self.file.try_clone()?;
        f.seek(SeekFrom::Start(start))?;
        Ok(Box::new(f.take(len)))
    }
}

pub struct RemoteZip {
    source: Box<dyn RangeSource>,
    entries: Vec<Entry>,
}

fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}
fn u64_at(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}

impl RemoteZip {
    pub fn open(url: &str) -> Result<RemoteZip> {
        Self::from_source(Box::new(Http::open(url)?))
    }

    pub fn open_local(path: &Path) -> Result<RemoteZip> {
        Self::from_source(Box::new(LocalFile::open(path)?))
    }

    fn read_all(source: &dyn RangeSource, start: u64, len: u64) -> Result<Vec<u8>> {
        let mut v = Vec::with_capacity(len as usize);
        source.read_range(start, len)?.read_to_end(&mut v)?;
        if v.len() as u64 != len {
            return Err(Error::Zip(format!("short read at {start}: {} of {len}", v.len())));
        }
        Ok(v)
    }

    pub fn from_source(source: Box<dyn RangeSource>) -> Result<RemoteZip> {
        let len = source.len();
        let tail_len = len.min(65_536 + 22 + 20);
        let tail = Self::read_all(&*source, len - tail_len, tail_len)?;
        let eocd = (0..=tail.len().saturating_sub(22))
            .rev()
            .find(|&i| u32_at(&tail, i) == 0x0605_4b50)
            .ok_or_else(|| Error::Zip("no end of central directory".into()))?;
        let mut count = u16_at(&tail, eocd + 10) as u64;
        let mut cd_size = u32_at(&tail, eocd + 12) as u64;
        let mut cd_offset = u32_at(&tail, eocd + 16) as u64;
        if eocd >= 20 && u32_at(&tail, eocd - 20) == 0x0706_4b50 {
            let z64_off = u64_at(&tail, eocd - 20 + 8);
            let z = Self::read_all(&*source, z64_off, 56)?;
            if u32_at(&z, 0) != 0x0606_4b50 {
                return Err(Error::Zip("bad ZIP64 end of central directory".into()));
            }
            count = u64_at(&z, 32);
            cd_size = u64_at(&z, 40);
            cd_offset = u64_at(&z, 48);
        }
        let cd = Self::read_all(&*source, cd_offset, cd_size)?;
        let entries = parse_central_directory(&cd, count)?;
        Ok(RemoteZip { source, entries })
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn entry(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.name == name)
    }

    fn data_offset(&self, e: &Entry) -> Result<u64> {
        let h = Self::read_all(&*self.source, e.local_header_offset, 30)?;
        if u32_at(&h, 0) != 0x0403_4b50 {
            return Err(Error::Zip(format!("{}: bad local header", e.name)));
        }
        Ok(e.local_header_offset + 30 + u16_at(&h, 26) as u64 + u16_at(&h, 28) as u64)
    }

    /// Reads a small member whole (e.g. BuildManifest.plist).
    pub fn read(&self, e: &Entry) -> Result<Vec<u8>> {
        let start = self.data_offset(e)?;
        let raw = Self::read_all(&*self.source, start, e.compressed_size)?;
        let data = match e.method {
            0 => raw,
            8 => {
                let mut v = Vec::with_capacity(e.uncompressed_size as usize);
                flate2::read::DeflateDecoder::new(&raw[..]).read_to_end(&mut v)?;
                v
            }
            m => return Err(Error::Zip(format!("{}: compression method {m}", e.name))),
        };
        if crc32fast::hash(&data) != e.crc32 {
            return Err(Error::Zip(format!("{}: CRC-32 mismatch", e.name)));
        }
        Ok(data)
    }

    /// Writes a member to `dest`. A stored member resumes from `dest.part`; `dest` appears only
    /// once the whole member is there and its CRC-32 matches.
    pub fn fetch(&self, e: &Entry, dest: &Path, progress: &mut dyn FnMut(u64, u64)) -> Result<()> {
        if let Ok(m) = std::fs::metadata(dest) {
            if m.len() == e.uncompressed_size {
                progress(e.uncompressed_size, e.uncompressed_size);
                return Ok(());
            }
        }
        let part = dest.with_extension(format!(
            "{}part",
            dest.extension().map(|x| format!("{}.", x.to_string_lossy())).unwrap_or_default()
        ));
        let start = self.data_offset(e)?;
        let mut have = match e.method {
            0 => std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0).min(e.compressed_size),
            _ => 0,
        };
        let mut out = OpenOptions::new().create(true).write(true).truncate(false).open(&part)?;
        out.set_len(have)?;
        out.seek(SeekFrom::Start(have))?;
        let mut buf = vec![0u8; 1 << 20];
        match e.method {
            0 => {
                let mut r = self.source.read_range(start + have, e.compressed_size - have)?;
                loop {
                    let n = r.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    out.write_all(&buf[..n])?;
                    have += n as u64;
                    progress(have, e.uncompressed_size);
                }
            }
            8 => {
                let r = self.source.read_range(start, e.compressed_size)?;
                let mut d = flate2::read::DeflateDecoder::new(r);
                loop {
                    let n = d.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    out.write_all(&buf[..n])?;
                    have += n as u64;
                    progress(have, e.uncompressed_size);
                }
            }
            m => return Err(Error::Zip(format!("{}: compression method {m}", e.name))),
        }
        out.flush()?;
        drop(out);
        if have != e.uncompressed_size {
            return Err(Error::Zip(format!("{}: {have} of {} bytes", e.name, e.uncompressed_size)));
        }
        let mut f = File::open(&part)?;
        let mut h = crc32fast::Hasher::new();
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
        }
        if h.finalize() != e.crc32 {
            let _ = std::fs::remove_file(&part);
            return Err(Error::Zip(format!("{}: CRC-32 mismatch, downloaded again next time", e.name)));
        }
        std::fs::rename(&part, dest)?;
        Ok(())
    }
}

fn parse_central_directory(cd: &[u8], count: u64) -> Result<Vec<Entry>> {
    let mut entries = Vec::with_capacity(count as usize);
    let mut i = 0usize;
    while i + 46 <= cd.len() && (entries.len() as u64) < count {
        if u32_at(cd, i) != 0x0201_4b50 {
            return Err(Error::Zip(format!("bad central directory record at {i}")));
        }
        let method = u16_at(cd, i + 10);
        let crc32 = u32_at(cd, i + 16);
        let mut compressed_size = u32_at(cd, i + 20) as u64;
        let mut uncompressed_size = u32_at(cd, i + 24) as u64;
        let name_len = u16_at(cd, i + 28) as usize;
        let extra_len = u16_at(cd, i + 30) as usize;
        let comment_len = u16_at(cd, i + 32) as usize;
        let mut local_header_offset = u32_at(cd, i + 42) as u64;
        let name_end = i + 46 + name_len;
        let extra_end = name_end + extra_len;
        if extra_end > cd.len() {
            return Err(Error::Zip("central directory record runs past its end".into()));
        }
        let name = String::from_utf8_lossy(&cd[i + 46..name_end]).into_owned();
        let mut x = name_end;
        while x + 4 <= extra_end {
            let id = u16_at(cd, x);
            let size = u16_at(cd, x + 2) as usize;
            let body = x + 4;
            if id == 1 {
                let mut p = body;
                if uncompressed_size == 0xffff_ffff && p + 8 <= body + size {
                    uncompressed_size = u64_at(cd, p);
                    p += 8;
                }
                if compressed_size == 0xffff_ffff && p + 8 <= body + size {
                    compressed_size = u64_at(cd, p);
                    p += 8;
                }
                if local_header_offset == 0xffff_ffff && p + 8 <= body + size {
                    local_header_offset = u64_at(cd, p);
                }
            }
            x = body + size;
        }
        entries.push(Entry { name, method, crc32, compressed_size, uncompressed_size, local_header_offset });
        i = extra_end + comment_len;
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ZIP with one stored and one deflated member, written by hand.
    fn sample() -> Vec<u8> {
        use std::io::Write as _;
        let members: [(&str, &[u8], bool); 2] = [
            ("Firmware/all_flash/DeviceTree.test.im4p", b"device tree bytes", false),
            ("big.dmg.aea", &[7u8; 5000], true),
        ];
        let mut zip = Vec::new();
        let mut cd = Vec::new();
        for (name, data, deflate) in members {
            let crc = crc32fast::hash(data);
            let body = if deflate {
                let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                e.write_all(data).unwrap();
                e.finish().unwrap()
            } else {
                data.to_vec()
            };
            let method: u16 = if deflate { 8 } else { 0 };
            let off = zip.len() as u32;
            zip.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            zip.extend_from_slice(&[20, 0, 0, 0]);
            zip.extend_from_slice(&method.to_le_bytes());
            zip.extend_from_slice(&[0; 4]);
            zip.extend_from_slice(&crc.to_le_bytes());
            zip.extend_from_slice(&(body.len() as u32).to_le_bytes());
            zip.extend_from_slice(&(data.len() as u32).to_le_bytes());
            zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
            zip.extend_from_slice(&0u16.to_le_bytes());
            zip.extend_from_slice(name.as_bytes());
            zip.extend_from_slice(&body);
            cd.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            cd.extend_from_slice(&[20, 0, 20, 0, 0, 0]);
            cd.extend_from_slice(&method.to_le_bytes());
            cd.extend_from_slice(&[0; 4]);
            cd.extend_from_slice(&crc.to_le_bytes());
            cd.extend_from_slice(&(body.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
            cd.extend_from_slice(&[0; 12]);
            cd.extend_from_slice(&off.to_le_bytes());
            cd.extend_from_slice(name.as_bytes());
        }
        let cd_off = zip.len() as u32;
        zip.extend_from_slice(&cd);
        zip.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        zip.extend_from_slice(&[0; 4]);
        zip.extend_from_slice(&2u16.to_le_bytes());
        zip.extend_from_slice(&2u16.to_le_bytes());
        zip.extend_from_slice(&(cd.len() as u32).to_le_bytes());
        zip.extend_from_slice(&cd_off.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip
    }

    #[test]
    fn lists_reads_and_fetches_with_resume() {
        let dir = std::env::temp_dir().join(format!("idroid-zip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.ipsw");
        std::fs::write(&path, sample()).unwrap();
        let z = RemoteZip::open_local(&path).unwrap();
        assert_eq!(z.entries().len(), 2);
        let dt = z.entry("Firmware/all_flash/DeviceTree.test.im4p").unwrap().clone();
        assert_eq!(dt.base_name(), "DeviceTree.test.im4p");
        assert_eq!(z.read(&dt).unwrap(), b"device tree bytes");

        // A partial stored member resumes.
        let dest = dir.join(dt.base_name());
        std::fs::write(dir.join("DeviceTree.test.im4p.part"), b"device").unwrap();
        let mut last = 0;
        z.fetch(&dt, &dest, &mut |d, _| last = d).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"device tree bytes");
        assert_eq!(last, 17);

        let big = z.entry("big.dmg.aea").unwrap().clone();
        assert_eq!(big.method, 8);
        let dest = dir.join("big.dmg.aea");
        z.fetch(&big, &dest, &mut |_, _| {}).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), vec![7u8; 5000]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
