//! The sound of the player: what ffmpeg decodes is streamed to the sound card.
//! The level of the application only changes what is heard while working; the
//! volume of each clip is applied before, by ffmpeg, as in the exported video.

use std::num::NonZero;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use mvsd_autocut_core::cancel::CancelToken;
use mvsd_autocut_core::preview::AUDIO_RATE;
use rodio::mixer::Mixer;
use rodio::{ChannelCount, DeviceSinkBuilder, MixerDeviceSink, SampleRate, Source};

/// Samples (both channels) dropped at the start: what the sound card holds
/// back is about this long, and the picture is shown at once.
const LATENCY_SKIP: usize = 2 * 2880;
const CHANNELS: ChannelCount = NonZero::<u16>::MIN.saturating_add(1);

/// The level heard, from 0 to 1, shared with the sound being played.
#[derive(Debug, Clone)]
struct Level(Arc<AtomicU32>);

impl Level {
    fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }

    fn set(&self, level: f32) {
        self.0.store(level.to_bits(), Ordering::Relaxed);
    }
}

/// The sound card, to keep for as long as the window lives.
pub struct Device {
    _sink: Option<MixerDeviceSink>,
}

impl Device {
    /// Opens the default output; without one, the program stays silent.
    pub fn open() -> (Self, Speaker) {
        let sink = DeviceSinkBuilder::open_default_sink().ok();
        let speaker = Speaker {
            mixer: sink.as_ref().map(|s| s.mixer().clone()),
            level: Level(Arc::new(AtomicU32::new(1.0_f32.to_bits()))),
        };
        (Self { _sink: sink }, speaker)
    }
}

/// Where a player sends its sound. Cheap to copy.
#[derive(Clone)]
pub struct Speaker {
    mixer: Option<Mixer>,
    level: Level,
}

impl Speaker {
    /// A speaker that plays nothing.
    #[cfg(test)]
    pub fn mute() -> Self {
        Self {
            mixer: None,
            level: Level(Arc::new(AtomicU32::new(0))),
        }
    }

    /// The level heard now: `volume` from 0 to 1, or nothing when `muted`.
    pub fn set(&self, volume: f32, muted: bool) {
        let volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.level.set(if muted { 0.0 } else { volume });
    }

    pub fn available(&self) -> bool {
        self.mixer.is_some()
    }

    /// Starts playing `chunks`, once `go` is set, until `stop`.
    pub fn play(&self, chunks: Receiver<Vec<f32>>, go: &Arc<AtomicBool>, stop: &CancelToken) {
        let Some(mixer) = &self.mixer else { return };
        mixer.add(Stream {
            chunks,
            current: Vec::new().into_iter(),
            go: Arc::clone(go),
            stop: stop.clone(),
            level: self.level.clone(),
            skip: LATENCY_SKIP,
        });
    }
}

/// Interleaved stereo samples arriving in chunks.
struct Stream {
    chunks: Receiver<Vec<f32>>,
    current: std::vec::IntoIter<f32>,
    go: Arc<AtomicBool>,
    stop: CancelToken,
    level: Level,
    skip: usize,
}

impl Iterator for Stream {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.stop.is_cancelled() {
            return None;
        }
        // Silence until the picture starts, and while the next chunk is awaited.
        if !self.go.load(Ordering::Acquire) {
            return Some(0.0);
        }
        loop {
            if let Some(sample) = self.current.next() {
                if self.skip > 0 {
                    self.skip -= 1;
                    continue;
                }
                return Some(sample * self.level.get());
            }
            match self.chunks.try_recv() {
                Ok(chunk) => self.current = chunk.into_iter(),
                Err(TryRecvError::Empty) => return Some(0.0),
                Err(TryRecvError::Disconnected) => return None,
            }
        }
    }
}

impl Source for Stream {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> ChannelCount {
        CHANNELS
    }

    fn sample_rate(&self) -> SampleRate {
        NonZero::new(AUDIO_RATE).unwrap_or(NonZero::<u32>::MIN)
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::sync_channel;

    #[test]
    fn the_stream_waits_scales_and_ends() {
        let (send, chunks) = sync_channel(4);
        let go = Arc::new(AtomicBool::new(false));
        let level = Level(Arc::new(AtomicU32::new(0.5_f32.to_bits())));
        let mut stream = Stream {
            chunks,
            current: Vec::new().into_iter(),
            go: Arc::clone(&go),
            stop: CancelToken::default(),
            level,
            skip: 2,
        };
        send.send(vec![1.0, 1.0, 0.5, -0.5]).unwrap();
        // Not started: silence, and nothing is taken.
        assert_eq!(stream.next(), Some(0.0));
        go.store(true, Ordering::Release);
        // The two first samples are dropped; the others follow, at half level.
        assert_eq!(stream.next(), Some(0.25));
        assert_eq!(stream.next(), Some(-0.25));
        // Nothing yet: silence rather than the end.
        assert_eq!(stream.next(), Some(0.0));
        drop(send);
        assert_eq!(stream.next(), None);
        assert!(stream.sample_rate().get() == AUDIO_RATE && stream.channels().get() == 2);
    }

    #[test]
    fn the_level_follows_volume_and_mute() {
        let speaker = Speaker::mute();
        speaker.set(0.7, false);
        assert!((speaker.level.get() - 0.7).abs() < 1e-6);
        speaker.set(0.7, true);
        assert!(speaker.level.get().abs() < 1e-6);
        speaker.set(f32::NAN, false);
        assert!(speaker.level.get().abs() < 1e-6);
        speaker.set(9.0, false);
        assert!((speaker.level.get() - 1.0).abs() < 1e-6);
    }
}
