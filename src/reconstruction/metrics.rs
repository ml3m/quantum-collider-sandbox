use super::{Key, Track, reader};
use anyhow::{Result, ensure};
use serde::Serialize;
use std::{collections::BTreeMap, io::Read};

#[derive(Serialize)]
pub(super) struct Efficiency {
    pub successes: usize,
    pub total: usize,
    pub fraction: Option<f64>,
    pub wilson_95: Option<[f64; 2]>,
}

impl Efficiency {
    pub fn new(successes: usize, total: usize) -> Self {
        let n = total as f64;
        let fraction = (total > 0).then(|| successes as f64 / n);
        let wilson_95 = fraction.map(|p| {
            let z = 1.959_963_984_540_054;
            let a = z * z / n;
            let center = (p + a / 2.) / (1. + a);
            let half = z * ((p * (1. - p) + a / 4.) / n).sqrt() / (1. + a);
            [(center - half).max(0.), (center + half).min(1.)]
        });
        Self {
            successes,
            total,
            fraction,
            wilson_95,
        }
    }
}

#[derive(Serialize)]
pub(super) struct Validation {
    pub efficiency: Efficiency,
    pub unmatched_fits: usize,
    pub bins: Vec<Bin>,
}

#[derive(Serialize)]
pub(super) struct Bin {
    pub pt_min_gev: f64,
    pub pt_max_gev: Option<f64>,
    pub efficiency: Efficiency,
    pub relative_pt_bias: Option<f64>,
    pub relative_pt_resolution: Option<f64>,
}

#[derive(Default, Clone, Copy)]
struct Stats {
    total: usize,
    matched: usize,
    mean: f64,
    m2: f64,
}

const LOWER: [f64; 8] = [0., 0.5, 1., 2., 5., 10., 20., 50.];

pub(super) fn read_truth(input: impl Read) -> Result<BTreeMap<Key, f64>> {
    let mut rows = reader(input, &["event", "track", "pt_gev"])?;
    let mut truth = BTreeMap::<Key, f64>::new();
    for row in rows.deserialize() {
        let (event, track, pt): (u64, u64, f64) = row?;
        ensure!(
            pt.is_finite() && pt > 0.,
            "invalid truth pT for ({event}, {track})"
        );
        ensure!(
            truth.insert((event, track), pt).is_none(),
            "duplicate truth ({event}, {track})"
        );
    }
    Ok(truth)
}

pub(super) fn validate(input: impl Read, tracks: &[Track]) -> Result<Validation> {
    let truth = read_truth(input)?;
    let fits: BTreeMap<_, _> = tracks
        .iter()
        .filter_map(|t| t.pt_gev.map(|pt| ((t.event, t.track), pt)))
        .collect();
    let mut stats = [Stats::default(); LOWER.len()];
    for (key, &pt) in &truth {
        let bin = &mut stats[LOWER.partition_point(|&edge| edge <= pt) - 1];
        bin.total += 1;
        if let Some(&fitted) = fits.get(key) {
            let residual = (fitted - pt) / pt;
            bin.matched += 1;
            let delta = residual - bin.mean;
            bin.mean += delta / bin.matched as f64;
            bin.m2 += delta * (residual - bin.mean);
            ensure!(bin.m2.is_finite(), "truth residual overflow for {key:?}");
        }
    }
    let matched = stats.iter().map(|s| s.matched).sum();
    let bins = stats
        .iter()
        .enumerate()
        .map(|(i, s)| Bin {
            pt_min_gev: LOWER[i],
            pt_max_gev: LOWER.get(i + 1).copied(),
            efficiency: Efficiency::new(s.matched, s.total),
            relative_pt_bias: (s.matched > 0).then_some(s.mean),
            relative_pt_resolution: (s.matched > 1).then(|| (s.m2 / (s.matched - 1) as f64).sqrt()),
        })
        .collect();
    Ok(Validation {
        efficiency: Efficiency::new(matched, truth.len()),
        unmatched_fits: tracks.len() - matched,
        bins,
    })
}
