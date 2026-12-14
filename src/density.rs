//! Sparse, regular density grids in simulation units.

use crate::{
    catalog::{NUM_PARTICLES, species},
    sim::World,
};
use anyhow::{Context, Result, ensure};
use glam::{DVec3, UVec3};
use std::{collections::BTreeMap, fs, path::Path};

const MAX_BINS: u32 = 1024;
const HEADER: &str = "ix,iy,iz,x,y,z,count,number_density,charge,mass,px,py,pz";

/// Map a point in `[-half, half]³` to `ix + n * (iy + n * iz)`.
/// The positive faces belong to the last bins. Returns `None` for points
/// outside the box, non-finite points, invalid widths or `n` outside `1..=1024`.
///
/// ```
/// use collider::density::cell;
/// use glam::DVec3;
///
/// assert_eq!(cell(DVec3::new(1., -1., 0.), 1., 2), Some(5));
/// assert_eq!(cell(DVec3::splat(1.1), 1., 2), None);
/// ```
#[inline]
pub fn cell(x: DVec3, half: f64, n: u32) -> Option<u32> {
    if !(1..=MAX_BINS).contains(&n) || !x.is_finite() || x.abs().max_element() > half {
        return None;
    }
    let step = 2. * half / f64::from(n);
    if !step.is_finite() || step <= 0. {
        return None;
    }
    let ijk = ((x + DVec3::splat(half)) / step)
        .as_uvec3()
        .min(UVec3::splat(n - 1));
    Some(ijk.x + n * (ijk.y + n * ijk.z))
}

#[derive(Default)]
struct Totals {
    count: usize,
    charge: f64,
    mass: f64,
    momentum: DVec3,
}

/// Create a new `.csv` file with one row per occupied cell in ascending
/// [`cell`] order (x varies fastest). `resolution` is the number of bins per
/// axis, from 1 through 1024. All in-box particles contribute, including
/// photons and frozen particles. An empty grid still has a header.
///
/// `ix,iy,iz` are zero-based indices and `x,y,z` are cell centers. The
/// `number_density` is `count` divided by cell volume. `charge` (in e),
/// `mass` (rest mass in proton units) and `px,py,pz` are sums over the cell.
///
/// ```
/// use collider::{catalog::PROTON, density, sim::World};
/// use glam::DVec3;
///
/// let mut w = World::new(Default::default(), 0);
/// w.push(PROTON, DVec3::ZERO, DVec3::X);
/// let path = std::env::temp_dir().join(format!("density-{}.csv", std::process::id()));
/// density::save(&path, &w, 32)?;
/// # std::fs::remove_file(path)?;
/// # Ok::<(), anyhow::Error>(())
/// ```
pub fn save(path: &Path, w: &World, resolution: u32) -> Result<()> {
    ensure!(
        path.extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("csv")),
        "expected a .csv path: {}",
        path.display()
    );
    let n = resolution;
    ensure!(
        (1..=MAX_BINS).contains(&n),
        "expected 1..={MAX_BINS} bins per axis"
    );
    let half = w.cfg.half;
    let step = 2. * half / f64::from(n);
    let volume = step.powi(3);
    ensure!(volume.is_finite() && volume > 0., "invalid cell volume");
    ensure!(
        w.kind.len() == w.len() && w.p.len() == w.len(),
        "inconsistent particle array lengths"
    );

    let mut cells = BTreeMap::<u32, Totals>::new();
    for i in 0..w.len() {
        ensure!(
            w.kind[i] < NUM_PARTICLES,
            "invalid particle type at index {i}"
        );
        ensure!(w.x[i].is_finite(), "non-finite position at index {i}");
        ensure!(
            w.p[i].length_squared().is_finite(),
            "invalid momentum at index {i}"
        );
        let Some(key) = cell(w.x[i], half, n) else {
            continue;
        };
        let s = species(w.kind[i]);
        let totals = cells.entry(key).or_default();
        totals.count += 1;
        totals.charge += s.charge;
        totals.mass += s.mass;
        totals.momentum += w.p[i];
    }

    let file =
        fs::File::create_new(path).with_context(|| format!("creating {}", path.display()))?;
    let result = (|| -> Result<()> {
        let mut writer = csv::Writer::from_writer(file);
        writer.write_record(HEADER.split(','))?;
        for (key, t) in cells {
            let index = UVec3::new(key % n, key / n % n, key / (n * n));
            let center = (index.as_dvec3() + DVec3::splat(0.5)) * step - DVec3::splat(half);
            let density = t.count as f64 / volume;
            ensure!(density.is_finite(), "number density overflow in cell {key}");
            writer.serialize((
                index.to_array(),
                center.to_array(),
                t.count,
                density,
                t.charge,
                t.mass,
                t.momentum.to_array(),
            ))?;
        }
        writer.flush()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result.with_context(|| format!("saving {}", path.display()))
}
