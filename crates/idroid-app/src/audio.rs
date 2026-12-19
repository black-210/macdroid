// SPDX-License-Identifier: GPL-3.0-or-later

//! iOS's speaker on Android's AAudio.

use std::sync::Mutex;

use ndk::audio::{AudioDirection, AudioFormat, AudioPerformanceMode, AudioStream, AudioStreamBuilder};

struct Stream {
    stream: AudioStream,
    frame_bytes: usize,
}

// SAFETY: an AAudio stream may be used from any thread; this one is only used under the mutex.
unsafe impl Send for Stream {}

#[derive(Default)]
pub struct AAudioOut {
    stream: Mutex<Option<Stream>>,
}

impl idroid_session::ios::AudioOut for AAudioOut {
    fn start(&self, sample_rate: u32, channels: u32, bits: u32) {
        let format = match bits {
            16 => AudioFormat::PCM_I16,
            32 => AudioFormat::PCM_Float,
            _ => {
                log::warn!("audio: {bits}-bit samples are not supported");
                return;
            }
        };
        let s = AudioStreamBuilder::new().and_then(|b| {
            b.direction(AudioDirection::Output)
                .sample_rate(sample_rate as i32)
                .channel_count(channels as i32)
                .format(format)
                .performance_mode(AudioPerformanceMode::LowLatency)
                .open_stream()
        });
        match s {
            Ok(stream) => {
                if let Err(e) = stream.request_start() {
                    log::warn!("audio: start: {e:?}");
                }
                *self.stream.lock().unwrap() = Some(Stream { stream, frame_bytes: (channels * bits / 8) as usize });
            }
            Err(e) => log::warn!("audio: open: {e:?}"),
        }
    }

    fn write(&self, pcm: &[u8]) {
        let g = self.stream.lock().unwrap();
        let Some(s) = g.as_ref() else { return };
        let frames = pcm.len() / s.frame_bytes.max(1);
        // SAFETY: `pcm` holds `frames` whole frames of the stream's format.
        let _ = unsafe { s.stream.write(pcm.as_ptr().cast(), frames as i32, 100_000_000) };
    }

    fn stop(&self) {
        *self.stream.lock().unwrap() = None;
    }
}
