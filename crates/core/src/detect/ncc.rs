//! Normalised cross-correlation (`TM_CCOEFF_NORMED`) on 8-bit grey images.
//!
//! Window means and variances come from integral images, and all sums are exact
//! integers. The search runs at half resolution first, then at full resolution
//! around the best candidates, which is about fifteen times less work.

/// Candidates of the half resolution pass that are re-examined at full resolution.
const CANDIDATES: usize = 3;
/// Full resolution search radius around a candidate, in pixels.
const RADIUS: usize = 2;

/// A grey image stored row by row.
#[derive(Debug, Clone, Default)]
pub struct Gray {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl Gray {
    /// Halves both sides by averaging 2x2 blocks, reusing `out`.
    fn halve_into(width: usize, height: usize, data: &[u8], out: &mut Gray) {
        out.width = width / 2;
        out.height = height / 2;
        out.data.clear();
        for rows in data.chunks_exact(width * 2).take(out.height) {
            let (top, bottom) = rows.split_at(width);
            out.data.extend(
                top.as_chunks::<2>()
                    .0
                    .iter()
                    .zip(bottom.as_chunks::<2>().0)
                    .map(|(a, b)| {
                        let sum =
                            u16::from(a[0]) + u16::from(a[1]) + u16::from(b[0]) + u16::from(b[1]);
                        // The average of four bytes fits in a byte.
                        u8::try_from((sum + 2) / 4).unwrap_or(u8::MAX)
                    }),
            );
        }
    }
}

/// A template with its precomputed statistics.
#[derive(Debug, Clone)]
struct Pattern {
    side: usize,
    pixels: Vec<u8>,
    sum: i64,
    /// `n * Σt² − (Σt)²`
    variance: i64,
}

impl Pattern {
    fn new(side: usize, pixels: Vec<u8>) -> Self {
        let sum: i64 = pixels.iter().map(|&p| i64::from(p)).sum();
        let squares: i64 = pixels.iter().map(|&p| i64::from(p) * i64::from(p)).sum();
        let n = to_i64(side * side);
        Self {
            side,
            variance: n * squares - sum * sum,
            sum,
            pixels,
        }
    }
}

/// A square template at full and half resolution.
#[derive(Debug, Clone)]
pub struct Template {
    full: Pattern,
    half: Pattern,
}

impl Template {
    /// `pixels` holds `side * side` grey values; `side` must be at least 2.
    #[must_use]
    pub fn new(side: usize, pixels: Vec<u8>) -> Self {
        debug_assert_eq!(pixels.len(), side * side);
        let mut half = Gray::default();
        Gray::halve_into(side, side, &pixels, &mut half);
        Self {
            half: Pattern::new(half.width, half.data),
            full: Pattern::new(side, pixels),
        }
    }

    #[must_use]
    pub fn side(&self) -> usize {
        self.full.side
    }
}

/// Integral images of an image and of its squares.
#[derive(Debug, Default)]
struct Integral {
    stride: usize,
    sum: Vec<u64>,
    squares: Vec<u64>,
}

impl Integral {
    fn compute(&mut self, width: usize, data: &[u8]) {
        let height = data.len() / width;
        self.stride = width + 1;
        let size = self.stride * (height + 1);
        self.sum.clear();
        self.sum.resize(size, 0);
        self.squares.clear();
        self.squares.resize(size, 0);
        for (y, row) in data.chunks_exact(width).enumerate() {
            let (mut sum, mut squares) = (0_u64, 0_u64);
            for (x, &p) in row.iter().enumerate() {
                sum += u64::from(p);
                squares += u64::from(p) * u64::from(p);
                let here = (y + 1) * self.stride + x + 1;
                self.sum[here] = self.sum[here - self.stride] + sum;
                self.squares[here] = self.squares[here - self.stride] + squares;
            }
        }
    }

