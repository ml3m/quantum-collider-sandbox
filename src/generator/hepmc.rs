//! One HepMC3 Asciiv3 listing. Keep compressed vertices in their original form.
use anyhow::{Context, Result, bail, ensure};
use glam::DVec3;
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashSet},
    io::{self, BufRead, Write},
};

pub const LIGHT_MM_NS: f64 = 299.792458;
const START: &str = "HepMC::Asciiv3-START_EVENT_LISTING";
const END: &str = "HepMC::Asciiv3-END_EVENT_LISTING";

#[derive(Default, Serialize)]
pub struct Run {
    version: String,
    records: Vec<String>,
    weight_names: Vec<String>,
    frame: Option<String>,
}

#[derive(Debug, Default, Clone, Copy, Serialize, PartialEq)]
pub struct Point {
    pub xyz_mm: DVec3,
    pub time_ns: f64,
    ct_mm: f64,
}

#[derive(Default, Clone, Copy, Serialize, PartialEq)]
struct VertexPosition {
    point: Point,
    explicit: bool,
}

#[derive(Serialize)]
pub struct Particle {
    pub id: i32,
    parent: i32,
    pub pdg: i32,
    pub p_gev: DVec3,
    energy_gev: f64,
    mass_gev: f64,
    pub status: i32,
    pub production: Point,
}

#[derive(Default, Serialize)]
struct Vertex {
    status: i32,
    incoming: Vec<i32>,
    position: VertexPosition,
    #[serde(skip)]
    before: usize,
}

#[derive(Default, Serialize)]
pub struct Event {
    pub number: i32,
    pub frame: Option<String>,
    units: String,
    origin: Point,
    origin_explicit: bool,
    pub weights: Vec<f64>,
    attributes: Vec<String>,
    pub cross_section_pb: Option<[f64; 2]>,
    // Positive keys represent implicit vertices keyed by their sole incoming particle.
    vertices: BTreeMap<i32, Vertex>,
    pub particles: Vec<Particle>,
}

fn finite(s: &str) -> Result<f64> {
    let x: f64 = s.parse()?;
    ensure!(x.is_finite(), "non-finite value {s}");
    Ok(x)
}

fn point(fields: &[&str], mm: f64) -> Result<Point> {
    if fields.is_empty() {
        return Ok(Point::default());
    }
    let ["@", x, y, z, ct] = fields else {
        bail!("expected @ x y z ct")
    };
    let xyz_mm = DVec3::new(finite(x)?, finite(y)?, finite(z)?) * mm;
    let ct_mm = finite(ct)? * mm;
    ensure!(xyz_mm.is_finite() && ct_mm.is_finite(), "position overflow");
    Ok(Point {
        xyz_mm,
        time_ns: ct_mm / LIGHT_MM_NS,
        ct_mm,
    })
}

fn scales(units: &str) -> Result<(f64, f64)> {
    match units {
        "GEV MM" => Ok((1., 1.)),
        "MEV MM" => Ok((0.001, 1.)),
        "GEV CM" => Ok((1., 10.)),
        "MEV CM" => Ok((0.001, 10.)),
        _ => bail!("unsupported HepMC units {units}"),
    }
}

fn names(s: &str) -> Result<Vec<String>> {
    ensure!(!s.is_empty(), "empty run weight names");
    let mut names = Vec::new();
    let mut name = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '|' => names.push(std::mem::take(&mut name)),
            '\\' => match chars.next() {
                Some('|') => name.push('|'),
                Some('\\') => name.push('\\'),
                _ => bail!("invalid escaped weight name"),
            },
            _ => name.push(c),
        }
    }
    names.push(name);
    Ok(names)
}

impl Event {
    pub fn finals(&self) -> impl Iterator<Item = &Particle> {
        self.particles.iter().filter(|p| p.status == 1)
    }

