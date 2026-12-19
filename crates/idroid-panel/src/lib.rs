// SPDX-License-Identifier: GPL-3.0-or-later

//! The host's end of the iOS device's panel, speaker and battery, as ikernel serves them on Unix
//! sockets in the app's private directory. The wire format is iDroid's `kernel/hostlink.h`:
//! little-endian records, each starting with a four-character magic (`IDFB`, `IDTC`, ...).

pub mod audio;
pub mod battery;
pub mod wire;

use std::io::{self, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;

pub use wire::{ClientMsg, Phase, Sensor, ServerMsg, StylusPhase};

/// A connection to the panel link. Messages from iOS arrive on `events`; input goes out through
/// [`PanelClient::send`] from any thread.
pub struct PanelClient {
    writer: Arc<Mutex<UnixStream>>,
    pub events: Receiver<ServerMsg>,
}

impl PanelClient {
    pub fn connect(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::from_stream(UnixStream::connect(path)?)
    }

    pub fn from_stream(stream: UnixStream) -> io::Result<Self> {
        let reader = stream.try_clone()?;
        let (tx, rx) = mpsc::channel();
        thread::Builder::new().name("panel-rx".into()).spawn(move || {
            let mut r = BufReader::with_capacity(1 << 20, reader);
            loop {
                match wire::read_server(&mut r) {
                    Ok(msg) => {
                        if tx.send(msg).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        if e.kind() != io::ErrorKind::UnexpectedEof {
                            log::warn!("panel link: {e}");
                        }
                        let _ = tx.send(ServerMsg::Disconnected);
                        break;
                    }
                }
            }
        })?;
        Ok(PanelClient { writer: Arc::new(Mutex::new(stream)), events: rx })
    }

    pub fn send(&self, msg: &ClientMsg) -> io::Result<()> {
        let bytes = msg.encode();
        self.writer.lock().unwrap().write_all(&bytes)
    }

    /// A clonable handle that only sends.
    pub fn sender(&self) -> PanelSender {
        PanelSender { writer: self.writer.clone() }
    }
}

#[derive(Clone)]
pub struct PanelSender {
    writer: Arc<Mutex<UnixStream>>,
}

impl PanelSender {
    pub fn send(&self, msg: &ClientMsg) -> io::Result<()> {
        let bytes = msg.encode();
        self.writer.lock().unwrap().write_all(&bytes)
    }
}

pub(crate) fn read_u32(r: &mut impl Read) -> io::Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}
