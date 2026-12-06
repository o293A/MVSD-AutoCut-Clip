//! Playing a clip, or passages one after the other, with their sound. ffmpeg
//! runs on a thread that hands over one frame at a time, and on another for the
//! sound; nothing here blocks the window for more than a process takes to stop.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{TrySendError, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};
use mvsd_autocut_core::cancel::CancelToken;
use mvsd_autocut_core::ffmpeg::Tools;
use mvsd_autocut_core::model::ClipInfo;
use mvsd_autocut_core::preview::{self, Quality};

use crate::audio::Speaker;
use crate::session::Wake;

/// Longest sleep without looking at cancellation.
const NAP: Duration = Duration::from_millis(15);
/// This close to the end of a clip, a failure to decode is only its end.
const TAIL: f64 = 0.5;
/// Chunks of sound decoded ahead of the sound card.
const QUEUE: usize = 16;
/// Longest the first picture waits for the first sound.
const SOUND_WAIT: Duration = Duration::from_millis(500);

/// A stretch of one clip to play.
#[derive(Debug, Clone)]
pub struct Part {
    /// Index of the clip in the analysed list.
    pub index: usize,
    pub clip: ClipInfo,
    pub start: f64,
    pub end: f64,
}

/// The last frame decoded and its instant.
type Slot = Arc<Mutex<Option<(f64, Vec<u8>)>>>;

struct Worker {
    playing: bool,
    cancel: CancelToken,
    thread: Option<JoinHandle<Result<(), String>>>,
    /// The thread feeding the sound card.
    sound: Option<JoinHandle<()>>,
}

impl Worker {
    fn finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    fn join(&mut self) -> Result<(), String> {
        match self.thread.take().map(JoinHandle::join) {
            Some(Ok(result)) => result,
            Some(Err(_)) => Err("la lecture s'est arrêtée de façon inattendue".to_owned()),
            None => Ok(()),
        }
    }
}

impl Drop for Worker {
    /// Waits, so that no ffmpeg keeps the clip open afterwards.
    fn drop(&mut self) {
        self.cancel.cancel();
        // Whatever it had to say no longer matters.
        let _ = self.join();
        if let Some(sound) = self.sound.take() {
            let _ = sound.join();
        }
    }
}

pub struct Player {
    tools: Tools,
    wake: Wake,
    parts: Vec<Part>,
    quality: Quality,
    speaker: Speaker,
    part: usize,
    /// Instant in the current clip, in seconds.
    time: f64,
    speed: f64,
    worker: Option<Worker>,
    slot: Slot,
    /// A buffer given back by the window, for the next frame: at full size a
    /// frame is several megabytes.
    spare: Arc<Mutex<Vec<u8>>>,
    /// A still frame asked for while another was being decoded.
    wanted: Option<f64>,
    pub texture: Option<TextureHandle>,
    pub error: Option<String>,
}

impl Player {
    /// Shows the first frame of the first part. `None` without any part.
    pub fn new(
        tools: Tools,
        wake: Wake,
        parts: Vec<Part>,
        quality: Quality,
        speaker: Speaker,
    ) -> Option<Self> {
        let first = parts.first()?.start;
        let mut player = Self {
            tools,
            wake,
            parts,
            quality,
            speaker,
            part: 0,
            time: 0.0,
            speed: 1.0,
            worker: None,
            slot: Slot::default(),
            spare: Arc::default(),
            wanted: None,
            texture: None,
            error: None,
        };
        player.seek(first);
        Some(player)
    }

    pub fn current(&self) -> &Part {
        &self.parts[self.part]
    }

    pub fn time(&self) -> f64 {
        self.time
    }

    pub fn speed(&self) -> f64 {
        self.speed
    }

    /// The volume of the clip being played.
    pub fn volume(&self) -> f64 {
        self.current().clip.volume
    }