    fn parse(lines: &[String], run: &Run) -> Result<Self> {
        let header: Vec<_> = lines[0].split_whitespace().collect();
        let ["E", number, nv, np, rest @ ..] = header.as_slice() else {
            bail!("invalid E header")
        };
        let nv: usize = nv.parse()?;
        let np: usize = np.parse()?;
        ensure!(
            nv <= 2_000_000 && np <= 2_000_000,
            "event exceeds the 2000000 object limit"
        );
        let unit_line: Vec<_> = lines
            .get(1)
            .context("missing units")?
            .split_whitespace()
            .collect();
        let ["U", energy, length] = unit_line.as_slice() else {
            bail!("expected U after E")
        };
        let units = format!("{energy} {length}");
        let (gev, mm) = scales(&units)?;
        let mut event = Self {
            number: number.parse()?,
            frame: run.frame.clone(),
            units,
            origin: point(rest, mm)?,
            origin_explicit: !rest.is_empty(),
            ..Self::default()
        };
        let mut particle_ids = HashSet::with_capacity(np);
        for line in &lines[2..] {
            let fields: Vec<_> = line.split_whitespace().collect();
            match fields.as_slice() {
                ["W", values @ ..] => {
                    ensure!(
                        !values.is_empty() && event.weights.is_empty(),
                        "invalid W record"
                    );
                    event.weights = values.iter().map(|s| finite(s)).collect::<Result<_>>()?;
                }
                ["A", object, name, values @ ..] => {
                    let id: i32 = object.parse()?;
                    match (id, *name) {
                        (0, "frame") => event.frame = Some(values.join(" ")),
                        (0, "GenCrossSection") => {
                            ensure!(values.len() >= 2, "incomplete GenCrossSection");
                            event.cross_section_pb = Some([finite(values[0])?, finite(values[1])?]);
                        }
                        _ => {}
                    }
                    event.attributes.push(line.clone());
                }
                ["P", id, parent, pdg, px, py, pz, e, m, status] => {
                    let id: i32 = id.parse()?;
                    ensure!(
                        id > 0 && particle_ids.insert(id),
                        "invalid or duplicate particle ID {id}"
                    );
                    let parent: i32 = parent.parse()?;
                    if parent > 0 {
                        event.vertices.entry(parent).or_insert_with(|| Vertex {
                            incoming: vec![parent],
                            ..Vertex::default()
                        });
                    }
                    event.particles.push(Particle {
                        id,
                        parent,
                        pdg: pdg.parse()?,
                        status: status.parse()?,
                        p_gev: DVec3::new(finite(px)?, finite(py)?, finite(pz)?) * gev,
                        energy_gev: finite(e)? * gev,
                        mass_gev: finite(m)? * gev,
                        production: event.origin,
                    });
                }
                ["V", id, status, ..] => {
                    let id: i32 = id.parse()?;
                    ensure!(
                        id < 0 && !event.vertices.contains_key(&id),
                        "invalid or duplicate vertex ID {id}"
                    );
                    let (prefix, list) = line.split_once('[').context("missing [")?;
                    ensure!(prefix.split_whitespace().count() == 3, "invalid V prefix");
                    let (list, trailing) = list.split_once(']').context("missing ]")?;
                    let incoming = if list.trim().is_empty() {
                        vec![]
                    } else {
                        list.split(',')
                            .map(|p| p.trim().parse())
                            .collect::<Result<_, _>>()?
                    };
                    let vertex = Vertex {
                        status: status.parse()?,
                        incoming,
                        before: event.particles.len(),
                        position: VertexPosition {
                            point: point(&trailing.split_whitespace().collect::<Vec<_>>(), mm)?,
                            explicit: trailing.contains('@'),
                        },
                    };
                    ensure!(
                        event.vertices.insert(id, vertex).is_none(),
                        "duplicate vertex {id}"
                    );
                }
                _ => bail!("invalid event record {line}"),
            }
        }
        ensure!(
            event.vertices.len() == nv && event.particles.len() == np,
            "incorrect vertex or particle count"
        );
        for attribute in &event.attributes {
            let id: i32 = attribute
                .split_whitespace()
                .nth(1)
                .context("invalid attribute")?
                .parse()?;
            ensure!(
                if id == 0 {
                    true
                } else if id < 0 {
                    event.vertices.contains_key(&id)
                } else {
                    particle_ids.contains(&id)
                },
                "attribute references missing object {id}"
            );
        }
        ensure!(
            run.weight_names.is_empty() || event.weights.len() == run.weight_names.len(),
            "weight count mismatch"
        );
        event.resolve()?;
        Ok(event)
    }

    // Visit vertices only when all their incoming particles have a production point.
    // This checks the entire ancestry graph without recursing on deep shower chains.
    fn resolve(&mut self) -> Result<()> {
        let mut remaining = BTreeMap::new();
        let mut outgoing = BTreeMap::<i32, Vec<usize>>::new();
        let by_id: BTreeMap<_, _> = self
            .particles
            .iter()
            .enumerate()
            .map(|(i, p)| (p.id, i))
            .collect();
        let mut ends = vec![None; self.particles.len()];
        let mut ready = vec![0];
        for (&id, v) in &self.vertices {
            remaining.insert(id, v.incoming.len());
            if v.incoming.is_empty() {
                ready.push(id);
            }
            for &p in &v.incoming {
                let i = *by_id
                    .get(&p)
                    .with_context(|| format!("missing incoming particle {p}"))?;
                ensure!(
                    ends[i].replace(id).is_none(),
                    "multiple ends for particle {p}"
                );
            }
        }
        for (i, p) in self.particles.iter().enumerate() {
            ensure!(
                p.parent == 0 || self.vertices.contains_key(&p.parent),
                "particle {} has missing vertex {}",
                p.id,
                p.parent
            );
            outgoing.entry(p.parent).or_default().push(i);
        }
        let mut visited = 0;
        while let Some(id) = ready.pop() {
            let mut production = self.origin;
            if let Some(v) = self.vertices.get(&id) {
                if v.position.explicit {
                    production = v.position.point;
                } else if let Some(&p) = v.incoming.first() {
                    production = self.particles[by_id[&p]].production;
                }
            }
            for i in outgoing.remove(&id).unwrap_or_default() {
                visited += 1;
                self.particles[i].production = production;
                if let Some(end) = ends[i] {
                    let n = remaining.get_mut(&end).unwrap();
                    *n -= 1;
                    if *n == 0 {
                        ready.push(end);
                    }
                }
            }
        }
        ensure!(
            visited == self.particles.len(),
            "cycle in particle ancestry"
        );
        Ok(())
    }
}

