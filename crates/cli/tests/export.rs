//! End to end on the reference montage, when present.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use assert_cmd::Command;
use mvsd_autocut_core::ffmpeg::{Tools, probe};
use serde_json::Value;

#[test]
fn exports_the_reference_into_a_readable_video_of_the_planned_length() {
    let reference = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference");
    if !reference.join("edit_example.mp4").exists() {
        eprintln!("skipped: the reference video is absent");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let sheet = dir.path().join("kills.jpg");
    let cache = dir.path().join("cache");
    let cli = |command: &str, target: &Path| {
        let output = Command::cargo_bin("mvsd-autocut-cli")
            .unwrap()
            .arg(command)
            .arg(&reference)
            .arg("-o")
            .arg(target)
            .arg("--json")
            .arg("--cache-dir")
            .arg(&cache)
            .assert()
            .code(0);
        serde_json::from_slice::<Value>(&output.get_output().stdout).unwrap()
    };

    let report = cli("export", &out);
    let tools = Tools::locate(None).unwrap();
    let videos = report["videos"].as_array().unwrap();
    assert_ne!(videos.len(), 0);
    for video in videos {
        let path = Path::new(video["path"].as_str().unwrap());
        let info = probe(&tools, path).unwrap();
        let planned = video["duration"].as_f64().unwrap();
        let segments = video["segments"].as_array().unwrap().len();
        #[allow(clippy::cast_precision_loss)]
        let tolerance = 0.1 * segments as f64;
        assert!(
            (info.duration - planned).abs() <= tolerance,
            "{} vs {planned}",
            info.duration
        );
        assert!(info.has_audio);
        let check = std::process::Command::new(&tools.ffmpeg)
            .args(["-v", "error", "-xerror", "-i"])
            .arg(path)
            .args(["-f", "null", "-"])
            .output()
            .unwrap();
        assert!(
            check.status.success() && check.stderr.is_empty(),
            "{check:?}"
        );
    }

    let report = cli("preview", &sheet);
    assert!(report["kills"].as_u64().unwrap() >= 21);
    assert!(std::fs::metadata(&sheet).unwrap().len() > 10_000);
}
