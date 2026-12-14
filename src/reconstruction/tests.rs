use super::*;

const HITS: &str = include_str!("../../examples/reconstruction/hits.csv");
const TRUTH: &str = include_str!("../../examples/reconstruction/truth.csv");
const HEADER: &str = "event,track,layer,x,y,z,energy,time\n";

#[test]
fn opposing_helices_recover_prompt_vertex_and_pair_mass() -> Result<()> {
    let report = reconstruct(HITS.as_bytes(), 2., muon_mass())?;
    assert!(report.failures.is_empty());
    assert_eq!(report.tracks.len(), 2);
    for (track, charge) in report.tracks.iter().zip([1, -1]) {
        assert_eq!(track.charge_e, Some(charge));
        let p = DVec3::new(0.599584916, 0., 0.299792458) * charge as f64;
        assert!(track.momentum_gev.unwrap().distance(p) < 1e-10);
        assert!((track.radius_mm - 1000.).abs() < 1e-8);
        assert!(track.beam_dca_mm < 1e-9);
        assert!(track.radial_rms_mm < 1e-9 && track.z_rms_mm < 1e-9);
        assert_eq!(track.residuals.len(), 6);
    }
    assert_eq!(report.vertices.len(), 1);
    assert!(report.vertices[0].position_mm.distance(DVec3::Z * 7.) < 1e-9);
    assert_eq!(report.pairs.len(), 1);
    assert!((report.pairs[0].invariant_mass_gev - 1.3572638383).abs() < 1e-9);
    let truth = metrics::validate(TRUTH.as_bytes(), &report.tracks)?;
    assert_eq!(truth.efficiency.fraction, Some(2. / 3.));
    assert!(truth.bins[1].relative_pt_resolution.unwrap() < 1e-10);
    assert!(truth.bins[1].relative_pt_bias.unwrap().abs() < 1e-10);
    Ok(())
}

#[test]
fn time_order_unwraps_angles_and_reversing_field_flips_charge() -> Result<()> {
    let mut input = HEADER.to_owned();
    for event in [2, 1] {
        for i in (1..=6).rev() {
            let t = i as f64 * 0.5;
            let theta = std::f64::consts::FRAC_PI_2 + t;
            let (x, y, z) = (100. * theta.cos(), 100. * (theta.sin() - 1.), 50. * t);
            input.push_str(&format!("{event},3,{i},{x},{y},{z},0.01,{t}\n"));
        }
    }
    for field in [-2., 2.] {
        let report = reconstruct(input.as_bytes(), field, 0.)?;
        assert_eq!(report.tracks.len(), 2);
        assert!(report.vertices.is_empty() && report.pairs.is_empty());
        for track in report.tracks {
            assert_eq!(track.charge_e, Some(-field.signum() as i8));
            assert!(
                track
                    .momentum_gev
                    .unwrap()
                    .distance(DVec3::new(-0.0599584916, 0., 0.0299792458))
                    < 1e-10
            );
            assert!(track.beam_z_mm.unwrap().abs() < 1e-9);
        }
    }
    Ok(())
}

#[test]
fn short_and_missing_tracks_have_distinct_denominators() -> Result<()> {
    let input = HITS
        .lines()
        .filter(|s| !s.starts_with("1,2,") || s.starts_with("1,2,1,"))
        .collect::<Vec<_>>()
        .join("\n");
    let report = reconstruct(input.as_bytes(), 2., 0.)?;
    assert_eq!(report.fit_efficiency.fraction, Some(0.5));
    assert_eq!(report.failures[0].track, 2);
    let truth = metrics::validate(TRUTH.as_bytes(), &report.tracks)?;
    assert_eq!(truth.efficiency.fraction, Some(1. / 3.));
    assert!(truth.bins[1].relative_pt_resolution.is_none());
    assert!(truth.bins[0].efficiency.wilson_95.is_none());
    let empty = reconstruct(HEADER.as_bytes(), 2., 0.)?;
    assert!(empty.fit_efficiency.fraction.is_none());
    assert_eq!(
        metrics::validate(TRUTH.as_bytes(), &[])?
            .efficiency
            .fraction,
        Some(0.)
    );
    Ok(())
}

#[test]
fn rejects_invalid_data_and_reports_unfit_groups() -> Result<()> {
    let line = format!("{HEADER}1,1,1,1,1,1,0,1\n1,1,2,2,2,2,0,2\n1,1,3,3,3,3,0,3\n");
    let report = reconstruct(line.as_bytes(), 2., 0.)?;
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.fit_efficiency.fraction, Some(0.));
    let no_field = reconstruct(HITS.as_bytes(), 0., 0.)?;
    assert_eq!(no_field.fit_efficiency.fraction, Some(1.));
    assert!(
        no_field
            .tracks
            .iter()
            .all(|t| t.charge_e.is_none() && t.momentum_gev.is_none())
    );
    assert!(no_field.pairs.is_empty());
    assert!(reconstruct(HITS.as_bytes(), 2., -1.).is_err());
    assert!(group(HITS.replace("0.00012", "NaN").as_bytes()).is_err());
    assert!(group(HITS.replace("1,1,1,", "1,1,2,").as_bytes()).is_err());
    assert!(metrics::validate(TRUTH.replace("1,3,", "1,1,").as_bytes(), &[]).is_err());
    Ok(())
}

#[test]
fn parallel_boost_preserves_threshold_mass() -> Result<()> {
    let p = DVec3::X * 1e12;
    assert!((invariant_mass(p, p, 0.1)? - 0.2).abs() < 1e-14);
    Ok(())
}
