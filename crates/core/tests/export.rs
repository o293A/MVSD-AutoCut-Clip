//! Export with the real ffmpeg, on generated clips with awkward names.
#![allow(clippy::unwrap_used, clippy::float_cmp)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use mvsd_autocut_core::Error;
use mvsd_autocut_core::cancel::CancelToken;
use mvsd_autocut_core::export::Export;
use mvsd_autocut_core::ffmpeg::{Tools, command, probe};
use mvsd_autocut_core::library::open_clip;
use mvsd_autocut_core::model::{ClipInfo, Segment, Timeline, VideoPlan};
use mvsd_autocut_core::params::{AspectFormat, Encoder, OutputParams, PerfParams};

fn make_clip(tools: &Tools, path: &Path, size: &str, rate: u32, audio: bool, seconds: u32) {
    let mut cmd = command(&tools.ffmpeg);
    cmd.args(["-v", "error", "-f", "lavfi", "-i"]);
    cmd.arg(format!(
        "testsrc2=size={size}:rate={rate}:duration={seconds}"
    ));
    if audio {
        cmd.args(["-f", "lavfi", "-i"]);
        cmd.arg(format!("sine=duration={seconds}"));
        cmd.args(["-c:a", "aac"]);
    }
    cmd.args([
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
    ]);
    assert!(cmd.arg(path).status().unwrap().success());
}

/// Two clips that differ in size, rate and sound.
fn session(tools: &Tools, dir: &Path) -> Vec<ClipInfo> {
    let first = dir.join("l'été #1 & 'test' 🎮.mp4");
    let second = dir.join("muet 100% [2].mp4");
    make_clip(tools, &first, "640x360", 30, true, 4);
    make_clip(tools, &second, "320x240", 60, false, 4);
    [first, second]
        .iter()
        .map(|p| open_clip(tools, p).unwrap())
        .collect()
}

fn segment(clip: usize, start: f64, end: f64) -> Segment {
    Segment {
        clip,
        start,
        end,
        kills: vec![start],
    }
}

fn timeline(videos: Vec<Vec<Segment>>) -> Timeline {
    Timeline {
        videos: videos
            .into_iter()
            .map(|segments| VideoPlan { segments })
            .collect(),
        ..Timeline::default()
    }
}

fn x264() -> OutputParams {
    OutputParams {
        encoder: Encoder::X264,
        ..OutputParams::default()
    }
}

fn files(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .map(|d| d.map(|e| e.unwrap().path()).collect())
        .unwrap_or_default()
}

/// Decodes the whole file; any damage is an error.
fn decodes(tools: &Tools, path: &Path) {
    let output = command(&tools.ffmpeg)
        .args(["-v", "error", "-xerror", "-i"])
        .arg(path)
        .args(["-f", "null", "-"])
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
}

