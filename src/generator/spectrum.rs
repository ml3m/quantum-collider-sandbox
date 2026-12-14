use super::hepmc::Event;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const LOWER_GEV: [u32; 9] = [0, 10, 20, 30, 40, 50, 60, 80, 120];

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bin {
    entries: u64,
    sumw: f64,
    sumw2: f64,
}

fn close(a: f64, b: f64, rtol: f64) -> bool {
    (a - b).abs() <= 1e-12 + rtol * a.abs().max(b.abs())
}

impl Bin {
    fn fill(&mut self, w: f64) -> Result<()> {
        self.entries += 1;
        self.sumw += w;
        self.sumw2 += w * w;
        ensure!(
            self.sumw.is_finite() && self.sumw2.is_finite(),
            "weight sum overflow"
        );
        Ok(())
    }

    fn matches(&self, other: &Self) -> bool {
        self.entries == other.entries
            && close(self.sumw, other.sumw, 1e-12)
            && close(self.sumw2, other.sumw2, 1e-12)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spectrum {
    events: Bin,
    multiplicity: BTreeMap<usize, Bin>,
    muon_pt_lower_gev: [u32; LOWER_GEV.len()],
    muon_pt: [Bin; LOWER_GEV.len() + 1],
    muon_pt_overflow: bool,
    cross_section_pb: Option<[f64; 2]>,
}

impl Spectrum {
    pub fn new() -> Self {
        Self {
            events: Bin::default(),
            multiplicity: BTreeMap::new(),
            muon_pt_lower_gev: LOWER_GEV,
            muon_pt: [Bin::default(); LOWER_GEV.len() + 1],
            muon_pt_overflow: true,
            cross_section_pb: None,
        }
    }

    pub fn count(&self) -> u64 {
        self.events.entries
    }

    pub fn add(&mut self, event: &Event) -> Result<()> {
        let w = event.weights.first().copied().unwrap_or(1.);
        self.events.fill(w)?;
        let mut n = 0;
        for p in event.finals() {
            n += 1;
            if matches!(p.pdg, 13 | -13) {
                let pt = p.p_gev.x.hypot(p.p_gev.y);
                ensure!(pt.is_finite(), "muon pT overflow");
                let bin = LOWER_GEV.partition_point(|&edge| edge as f64 <= pt) - 1;
                self.muon_pt[bin].fill(w)?;
            }
        }
        self.multiplicity.entry(n).or_default().fill(w)?;
        self.cross_section_pb = event.cross_section_pb;
        Ok(())
    }

    pub fn check(&self, reference: &Self) -> Result<()> {
        ensure!(
            self.count() > 0 && self.events.matches(&reference.events),
            "event rate mismatch: got {:?}, expected {:?}",
            self.events,
            reference.events
        );
        ensure!(
            self.multiplicity.keys().eq(reference.multiplicity.keys()),
            "multiplicity bins differ"
        );
        for (n, bin) in &self.multiplicity {
            ensure!(
                bin.matches(&reference.multiplicity[n]),
                "multiplicity mismatch at n={n}"
            );
        }
        ensure!(
            self.muon_pt_lower_gev == reference.muon_pt_lower_gev,
            "muon pT edges differ"
        );
        ensure!(
            self.muon_pt_overflow && reference.muon_pt_overflow,
            "muon pT overflow-bin convention differs"
        );
        for (i, bin) in self.muon_pt.iter().enumerate() {
            let edge = LOWER_GEV
                .get(i)
                .map_or("overflow".to_owned(), |edge| format!("{edge} GeV"));
            ensure!(
                bin.matches(&reference.muon_pt[i]),
                "muon pT mismatch in bin starting at {edge}"
            );
        }
        // GenCrossSection is a running estimate serialized with nine significant digits.
        if let Some([sigma, error]) = reference.cross_section_pb {
            ensure!(
                self.cross_section_pb
                    .is_some_and(|[s, e]| close(s, sigma, 5e-9) && close(e, error, 5e-9)),
                "cross section or error mismatch (pb): got {:?}, expected [{sigma}, {error}]",
                self.cross_section_pb
            );
        } else {
            ensure!(
                self.cross_section_pb.is_none(),
                "reference omits cross section"
            );
        }
        Ok(())
    }
}
