//! Detection with the real ffmpeg. The reference montage and the folder named by
//! `MVSD_CLIPS_DIR` are used when present.
#![allow(clippy::unwrap_used, clippy::cast_precision_loss)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use mvsd_autocut_core::Error;
use mvsd_autocut_core::cache::Cache;
use mvsd_autocut_core::cancel::CancelToken;
use mvsd_autocut_core::detect::{Detector, hysteresis};
use mvsd_autocut_core::ffmpeg::{Tools, command};
use mvsd_autocut_core::library::{analyze_all, list_videos, open_clip};
use mvsd_autocut_core::params::DetectParams;

/// Kill instants of the reference montage, from the specification.
const TRUTH: [f64; 23] = [
    1.0, 4.7, 13.6, 15.2, 18.0, 20.4, 24.5, 26.6, 28.3, 31.6, 34.8, 37.9, 40.2, 42.9, 47.0, 48.8,
    50.3, 51.9, 53.6, 58.1, 60.4, 62.3, 64.3,
];
const TOLERANCE: f64 = 0.25;

fn detector() -> Detector {
    Detector::new(Tools::locate(None).unwrap(), DetectParams::default(), true).unwrap()
}

fn reference() -> Option<PathBuf> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/edit_example.mp4");
    if path.exists() {
        Some(path)
    } else {
        eprintln!("skipped: {} is absent", path.display());
        None
    }
}

#[test]
fn finds_the_kills_of_the_reference_montage_and_caches_them() {
    let Some(path) = reference() else { return };
    let detector = detector();
    let clip = open_clip(&Tools::locate(None).unwrap(), &path).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::new(dir.path());
    let cancel = CancelToken::default();

    let started = Instant::now();
    let analysis = detector
        .analyze(&clip, Some(&cache), &cancel, &|_| {})
        .unwrap();
    let first = started.elapsed();
    // The specification lists the instants where the score rises, as sampled.
    let mut rises: Vec<f64> = hysteresis::rises(&analysis.curve, detector.params())
        .into_iter()
        .map(|i| i as f64 / f64::from(analysis.curve.scan_fps))
        .collect();
    rises.dedup_by(|later, kept| *later - *kept < detector.params().min_kill_gap);
    // Refinement then dates each kill where its rise begins, slightly earlier.
    let kills = analysis.kills(detector.params());
    assert_eq!(kills.len(), rises.len(), "{kills:?}");
    for (kill, rise) in kills.iter().zip(&rises) {
        assert!(
            (-0.31..=0.05).contains(&(kill.time - rise)),
            "rise {rise} refined to {}",
            kill.time
        );
    }

    // Each truth instant may be claimed by one detection only.
    let mut free = TRUTH.to_vec();
    let mut false_positives = Vec::new();
    for &time in &rises {
        match free.iter().position(|t| (t - time).abs() <= TOLERANCE) {
            Some(i) => {
                free.remove(i);
            }
            None => false_positives.push(time),
        }
    }
    println!("detected {rises:.2?}");
    println!("missed {free:?}, false positives {false_positives:.2?}, took {first:?}");
    assert!(TRUTH.len() - free.len() >= 21, "missed {free:?}");
    assert!(false_positives.len() <= 2, "extra {false_positives:?}");

    let started = Instant::now();
    let cached = detector
        .analyze(&clip, Some(&cache), &cancel, &|_| {})
        .unwrap();
    println!("from cache in {:?}", started.elapsed());
    assert_eq!(cached, analysis);
    assert!(started.elapsed() < Duration::from_millis(200));
}

#[test]
fn dates_a_synthetic_kill_to_the_frame_at_720p() {
    let tools = Tools::locate(None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("synthetic.mp4");
    let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/skull_template.png");
    // The icon is 51 px wide at 720p, centred on (640, 0.1176 * 720).
    let status = command(&tools.ffmpeg)
        .args(["-v", "error", "-f", "lavfi", "-i"])
        .arg("color=c=0x607080:size=1280x720:rate=60:duration=4")
        .arg("-i")
        .arg(icon)
        .args(["-filter_complex"])
        .arg("[1]scale=51:51[i];[0][i]overlay=615:59:enable='between(n,81,160)'")
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success());
    let detector = detector();
    let clip = open_clip(&tools, &path).unwrap();
    let analysis = detector
        .analyze(&clip, None, &CancelToken::default(), &|_| {})
        .unwrap();
    let kills = analysis.kills(detector.params());
    assert_eq!(kills.len(), 1, "{kills:?}");
    // Frame 81 at 60 fps.
    assert!((kills[0].time - 1.35).abs() <= 1.0 / 60.0, "{kills:?}");
}

#[test]
fn cancellation_answers_quickly() {
    let Some(path) = reference() else { return };
    let detector = detector();
    let clip = open_clip(&Tools::locate(None).unwrap(), &path).unwrap();
    let cancel = CancelToken::default();
    std::thread::scope(|scope| {
        let work = scope.spawn(|| detector.analyze(&clip, None, &cancel, &|_| {}));
        std::thread::sleep(Duration::from_millis(700));
        let asked = Instant::now();
        cancel.cancel();
        let result = work.join().unwrap();
        println!("cancelled in {:?}", asked.elapsed());
        assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
        assert!(asked.elapsed() < Duration::from_millis(200));
    });
}

/// Read only: nothing is ever written into the folder.
#[test]
fn analyses_a_folder_of_real_clips() {
    let Some(folder) = std::env::var_os("MVSD_CLIPS_DIR") else {
        eprintln!("skipped: MVSD_CLIPS_DIR is not set");
        return;
    };
    let tools = Tools::locate(None).unwrap();
    let detector = detector();
    let paths = list_videos(Path::new(&folder)).unwrap();
    assert_ne!(paths.len(), 0);
    let started = Instant::now();
    let results = analyze_all(
        &detector,
        &tools,
        &paths,
        None,
        0,
        &CancelToken::default(),
        &|_| {},
    );
    let elapsed = started.elapsed().as_secs_f64();
    let mut duration = 0.0;
    for (path, result) in paths.iter().zip(&results) {
        let (clip, analysis) = result.as_ref().unwrap();
        duration += clip.media.duration;
        let kills = analysis.kills(detector.params());
        println!(
            "{}: {} {:.2?}",
            path.file_name().unwrap().display(),
            kills.len(),
            kills.iter().map(|k| k.time).collect::<Vec<_>>()
        );
    }
    println!(
        "{duration:.1} s of video in {elapsed:.1} s: {:.1}x real time",
        duration / elapsed
    );
}
