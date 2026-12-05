//! Runs the real ffmpeg and ffprobe, which must be installed.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use mvsd_autocut_core::Error;
use mvsd_autocut_core::ffmpeg::{Tools, command, probe};

fn make_video(tools: &Tools, path: &Path, audio: bool) {
    let mut cmd = command(&tools.ffmpeg);
    cmd.args(["-v", "error", "-y", "-f", "lavfi"]);
    cmd.args(["-i", "testsrc=size=320x240:rate=30:duration=1"]);
    if audio {
        cmd.args(["-f", "lavfi", "-i", "sine=duration=1", "-c:a", "aac"]);
    }
    cmd.args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(path);
    assert!(cmd.status().unwrap().success());
}

#[test]
fn probes_a_file_with_a_trap_name() {
    let tools = Tools::locate(None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("l'été #1 & 'test' 🎮.mp4");
    make_video(&tools, &path, true);
    let info = probe(&tools, &path).unwrap();
    assert_eq!((info.width, info.height, info.rotation), (320, 240, 0));
    assert!(info.has_audio);
    assert!((info.fps - 30.0).abs() < 0.01);
    assert!((info.duration - 1.0).abs() < 0.1);
}

#[test]
fn probes_a_path_longer_than_260_characters() {
    let tools = Tools::locate(None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let short = dir.path().join("a.mp4");
    make_video(&tools, &short, false);
    let mut deep: PathBuf = dir.path().to_path_buf();
    for _ in 0..4 {
        deep.push("é".repeat(70));
    }
    std::fs::create_dir_all(&deep).unwrap();
    let long = deep.join("clip.mp4");
    std::fs::copy(&short, &long).unwrap();
    assert!(long.as_os_str().len() > 260);
    assert!(!probe(&tools, &long).unwrap().has_audio);
}

#[test]
fn corrupt_and_missing_files_are_errors() {
    let tools = Tools::locate(None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let corrupt = dir.path().join("corrupt.mp4");
    std::fs::write(&corrupt, b"this is not a video").unwrap();
    assert!(matches!(probe(&tools, &corrupt), Err(Error::Probe { .. })));
    assert!(matches!(
        probe(&tools, &dir.path().join("absent.mp4")),
        Err(Error::Io { .. })
    ));
}

#[test]
fn probes_the_reference_montage() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/edit_example.mp4");
    if !path.exists() {
        eprintln!("skipped: {} is absent", path.display());
        return;
    }
    let info = probe(&Tools::locate(None).unwrap(), &path).unwrap();
    assert_eq!((info.width, info.height), (1920, 1080));
    assert!((info.fps - 30.0).abs() < 0.01);
    assert!((info.duration - 65.667).abs() < 0.05);
    assert!(info.has_audio);
}

#[test]
fn the_player_gets_frames_from_any_instant() {
    use mvsd_autocut_core::cancel::CancelToken;
    use mvsd_autocut_core::{ffmpeg, library, preview};
    let tools = ffmpeg::Tools::locate(None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.mp4");
    let made = ffmpeg::command(&tools.ffmpeg)
        .args(["-v", "error", "-f", "lavfi", "-i"])
        .arg("testsrc2=size=1280x720:rate=60:duration=2")
        .args(["-pix_fmt", "yuv420p"])
        .arg(&path)
        .status()
        .unwrap();
    assert!(made.success());
    let clip = library::open_clip(&tools, &path).unwrap();
    let count = |from, until, still: bool| {
        let mut frames = 0;
        preview::frames(
            &tools,
            &clip,
            preview::SMALL,
            from,
            (!still).then_some(until),
            &CancelToken::default(),
            |f| {
                assert_eq!(f.len(), 960 * 540 * 3);
                frames += 1;
            },
        )
        .map(|()| frames)
    };
    assert_eq!(count(1.0, 2.0, true).unwrap(), 1);
    assert_eq!(count(0.5, 1.5, false).unwrap(), 30);
    // The very last frame can still be shown.
    assert_eq!(count(2.0 - 1.0 / 60.0, 2.0, true).unwrap(), 1);
}

#[test]
fn a_playlist_renamed_as_a_video_is_refused() {
    let tools = mvsd_autocut_core::ffmpeg::Tools::locate(None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let hidden = dir.path().join("secret.mov");
    let made = mvsd_autocut_core::ffmpeg::command(&tools.ffmpeg)
        .args(["-v", "error", "-f", "lavfi", "-i"])
        .arg("testsrc2=size=320x240:rate=30:duration=1")
        .args(["-pix_fmt", "yuv420p"])
        .arg(&hidden)
        .status()
        .unwrap();
    assert!(made.success());
    let fake = dir.path().join("faux.mp4");
    std::fs::write(
        &fake,
        "ffconcat version 1.0\nfile 'secret.mov'\nduration 1\n",
    )
    .unwrap();
    assert!(mvsd_autocut_core::ffmpeg::probe(&tools, &hidden).is_ok());
    assert!(mvsd_autocut_core::ffmpeg::probe(&tools, &fake).is_err());
}
