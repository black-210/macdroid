// SPDX-License-Identifier: GPL-3.0-or-later

//! The speaker link: 16 bytes (`IDAU`, sample rate, channels, bits per sample), then
//! interleaved PCM as iOS's audio server plays it.

use std::io::{self, Read};
use std::os::unix::net::UnixStream;
use std::path::Path;

pub const AUDIO: u32 = crate::wire::magic(b"IDAU");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub sample_rate: u32,
    pub channels: u32,
    pub bits: u32,
}

pub struct AudioStream<R: Read> {
    pub format: Format,
    inner: R,
}

impl AudioStream<UnixStream> {
    pub fn connect(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::new(UnixStream::connect(path)?)
    }
}

impl<R: Read> AudioStream<R> {
    pub fn new(mut inner: R) -> io::Result<Self> {
        let m = crate::read_u32(&mut inner)?;
        if m != AUDIO {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("audio link magic {m:#x}")));
        }
        let format = Format {
            sample_rate: crate::read_u32(&mut inner)?,
            channels: crate::read_u32(&mut inner)?,
            bits: crate::read_u32(&mut inner)?,
        };
        Ok(AudioStream { format, inner })
    }

    /// Reads PCM bytes (blocking).
    pub fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_header() {
        let mut s: Vec<u8> = [AUDIO, 48000, 2, 16].iter().flat_map(|v| v.to_le_bytes()).collect();
        s.extend_from_slice(&[9, 9]);
        let mut a = AudioStream::new(&s[..]).unwrap();
        assert_eq!(a.format, Format { sample_rate: 48000, channels: 2, bits: 16 });
        let mut b = [0u8; 4];
        assert_eq!(a.read(&mut b).unwrap(), 2);
    }
}
