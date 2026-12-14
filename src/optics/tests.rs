use std::f64::consts::{FRAC_PI_2, PI};

use serde_json::{Value, json};

use super::*;

#[test]
fn orbit_and_envelopes_follow_xsuite_at_every_station() -> Result<()> {
    let mut input: serde_json::Value = serde_json::from_str(EXAMPLE)?;
    input["bunches"][0]["x"]["position_m"] = 1e-6.into();
    input["bunches"][0]["y"]["position_m"] = (-1e-6).into();
    let report = simulate(&input.to_string())?;
    let reference: Vec<[f64; 6]> =
        serde_json::from_str(include_str!("../../examples/optics/xsuite_reference.json"))?;
    let stations = &report.bunches[0].stations;
    assert_eq!(stations.len(), reference.len());
    for (s, [z, x, y, sx, sy, dx]) in stations.iter().zip(reference) {
        assert!((z - s.s_m).abs() < 1e-12);
        assert!((x - s.x.position_m).abs() < 1e-11 && (y - s.y.position_m).abs() < 1e-11);
        assert!((sx - s.x.sigma_m).abs() < 1e-9 && (sy - s.y.sigma_m).abs() < 1e-9);
        assert!((dx - s.x.dispersion_m).abs() < 1e-6);
    }
    Ok(())
}

const EXAMPLE: &str = include_str!("../../examples/optics/fodo.json");

#[test]
fn combined_field_map_is_invariant_to_subdivision() -> Result<()> {
    let mut input = drift();
    let element =
        json!({"kind":"field","name":"slice","by_t":2.0,"gradient_t_per_m":-30.,"length_m":1.});
    input["elements"] = json!([element, element]);
    let split = simulate(&input.to_string())?;
    input["elements"] = json!([element]);
    input["elements"][0]["length_m"] = 2.0.into();
    let full = simulate(&input.to_string())?;
    let a = split.bunches[0].exit();
    let b = full.bunches[0].exit();
    close(a.x.dispersion_m, b.x.dispersion_m);
    close(a.x.dispersion_prime, b.x.dispersion_prime);
    close(a.x.sigma_m, b.x.sigma_m);
    close(a.y.sigma_m, b.y.sigma_m);
    close(a.field_t, 2.);
    Ok(())
}

fn close(actual: f64, expected: f64) {
    let tolerance = expected.abs() * 1e-10 + 1e-18;
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} vs {expected}"
    );
}

fn drift() -> Value {
    let mut input: Value = serde_json::from_str(EXAMPLE).unwrap();
    input["elements"] = json!([{"kind":"drift", "name":"D", "length_m":3.0}]);
    input
}

#[test]
fn waist_drift_and_energy_spread() -> Result<()> {
    let mut input = drift();
    input["bunches"][0]["x"]["slope_rad"] = json!(0.002);
    let report = simulate(&input.to_string())?;
    let beam = &report.bunches[0];
    let exit = beam.exit();
    close(exit.x.position_m, 0.006);
    close(exit.x.sigma_m.powi(2), 1e-8 * (4.0 + 9.0 / 4.0));
    close(exit.x.sigma_slope_rad, 5e-5);
    close(exit.x.projected_emittance_m_rad, 1e-8);
    close(
        beam.sigma_energy_gev,
        0.001 * 100.0_f64.powi(2) / report.energy_gev,
    );
    Ok(())
}

#[test]
fn quadrupole_swaps_planes_and_zero_strength_is_drift() -> Result<()> {
    let quad = |k1_per_m2| {
        Element::Quadrupole {
            name: "Q".into(),
            length_m: FRAC_PI_2,
            k1_per_m2,
        }
        .transfer(2.0)
    };
    let focused = quad(1.0)?;
    let reversed = quad(-1.0)?;
    assert_eq!(focused.x, reversed.y);
    assert_eq!(focused.y, reversed.x);
    close(focused.x.y_axis.x, 1.0);
    close(focused.x.x_axis.y, -1.0);
    close(focused.y.x_axis.x, FRAC_PI_2.cosh());
    close(focused.x.determinant(), 1.0);
    close(focused.y.determinant(), 1.0);
    let bend = Element::Bend {
        name: "B".into(),
        length_m: FRAC_PI_2,
        angle_rad: 0.0,
    }
    .transfer(2.0)?;
    assert_eq!(bend.x, quad(0.0)?.x);
    assert_eq!(bend.x.y_axis, DVec2::new(FRAC_PI_2, 1.0));
    assert_eq!(bend.dispersion, DVec2::ZERO);
    Ok(())
}