/// Stream a single run, validating each event before exposing it to the caller.
pub fn read(
    mut reader: impl BufRead,
    mut visit: impl FnMut(&Run, Event) -> Result<()>,
) -> Result<()> {
    let mut run = Run::default();
    let mut block = Vec::new();
    let mut bytes = 0;
    let mut line = String::new();
    let mut started = false;
    let mut ended = false;
    loop {
        line.clear();
        let len = read_line_limited(&mut reader, &mut line, 1 << 20)?;
        if len == 0 {
            break;
        }
        let s = line.trim();
        if s.is_empty() {
            continue;
        }
        ensure!(!ended, "data after HepMC footer");
        if run.version.is_empty() {
            ensure!(
                s.starts_with("HepMC::Version 3."),
                "expected HepMC3 version"
            );
            run.version = s.to_owned();
        } else if !started {
            ensure!(s == START, "missing Asciiv3 header");
            started = true;
        } else {
            if s.starts_with("E ") || s == END {
                if !block.is_empty() {
                    let event = Event::parse(&block, &run)
                        .with_context(|| format!("parsing {}", block[0]))?;
                    visit(&run, event)?;
                    block.clear();
                } else {
                    ensure!(s != END, "no events");
                }
                bytes = 0;
                ended = s == END;
                if ended {
                    continue;
                }
            }
            bytes += len;
            ensure!(bytes <= 64 << 20, "run header or event exceeds 64 MiB");
            if !block.is_empty() || s.starts_with("E ") {
                block.push(s.to_owned());
            } else {
                if let Some(w) = s.strip_prefix("W ") {
                    ensure!(run.weight_names.is_empty(), "duplicate run W");
                    run.weight_names = names(w)?;
                } else if let Some(frame) = s.strip_prefix("A frame ") {
                    run.frame = Some(frame.to_owned());
                } else {
                    ensure!(
                        s.starts_with("T ") || s.starts_with("A "),
                        "invalid run record {s}"
                    );
                }
                run.records.push(s.to_owned());
            }
        }
    }
    ensure!(ended, "missing HepMC footer");
    Ok(())
}

fn read_line_limited(
    reader: &mut impl BufRead,
    line: &mut String,
    limit: usize,
) -> io::Result<usize> {
    let mut total = 0;
    loop {
        let buffer = reader.fill_buf()?;
        if buffer.is_empty() {
            return Ok(total);
        }
        let len = buffer
            .iter()
            .position(|&byte| byte == b'\n')
            .map_or(buffer.len(), |i| i + 1);
        if total + len > limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "HepMC line too long",
            ));
        }
        let chunk = std::str::from_utf8(&buffer[..len])
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        line.push_str(chunk);
        let has_newline = chunk.ends_with('\n');
        total += len;
        reader.consume(len);
        if has_newline {
            return Ok(total);
        }
    }
}

pub fn write_header(w: &mut impl Write, run: &Run) -> Result<()> {
    writeln!(w, "{}\n{START}", run.version)?;
    for record in &run.records {
        writeln!(w, "{record}")?;
    }
    Ok(())
}