    /// Takes in new volumes of clips: `volume` tells that of a clip by its index.
    /// What is playing starts again, from where it is, with the new sound.
    pub fn set_volumes(&mut self, volume: impl Fn(usize) -> Option<f64>) {
        let current = self.part;
        let mut heard = false;
        for (i, part) in self.parts.iter_mut().enumerate() {
            if let Some(v) = volume(part.index)
                && (v - part.clip.volume).abs() > 1e-9
            {
                part.clip.volume = v;
                heard |= i == current;
            }
        }
        if heard && self.playing() {
            self.start(true);
        }
    }

    pub fn playing(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| w.playing)
    }

    /// Moves within the current clip, and goes on playing if it was.
    pub fn seek(&mut self, time: f64) {
        let media = &self.current().clip.media;
        let last = (media.duration - 1.0 / media.fps).max(0.0);
        let time = time.clamp(0.0, last);
        let shown = self.texture.is_some() && self.error.is_none() && !self.playing();
        // A held mouse button asks for the same frame over and over.
        if shown && (time - self.time).abs() < 1e-9 {
            return;
        }
        self.time = time;
        self.error = None;
        if self.playing() {
            self.start(true);
        } else {
            self.wanted = Some(self.time);
            self.pump();
        }
    }

    /// `frames` native frames forwards or backwards, paused.
    pub fn step(&mut self, frames: f64) {
        self.pause();
        let fps = self.current().clip.media.fps;
        self.seek(self.time + frames / fps);
    }

    pub fn pause(&mut self) {
        if self.playing() {
            self.worker = None;
        }
    }

    /// Puts `part` on the passage of the current clip that holds `time`, or on the
    /// next one when `time` is in a hole, or on the first one after the last.
    /// Returns where playing is to begin.
    fn locate(&mut self, time: f64) -> f64 {
        let clip = self.current().index;
        let of_clip = || {
            self.parts
                .iter()
                .enumerate()
                .filter(|(_, p)| p.index == clip)
        };
        let inside = of_clip().find(|(_, p)| p.start - 1e-9 <= time && time <= p.end + 1e-9);
        let (i, at) = match inside {
            Some((i, _)) => (i, time),
            None => match of_clip()
                .find(|(_, p)| p.start > time)
                .or_else(|| of_clip().next())
            {
                Some((i, p)) => (i, p.start),
                None => return time,
            },
        };
        self.part = i;
        at
    }

    pub fn toggle(&mut self) {
        if self.playing() {
            self.pause();
            return;
        }
        self.time = self.locate(self.time);
        let end = self.current().end;
        // At the end, from the beginning again.
        if self.time >= end - 0.1 {
            self.part = if self.part + 1 == self.parts.len() {
                0
            } else {
                self.part
            };
            self.time = self.current().start;
        }
        self.error = None;
        self.start(true);
    }

    pub fn set_speed(&mut self, speed: f64) {
        self.speed = speed;
        if self.playing() {
            self.start(true);
        }
    }

    fn pump(&mut self) {
        if self.worker.as_ref().is_none_or(Worker::finished) && self.wanted.is_some() {
            self.start(false);
        }
    }

    fn start(&mut self, playing: bool) {
        // The previous ffmpeg is gone before the next one starts.
        self.worker = None;
        if playing {
            // Passages are played, holes between them are not.
            self.time = self.locate(self.time);
        }
        self.wanted = None;
        self.slot = Slot::default();
        let part = self.current().clone();
        let (tools, slot, wake, spare) = (
            self.tools.clone(),
            Arc::clone(&self.slot),
            Arc::clone(&self.wake),
            Arc::clone(&self.spare),
        );
        let cancel = CancelToken::default();
        let token = cancel.clone();
        let (time, speed) = (self.time, self.speed);
        let quality = self.quality;
        let rate = preview::fps(&part.clip.media, quality);
        // Half a frame early, so that rounding cannot skip the frame wanted.
        let from = if playing {
            time
        } else {
            time - 0.5 / part.clip.media.fps
        };
        let go = Arc::new(AtomicBool::new(false));
        let (sound, heard) = if playing && part.clip.media.has_audio && self.speaker.available() {
            let (thread, heard) = self.stream_sound(&part, (time, speed), &go, &cancel);
            (Some(thread), Some(heard))
        } else {
            (None, None)
        };
        let started = Arc::clone(&go);
        let thread = thread::spawn(move || {
            let mut began = None;
            let mut count = 0.0;
            let result = preview::frames(
                &tools,
                &part.clip,
                quality,
                from,
                playing.then_some(part.end),
                &token,
                |pixels| {
                    let at = if playing { time + count / rate } else { time };
                    if playing {
                        if began.is_none() {
                            // The sound starts with the picture, once it has something.
                            let limit = Instant::now() + SOUND_WAIT;
                            while heard.as_ref().is_some_and(|h| !h.load(Ordering::Acquire))
                                && Instant::now() < limit
                                && !token.is_cancelled()
                            {
                                thread::sleep(Duration::from_millis(5));
                            }
                            started.store(true, Ordering::Release);
                        }
                        // Timed from the first frame: starting ffmpeg does not count.
                        let began = *began.get_or_insert_with(Instant::now);
                        let due = began + Duration::from_secs_f64(count / rate / speed);
                        while !token.is_cancelled() {
                            let left = due.saturating_duration_since(Instant::now());
                            if left.is_zero() {
                                break;
                            }
                            thread::sleep(left.min(NAP));
                        }
                    }
                    count += 1.0;
                    let mut copy =
                        std::mem::take(&mut *spare.lock().unwrap_or_else(PoisonError::into_inner));
                    copy.clear();
                    copy.extend_from_slice(pixels);
                    *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some((at, copy));
                    wake();
                },
            );
            wake();
            result.map_err(|e| e.to_string())
        });
        self.worker = Some(Worker {
            playing,
            cancel,
            thread: Some(thread),
            sound,
        });
    }

    /// Decodes the sound of `part` from `time` on a thread, to the speaker. The
    /// flag tells when the first of it is there, or that there will be none.
    fn stream_sound(
        &self,
        part: &Part,
        (time, speed): (f64, f64),
        go: &Arc<AtomicBool>,
        cancel: &CancelToken,
    ) -> (JoinHandle<()>, Arc<AtomicBool>) {
        let (send, chunks) = sync_channel::<Vec<f32>>(QUEUE);
        self.speaker.play(chunks, go, cancel);
        let heard = Arc::new(AtomicBool::new(false));
        let (tools, clip, end) = (self.tools.clone(), part.clip.clone(), part.end);
        let (token, flag) = (cancel.clone(), Arc::clone(&heard));
        let thread = thread::spawn(move || {
            // A sound that cannot be decoded is only a silent clip.
            let _ = preview::audio(&tools, &clip, (time, end), speed, &token, |samples| {
                let mut chunk = samples.to_vec();
                loop {
                    match send.try_send(chunk) {
                        Ok(()) => {
                            flag.store(true, Ordering::Release);
                            return;
                        }
                        Err(TrySendError::Full(back)) if !token.is_cancelled() => {
                            chunk = back;
                            thread::sleep(NAP);
                        }
                        Err(_) => return,
                    }
                }
            });
            flag.store(true, Ordering::Release);
        });
        (thread, heard)
    }

    /// Takes in what was decoded. To call before drawing.
    pub fn poll(&mut self, ctx: &Context) {
        // Read first: a worker seen finished has left its last frame.
        let finished = self.worker.as_ref().is_some_and(Worker::finished);
        let frame = self
            .slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some((at, pixels)) = frame {
            if self.playing() {
                self.time = at;
            }
            let (width, height) = preview::size(&self.current().clip.media, self.quality);
            let image = ColorImage::from_rgb([width as usize, height as usize], &pixels);
            *self.spare.lock().unwrap_or_else(PoisonError::into_inner) = pixels;
            match &mut self.texture {
                Some(texture) => texture.set(image, TextureOptions::LINEAR),
                None => {
                    self.texture = Some(ctx.load_texture("player", image, TextureOptions::LINEAR));
                }
            }
        }
        if finished && let Some(mut worker) = self.worker.take() {
            // The sound may outlast the picture: nothing left to decode there.
            let tail = self.time >= self.current().clip.media.duration - TAIL;
            match worker
                .join()
                .or_else(|e| if tail { Ok(()) } else { Err(e) })
            {
                Err(error) => self.error = Some(error),
                Ok(()) if worker.playing => {
                    if self.part + 1 < self.parts.len() {
                        self.part += 1;
                        self.time = self.current().start;
                        self.start(true);
                    } else {
                        self.time = self.current().end;
                    }
                }
                Ok(()) => {}
            }
        }
        self.pump();
        if self.worker.is_some() {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mvsd_autocut_core::ffmpeg::command;
    use mvsd_autocut_core::library::open_clip;

    fn wait(player: &mut Player, ctx: &Context, until: impl Fn(&Player) -> bool) {
        let limit = Instant::now() + Duration::from_secs(30);
        while !until(player) {
            assert!(Instant::now() < limit, "{:?}", player.error);
            thread::sleep(Duration::from_millis(5));
            player.poll(ctx);
        }
    }

    #[test]
    fn shows_stills_and_plays_the_parts_one_after_the_other() {
        let tools = Tools::locate(None).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mp4");
        let made = command(&tools.ffmpeg)
            .args(["-v", "error", "-f", "lavfi", "-i"])
            .arg("testsrc2=size=320x240:rate=30:duration=2")
            .args(["-pix_fmt", "yuv420p"])
            .arg(&path)
            .status()
            .unwrap();
        assert!(made.success());
        let clip = open_clip(&tools, &path).unwrap();
        let part = |start, end| Part {
            index: 0,
            clip: clip.clone(),
            start,
            end,
        };
        let ctx = Context::default();
        let wake: Wake = Arc::new(|| {});
        let parts = vec![part(0.2, 0.5), part(1.0, 1.3)];
        let mut player = Player::new(tools, wake, parts, preview::SMALL, Speaker::mute()).unwrap();
        wait(&mut player, &ctx, |p| p.worker.is_none());
        assert!(player.texture.is_some() && player.error.is_none());
        // Far past the end: the last frame, which exists.
        player.seek(99.0);
        player.seek(98.0);
        wait(&mut player, &ctx, |p| {
            p.worker.is_none() && p.wanted.is_none()
        });
        assert!(player.error.is_none(), "{:?}", player.error);

        player.seek(0.2);
        let began = Instant::now();
        player.set_speed(2.0);
        player.toggle();
        wait(&mut player, &ctx, |p| !p.playing());
        assert!(player.error.is_none(), "{:?}", player.error);
        assert_eq!(player.part, 1);
        assert!((player.time() - 1.3).abs() < 0.05, "{}", player.time());
        // 0.6 s of video at double speed.
        // A picture shorter than the clip claims to be is not an error.
        player.parts[1].clip.media.duration = 2.4;
        player.parts[1].start = 2.2;
        player.parts[1].end = 2.4;
        player.part = 0;
        player.time = 0.45;
        player.toggle();
        wait(&mut player, &ctx, |p| !p.playing());
        assert!(player.error.is_none(), "{:?}", player.error);
        assert!(began.elapsed() >= Duration::from_millis(250));
        // Stopping in the middle is quick.
        player.set_speed(0.5);
        player.toggle();
        let stopping = Instant::now();
        player.pause();
        assert!(stopping.elapsed() < Duration::from_millis(500));

        // Holes are skipped: playing begins in a passage.
        player.pause();
        player.parts = vec![part(0.2, 0.5), part(1.0, 1.3)];
        player.part = 0;
        assert_eq!(player.locate(0.3), 0.3);
        assert_eq!((player.locate(0.7), player.part), (1.0, 1));
        assert_eq!((player.locate(1.2), player.part), (1.2, 1));
        // After the last passage: back to the first.
        assert_eq!((player.locate(1.8), player.part), (0.2, 0));
        assert_eq!((player.locate(0.0), player.part), (0.2, 0));
    }
}
