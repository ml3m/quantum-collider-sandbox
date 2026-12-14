use super::*;

const CONFIG: &str = include_str!("../../examples/detector/silicon.json");
const INPUT: &str = include_str!("../../examples/detector/silicon.csv");

fn replay(config: &Config, input: &str, seed: u64) -> Result<String> {
    let groups = crossings(config, input.as_bytes())?;
    let mut csv = Vec::new();
    write_hits(config, groups, seed, &mut csv)?;
    Ok(String::from_utf8(csv)?)
}

#[test]
fn silicon_steps_combine_before_threshold_and_replay_exactly() -> Result<()> {
    let mut config = Config::parse(CONFIG)?;
    config.layers[1].response.efficiency = 1.0;
    let output = replay(&config, INPUT, 42)?;
    assert_eq!(output, replay(&config, INPUT, 42)?);
    assert_ne!(output, replay(&config, INPUT, 43)?);
    let mut reader = csv::Reader::from_reader(output.as_bytes());
    assert!(reader.headers()?.iter().eq(HITS));
    let hits: Vec<Step> = reader.deserialize().collect::<csv::Result<_>>()?;
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0], (0, 1, 0, 0., 0., 10., 0.00011628, 1.));
    assert_eq!(hits[1].2, 1);
    Ok(())
}

#[test]
fn keys_isolate_crossings_and_zero_deposits_do_not_advance_time() -> Result<()> {
    let mut config = Config::parse(CONFIG)?;
    let input = format!(
        "{}\n2,1,0,0,0,10,0.0001,3\n1,1,0,1,0,10,1,2\n1,1,0,0,0,10,0,0\n1,1,0,5,0,10,3,1\n1,2,0,0,0,10,0.00001,1\n",
        STEPS.join(",")
    );
    let output = replay(&config, &input, 1)?;
    let hits: Vec<Step> = csv::Reader::from_reader(output.as_bytes())
        .deserialize()
        .collect::<csv::Result<_>>()?;
    assert_eq!(
        hits,
        [
            (1, 1, 0, 4., 0., 10., 4., 1.),
            (2, 1, 0, 0., 0., 10., 0.0001, 3.)
        ]
    );
    config.layers[0].response.efficiency = 0.0;
    assert_eq!(
        replay(&config, &input, 1)?,
        "event,track,layer,x,y,z,energy,time\n"
    );
    Ok(())
}

#[test]
fn reject_invalid_geometry_calibration_and_steps() -> Result<()> {
    for (from, to) in [
        ("\"version\": 1", "\"version\": 2"),
        (
            "\"id\": 1, \"material\": \"G4_Si\", \"center_mm\": [0, 0, 20]",
            "\"id\": 0, \"material\": \"G4_Si\", \"center_mm\": [0, 0, 20]",
        ),
        ("[0, 0, 20]", "[0, 0, 10]"),
        ("0.300", "0"),
        ("0.97", "1.1"),
        ("0.000002", "-1"),
        ("1.02", "0"),
        ("0.00003", "-1"),
        ("G4_Si", ""),
        ("sigma_ns", "sigma_ms"),
    ] {
        assert!(Config::parse(&CONFIG.replace(from, to)).is_err(), "{from}");
    }
    let config = Config::parse(CONFIG)?;
    for (from, to) in [
        ("edep_GeV", "edep_MeV"),
        ("0,1,0,", "0,1,9,"),
        ("9.925", "9.5"),
        ("9.925", "inf"),
        ("0.00005814", "-1"),
        ("0.00005814", "1e308"),
        ("1.001", "NaN"),
    ] {
        assert!(
            replay(&config, &INPUT.replace(from, to), 0).is_err(),
            "{from}"
        );
    }
    Ok(())
}

#[test]
fn calibrated_efficiency_and_standardized_residuals() -> Result<()> {
    let config = Config::parse(CONFIG)?;
    let r = &config.layers[1].response;
    let deposit = Signal {
        position: DVec3::ZERO,
        energy: 0.0001,
        time: 1.0,
    };
    let mut rng = StdRng::seed_from_u64(806);
    let mut n = 0.0;
    let mut sums = [0.0; 4];
    let mut squares = [0.0; 4];
    let trials = 20_000;
    for _ in 0..trials {
        if let Some(hit) = r.digitize(deposit, &mut rng)? {
            n += 1.0;
            // Expected energy width combines 2 keV noise with 3% of 102 keV.
            let residuals = [
                (hit.energy * 1e6 - 102.0) / 2.0_f64.hypot(3.06),
                hit.position.x / 0.015,
                hit.position.y / 0.015,
                (hit.time - 1.0) / 0.1,
            ];
            for (i, residual) in residuals.into_iter().enumerate() {
                sums[i] += residual;
                squares[i] += residual * residual;
            }
        }
    }
    let total = f64::from(trials);
    assert!((n - total * 0.97).abs() < 6.0 * (total * 0.97 * 0.03).sqrt());
    for i in 0..4 {
        assert!(sums[i].abs() < 6.0 * n.sqrt());
        assert!((squares[i] - n).abs() < 6.0 * (2.0 * n).sqrt());
    }
    Ok(())
}

#[test]
fn curved_example_keeps_two_six_layer_helices() -> Result<()> {
    let config = Config::parse(include_str!("../../examples/detector/curved.json"))?;
    let output = replay(
        &config,
        include_str!("../../examples/detector/curved.csv"),
        42,
    )?;
    let hits: Vec<Step> = csv::Reader::from_reader(output.as_bytes())
        .deserialize()
        .collect::<csv::Result<_>>()?;
    assert_eq!(hits.len(), 12);
    for (i, (event, track, layer, x, y, z, _, _)) in hits.into_iter().enumerate() {
        assert_eq!(
            (event, track, layer),
            (1, 1 + i as u64 / 6, 1 + i as u32 % 6)
        );
        assert!((x.hypot(y + 1000.) - 1000.).abs() < 1e-8);
        assert_eq!(z, 7.0 + x.signum() * 50.0 * f64::from(layer));
    }
    Ok(())
}
