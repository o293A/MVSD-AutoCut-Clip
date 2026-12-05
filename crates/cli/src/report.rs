//! What the commands print.

use std::path::{Path, PathBuf};

use anyhow::Result;
use mvsd_autocut_core::contact::Shot;
use mvsd_autocut_core::export::Export;
use mvsd_autocut_core::model::{Timeline, VideoPlan};
use mvsd_autocut_core::preset::Preset;
use serde_json::{Value, json};

use crate::commands::Session;

fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .display()
        .to_string()
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

fn print_json(value: &Value) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

fn errors(session: &Session) -> Vec<Value> {
    session
        .failures
        .iter()
        .map(|(path, error)| json!({ "file": text(path), "error": error }))
        .collect()
}

fn print_errors(session: &Session) {
    for (path, error) in &session.failures {
        println!("{}: ERROR {error}", name(path));
    }
}

pub fn analysis(session: &Session, preset: &Preset, elapsed: f64, as_json: bool) -> Result<()> {
    let (mut total, mut duration) = (0, 0.0);
    let mut clips = Vec::new();
    for (clip, analysis) in session.clips.iter().zip(&session.analyses) {
        let kills = analysis.kills(&preset.detect);
        total += kills.len();
        duration += clip.media.duration;
        if as_json {
            let kills: Vec<_> = kills
                .iter()
                .map(|k| json!({ "time": k.time, "score": k.score }))
                .collect();
            clips.push(json!({
                "file": text(&clip.path),
                "duration": clip.media.duration,
                "kills": kills,
            }));
        } else {
            let times: Vec<_> = kills.iter().map(|k| format!("{:.2}", k.time)).collect();
            println!(
                "{}: {} kill(s) {}",
                name(&clip.path),
                times.len(),
                times.join(" ")
            );
        }
    }
    if as_json {
        clips.extend(errors(session));
        return print_json(&json!({ "clips": clips, "elapsed_seconds": elapsed }));
    }
    print_errors(session);
    println!(
        "{total} kill(s) in {duration:.1} s of video, analysed in {elapsed:.1} s ({:.1}x real time)",
        duration / elapsed.max(0.001)
    );
    Ok(())
}

fn video_json(session: &Session, video: &VideoPlan) -> Value {
    let segments: Vec<_> = video
        .segments
        .iter()
        .map(|s| {
            json!({
                "file": text(&session.clips[s.clip].path),
                "start": s.start,
                "end": s.end,
                "kills": s.kills,
            })
        })
        .collect();
    json!({
        "duration": video.duration(),
        "kills": video.kill_count(),
        "segments": segments,
    })
}

pub fn plan(session: &Session, preset: &Preset, as_json: bool) -> Result<()> {
    let timeline = session.timeline(preset);
    let file = |i: usize| name(&session.clips[i].path);
    let rushes: f64 = session.clips.iter().map(|c| c.media.duration).sum();
    if as_json {
        let videos: Vec<_> = timeline
            .videos
            .iter()
            .map(|v| video_json(session, v))
            .collect();
        let without: Vec<_> = timeline
            .clips_without_kills
            .iter()
            .map(|&i| file(i))
            .collect();
        return print_json(&json!({
            "rushes_duration": rushes,
            "videos": videos,
            "clips_without_kills": without,
            "errors": errors(session),
        }));
    }
    for (n, video) in timeline.videos.iter().enumerate() {
        println!(
            "video {}: {:.1} s, {} kill(s), {} segment(s)",
            n + 1,
            video.duration(),
            video.kill_count(),
            video.segments.len()
        );
        for s in &video.segments {
            println!(
                "  {:>6.2} to {:>6.2}  {} kill(s)  {}",
                s.start,
                s.end,
                s.kills.len(),
                file(s.clip)
            );
        }
    }
    for &i in &timeline.clips_without_kills {
        println!("no kill: {}", file(i));
    }
    print_errors(session);
    let total: f64 = timeline.videos.iter().map(VideoPlan::duration).sum();
    println!(
        "{rushes:.1} s of rushes, {total:.1} s kept in {} video(s)",
        timeline.videos.len()
    );
    Ok(())
}

pub fn export(
    session: &Session,
    timeline: &Timeline,
    export: &Export<'_>,
    results: &[mvsd_autocut_core::Result<PathBuf>],
    elapsed: f64,
    as_json: bool,
) -> Result<()> {
    let encoder = format!("{:?}", export.encoder()).to_lowercase();
    let frame = export.frame();
    if as_json {
        let videos: Vec<_> = timeline
            .videos
            .iter()
            .zip(export.paths())
            .zip(results)
            .map(|((video, path), result)| {
                let mut value = video_json(session, video);
                value["path"] = json!(text(path));
                if let Err(error) = result {
                    value["error"] = json!(error.to_string());
                }
                value
            })
            .collect();
        return print_json(&json!({
            "encoder": encoder,
            "width": frame.width,
            "height": frame.height,
            "fps": frame.fps,
            "videos": videos,
            "errors": errors(session),
            "elapsed_seconds": elapsed,
        }));
    }
    for ((video, path), result) in timeline.videos.iter().zip(export.paths()).zip(results) {
        match result {
            Ok(_) => println!(
                "{} : {:.1} s, {} kill(s)",
                path.display(),
                video.duration(),
                video.kill_count()
            ),
            Err(error) => println!("{} : ERROR {error}", path.display()),
        }
    }
    print_errors(session);
    println!(
        "{}x{} at {:.0} fps with {encoder}, exported in {elapsed:.1} s",
        frame.width, frame.height, frame.fps
    );
    Ok(())
}

pub fn sheet(session: &Session, shots: &[Shot<'_>], output: &Path, as_json: bool) -> Result<()> {
    let clips: Vec<String> = session.clips.iter().map(|c| name(&c.path)).collect();
    if as_json {
        return print_json(&json!({
            "sheet": text(output),
            "kills": shots.len(),
            "clips": clips,
            "errors": errors(session),
        }));
    }
    for (i, clip) in clips.iter().enumerate() {
        println!("#{} {clip}", i + 1);
    }
    print_errors(session);
    println!("{} kill(s) written to {}", shots.len(), output.display());
    Ok(())
}