#[test]
fn signed_sector_dispersion_moves_off_momentum_centroid() -> Result<()> {
    for sign in [-1.0, 1.0] {
        let mut input = drift();
        input["bunches"][0]["mean_delta"] = json!(0.01);
        input["elements"] =
            json!([{"kind":"bend", "name":"B", "length_m":PI, "angle_rad":sign*FRAC_PI_2}]);
        let report = simulate(&input.to_string())?;
        let exit = report.bunches[0].exit();
        close(exit.x.dispersion_m, sign * 2.0);
        close(exit.x.dispersion_prime, sign);
        close(exit.x.position_m, sign * 0.02);
        close(exit.x.slope_rad, sign * 0.01);
        close(exit.field_t, sign * report.rigidity_t_m / 2.0);
        close(exit.y.dispersion_m, 0.0);
        assert!(exit.x.projected_emittance_m_rad > exit.x.intrinsic_emittance_m_rad);
    }
    Ok(())
}

#[test]
fn example_matches_reference_rays_and_preserves_intrinsic_emittance() -> Result<()> {
    let report = simulate(EXAMPLE)?;
    let beam = &report.bunches[0];
    assert_eq!(beam.stations.len(), 6);
    for station in &beam.stations {
        for d in [&station.x, &station.y] {
            close(d.position_m, 0.0);
            close(d.intrinsic_emittance_m_rad, 1e-8);
        }
    }
    let ip = beam.exit();
    close(ip.s_m, 5.0);
    close(ip.x.dispersion_m, 0.3293322569727156);
    close(ip.x.dispersion_prime, 0.16464087321909845);
    close(ip.x.sigma_m, 0.00043230096071192266);
    close(ip.y.sigma_m, 0.00037811282877787895);
    close(
        report.luminosity_cm2_s,
        1e24 / (4.0 * PI * ip.x.sigma_m * ip.y.sigma_m),
    );
    Ok(())
}

#[test]
fn two_sigma_offset_and_pair_count_scale_overlap() -> Result<()> {
    let mut input = drift();
    let centered = simulate(&input.to_string())?.luminosity_cm2_s;
    let mut other = input["bunches"][0].clone();
    other["id"] = json!("other");
    other["x"]["position_m"] = json!(0.0004);
    input["bunches"].as_array_mut().unwrap().push(other);
    input["collisions"][0]["b"] = json!("other");
    input["collisions"][0]["pairs"] = json!(50);
    let separated = simulate(&input.to_string())?.luminosity_cm2_s;
    close(separated / centered, 0.5 * (-0.64_f64).exp());
    Ok(())
}

#[test]
fn common_momentum_error_broadens_only_one_diagonal() -> Result<()> {
    let mut input = drift();
    let centered = simulate(&input.to_string())?.luminosity_cm2_s;
    // Dispersion variance equals intrinsic variance in both planes, giving
    // correlation 1/2 and a combined-overlap area larger by sqrt(3).
    for axis in ["x", "y"] {
        input["bunches"][0][axis]["dispersion_m"] = json!(0.25);
    }
    close(
        simulate(&input.to_string())?.luminosity_cm2_s / centered,
        1.0 / 3.0_f64.sqrt(),
    );
    Ok(())
}

#[test]
fn invalid_lattices_fail_before_reporting() {
    for (path, value) in [
        ("/version", json!(2)),
        ("/pdg", json!(22)),
        ("/momentum_gev_c", json!(0)),
        ("/elements/0/length_m", json!(-1)),
        ("/bunches/0/x/beta_m", json!(0)),
        ("/bunches/0/sigma_delta", json!(-0.01)),
        ("/collisions/0/b", json!("absent")),
        ("/collisions/0/pairs", json!(0)),
    ] {
        let mut input = drift();
        *input.pointer_mut(path).unwrap() = value;
        assert!(simulate(&input.to_string()).is_err(), "accepted {path}");
    }
    let mut input = drift();
    input["bunches"][0]["x"]["alpha"] = json!(1e4);
    assert!(simulate(&input.to_string()).is_err());

    let mut input = drift();
    input["elements"][0]["angle_rad"] = json!(1);
    assert!(simulate(&input.to_string()).is_err());
    assert!(simulate(&EXAMPLE.replace("\"k1_per_m2\": 1.0", "\"k1_per_m2\": 1e10")).is_err());

    let input = EXAMPLE.trim_end().trim_end_matches('}');
    let input = format!("{input}, \"unexpected\": true}}");
    assert!(simulate(&input).is_err());

    let mut input = drift();
    input["collisions"] = json!([
        {"a":"protons", "b":"protons", "pairs":1, "revolution_hz":1.0},
        {"a":"protons", "b":"protons", "pairs":1, "revolution_hz":1.0}
    ]);
    assert!(simulate(&input.to_string()).is_err());
}
