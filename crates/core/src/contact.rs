//! The contact sheet: one thumbnail per detected kill, labelled with the clip
//! number and the instant, to check detections at a glance.

use std::io::{BufWriter, Write};
use std::path::Path;

use image::codecs::jpeg::JpegEncoder;
use image::{Rgb, RgbImage};

use crate::cancel::CancelToken;
use crate::error::{Error, Result};
use crate::ffmpeg::{self, Tools, stream_frames};
use crate::model::ClipInfo;
use crate::parallel;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
const LABEL: u32 = 22;
const COLUMNS: usize = 5;
/// The icon is fully shown this long after a kill starts.
const AFTER_KILL: f64 = 0.35;
/// JPEG sides are limited to 65535 pixels.
const MAX_THUMBNAILS: usize = 1500;
const JOBS: usize = 4;

/// One kill to show.
#[derive(Debug, Clone, Copy)]
pub struct Shot<'a> {
    /// Number printed on the label.
    pub number: usize,
    pub clip: &'a ClipInfo,
    pub time: f64,
}

/// Writes the sheet as a JPEG, atomically, replacing any previous one.
///
/// # Errors
/// Returns an error if there is nothing or too much to show, a frame cannot be
/// read, the file cannot be written or the work is cancelled.
pub fn write(tools: &Tools, shots: &[Shot<'_>], target: &Path, cancel: &CancelToken) -> Result<()> {
    let fail = |detail: String| Error::Image {
        path: target.to_path_buf(),
        detail,
    };
    if shots.is_empty() {
        return Err(fail("no kill to show".into()));
    }
    if shots.len() > MAX_THUMBNAILS {
        return Err(fail(format!("more than {MAX_THUMBNAILS} kills")));
    }
    if shots.iter().any(|s| same_path(&s.clip.path, target)) {
        return Err(Error::OutputIsSource(target.to_path_buf()));
    }
    let thumbnails = parallel::map(shots.len(), JOBS, |i| thumbnail(tools, &shots[i], cancel))
        .into_iter()
        .collect::<Result<Vec<_>>>()?;

    let rows = shots.len().div_ceil(COLUMNS);
    let columns = shots.len().min(COLUMNS);
    // Bounded by MAX_THUMBNAILS.
    let size = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let mut sheet = RgbImage::new(size(columns) * WIDTH, size(rows) * (HEIGHT + LABEL));
    for (i, (shot, pixels)) in shots.iter().zip(thumbnails).enumerate() {
        let x = size(i % COLUMNS) * WIDTH;
        let y = size(i / COLUMNS) * (HEIGHT + LABEL);
        let picture = RgbImage::from_raw(WIDTH, HEIGHT, pixels)
            .ok_or_else(|| fail("incomplete frame".into()))?;
        image::imageops::replace(&mut sheet, &picture, x.into(), y.into());
        let label = format!("#{} {:.2}s", shot.number, shot.time);
        draw_text(&mut sheet, x + 6, y + HEIGHT + 4, &label);
    }

    let dir = match target.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    std::fs::create_dir_all(dir).map_err(Error::io(dir))?;
    let mut part = tempfile::Builder::new()
        .suffix(".part")
        .tempfile_in(dir)
        .map_err(Error::io(dir))?;
    let mut writer = BufWriter::new(&mut part);
    sheet
        .write_with_encoder(JpegEncoder::new_with_quality(&mut writer, 88))
        .map_err(|e| fail(e.to_string()))?;
    writer.flush().map_err(Error::io(target))?;
    drop(writer);
    part.persist(target)
        .map_err(|e| Error::io(target)(e.error))?;
    Ok(())
}

fn same_path(a: &Path, b: &Path) -> bool {
    matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

fn thumbnail(tools: &Tools, shot: &Shot<'_>, cancel: &CancelToken) -> Result<Vec<u8>> {
    let path = std::path::absolute(&shot.clip.path).map_err(Error::io(&shot.clip.path))?;
    // Stay inside the clip for a kill at its very end.
    let last = (shot.clip.media.duration - 0.1).max(0.0);
    let time = (shot.time + AFTER_KILL).min(last);
    let mut command = ffmpeg::command(&tools.ffmpeg);
    command.args(["-v", "error", "-nostdin", "-ss", &time.to_string()]);
    command.args(ffmpeg::INPUT_GUARD).arg("-i").arg(path);
    command.args(["-map", "0:V:0", "-frames:v", "1", "-vf"]);
    command.arg(format!(
        "scale={WIDTH}:{HEIGHT}:force_original_aspect_ratio=decrease,\
         pad={WIDTH}:{HEIGHT}:(ow-iw)/2:(oh-ih)/2,format=rgb24"
    ));
    command.args(["-f", "rawvideo", "pipe:1"]);
    let mut pixels = Vec::new();
    stream_frames(
        command,
        &shot.clip.path,
        (WIDTH * HEIGHT * 3) as usize,
        cancel,
        |frame| pixels = frame.to_vec(),
    )?;
    Ok(pixels)
}

/// 3x5 glyphs, one row per entry, the high bit on the left.
fn glyph(c: char) -> [u8; 5] {
    match c {
        '0' => [7, 5, 5, 5, 7],
        '1' => [2, 6, 2, 2, 7],
        '2' => [7, 1, 7, 4, 7],
        '3' => [7, 1, 7, 1, 7],
        '4' => [5, 5, 7, 1, 1],
        '5' => [7, 4, 7, 1, 7],
        '6' => [7, 4, 7, 5, 7],
        '7' => [7, 1, 1, 1, 1],
        '8' => [7, 5, 7, 5, 7],
        '9' => [7, 5, 7, 1, 7],
        '.' => [0, 0, 0, 0, 2],
        '#' => [5, 7, 5, 7, 5],
        's' => [0, 3, 2, 1, 3],
        _ => [0; 5],
    }
}

fn draw_text(image: &mut RgbImage, x: u32, y: u32, text: &str) {
    const SCALE: u32 = 3;
    let mut left = x;
    for c in text.chars() {
        for (row, bits) in (0..).zip(glyph(c)) {
            for column in 0..3 {
                if bits & (4 >> column) == 0 {
                    continue;
                }
                for dy in 0..SCALE {
                    for dx in 0..SCALE {
                        let (px, py) = (left + column * SCALE + dx, y + row * SCALE + dy);
                        if px < image.width() && py < image.height() {
                            image.put_pixel(px, py, Rgb([230, 232, 238]));
                        }
                    }
                }
            }
        }
        left += 4 * SCALE;
    }
}
