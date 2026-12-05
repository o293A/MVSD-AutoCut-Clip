//! The kill icon, resized to every requested scale.

use image::imageops::{self, FilterType};

use super::ncc::Template;
use crate::error::{Error, Result};

/// The built-in icon, cut out of a 1080p frame.
pub const BUILTIN_PNG: &[u8] = include_bytes!("../../../../assets/skull_template.png");

/// Resizes the built-in icon to each scale.
///
/// # Errors
/// Returns [`Error::Template`] if the embedded image cannot be decoded.
pub fn builtin(scales: &[f64]) -> Result<Vec<Template>> {
    let icon = image::load_from_memory(BUILTIN_PNG)
        .map_err(|e| Error::Template(e.to_string()))?
        .to_luma8();
    Ok(scales
        .iter()
        .map(|&scale| {
            // Scales are validated to 0.5..=2.0, so the side stays small and positive.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let side = (f64::from(icon.width()) * scale).round() as u32;
            let resized = imageops::resize(&icon, side, side, FilterType::Triangle);
            Template::new(resized.width() as usize, resized.into_raw())
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_icon_comes_in_each_scale() {
        let sides: Vec<_> = builtin(&[0.85, 1.0, 1.15])
            .unwrap()
            .iter()
            .map(Template::side)
            .collect();
        assert_eq!(sides, [65, 77, 89]);
    }
}
