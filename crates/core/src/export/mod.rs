//! Turning a [`Timeline`] into video files. Sources are only read; each output is
//! written next to its final name and renamed once complete.

pub mod encoder;
pub mod naming;
pub mod render;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::cancel::CancelToken;
use crate::error::{Error, Result};
use crate::ffmpeg::{Tools, stream_lines};
use crate::model::{ClipInfo, Timeline, VideoPlan};
use crate::parallel;
use crate::params::{Encoder, OutputParams, PerfParams};
use render::Frame;

/// Progress of one video.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Progress {
    pub video: usize,
    /// From 0 to 1.
    pub fraction: f64,
    /// Seconds of video produced per second of work.
    pub speed: f64,
}

/// A prepared export: encoder chosen, names settled, shared format decided.
#[derive(Debug)]
pub struct Export<'a> {
    tools: &'a Tools,
    clips: &'a [ClipInfo],
    timeline: &'a Timeline,
    output: &'a OutputParams,
    perf: &'a PerfParams,
    encoder: Encoder,
    frame: Frame,
    paths: Vec<PathBuf>,
}

/// Today as `YYYY-MM-DD`, local time.
#[must_use]
pub fn today() -> String {
    jiff::Zoned::now().strftime("%Y-%m-%d").to_string()
}

impl<'a> Export<'a> {
    /// `Segment::clip` of the timeline indexes into `clips`.
    ///
    /// # Errors
    /// Returns an error for invalid parameters, an empty or inconsistent timeline,
    /// an output that would replace a source, or no working encoder.
    pub fn prepare(
        tools: &'a Tools,
        clips: &'a [ClipInfo],
        timeline: &'a Timeline,
        output: &'a OutputParams,
        perf: &'a PerfParams,
        dir: &Path,
    ) -> Result<Self> {
        output.validate()?;
        perf.validate()?;
        let mut used = Vec::new();
        for segment in timeline.videos.iter().flat_map(|v| &v.segments) {
            let valid = segment.start >= 0.0 && segment.end > segment.start;
            match clips.get(segment.clip) {
                Some(clip) if valid => used.push(clip),
                _ => {
                    return Err(Error::InvalidParam {
                        field: "timeline",
                        reason: format!("unusable segment {segment:?}"),
                    });
                }
            }
        }
        if used.is_empty() {
            return Err(Error::NothingToExport);
        }
        let paths = naming::output_paths(timeline, &output.name_template, &today(), dir);
        for path in &paths {
            if clips.iter().any(|c| same_file(&c.path, path)) {
                return Err(Error::OutputIsSource(path.clone()));
            }
        }
        Ok(Self {
            tools,
            clips,
            timeline,
            output,
            perf,
            encoder: encoder::resolve(tools, output.encoder)?,
            frame: Frame::new(&used, output),
            paths,
        })
    }

    /// The files this export will write, one per video.
    #[must_use]
    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }

    #[must_use]
    pub fn encoder(&self) -> Encoder {
        self.encoder
    }

    #[must_use]
    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// Videos encoded at once: one on a hardware encoder, a quarter of the cores
    /// with x264, unless set.
    fn jobs(&self) -> usize {
        match self.perf.export_jobs {
            0 if self.encoder == Encoder::X264 => {
                std::thread::available_parallelism().map_or(1, |n| (n.get() / 4).max(1))
            }
            0 => 1,
            set => set as usize,
        }
    }

    /// Writes every video. One that fails does not stop the others; results are
    /// in video order. Without `overwrite`, an existing file is kept.
    #[must_use]
    pub fn run(
        &self,
        overwrite: bool,
        cancel: &CancelToken,
        progress: &(dyn Fn(Progress) + Sync),
    ) -> Vec<Result<PathBuf>> {
        parallel::map(self.timeline.videos.len(), self.jobs(), |n| {
            let target = &self.paths[n];
            self.video(
                n,
                &self.timeline.videos[n],
                target,
                overwrite,
                cancel,
                progress,
            )
            .map(|()| target.clone())
        })
    }

    fn video(
        &self,
        n: usize,
        video: &VideoPlan,
        target: &Path,
        overwrite: bool,
        cancel: &CancelToken,
        progress: &(dyn Fn(Progress) + Sync),
    ) -> Result<()> {
        if !overwrite && target.exists() {
            return Err(Error::OutputExists(target.to_path_buf()));
        }
        let dir = target.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(dir).map_err(Error::io(dir))?;
        // Both are removed on every way out, including cancellation.
        let work = tempfile::Builder::new()
            .prefix("mvsd-autocut-")
            .tempdir()
            .map_err(Error::io(std::env::temp_dir()))?;
        let part = tempfile::Builder::new()
            .prefix("export-")
            .suffix(".part")
            .tempfile_in(dir)
            .map_err(Error::io(dir))?
            .into_temp_path();

        let total: u64 = video.segments.iter().map(|s| self.frame.frames(s)).sum();
        let started = Instant::now();
        let report = |done: u64| {
            // Frame counts are far below 2^52.
            #[allow(clippy::cast_precision_loss)]
            let (done, total) = (done as f64, total as f64);
            progress(Progress {
                video: n,
                // The last percent is the assembly.
                fraction: (done / total).min(1.0) * 0.99,
                speed: done / self.frame.fps / started.elapsed().as_secs_f64().max(0.001),
            });
        };

        let mut pieces = Vec::new();
        let mut done = 0;
        for (i, segment) in video.segments.iter().enumerate() {
            let name = format!("piece_{i:04}.mov");
            let path = work.path().join(&name);
            self.piece(segment, &path, cancel, &|frame| report(done + frame))?;
            done += self.frame.frames(segment);
            report(done);
            pieces.push(name);
        }

        let list = work.path().join("list.txt");
        fs::write(&list, render::concat_list(&pieces)).map_err(Error::io(&list))?;
        let join = render::join_command(self.tools, &list, &self.frame, &part);
        stream_lines(join, target, cancel, |_| {})?;

        let persisted = if overwrite {
            part.persist(target)
        } else {
            part.persist_noclobber(target)
        };
        persisted.map_err(|e| {
            if e.error.kind() == std::io::ErrorKind::AlreadyExists {
                Error::OutputExists(target.to_path_buf())
            } else {
                Error::io(target)(e.error)
            }
        })?;
        progress(Progress {
            video: n,
            fraction: 1.0,
            speed: video.duration() / started.elapsed().as_secs_f64().max(0.001),
        });
        Ok(())
    }

    fn piece(
        &self,
        segment: &crate::model::Segment,
        path: &Path,
        cancel: &CancelToken,
        on_frame: &dyn Fn(u64),
    ) -> Result<()> {
        let clip = &self.clips[segment.clip];
        let encode = |hwaccel: bool| {
            let command = render::piece_command(
                self.tools,
                clip,
                segment,
                &self.frame,
                (self.encoder, self.output),
                hwaccel,
                path,
            )?;
            stream_lines(command, &clip.path, cancel, |line| {
                if let Some(frame) = line.strip_prefix("frame=").and_then(|v| v.parse().ok()) {
                    on_frame(frame);
                }
            })
        };
        match encode(self.perf.hwaccel) {
            Err(Error::Ffmpeg { detail, .. }) if self.perf.hwaccel => {
                tracing::warn!(%detail, "hardware decoding failed, retrying in software");
                encode(false)
            }
            other => other,
        }
    }
}

/// Whether writing to `target` would replace `source`.
fn same_file(source: &Path, target: &Path) -> bool {
    match (fs::canonicalize(source), fs::canonicalize(target)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}
