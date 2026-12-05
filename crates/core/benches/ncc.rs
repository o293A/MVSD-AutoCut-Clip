//! Template matching of one 1080p search area against the three default scales.
#![allow(clippy::unwrap_used, missing_docs)]

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use mvsd_autocut_core::detect::ncc::Matcher;
use mvsd_autocut_core::detect::template;

fn bench(c: &mut Criterion) {
    let templates = template::builtin(&[0.85, 1.0, 1.15]).unwrap();
    let mut state = 1_u32;
    let frame: Vec<u8> = (0..240 * 180)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            state.to_le_bytes()[3]
        })
        .collect();
    let mut matcher = Matcher::default();
    let mut group = c.benchmark_group("ncc_240x180");
    group.bench_function("coarse_to_fine", |b| {
        b.iter(|| matcher.best_score(240, black_box(&frame), &templates));
    });
    group.sample_size(10);
    group.bench_function("exhaustive", |b| {
        b.iter(|| matcher.exhaustive_score(240, black_box(&frame), &templates));
    });
    group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