pub fn write_event(w: &mut impl Write, event: &Event) -> Result<()> {
    let (gev, mm) = scales(&event.units)?;
    write!(
        w,
        "E {} {} {}",
        event.number,
        event.vertices.len(),
        event.particles.len()
    )?;
    if event.origin_explicit {
        write!(
            w,
            " @ {} {} {} {:e}",
            event.origin.xyz_mm.x / mm,
            event.origin.xyz_mm.y / mm,
            event.origin.xyz_mm.z / mm,
            event.origin.ct_mm / mm
        )?;
    }
    writeln!(w)?;
    writeln!(w, "U {}", event.units)?;
    if !event.weights.is_empty() {
        write!(w, "W")?;
        for weight in &event.weights {
            write!(w, " {weight:e}")?;
        }
        writeln!(w)?;
    }
    for record in &event.attributes {
        writeln!(w, "{record}")?;
    }
    let mut vertices: Vec<_> = event.vertices.range(..0).rev().collect();
    vertices.sort_by_key(|(_, v)| v.before);
    let mut vertices = vertices.into_iter().peekable();
    for i in 0..=event.particles.len() {
        while let Some((id, v)) = vertices.next_if(|(_, v)| v.before == i) {
            write!(w, "V {id} {} [", v.status)?;
            for (j, p) in v.incoming.iter().enumerate() {
                if j > 0 {
                    write!(w, ",")?;
                }
                write!(w, "{p}")?;
            }
            write!(w, "]")?;
            if v.position.explicit {
                write!(
                    w,
                    " @ {} {} {} {:e}",
                    v.position.point.xyz_mm.x / mm,
                    v.position.point.xyz_mm.y / mm,
                    v.position.point.xyz_mm.z / mm,
                    v.position.point.ct_mm / mm
                )?;
            }
            writeln!(w)?;
        }
        if let Some(p) = event.particles.get(i) {
            let [x, y, z] = (p.p_gev / gev).to_array();
            writeln!(
                w,
                "P {} {} {} {x:e} {y:e} {z:e} {:e} {:e} {}",
                p.id,
                p.parent,
                p.pdg,
                p.energy_gev / gev,
                p.mass_gev / gev,
                p.status
            )?;
        }
    }
    Ok(())
}

pub fn write_footer(w: &mut impl Write) -> Result<()> {
    writeln!(w, "{END}")?;
    w.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const TEST: &str = "HepMC::Version 3.02.05\nHepMC::Asciiv3-START_EVENT_LISTING\nW nominal|alt\\|name\nA frame ee_cm\nE 7 2 4 @ 10 20 30 299.792458\nU MEV CM\nW 2 -1\nP 10 0 11 0 0 0 500 0.511 4\nP 20 0 -11 0 0 0 -500 0.511 4\nV -42 0 [10,20] @ 0 0 0 0\nP 30 -42 23 0 0 0 1000 1000 2\nV -99 0 [30] @ 0 0 0 2.99792458\nP 40 -99 13 300 400 0 500 105 1\nHepMC::Asciiv3-END_EVENT_LISTING\n";

    #[test]
    fn parses_units_weights_ancestry_and_absolute_zero_position() {
        let mut events = Vec::new();
        read(Cursor::new(TEST), |run, event| {
            assert_eq!(run.weight_names, ["nominal", "alt|name"]);
            assert_eq!(event.frame.as_deref(), Some("ee_cm"));
            assert_eq!(event.weights, [2., -1.]);
            assert_eq!(event.particles[3].pdg, 13);
            assert!((event.particles[3].p_gev.x - 0.3).abs() < 1e-12);
            assert!((event.particles[3].p_gev.y - 0.4).abs() < 1e-12);
            assert!((event.particles[3].production.xyz_mm.length()).abs() < 1e-12);
            assert!((event.particles[3].production.time_ns - 0.1).abs() < 1e-12);
            assert!((event.origin.xyz_mm.x - 100.).abs() < 1e-12);
            assert!((event.origin.time_ns - 10.).abs() < 1e-12);
            assert_eq!(event.finals().count(), 1);
            events.push(event);
            Ok(())
        })
        .unwrap();
        let mut bytes = Vec::new();
        let run = Run {
            version: "HepMC::Version 3.02.05".into(),
            records: vec!["W nominal|alt name".into(), "A frame ee_cm".into()],
            ..Run::default()
        };
        write_header(&mut bytes, &run).unwrap();
        write_event(&mut bytes, &events[0]).unwrap();
        write_footer(&mut bytes).unwrap();
        read(Cursor::new(bytes), |_, round_trip| {
            assert_eq!(round_trip.number, 7);
            assert_eq!(round_trip.weights, [2., -1.]);
            assert_eq!(round_trip.vertices.len(), 2);
            assert_eq!(
                round_trip.particles[3].production,
                events[0].particles[3].production
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn accepts_sparse_particle_and_vertex_ids() {
        let input = TEST
            .replace("V -42", "V -142")
            .replace("P 30 -42", "P 30 -142")
            .replace("V -99", "V -199")
            .replace("P 40 -99", "P 40 -199");
        read(Cursor::new(input), |_, event| {
            assert!(event.vertices.contains_key(&-142));
            assert_eq!(event.particles[2].parent, -142);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn rejects_bad_footer_units_and_missing_parent() {
        for invalid in [
            TEST.replace(END, ""),
            TEST.replace("MEV CM", "TEV M"),
            TEST.replace("P 30 -42", "P 30 -404"),
        ] {
            assert!(read(Cursor::new(invalid), |_, _| Ok(())).is_err());
        }
    }
}
