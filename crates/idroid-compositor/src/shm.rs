// SPDX-License-Identifier: GPL-3.0-or-later

//! wl_shm: pools are the client's memfds mapped read-only; a buffer is a rectangle in a pool.

use std::fs::File;
use std::os::fd::OwnedFd;
use std::sync::{Arc, Mutex};

use memmap2::{Mmap, MmapOptions};
use wayland_server::protocol::wl_shm::Format;

pub struct Pool {
    file: File,
    map: Option<Mmap>,
}

impl Pool {
    pub fn new(fd: OwnedFd, size: i32) -> Option<Arc<Mutex<Pool>>> {
        let file = File::from(fd);
        let mut p = Pool { file, map: None };
        p.resize(size).then_some(())?;
        Some(Arc::new(Mutex::new(p)))
    }

    pub fn resize(&mut self, size: i32) -> bool {
        if size <= 0 {
            return false;
        }
        // SAFETY: a client's shm pool, mapped read-only and private to this process; a client that
        // shrinks it under us makes our reads fault, which is the same contract every compositor has.
        match unsafe { MmapOptions::new().len(size as usize).map(&self.file) } {
            Ok(m) => {
                self.map = Some(m);
                true
            }
            Err(e) => {
                log::warn!("wayland: shm pool of {size} bytes: {e}");
                false
            }
        }
    }

    pub fn bytes(&self) -> &[u8] {
        self.map.as_deref().unwrap_or(&[])
    }
}

pub struct BufferData {
    pub pool: Arc<Mutex<Pool>>,
    pub offset: i32,
    pub width: i32,
    pub height: i32,
    pub stride: i32,
    pub format: Format,
}

impl BufferData {
    /// The buffer's pixels as tight BGRA8 rows (XRGB's padding byte made opaque).
    pub fn copy_bgra(&self) -> Option<Vec<u8>> {
        if self.width <= 0 || self.height <= 0 || self.stride < self.width * 4 || self.offset < 0 {
            return None;
        }
        let pool = self.pool.lock().ok()?;
        let src = pool.bytes();
        let (w, h, stride, off) =
            (self.width as usize, self.height as usize, self.stride as usize, self.offset as usize);
        let end = off.checked_add(stride.checked_mul(h - 1)?)?.checked_add(w * 4)?;
        if end > src.len() {
            return None;
        }
        let mut out = vec![0u8; w * h * 4];
        for row in 0..h {
            let s = &src[off + row * stride..off + row * stride + w * 4];
            out[row * w * 4..(row + 1) * w * 4].copy_from_slice(s);
        }
        if self.format == Format::Xrgb8888 {
            for px in out.as_chunks_mut::<4>().0 {
                px[3] = 255;
            }
        }
        Some(out)
    }
}
