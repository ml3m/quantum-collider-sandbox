//! HepMC3 event interchange and generator regression checks. See docs/generator.md.
mod hepmc;
mod spectrum;

use anyhow::{Context, Result, ensure};
use collider::{
    catalog, events,
    sim::{Config, World},
};
use hepmc::Event;
use spectrum::Spectrum;
use std::{
    fs::{self, File},
    io::{BufReader, BufWriter},
    path::PathBuf,
};

#[derive(clap::Args)]
pub struct Options {
    /// Uncompressed HepMC3 Asciiv3 file.
    input: PathBuf,
    /// Compare spectrum and rates against a reference JSON file.
    #[arg(long)]
    reference: Option<PathBuf>,
    /// Re-encode the full validated listing to a new HepMC3 file.
    #[arg(long)]
    round_trip: Option<PathBuf>,
    /// Print this event's physical record and ancestry as JSON (zero-based index).
    #[arg(long)]
    event: Option<u64>,
    /// Export the selected event's status-1 particles as a sandbox CSV or HDF5 file.
    #[arg(long, requires_all=["event", "length_per_mm", "momentum_per_gev"])]
    world: Option<PathBuf>,
    /// Simulation lengths per mm.
    #[arg(long, requires = "world")]
    length_per_mm: Option<f64>,
    /// Simulation momentum units per GeV/c (31.973667743683553 for proton mass units).
    #[arg(long, requires = "world")]
    momentum_per_gev: Option<f64>,
}

fn project(event: &Event, length: f64, momentum: f64) -> Result<World> {
    ensure!(
        [length, momentum].iter().all(|&x| x.is_finite() && x > 0.),
        "scales must be finite and positive"
    );
    let mut world = World::new(Config::default(), 42);
    for p in event.finals() {
        let kind = catalog::from_pdg(p.pdg).with_context(|| {
            format!(
                "event {} particle {}: unsupported signed PDG {}",
                event.number, p.id, p.pdg
            )
        })?;
        let x = p.production.xyz_mm * length;
        let momentum = p.p_gev * momentum;
        ensure!(
            x.is_finite() && momentum.length_squared().is_finite(),
            "scaled vector overflow for particle {}",
            p.id
        );
        ensure!(
            x.abs().max_element() <= world.cfg.half,
            "particle {} outside sandbox box, reduce --length-per-mm",
            p.id
        );
        world.push(kind, x, momentum);
    }
    ensure!(
        !world.is_empty(),
        "event {} has no final particles",
        event.number
    );
    Ok(world)
}

fn process(args: &Options, mut output: Option<BufWriter<File>>) -> Result<()> {
    let mut spectrum = Spectrum::new();
    let mut selected = None;
    let input = BufReader::new(File::open(&args.input)?);
    hepmc::read(input, |run, event| {
        if let Some(w) = &mut output {
            if spectrum.count() == 0 {
                hepmc::write_header(w, run)?;
            }
            hepmc::write_event(w, &event)?;
        }
        let index = spectrum.count();
        spectrum.add(&event)?;
        if args.event == Some(index) {
            selected = Some((serde_json::to_value(run)?, event));
        }
        Ok(())
    })?;
    if let Some(w) = &mut output {
        hepmc::write_footer(w)?;
    }
    if let Some(path) = &args.reference {
        let reference = serde_json::from_reader(BufReader::new(File::open(path)?))?;
        spectrum
            .check(&reference)
            .with_context(|| format!("comparing {}", path.display()))?;
    }
    let mut report = serde_json::to_value(spectrum)?;
    if let Some(index) = args.event {
        let (run, event) = selected.with_context(|| format!("missing event index {index}"))?;
        if let Some(path) = &args.world {
            let length = args.length_per_mm.context("missing --length-per-mm")?;
            let momentum = args
                .momentum_per_gev
                .context("missing --momentum-per-gev")?;
            let world = project(&event, length, momentum)?;
            let ids: Vec<_> = event.finals().map(|p| p.id).collect();
            report["world"] = serde_json::json!({"length_per_mm": length, "momentum_per_gev": momentum, "particle_id_by_world_id": ids});
            events::save(path, &world, &[])?;
        }
        report["run"] = run;
        report["event"] = serde_json::to_value(event)?;
    }
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

pub fn run(args: Options) -> Result<()> {
    let output = args
        .round_trip
        .as_ref()
        .map(File::create_new)
        .transpose()?
        .map(BufWriter::new);
    let result = process(&args, output);
    if result.is_err()
        && let Some(path) = args.round_trip
    {
        let _ = fs::remove_file(path);
    }
    result.with_context(|| format!("processing {}", args.input.display()))
}
