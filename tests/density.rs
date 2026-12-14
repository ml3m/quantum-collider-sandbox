use collider::{
    catalog::{ANTIPROTON, NUM_PARTICLES, PHOTON, PROTON},
    density::{cell, save},
    sim::World,
};
use glam::DVec3;
use std::{fs, path::PathBuf};

fn path() -> PathBuf {
    std::env::temp_dir().join(format!(
        "collider-density-{:016x}.csv",
        rand::random::<u64>()
    ))
}

#[test]
fn cell_includes_both_faces_and_assigns_internal_edges_to_the_upper_bin() {
    assert_eq!(cell(-DVec3::ONE, 1., 4), Some(0));
    assert_eq!(cell(DVec3::new(-0.5, 0., 0.5), 1., 4), Some(57));
    assert_eq!(cell(DVec3::ONE, 1., 1024), Some(1024_u32.pow(3) - 1));
    assert_eq!(cell(DVec3::ONE, 1., 1), Some(0));
    assert_eq!(cell(DVec3::X * 1_f64.next_up(), 1., 4), None);
    assert_eq!(cell(DVec3::new(0., f64::NAN, 0.), 1., 4), None);
    assert_eq!(cell(DVec3::ZERO, 0., 4), None);
    assert_eq!(cell(DVec3::ZERO, 1., 0), None);
    assert_eq!(cell(DVec3::ZERO, 1., u32::MAX), None);
}

#[test]
fn sparse_rows_have_centers_and_totals_in_x_fastest_order() -> anyhow::Result<()> {
    let mut w = World::new(Default::default(), 0);
    w.cfg.half = 2.;
    w.push(PROTON, DVec3::splat(2.), DVec3::Y);
    w.push(ANTIPROTON, DVec3::new(-2., 0., -2.), -DVec3::Z);
    w.push(PROTON, DVec3::new(2., -2., -2.), DVec3::X);
    w.push(PHOTON, DVec3::new(0., -1., -1.), DVec3::new(-1., 2., 3.));
    w.frozen[2] = true;
    w.push(PROTON, -3. * DVec3::X, DVec3::Y);

    let file = path();
    save(&file, &w, 2)?;
    let rows = csv::Reader::from_path(&file)?
        .deserialize::<[f64; 13]>()
        .collect::<Result<Vec<_>, _>>()?;
    fs::remove_file(file)?;
    assert_eq!(
        rows,
        [
            [1., 0., 0., 1., -1., -1., 2., 0.25, 1., 1., 0., 2., 3.],
            [0., 1., 0., -1., 1., -1., 1., 0.125, -1., 1., 0., 0., -1.],
            [1., 1., 1., 1., 1., 1., 1., 0.125, 1., 1., 0., 1., 0.],
        ]
    );
    Ok(())
}

#[test]
fn empty_export_has_a_header_and_cannot_be_overwritten() -> anyhow::Result<()> {
    let mut w = World::new(Default::default(), 0);
    let file = path().with_extension("CSV");
    save(&file, &w, 1024)?;
    w.push(PROTON, DVec3::ZERO, DVec3::ZERO);
    assert!(save(&file, &w, 1).is_err());
    let contents = fs::read_to_string(&file)?;
    fs::remove_file(file)?;
    assert_eq!(
        contents,
        "ix,iy,iz,x,y,z,count,number_density,charge,mass,px,py,pz\n"
    );
    Ok(())
}

#[test]
fn invalid_exports_leave_no_file() {
    let mut w = World::new(Default::default(), 0);
    w.push(PROTON, DVec3::ZERO, DVec3::ZERO);
    let file = path();
    let invalid = |w: &World, n| {
        assert!(save(&file, w, n).is_err());
        assert!(!file.exists());
    };
    assert!(save(&file.with_extension("h5"), &w, 4).is_err());
    invalid(&w, 0);
    invalid(&w, 1025);
    for half in [0., -1., f64::NAN, f64::INFINITY, 1e200, 1e-104] {
        w.cfg.half = half;
        invalid(&w, 2);
    }
    w.cfg.half = 1.;
    w.x[0].y = f64::NAN;
    invalid(&w, 2);
    w.x[0] = DVec3::ZERO;
    w.p[0].z = f64::INFINITY;
    invalid(&w, 2);
    w.p[0] = DVec3::ZERO;
    w.kind[0] = NUM_PARTICLES;
    invalid(&w, 2);
    w.kind.clear();
    invalid(&w, 2);
}
