//! Built-in particle data. Kinds are the original zero-based simulation IDs.

use serde::{Deserialize, Deserializer};
use std::sync::LazyLock;

pub const NUM_PARTICLES: usize = 40;
pub const PROTON_MASS_MEV: f64 = 938.272_088_16;
pub const LIFETIME_SCALE: f64 = 1e-7;

pub const ELECTRON: usize = 0;
pub const POSITRON: usize = 1;
pub const PHOTON: usize = 12;
pub const GLUON: usize = 16;
pub const PI_PLUS: usize = 18;
pub const PI_MINUS: usize = 19;
pub const PI_ZERO: usize = 20;
pub const PROTON: usize = 26;
pub const ANTIPROTON: usize = 27;
pub const NEUTRON: usize = 28;
pub const ANTINEUTRON: usize = 29;

#[derive(Debug, Deserialize)]
pub struct Species {
    pub kind: usize,
    pub pdg: i32,
    pub name: String,
    pub symbol: String,
    /// Rest mass in proton units.
    #[serde(rename = "mass_mev", deserialize_with = "mass")]
    pub mass: f64,
    #[serde(rename = "charge_e")]
    pub charge: f64,
    pub spin: f64,
    /// Mean proper lifetime in simulation units. Stable particles have infinite lifetime.
    #[serde(rename = "lifetime_s", deserialize_with = "lifetime")]
    pub lifetime: f64,
    pub baryon_num: i8,
    pub lepton_num: i8,
    pub strangeness: i8,
    pub anti_id: Option<usize>,
    pub color: [f32; 3],
    pub radius: f64,
    /// Relative branching weights and daughter kinds, before threshold checks.
    pub decays: Vec<(f64, Vec<usize>)>,
}

fn mass<'de, D: Deserializer<'de>>(de: D) -> Result<f64, D::Error> {
    Ok(f64::deserialize(de)? / PROTON_MASS_MEV)
}

fn lifetime<'de, D: Deserializer<'de>>(de: D) -> Result<f64, D::Error> {
    Ok(Option::<f64>::deserialize(de)?.unwrap_or(f64::INFINITY) / LIFETIME_SCALE)
}

static TABLE: LazyLock<Vec<Species>> = LazyLock::new(|| {
    let table: Vec<Species> = serde_json::from_str(include_str!("catalog.json"))
        .expect("invalid built-in particle catalog");
    assert_eq!(table.len(), NUM_PARTICLES);
    for (i, s) in table.iter().enumerate() {
        assert_eq!(s.kind, i, "catalog must be indexed by kind");
    }
    table
});

/// Look up a simulation kind in `0..NUM_PARTICLES`.
#[inline]
pub fn species(kind: usize) -> &'static Species {
    &TABLE[kind]
}

/// Exact signed PDG lookup. An unrepresented particle has no simulation kind.
pub fn from_pdg(pdg: i32) -> Option<usize> {
    TABLE.iter().position(|s| s.pdg == pdg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_antiparticles_round_trip() {
        let codes = [
            11, -11, 13, -13, 15, -15, 12, -12, 14, -14, 16, -16, 22, 24, -24, 23, 21, 25, 211,
            -211, 111, 321, -321, 310, 221, 113, 2212, -2212, 2112, -2112, 3122, 3222, 3112, 3312,
            3334, 2224, 443, 421, 521, 511,
        ];
        for (kind, pdg) in codes.into_iter().enumerate() {
            assert_eq!(from_pdg(pdg), Some(kind));
            let s = species(kind);
            if let Some(anti) = s.anti_id {
                let a = species(anti);
                assert_eq!(a.anti_id, Some(kind));
                assert_eq!(a.mass, s.mass);
                assert_eq!(a.charge, -s.charge);
                assert_eq!(a.baryon_num, -s.baryon_num);
                assert_eq!(a.lepton_num, -s.lepton_num);
            }
        }
        assert_eq!(from_pdg(-521), None);
        assert_eq!(from_pdg(99999), None);
    }

    #[test]
    fn units_and_special_masses() {
        assert_eq!(species(PROTON).name, "proton");
        assert!((species(PROTON).mass - 1.0).abs() < 1e-15);
        assert!(species(PROTON).lifetime.is_infinite());
        assert!((species(2).lifetime - 21.969811).abs() < 1e-12);
        assert_eq!(species(PHOTON).mass, 0.0);
        assert_eq!(species(GLUON).mass, 0.0);
        assert!(species(6).mass > 0.0);
    }
}