#[test]
fn joins_clips_of_different_formats_without_touching_them() {
    let tools = Tools::locate(None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let clips = session(&tools, dir.path());
    let before: Vec<_> = clips.iter().map(|c| fs::read(&c.path).unwrap()).collect();
    let out = dir.path().join("sortie d'été");
    // The last segment runs to the very end of its clip.
    let plan = timeline(vec![
        vec![
            segment(0, 0.5, 2.0),
            segment(1, 1.0, 2.25),
            segment(0, 3.0, 4.0),
        ],
        vec![segment(1, 0.0, 1.0)],
    ]);
    let (output, perf) = (x264(), PerfParams::default());
    let export = Export::prepare(&tools, &clips, &plan, &output, &perf, &out).unwrap();
    let done = AtomicBool::new(false);
    let results = export.run(false, &CancelToken::default(), &|p| {
        assert!((0.0..=1.0).contains(&p.fraction));
        if p.video == 0 && p.fraction == 1.0 {
            done.store(true, Ordering::Relaxed);
        }
    });
    assert!(done.load(Ordering::Relaxed));
    let paths: Vec<PathBuf> = results.into_iter().map(Result::unwrap).collect();
    assert_eq!(files(&out).len(), 2, "no leftover: {:?}", files(&out));

    let info = probe(&tools, &paths[0]).unwrap();
    assert_eq!((info.width, info.height, info.has_audio), (640, 360, true));
    assert!((info.fps - 60.0).abs() < 0.1, "{}", info.fps);
    assert!((info.duration - 3.75).abs() < 0.1, "{}", info.duration);
    decodes(&tools, &paths[0]);
    // The second video holds only the silent clip.
    let info = probe(&tools, &paths[1]).unwrap();
    assert!((info.duration - 1.0).abs() < 0.1);

    // Existing files are kept unless asked otherwise.
    let again = export.run(false, &CancelToken::default(), &|_| {});
    assert!(
        again
            .iter()
            .all(|r| matches!(r, Err(Error::OutputExists(_))))
    );
    assert!(
        export
            .run(true, &CancelToken::default(), &|_| {})
            .iter()
            .all(Result::is_ok)
    );
    for (clip, bytes) in clips.iter().zip(before) {
        assert_eq!(fs::read(&clip.path).unwrap(), bytes);
    }
}

#[test]
fn vertical_and_muted() {
    let tools = Tools::locate(None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let clips = session(&tools, dir.path());
    let plan = timeline(vec![vec![segment(0, 0.0, 1.0)]]);
    let output = OutputParams {
        format: AspectFormat::Vertical,
        mute: true,
        max_bitrate_kbps: Some(6000),
        ..x264()
    };
    let perf = PerfParams::default();
    let export = Export::prepare(&tools, &clips, &plan, &output, &perf, dir.path()).unwrap();
    let path = export
        .run(false, &CancelToken::default(), &|_| {})
        .remove(0)
        .unwrap();
    let info = probe(&tools, &path).unwrap();
    assert_eq!(
        (info.width, info.height, info.has_audio),
        (1080, 1920, false)
    );
    decodes(&tools, &path);
}

#[test]
fn cancellation_leaves_nothing_behind() {
    let tools = Tools::locate(None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("long.mp4");
    make_clip(&tools, &source, "1920x1080", 60, true, 8);
    let clips = [open_clip(&tools, &source).unwrap()];
    let out = dir.path().join("out");
    let plan = timeline(vec![vec![segment(0, 0.0, 8.0)]]);
    let output = OutputParams {
        x264_preset: mvsd_autocut_core::params::X264Preset::Slow,
        ..x264()
    };
    let perf = PerfParams::default();
    let export = Export::prepare(&tools, &clips, &plan, &output, &perf, &out).unwrap();
    let cancel = CancelToken::default();
    let result = export
        .run(false, &cancel, &|p| {
            if p.fraction > 0.0 {
                cancel.cancel();
            }
        })
        .remove(0);
    assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
    assert_eq!(files(&out), Vec::<PathBuf>::new());
}

#[test]
fn refuses_to_overwrite_a_source_and_bad_timelines() {
    let tools = Tools::locate(None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("montage_01.mp4");
    make_clip(&tools, &source, "320x240", 30, false, 1);
    let clips = [open_clip(&tools, &source).unwrap()];
    let (output, perf) = (x264(), PerfParams::default());
    let prepare = |plan: &Timeline| {
        Export::prepare(&tools, &clips, plan, &output, &perf, dir.path()).map(|_| ())
    };
    let good = timeline(vec![vec![segment(0, 0.0, 0.5)]]);
    assert!(matches!(prepare(&good), Err(Error::OutputIsSource(_))));
    assert!(matches!(
        prepare(&Timeline::default()),
        Err(Error::NothingToExport)
    ));
    let bad = timeline(vec![vec![segment(7, 0.0, 0.5)]]);
    assert!(matches!(prepare(&bad), Err(Error::InvalidParam { .. })));
}

/// The blurred background of a grey picture is grey on both sides, also when the
/// source is decoded by hardware.
#[test]
fn vertical_background_keeps_the_colours() {
    let tools = Tools::locate(None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("grey.mp4");
    let made = command(&tools.ffmpeg)
        .args(["-v", "error", "-f", "lavfi", "-i"])
        .arg("color=c=0x808080:size=1920x1080:rate=30:duration=1")
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(&source)
        .status()
        .unwrap();
    assert!(made.success());
    let clips = [open_clip(&tools, &source).unwrap()];
    let plan = timeline(vec![vec![segment(0, 0.0, 0.5)]]);
    let output = OutputParams {
        format: AspectFormat::Vertical,
        ..x264()
    };
    for hwaccel in [true, false] {
        let perf = PerfParams {
            hwaccel,
            ..PerfParams::default()
        };
        let out = dir.path().join(format!("{hwaccel}"));
        let export = Export::prepare(&tools, &clips, &plan, &output, &perf, &out).unwrap();
        let path = export
            .run(false, &CancelToken::default(), &|_| {})
            .remove(0)
            .unwrap();
        let frame = command(&tools.ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(path)
            .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
            .output()
            .unwrap()
            .stdout;
        assert_eq!(frame.len(), 1080 * 1920 * 3);
        for (x, y) in [(100, 100), (980, 100), (100, 1800), (980, 1800)] {
            let pixel = &frame[(y * 1080 + x) * 3..][..3];
            assert!(
                pixel.iter().all(|&c| c.abs_diff(128) < 8),
                "hwaccel {hwaccel}, ({x},{y}): {pixel:?}"
            );
        }
    }
}

/// Loudest sample of the sound of `path`, in dB.
fn loudest(tools: &Tools, path: &Path) -> f64 {
    let out = command(&tools.ffmpeg)
        .args(["-v", "info", "-nostdin", "-i"])
        .arg(path)
        .args(["-af", "volumedetect", "-vn", "-f", "null", "-"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stderr);
    let line = text.lines().find(|l| l.contains("max_volume")).unwrap();
    let value = line.rsplit("max_volume:").next().unwrap();
    value.trim().trim_end_matches(" dB").parse().unwrap()
}

#[test]
fn the_volume_of_a_clip_is_in_the_exported_sound() {
    let tools = Tools::locate(None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut clips = session(&tools, dir.path());
    let plan = timeline(vec![vec![segment(0, 0.5, 2.0)]]);
    let (output, perf) = (x264(), PerfParams::default());
    let mut level = |volume: f64| {
        clips[0].volume = volume;
        let out = dir.path().join(format!("out{volume}"));
        let export = Export::prepare(&tools, &clips, &plan, &output, &perf, &out).unwrap();
        let path = export
            .run(false, &CancelToken::default(), &|_| {})
            .remove(0)
            .unwrap();
        loudest(&tools, &path)
    };
    let recorded = level(1.0);
    let half = level(0.5);
    assert!((recorded - half - 6.0).abs() < 1.0, "{recorded} / {half}");
    assert!(level(0.0) < -80.0);
    assert!(level(2.0) <= 0.0);
}

/// A clip whose sound outlasts its picture is as long as its picture, and a
/// passage up to the end of that exports.
#[test]
fn a_passage_to_the_end_of_the_picture_exports() {
    let tools = Tools::locate(None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long sound.mp4");
    let made = command(&tools.ffmpeg)
        .args(["-v", "error", "-f", "lavfi", "-i"])
        .arg("testsrc2=size=320x240:rate=30:duration=2")
        .args(["-f", "lavfi", "-i", "sine=duration=4"])
        .args(["-c:a", "aac", "-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(&path)
        .status()
        .unwrap();
    assert!(made.success());
    let clips = vec![open_clip(&tools, &path).unwrap()];
    let end = clips[0].media.duration;
    assert!(end < 2.5, "{end}");
    let plan = timeline(vec![vec![segment(0, 0.5, 1.0), segment(0, end - 0.5, end)]]);
    let (output, perf) = (x264(), PerfParams::default());
    let export = Export::prepare(&tools, &clips, &plan, &output, &perf, dir.path()).unwrap();
    let results = export.run(false, &CancelToken::default(), &|_| {});
    decodes(&tools, &results.into_iter().next().unwrap().unwrap());
}
