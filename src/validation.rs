//! Opposite-sign dimuon mass in GeV. Keep detector four-vectors in natural units.

use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read, Write},
    path::PathBuf,
};

use anyhow::{Context, Result, ensure};
use glam::DVec3;
use serde::{Deserialize, Serialize};

const CMS_Z: &str = include_str!("../examples/validation/cms-z.json");

#[derive(clap::Args)]
pub struct Options {
    /// CMS dimuon CSV, or - for standard input.
    #[arg(long)]
    input: PathBuf,
    /// JSON histogram with cuts and agreement criterion (default: CMS Run2010B Z window).
    #[arg(long)]
    reference: Option<PathBuf>,
    /// Write the JSON report to a new file instead of standard output.
    #[arg(long)]
    output: Option<PathBuf>,
    /// Create a standalone SVG plot of the measured and reference spectra.
    #[arg(long)]
    plot: Option<PathBuf>,
}

pub fn run(args: Options) -> Result<()> {
    let reference = match args.reference {
        Some(path) => {
            let text =
                fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
            Reference::parse(&text)
                .with_context(|| format!("invalid reference {}", path.display()))?
        }
        None => Reference::parse(CMS_Z)?,
    };
    let input: Box<dyn Read> = if args.input.as_os_str() == "-" {
        Box::new(io::stdin().lock())
    } else {
        Box::new(
            File::open(&args.input).with_context(|| format!("opening {}", args.input.display()))?,
        )
    };
    let report = analyze(input, &reference)
        .with_context(|| format!("analyzing {}", args.input.display()))?;
    let mut output: Box<dyn Write> = match args.output {
        Some(path) => Box::new(
            File::create_new(&path).with_context(|| format!("creating {}", path.display()))?,
        ),
        None => Box::new(io::stdout().lock()),
    };
    serde_json::to_writer_pretty(&mut output, &report)?;
    writeln!(output)?;
    output.flush()?;
    if let Some(path) = args.plot {
        report.plot(File::create_new(path)?)?;
    }
    ensure!(report.passed, "dimuon comparison failed (see JSON report)");
    Ok(())
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    version: u32,
    source: String,
    min_pt_gev: f64,
    max_abs_eta: Option<f64>,
    edges_gev: Vec<f64>,
    counts: Vec<f64>,
    comparison: Comparison,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum Comparison {
    SameEvents {
        expected: Cutflow,
    },
    Independent {
        sigma: Vec<f64>,
        max_chi2_per_dof: f64,
    },
}

#[derive(Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Cutflow {
    rows: u64,
    opposite_sign: u64,
    selected: u64,
    underflow: u64,
    in_range: u64,
    overflow: u64,
}

impl Reference {
    fn parse(text: &str) -> Result<Self> {
        let r: Self = serde_json::from_str(text)?;
        ensure!(
            r.version == 1 && !r.source.trim().is_empty(),
            "expected version 1 and a reference source"
        );
        ensure!(
            r.min_pt_gev.is_finite()
                && r.min_pt_gev >= 0.
                && r.max_abs_eta.is_none_or(|eta| eta.is_finite() && eta >= 0.),
            "negative selection threshold"
        );
        ensure!(
            !r.counts.is_empty()
                && r.edges_gev.len() == r.counts.len() + 1
                && r.edges_gev.iter().all(|edge| edge.is_finite())
                && r.edges_gev[0] >= 0.
                && r.edges_gev.windows(2).all(|pair| pair[0] < pair[1]),
            "expected one more increasing nonnegative mass edge than bins"
        );
        ensure!(
            r.counts.iter().all(|&n| n.is_finite() && n >= 0.) && r.counts.iter().any(|&n| n > 0.),
            "negative or empty reference histogram"
        );
        match &r.comparison {
            Comparison::SameEvents { expected: c } => {
                ensure!(
                    r.counts.iter().all(|n| n.fract() == 0.)
                        && r.counts.iter().sum::<f64>() == c.in_range as f64
                        && c.rows >= c.opposite_sign
                        && c.opposite_sign >= c.selected
                        && c.selected
                            .checked_sub(c.underflow)
                            .and_then(|n| n.checked_sub(c.overflow))
                            == Some(c.in_range),
                    "inconsistent same-event counts or cutflow"
                );
            }
            Comparison::Independent {
                sigma,
                max_chi2_per_dof,
            } => {
                ensure!(
                    sigma.len() == r.counts.len()
                        && sigma.iter().all(|&s| s.is_finite() && s >= 0.)
                        && max_chi2_per_dof.is_finite()
                        && *max_chi2_per_dof >= 0.,
                    "expected a nonnegative sigma per bin and chi-square limit"
                );
            }
        }
        Ok(r)
    }
}

