//! The volume of a clip is heard by the player: runs the real ffmpeg.
#![allow(clippy::unwrap_used)]

use mvsd_autocut_core::cancel::CancelToken;
use mvsd_autocut_core::ffmpeg::{Tools, command};
use mvsd_autocut_core::library::open_clip;
use mvsd_autocut_core::preview::{AUDIO_RATE, audio};

/// Loudest sample and number of samples of the sound from 0.2 s to 0.8 s.
fn heard(tools: &Tools, clip: &mvsd_autocut_core::model::ClipInfo, speed: f64) -> (f32, usize) {
    let (mut peak, mut count) = (0.0_f32, 0);
    audio(
        tools,
        clip,
        (0.2, 0.8),
        speed,
        &CancelToken::default(),
        |samples| {
            count += samples.len();
            peak = samples.iter().fold(peak, |m, s| m.max(s.abs()));
        },
    )
    .unwrap();
    (peak, count)
}

#[test]
fn the_player_hears_the_volume_and_the_speed_of_a_clip() {
    let tools = Tools::locate(None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.mp4");
    let made = command(&tools.ffmpeg)
        .args(["-v", "error", "-f", "lavfi", "-i"])
        .arg("testsrc=size=320x240:rate=30:duration=2")
        .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=2"])
        .args(["-c:a", "aac", "-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(&path)
        .status()
        .unwrap();
    assert!(made.success());
    let mut clip = open_clip(&tools, &path).unwrap();
    let (loud, count) = heard(&tools, &clip, 1.0);
    assert!(loud > 0.05, "{loud}");
    // 0.6 s of stereo sound, give or take a chunk.
    let expected = usize::try_from(AUDIO_RATE).unwrap() * 6 / 10 * 2;
    assert!(
        count.abs_diff(expected) < 2 * 2400 * 2,
        "{count} vs {expected}"
    );

    clip.volume = 0.5;
    let (half, _) = heard(&tools, &clip, 1.0);
    assert!((half / loud - 0.5).abs() < 0.05, "{half} / {loud}");
    clip.volume = 0.0;
    assert!(heard(&tools, &clip, 1.0).0 < 1e-6);
    // Louder is kept from clipping.
    clip.volume = 2.0;
    assert!(heard(&tools, &clip, 1.0).0 <= 1.0);
    // Twice as fast: half as long, same pitch and level.
    clip.volume = 1.0;
    let (_, fast) = heard(&tools, &clip, 2.0);
    assert!(fast < count * 3 / 4, "{fast} vs {count}");
}
