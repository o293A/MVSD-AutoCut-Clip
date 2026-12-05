//! Replanning a large session: 500 clips of 20 kills.
#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use mvsd_autocut_core::params::{CutParams, OutputMode, OutputParams};
use mvsd_autocut_core::plan::{ClipKills, plan};

fn bench(c: &mut Criterion) {
    let clips: Vec<ClipKills> = (0..500)
        .map(|i| ClipKills {
            cuts: None,
            duration: 200.0,
            kills: (0..20_u32).map(|k| f64::from(k * 9 + i % 7)).collect(),
        })
        .collect();
    let cut = CutParams::default();
    let mut group = c.benchmark_group("plan_10000_kills");
    for mode in [OutputMode::Split, OutputMode::Best, OutputMode::All] {
        let output = OutputParams {
            mode,
            ..OutputParams::default()
        };
        group.bench_function(format!("{mode:?}"), |b| {
            b.iter(|| plan(black_box(&clips), &cut, &output));
        });
    }
    group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