#[derive(Deserialize)]
struct Pair {
    e1: f64,
    px1: f64,
    py1: f64,
    pz1: f64,
    pt1: f64,
    eta1: f64,
    q1: i8,
    e2: f64,
    px2: f64,
    py2: f64,
    pz2: f64,
    pt2: f64,
    eta2: f64,
    q2: i8,
}

impl Pair {
    fn mass_gev(&self) -> Result<f64> {
        ensure!(
            matches!(self.q1, -1 | 1) && matches!(self.q2, -1 | 1),
            "charges must be ±1"
        );
        ensure!(
            self.e1 > 0. && self.e2 > 0.,
            "expected positive muon energies"
        );
        ensure!(
            self.pt1 >= 0.
                && self.pt2 >= 0.
                && self.pt1.is_finite()
                && self.pt2.is_finite()
                && self.eta1.is_finite()
                && self.eta2.is_finite(),
            "invalid pt or eta"
        );
        let e2 = (self.e1 + self.e2).powi(2);
        let p = DVec3::new(
            self.px1 + self.px2,
            self.py1 + self.py2,
            self.pz1 + self.pz2,
        );
        let m2 = e2 - p.length_squared();
        // Only absorb roundoff in the pair subtraction. Individual CMS tracks are rounded.
        ensure!(
            m2.is_finite() && m2 >= -16. * f64::EPSILON * e2,
            "invalid pair mass squared {m2}"
        );
        Ok(m2.max(0.).sqrt())
    }
}

fn analyze(input: impl Read, reference: &Reference) -> Result<Report<'_>> {
    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(input);
    let headers: csv::StringRecord = reader
        .headers()?
        .iter()
        .map(str::to_ascii_lowercase)
        .collect();
    let mut seen = HashSet::new();
    for header in &headers {
        ensure!(seen.insert(header), "duplicate CSV column {header}");
    }
    let mut counts = vec![0_u64; reference.counts.len()];
    let mut flow = Cutflow::default();
    let mut row = csv::StringRecord::new();
    while reader.read_record(&mut row)? {
        flow.rows += 1;
        let context = || format!("CSV record {}", flow.rows);
        let pair: Pair = row.deserialize(Some(&headers)).with_context(context)?;
        let mass = pair.mass_gev().with_context(context)?;
        if pair.q1 == pair.q2 {
            continue;
        }
        flow.opposite_sign += 1;
        if pair.pt1.min(pair.pt2) < reference.min_pt_gev
            || reference
                .max_abs_eta
                .is_some_and(|max| pair.eta1.abs().max(pair.eta2.abs()) > max)
        {
            continue;
        }
        flow.selected += 1;
        match reference.edges_gev.partition_point(|&edge| edge <= mass) {
            0 => flow.underflow += 1,
            i if i > counts.len() => flow.overflow += 1,
            i => {
                counts[i - 1] += 1;
                flow.in_range += 1;
            }
        }
    }
    ensure!(
        flow.in_range > 0,
        "no in-range dimuons after selection ({flow:?})"
    );
    compare(reference, flow, &counts)
}

#[derive(Serialize)]
struct Report<'a> {
    reference: &'a Reference,
    cutflow: Cutflow,
    bins: Vec<Bin>,
    statistics: Option<Statistics>,
    passed: bool,
}

#[derive(Serialize)]
struct Bin {
    low_gev: f64,
    high_gev: f64,
    observed: u64,
    observed_sigma: f64,
    reference: f64,
    reference_sigma: f64,
    difference: f64,
    pull: Option<f64>,
}

