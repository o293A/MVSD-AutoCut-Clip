//! A montage on generated clips: numbered, filed away, never replacing anything.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;

use mvsd_autocut_core::Error;
use mvsd_autocut_core::cancel::CancelToken;
use mvsd_autocut_core::ffmpeg::{Tools, command, probe};
use mvsd_autocut_core::library::{list_videos, open_clip};
use mvsd_autocut_core::model::ClipInfo;
use mvsd_autocut_core::montage::{Fit, Job, create, last_number, select};
use mvsd_autocut_core::params::{CutParams, Encoder, OutputParams, PerfParams};
use mvsd_autocut_core::plan::ClipKills;

fn make_clip(tools: &Tools, path: &Path) {
    let status = command(&tools.ffmpeg)
        .args(["-v", "error", "-f", "lavfi", "-i"])
        .arg("testsrc2=size=640x400:rate=30:duration=4")
        .args([
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
}

fn clips_in(tools: &Tools, folder: &Path) -> Vec<ClipInfo> {
    list_videos(folder)
        .unwrap()
        .iter()
        .map(|p| open_clip(tools, p).unwrap())
        .collect()
}

#[test]
fn montages_are_numbered_and_their_clips_filed_away() {
    let tools = Tools::locate(None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("clips de l'été");
    fs::create_dir(&folder).unwrap();
    for name in ["a.mp4", "b.mp4", "c.mp4"] {
        make_clip(&tools, &folder.join(name));
    }
    let save = dir.path().join("montages.txt");
    let output = OutputParams {
        encoder: Encoder::X264,
        ..OutputParams::default()
    };
    let perf = PerfParams::default();
    let make = |target: f64| {
        let clips = clips_in(&tools, &folder);
        let kills: Vec<ClipKills> = clips
            .iter()
            .map(|c| ClipKills {
                duration: c.media.duration,
                kills: vec![2.0],
                cuts: None,
            })
            .collect();
        let timeline = select(&kills, &CutParams::default(), target, Fit::Around, 0);
        let job = Job {
            tools: &tools,
            clips: &clips,
            timeline: &timeline,
            output: &output,
            perf: &perf,
            folder: &folder,
            save: &save,
        };
        create(job, &CancelToken::default(), &|_| {})
    };

    // Each clip gives 2.7 s: two are needed to reach 3 s.
    let first = make(3.0).unwrap();
    assert_eq!((first.number, first.moved), (1, 2));
    assert_eq!(first.video, folder.join("sortie").join("1.mp4"));
    let info = probe(&tools, &first.video).unwrap();
    assert_eq!((info.width, info.height), (640, 400), "size of the source");
    assert!(info.duration >= 3.0, "long enough: {}", info.duration);
    assert_eq!(fs::read_dir(folder.join("1")).unwrap().count(), 2);
    let left = list_videos(&folder).unwrap();
    assert_eq!(left.len(), 1);

    // Deleting a montage does not give its number back.
    fs::remove_dir_all(folder.join("1")).unwrap();
    fs::remove_file(&first.video).unwrap();
    // A number already taken by something else: refused, nothing touched.
    fs::create_dir(folder.join("2")).unwrap();
    assert!(matches!(make(60.0), Err(Error::OutputExists(_))));
    assert_eq!(last_number(&save).unwrap(), 1);
    assert!(left[0].exists());
    fs::remove_dir(folder.join("2")).unwrap();
    let sidecar = mvsd_autocut_core::edits::Edits::sidecar(&left[0]);
    fs::write(&sidecar, r#"{"kills":[2.0]}"#).unwrap();

    // A montage that fails gives its number back and leaves no folder.
    let clips = clips_in(&tools, &folder);
    let kills = [ClipKills {
        duration: clips[0].media.duration,
        kills: vec![2.0],
        cuts: None,
    }];
    let timeline = select(&kills, &CutParams::default(), 60.0, Fit::Around, 0);
    let cancel = CancelToken::default();
    cancel.cancel();
    let job = Job {
        tools: &tools,
        clips: &clips,
        timeline: &timeline,
        output: &output,
        perf: &perf,
        folder: &folder,
        save: &save,
    };
    assert!(matches!(
        create(job, &cancel, &|_| {}),
        Err(Error::Cancelled)
    ));
    assert_eq!(last_number(&save).unwrap(), 1);
    assert!(!folder.join("2").exists() && left[0].exists());
    let second = make(60.0).unwrap();
    assert_eq!((second.number, second.moved), (2, 1));
    assert_eq!(second.not_moved.len(), 0);
    assert_eq!(last_number(&save).unwrap(), 2);
    // Its corrections went with it.
    let filed = folder.join("2").join(sidecar.file_name().unwrap());
    assert!(filed.exists() && !sidecar.exists());
    assert!(matches!(make(60.0), Err(Error::NothingToExport)));
}

/// A video asked to last at most a limit never lasts longer, whatever the number
/// of pieces joined.
#[test]
fn a_strict_limit_holds_on_the_exported_file() {
    use mvsd_autocut_core::export::Export;
    let tools = Tools::locate(None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    for i in 0..9 {
        make_clip(&tools, &dir.path().join(format!("c{i}.mp4")));
    }
    let clips = clips_in(&tools, dir.path());
    let kills: Vec<ClipKills> = clips
        .iter()
        .map(|c| ClipKills {
            duration: c.media.duration,
            kills: vec![1.0, 2.2, 3.0],
            cuts: None,
        })
        .collect();
    let (output, perf) = (OutputParams::default(), PerfParams::default());
    let output = OutputParams {
        encoder: Encoder::X264,
        ..output
    };
    for limit in [7.0, 12.0, 20.0] {
        let timeline = select(&kills, &CutParams::default(), limit, Fit::AtMost, 5);
        assert!(!timeline.videos[0].segments.is_empty(), "{limit}");
        let out = dir.path().join(format!("out{limit}"));
        let export = Export::prepare(&tools, &clips, &timeline, &output, &perf, &out).unwrap();
        let path = export
            .run(false, &CancelToken::default(), &|_| {})
            .remove(0)
            .unwrap();
        let length = probe(&tools, &path).unwrap().duration;
        assert!(length <= limit, "{limit}: {length}");
        assert!(length > limit - 5.0, "{limit}: {length} is far too short");
    }
}