    fn window(&self, table: &[u64], x: usize, y: usize, side: usize) -> i64 {
        let top = y * self.stride + x;
        let bottom = top + side * self.stride;
        let value = table[bottom + side] + table[top] - table[bottom] - table[top + side];
        i64::try_from(value).unwrap_or(i64::MAX)
    }
}

fn to_i64(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// Correlation of `pattern` with the window of `image` at `(x, y)`, in `-1..=1`.
/// A flat window or template scores 0.
fn score_at(
    width: usize,
    data: &[u8],
    integral: &Integral,
    pattern: &Pattern,
    x: usize,
    y: usize,
) -> f64 {
    let side = pattern.side;
    let n = to_i64(side * side);
    let sum = integral.window(&integral.sum, x, y, side);
    let variance = n * integral.window(&integral.squares, x, y, side) - sum * sum;
    if variance <= 0 || pattern.variance <= 0 {
        return 0.0;
    }
    let mut product = 0_i64;
    for (row, template_row) in pattern.pixels.chunks_exact(side).enumerate() {
        let start = (y + row) * width + x;
        // A row of at most a few hundred byte products fits in an i32, which
        // lets the compiler vectorise this loop.
        let line: i32 = data[start..start + side]
            .iter()
            .zip(template_row)
            .map(|(&a, &b)| i32::from(a) * i32::from(b))
            .sum();
        product += i64::from(line);
    }
    let numerator = n * product - sum * pattern.sum;
    // Both factors are below 2^53 for templates up to 300 px, so f64 is accurate.
    #[allow(clippy::cast_precision_loss)]
    let score = numerator as f64 / ((variance as f64) * (pattern.variance as f64)).sqrt();
    score
}

/// Reusable buffers, so that matching a frame allocates nothing once warmed up.
#[derive(Debug, Default)]
pub struct Matcher {
    full: Integral,
    half_image: Gray,
    half: Integral,
}

impl Matcher {
    /// Best score of any template anywhere in the `width`-wide image `data`.
    pub fn best_score(&mut self, width: usize, data: &[u8], templates: &[Template]) -> f64 {
        let height = data.len() / width;
        self.full.compute(width, data);
        Gray::halve_into(width, height, data, &mut self.half_image);
        let small = &self.half_image;
        self.half.compute(small.width, &small.data);

        let mut best = 0.0_f64;
        for template in templates {
            let side = template.full.side;
            if side > width || side > height {
                continue;
            }
            let mut top = [(f64::MIN, 0, 0); CANDIDATES];
            for y in 0..=small.height - template.half.side {
                for x in 0..=small.width - template.half.side {
                    let score =
                        score_at(small.width, &small.data, &self.half, &template.half, x, y);
                    if score > top[CANDIDATES - 1].0 {
                        let at = top.iter().position(|t| score > t.0).unwrap_or(0);
                        top[at..].rotate_right(1);
                        top[at] = (score, x, y);
                    }
                }
            }
            for &(coarse, x, y) in &top {
                if coarse <= f64::MIN {
                    continue;
                }
                let (cx, cy) = (2 * x, 2 * y);
                for y in cy.saturating_sub(RADIUS)..=(cy + RADIUS).min(height - side) {
                    for x in cx.saturating_sub(RADIUS)..=(cx + RADIUS).min(width - side) {
                        best = best.max(score_at(width, data, &self.full, &template.full, x, y));
                    }
                }
            }
        }
        best
    }

    /// Reference implementation scanning every position at full resolution.
    pub fn exhaustive_score(&mut self, width: usize, data: &[u8], templates: &[Template]) -> f64 {
        let height = data.len() / width;
        self.full.compute(width, data);
        let mut best = 0.0_f64;
        for template in templates {
            let side = template.full.side;
            if side > width || side > height {
                continue;
            }
            for y in 0..=height - side {
                for x in 0..=width - side {
                    best = best.max(score_at(width, data, &self.full, &template.full, x, y));
                }
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic noise.
    fn noise(len: usize, seed: u32) -> Vec<u8> {
        let mut state = seed;
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state.to_le_bytes()[0]
            })
            .collect()
    }

    /// A smooth ring with a dot, which survives halving like the real icon.
    fn icon(side: usize) -> Vec<u8> {
        let c = side / 2;
        (0..side * side)
            .map(|i| {
                let d = (i % side).abs_diff(c).pow(2) + (i / side).abs_diff(c).pow(2);
                if d < (side / 6).pow(2) || (d > (side / 3).pow(2) && d < (side / 2).pow(2)) {
                    230
                } else {
                    30
                }
            })
            .collect()
    }

    fn paste(image: &mut [u8], width: usize, patch: &[u8], side: usize, x: usize, y: usize) {
        for (row, line) in patch.chunks_exact(side).enumerate() {
            let start = (y + row) * width + x;
            image[start..start + side].copy_from_slice(line);
        }
    }

    #[test]
    fn finds_an_exact_copy_at_any_parity() {
        let side = 31;
        let template = [Template::new(side, icon(side))];
        let mut matcher = Matcher::default();
        for (x, y) in [(0, 0), (41, 17), (40, 18), (120 - side, 90 - side)] {
            let mut image = noise(120 * 90, 7);
            paste(&mut image, 120, &icon(side), side, x, y);
            let score = matcher.best_score(120, &image, &template);
            assert!(score > 0.9999, "({x},{y}): {score}");
        }
    }

    #[test]
    fn matches_the_definition_and_ignores_brightness() {
        let side = 5;
        let pixels = noise(side * side, 3);
        let image: Vec<u8> = pixels.iter().map(|&p| p / 2 + 40).collect();
        let template = [Template::new(side, pixels)];
        let mut matcher = Matcher::default();
        let score = matcher.exhaustive_score(side, &image, &template);
        assert!(score > 0.999 && score <= 1.000_001, "{score}");
    }

    #[test]
    fn noise_and_flat_images_score_low() {
        let template = [Template::new(31, icon(31))];
        let mut matcher = Matcher::default();
        assert!(matcher.best_score(120, &noise(120 * 90, 11), &template) < 0.3);
        assert!(
            matcher
                .best_score(120, &vec![90; 120 * 90], &template)
                .abs()
                < 1e-12
        );
    }
}