impl Report<'_> {
    fn plot(&self, mut out: impl Write) -> Result<()> {
        let edges = &self.reference.edges_gev;
        let low = edges[0];
        let high = edges[edges.len() - 1];
        let peak = self
            .bins
            .iter()
            .map(|b| (b.observed as f64 + b.observed_sigma).max(b.reference + b.reference_sigma))
            .fold(1., f64::max);
        let x = |v: f64| 70. + 680. * (v - low) / (high - low);
        let y = |v: f64| 370. - 300. * (v / peak);
        writeln!(
            out,
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 800 450" font-family="sans-serif" font-size="14"><rect width="800" height="450" fill="white"/><text x="70" y="30">Opposite-sign dimuons · counts per bin</text><text x="490" y="30" fill="teal">Observed ± √N</text><text x="650" y="30" fill="darkorange">Reference</text>"#
        )?;
        for i in 0..=5 {
            let f = f64::from(i) / 5.;
            let v = low + (high - low) * f;
            let h = y(peak * f);
            writeln!(
                out,
                r#"<path d="M70 {h}H760" stroke="lightgray"/><text x="62" y="{h}" text-anchor="end">{:.1}</text><text x="{}" y="393" text-anchor="middle">{v:.1}</text>"#,
                peak * f,
                x(v)
            )?;
        }
        for b in &self.bins {
            let (a, z) = (x(b.low_gev), x(b.high_gev));
            let m = (a + z) * 0.5;
            let n = b.observed as f64;
            writeln!(
                out,
                r#"<g><title>[{}, {}) GeV: observed {}, reference {}</title><path d="M{a} {}H{z}" stroke="darkorange" stroke-width="3"/><path d="M{m} {}V{}" stroke="teal" stroke-width="2"/><circle cx="{m}" cy="{}" r="4" fill="teal"/></g>"#,
                b.low_gev,
                b.high_gev,
                b.observed,
                b.reference,
                y(b.reference),
                y(n + b.observed_sigma),
                y(n - b.observed_sigma),
                y(n)
            )?;
        }
        writeln!(
            out,
            r#"<text x="415" y="428" text-anchor="middle">Dimuon invariant mass (GeV)</text></svg>"#
        )?;
        Ok(())
    }
}

#[derive(Default, Serialize)]
struct Statistics {
    chi2: f64,
    dof: usize,
    chi2_per_dof: f64,
}

fn compare<'a>(reference: &'a Reference, cutflow: Cutflow, counts: &[u64]) -> Result<Report<'a>> {
    let mut bins = Vec::with_capacity(counts.len());
    let mut stats = Statistics::default();
    for (i, &observed) in counts.iter().enumerate() {
        let target = reference.counts[i];
        let observed_sigma = (observed as f64).sqrt();
        let difference = observed as f64 - target;
        let (reference_sigma, pull) = match &reference.comparison {
            Comparison::SameEvents { .. } => (target.sqrt(), None),
            Comparison::Independent { sigma, .. } => {
                let error = observed_sigma.hypot(sigma[i]);
                if error == 0. {
                    ensure!(difference == 0., "bin {} differs with zero variance", i + 1);
                    (sigma[i], None)
                } else {
                    let pull = difference / error;
                    stats.chi2 += pull * pull;
                    stats.dof += 1;
                    (sigma[i], Some(pull))
                }
            }
        };
        bins.push(Bin {
            low_gev: reference.edges_gev[i],
            high_gev: reference.edges_gev[i + 1],
            observed,
            observed_sigma,
            reference: target,
            reference_sigma,
            difference,
            pull,
        });
    }
    let (statistics, passed) = match &reference.comparison {
        Comparison::SameEvents { expected } => (
            None,
            expected == &cutflow && bins.iter().all(|b| b.difference == 0.),
        ),
        Comparison::Independent {
            max_chi2_per_dof, ..
        } => {
            ensure!(
                stats.dof > 0 && stats.chi2.is_finite(),
                "empty or non-finite chi-square"
            );
            stats.chi2_per_dof = stats.chi2 / stats.dof as f64;
            let passed = stats.chi2_per_dof <= *max_chi2_per_dof;
            (Some(stats), passed)
        }
    };
    Ok(Report {
        reference,
        cutflow,
        bins,
        statistics,
        passed,
    })
}

#[cfg(test)]
mod tests;
