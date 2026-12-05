//! Exit codes and output of the command line.
#![allow(clippy::unwrap_used)]

use assert_cmd::Command;

fn cli() -> Command {
    Command::cargo_bin("mvsd-autocut-cli").unwrap()
}

#[test]
fn usage_errors_exit_with_1() {
    cli().assert().code(1);
    cli().args(["analyze"]).assert().code(1);
    let empty = tempfile::tempdir().unwrap();
    cli().arg("analyze").arg(empty.path()).assert().code(1);
    cli().arg("--help").assert().code(0);
}

#[test]
fn a_corrupt_clip_is_reported_without_stopping_the_others() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("broken.mp4"), "nonsense").unwrap();
    let good = dir.path().join("good l'été.mp4");
    let made = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i"])
        .arg("testsrc=size=640x360:rate=30:duration=1")
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(&good)
        .status()
        .unwrap();
    assert!(made.success());

    let output = cli()
        .arg("analyze")
        .arg(dir.path())
        .args(["--json", "--no-cache"])
        .assert()
        .code(3);
    let report: serde_json::Value = serde_json::from_slice(&output.get_output().stdout).unwrap();
    // Analysed clips come first, in playback order; failures follow.
    assert_eq!(report["clips"][0]["kills"].as_array().unwrap().len(), 0);
    assert!(report["clips"][1]["error"].is_string());
}

#[test]
fn plan_rejects_bad_values_before_analysing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.mp4"), "x").unwrap();
    for bad in [["--pre", "-1"], ["--gap", "nan"], ["--preset", "absent"]] {
        cli()
            .arg("plan")
            .arg(dir.path())
            .args(bad)
            .arg("--no-cache")
            .assert()
            .code(1);
    }
}

#[test]
fn plan_lists_clips_without_kills() {
    let dir = tempfile::tempdir().unwrap();
    let made = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i"])
        .arg("testsrc=size=640x360:rate=30:duration=1")
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(dir.path().join("empty.mp4"))
        .status()
        .unwrap();
    assert!(made.success());
    let output = cli()
        .arg("plan")
        .arg(dir.path())
        .args([
            "--json",
            "--no-cache",
            "--preset",
            "Nerveux",
            "--mode",
            "best",
        ])
        .assert()
        .code(0);
    let report: serde_json::Value = serde_json::from_slice(&output.get_output().stdout).unwrap();
    assert_eq!(report["videos"].as_array().unwrap().len(), 0);
    assert_eq!(report["clips_without_kills"][0], "empty.mp4");
}
