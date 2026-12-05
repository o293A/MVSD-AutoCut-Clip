//! Output file names.

use std::path::{Path, PathBuf};

use crate::model::Timeline;

/// The path of each video of `timeline` inside `dir`. `date` is `YYYY-MM-DD`.
/// The template must have been validated. Names that would collide get a number.
#[must_use]
pub fn output_paths(timeline: &Timeline, template: &str, date: &str, dir: &Path) -> Vec<PathBuf> {
    let mut stems: Vec<String> = Vec::new();
    for (n, video) in timeline.videos.iter().enumerate() {
        let base = template
            .replace("{date}", date)
            .replace("{index}", &format!("{:02}", n + 1))
            .replace("{kills}", &video.kill_count().to_string())
            .replace("{duration}", &format!("{:.0}", video.duration()));
        let mut stem = base.clone();
        let mut copy = 1;
        // Windows file names ignore case.
        while stems
            .iter()
            .any(|s| s.to_lowercase() == stem.to_lowercase())
        {
            copy += 1;
            stem = format!("{base}_{copy}");
        }
        stems.push(stem);
    }
    stems
        .into_iter()
        .map(|stem| dir.join(format!("{stem}.mp4")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Segment, VideoPlan};

    #[test]
    fn placeholders_are_filled_and_collisions_numbered() {
        let video = VideoPlan {
            segments: vec![Segment {
                clip: 0,
                start: 0.0,
                end: 12.4,
                kills: vec![1.0, 2.0],
            }],
        };
        let timeline = Timeline {
            videos: vec![video.clone(), video],
            ..Timeline::default()
        };
        let names = |template| {
            output_paths(&timeline, template, "2026-12-05", Path::new("o"))
                .iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names("{date}_{index}_{kills}k_{duration}s"),
            ["2026-12-05_01_2k_12s.mp4", "2026-12-05_02_2k_12s.mp4"]
        );
        assert_eq!(names("clip"), ["clip.mp4", "clip_2.mp4"]);
    }
}
