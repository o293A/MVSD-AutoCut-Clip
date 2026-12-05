//! Placement of the search area, whatever the resolution and aspect ratio.

use crate::params::Roi;

/// Reference height: the area is rescaled as if the video were 1080p.
const REFERENCE_HEIGHT: f64 = 1080.0;

/// Source crop and the size it is rescaled to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Crop {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub out_width: u32,
    pub out_height: u32,
}

/// Rounds a non-negative pixel count; `as` saturates and maps NaN to 0.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn pixels(value: f64) -> u32 {
    value.round().max(0.0) as u32
}

impl Crop {
    /// The area of a `width` x `height` video, clamped to the frame.
    #[must_use]
    pub fn new(roi: Roi, width: u32, height: u32) -> Self {
        let h = f64::from(height);
        let scale = REFERENCE_HEIGHT / h;
        let crop_width = pixels(2.0 * roi.half_width * h).clamp(1, width);
        let y = pixels(roi.top * h).min(height - 1);
        let crop_height = pixels((roi.bottom - roi.top) * h).clamp(1, height - y);
        Self {
            x: (width - crop_width) / 2,
            y,
            width: crop_width,
            height: crop_height,
            out_width: pixels(f64::from(crop_width) * scale).max(1),
            out_height: pixels(f64::from(crop_height) * scale).max(1),
        }
    }

    /// ffmpeg filters producing the rescaled grey area.
    #[must_use]
    pub fn filters(&self) -> String {
        format!(
            "crop={}:{}:{}:{}:exact=1,scale={}:{},format=gray",
            self.width, self.height, self.x, self.y, self.out_width, self.out_height
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_height_and_stays_centred() {
        let hd = Crop::new(Roi::default(), 1920, 1080);
        assert_eq!((hd.x, hd.y, hd.width, hd.height), (840, 40, 240, 180));
        assert_eq!((hd.out_width, hd.out_height), (240, 180));
        for (w, h) in [(1280, 720), (2560, 1440), (3440, 1440)] {
            let crop = Crop::new(Roi::default(), w, h);
            assert!(crop.x.abs_diff(w - crop.x - crop.width) <= 1);
            assert!(crop.out_width.abs_diff(240) <= 1 && crop.out_height.abs_diff(180) <= 1);
        }
    }

    #[test]
    fn narrow_videos_are_clamped() {
        let crop = Crop::new(Roi::default(), 100, 1080);
        assert_eq!((crop.x, crop.width), (0, 100));
    }
}
