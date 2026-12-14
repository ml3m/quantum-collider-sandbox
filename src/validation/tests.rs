use super::*;

const HEADER: &str = "E1,px1 ,py1,pz1,pt1,eta1,Q1,E2,px2,py2,pz2,pt2,eta2,Q2,M\n";
const PAIR: &str = "5,3,0,4,3,1,1,5,3,0,-4,3,-1,-1,999\n"; // E = 10, |p| = 6
const TOY: &str = r#"{
    "version": 1, "source": "toy", "min_pt_gev": 3, "max_abs_eta": 1,
    "edges_gev": [6,8,11], "counts": [0,1],
    "comparison": {"mode":"independent", "sigma":[0,1], "max_chi2_per_dof":1.8}
}"#;

#[test]
fn reconstructs_mass_without_m_and_applies_inclusive_cuts() -> Result<()> {
    let reference = Reference::parse(TOY)?;
    let input = [
        HEADER,
        PAIR,
        "5,3,0,4,3,1,1,5,3,0,-4,3,-1,-1,7\n",
        "3,3,0,0,3,0,1,3,-3,0,0,3,0,-1,0\n",     // lower edge
        "3,3,0,0,3,0,1,3,3,0,0,3,0,-1,0\n",      // underflow
        "5.5,5,0,0,5,0,1,5.5,-5,0,0,5,0,-1,0\n", // upper edge
        "5,5,0,0,5,0,1,5,-5,0,0,5,0,1,0\n",      // same sign
        "5,5,0,0,5,0,1,5,-2,0,0,2,0,-1,0\n",     // low pt2
        "5,3,0,4,3,-1.1,1,5,3,0,-4,3,-1,-1,0\n", // large |eta1|
    ]
    .concat();
    let report = analyze(input.as_bytes(), &reference)?;
    assert_eq!(
        report.cutflow,
        Cutflow {
            rows: 8,
            opposite_sign: 7,
            selected: 5,
            underflow: 1,
            in_range: 3,
            overflow: 1
        }
    );
    assert_eq!((report.bins[0].observed, report.bins[1].observed), (1, 2));
    Ok(())
}

#[test]
fn combines_independent_errors_and_excludes_empty_zero_variance_bins() -> Result<()> {
    let reference = Reference::parse(TOY)?;
    let input = format!("{HEADER}{}", PAIR.repeat(4));
    let report = analyze(input.as_bytes(), &reference)?;
    assert!(report.passed);
    assert_eq!(report.bins[0].pull, None);
    assert_eq!(report.bins[1].observed_sigma, 2.);
    assert!((report.bins[1].pull.unwrap() - 3. / 5_f64.sqrt()).abs() < 1e-12);
    let stats = report.statistics.unwrap();
    assert_eq!(stats.dof, 1);
    assert!((stats.chi2 - 1.8).abs() < 1e-12);
    let stricter = Reference::parse(&TOY.replace("1.8", "1.7"))?;
    assert!(!analyze(input.as_bytes(), &stricter)?.passed);
    let undefined = Reference::parse(&TOY.replace("\"counts\": [0,1]", "\"counts\": [1,1]"))?;
    assert!(analyze(input.as_bytes(), &undefined).is_err());
    Ok(())
}

#[test]
fn same_events_require_exact_bins_and_flow_without_independence_assumption() -> Result<()> {
    let reference = Reference::parse(CMS_Z)?;
    let flow = || Cutflow {
        rows: 100000,
        opposite_sign: 63946,
        selected: 63946,
        underflow: 63277,
        in_range: 669,
        overflow: 0,
    };
    let mut counts = [60, 62, 57, 50, 55, 114, 185, 38, 23, 25];
    let report = compare(&reference, flow(), &counts)?;
    assert!(report.passed && report.statistics.is_none());
    assert!(report.bins.iter().all(|bin| bin.pull.is_none()));
    assert!(
        !compare(
            &reference,
            Cutflow {
                rows: 100001,
                ..flow()
            },
            &counts
        )?
        .passed
    );
    counts.swap(0, 1);
    let report = compare(&reference, flow(), &counts)?;
    assert!(!report.passed);
    assert_eq!(report.bins[0].difference, 2.);
    Ok(())
}

#[test]
fn rejects_bad_records_even_before_charge_selection() -> Result<()> {
    let reference = Reference::parse(TOY)?;
    for bad in [
        "0,3,0,4,3,1,1,5,3,0,-4,3,-1,1,0",
        "5,3,0,4,3,1,1,5,3,0,-4,3,-1,0,0",
        "5,3,0,4,3,NaN,1,5,3,0,-4,3,-1,1,0",
        "5,3,0,4,3,1,1,5,inf,0,-4,3,-1,1,0",
        "1e300,3,0,4,3,1,1,5,3,0,-4,3,-1,1,0",
        "5,30,0,4,3,1,1,5,3,0,-4,3,-1,1,0",
    ] {
        let input = format!("{HEADER}{PAIR}{bad}");
        let error = analyze(input.as_bytes(), &reference).err().unwrap();
        assert!(error.to_string().contains("record 2"));
    }
    let input = format!("{HEADER}{PAIR}");
    for bad in [
        input.replace("px1 ", "PX2"),
        input.replace("E1", "unused"),
        HEADER.to_owned(),
    ] {
        assert!(analyze(bad.as_bytes(), &reference).is_err());
    }
    Ok(())
}

#[test]
fn rejects_invalid_reference() {
    for bad in [
        TOY.replace("6,8,11", "6,6,11"),
        TOY.replace("6,8,11", "6,11"),
        TOY.replace("[0,1]", "[0,-1]"),
        TOY.replace("[0,1]", "[0,0]"),
        TOY.replace("[0,1]", "[0,1e999]"),
        TOY.replace("\"sigma\":[0,1]", "\"sigma\":[1]"),
        TOY.replace("min_pt_gev", "min_pt_mev"),
        CMS_Z.replace("63277", "63278"),
    ] {
        assert!(Reference::parse(&bad).is_err());
    }
}
