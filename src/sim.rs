//! Positions, momenta and fields in reduced units. See README for the Hamiltonian.
use crate::{
    catalog::species,
    neighbors::{BLOCK, List, image},
    reaction,
};
use glam::DVec3;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha12Rng;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

pub const C: f64 = 30.;
pub mod checkpoint;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub dt: f64,
    pub half: f64,
    pub periodic: bool,
    pub detector: bool,
    pub cutoff: f64,
    pub soft: f64,
    pub coulomb: f64,
    pub gravity: f64,
    pub strong: f64,
    pub range: f64,
    pub electric: DVec3,
    pub magnetic: DVec3,
    pub gm: f64,
    pub center: DVec3,
    pub drag: f64,
    pub reactions: bool,
    pub decays: bool,
    pub elastic: bool,
    pub relativistic: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            dt: 0.002,
            half: 12.,
            periodic: false,
            detector: false,
            cutoff: 10.,
            soft: 0.2,
            coulomb: 0.,
            gravity: 0.,
            strong: 0.,
            range: 0.5,
            electric: DVec3::ZERO,
            magnetic: DVec3::ZERO,
            gm: 0.,
            center: DVec3::ZERO,
            drag: 0.,
            reactions: false,
            decays: false,
            elastic: false,
            relativistic: true,
        }
    }
}
impl Config {
    pub fn radius(self) -> f64 {
        if self.periodic {
            self.cutoff.min(self.half)
        } else {
            self.cutoff
        }
    }
    fn pairs(self) -> bool {
        self.coulomb != 0. || self.gravity != 0. || self.strong != 0.
    }
}

#[derive(Default, Debug, Clone, Copy, Serialize)]
pub struct Stats {
    pub time: f64,
    pub count: usize,
    pub kinetic: f64,
    pub potential: f64,
    pub momentum: DVec3,
    pub charge: f64,
    pub pairs: usize,
    pub rebuilds: usize,
    pub max_speed: f64,
}
impl Stats {
    pub fn energy(self) -> f64 {
        self.kinetic + self.potential
    }
    pub fn row(self) -> [f64; 5] {
        [
            self.time,
            self.count as f64,
            self.kinetic,
            self.potential,
            self.charge,
        ]
    }
}
#[derive(Default, Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Counters {
    pub elastic: usize,
    pub decays: usize,
    pub annihilations: usize,
    pub inelastic: usize,
    pub hits: usize,
    pub detected_energy: f64,
    pub captures: usize,
}

#[derive(Default, Clone, Copy)]
struct Field {
    f: DVec3,
    u: f64,
    pairs: usize,
}

pub struct World {
    pub cfg: Config,
    pub time: f64,
    pub steps: u64,
    pub events: Counters,
    pub x: Vec<DVec3>,
    pub p: Vec<DVec3>,
    pub kind: Vec<usize>,
    pub frozen: Vec<bool>,
    pub id: Vec<u64>,
    pub flashes: Vec<(DVec3, f64)>,
    next_id: u64,
    rng: ChaCha12Rng,
    mass: Vec<f64>,
    charge: Vec<f64>,
    fields: Vec<Field>,
    cached: Option<Config>,
    neighbors: List,
    removed: Vec<bool>,
    products: Vec<(usize, DVec3, DVec3)>,
}

// E/c². The massless limit is also useful for freely streaming photons.
fn inertia(p: DVec3, m: f64, rel: bool) -> f64 {
    if rel || m == 0. {
        (m * m + p.length_squared() / (C * C)).sqrt()
    } else {
        m
    }
}
fn velocity(p: DVec3, m: f64, rel: bool) -> DVec3 {
    p / inertia(p, m, rel).max(f64::MIN_POSITIVE)
}

impl World {
    /// Wall time spent rebuilding neighbor lists since creation or restore.
    /// Timing is diagnostic only and is excluded from deterministic checkpoints.
    pub fn rebuild_time(&self) -> std::time::Duration {
        self.neighbors.rebuild_time
    }

    pub fn new(cfg: Config, seed: u64) -> Self {
        Self {
            cfg,
            time: 0.,
            steps: 0,
            events: Counters::default(),
            x: vec![],
            p: vec![],
            kind: vec![],
            frozen: vec![],
            id: vec![],
            flashes: vec![],
            next_id: 0,
            rng: ChaCha12Rng::seed_from_u64(seed),
            mass: vec![],
            charge: vec![],
            fields: vec![],
            cached: None,
            neighbors: List::default(),
            removed: vec![],
            products: vec![],
        }
    }
    pub fn len(&self) -> usize {
        self.x.len()
    }
    pub fn is_empty(&self) -> bool {
        self.x.is_empty()
    }
    pub fn velocity(&self, i: usize) -> DVec3 {
        velocity(self.p[i], self.mass[i], self.cfg.relativistic)
    }
    pub fn kinetic(&self, i: usize) -> f64 {
        let p = self.p[i];
        let m = self.mass[i];
        p.length_squared() / (m + inertia(p, m, self.cfg.relativistic)).max(f64::MIN_POSITIVE)
    }
    pub fn invalidate(&mut self) {
        self.cached = None;
        self.neighbors.invalidate();
    }
    /// Replace a particle by stable ID. Validate the full edit before changing any state.
    pub fn edit_particle(
        &mut self,
        id: u64,
        kind: usize,
        x: DVec3,
        p: DVec3,
        frozen: bool,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            kind < crate::catalog::NUM_PARTICLES,
            "Unknown particle species"
        );
        anyhow::ensure!(
            x.is_finite() && x.abs().max_element() <= self.cfg.half,
            "Position outside the box"
        );
        anyhow::ensure!(
            p.length_squared().is_finite() && (species(kind).mass > 0. || p.length_squared() > 0.),
            "Invalid momentum"
        );
        let i = self
            .id
            .iter()
            .position(|&k| k == id)
            .ok_or_else(|| anyhow::anyhow!("Particle is no longer present"))?;
        self.kind[i] = kind;
        self.mass[i] = species(kind).mass;
        self.charge[i] = species(kind).charge;
        self.x[i] = x;
        self.p[i] = p;
        self.frozen[i] = frozen;
        self.invalidate();
        Ok(())
    }
    pub fn push(&mut self, kind: usize, x: DVec3, p: DVec3) -> usize {
        let s = species(kind);
        self.x.push(x);
        self.p.push(p);
        self.kind.push(kind);
        self.id.push(self.next_id);
        self.next_id += 1;
        self.mass.push(s.mass);
        self.charge.push(s.charge);
        self.frozen.push(false);
        self.fields.push(Field::default());
        self.invalidate();
        self.len() - 1
    }
    pub fn add(&mut self, kind: usize, x: DVec3, v: DVec3) -> usize {
        let m = species(kind).mass;
        let p = if m == 0. {
            v.normalize_or(DVec3::X)
        } else if self.cfg.relativistic {
            assert!(
                v.length_squared() < C * C,
                "massive particle must have speed < c"
            );
            v * (m / (1. - v.length_squared() / (C * C)).sqrt())
        } else {
            v * m
        };
        self.push(kind, x, p)
    }
    fn remove(&mut self, i: usize) {
        self.x.swap_remove(i);
        self.p.swap_remove(i);
        self.kind.swap_remove(i);
        self.id.swap_remove(i);
        self.mass.swap_remove(i);
        self.charge.swap_remove(i);
        self.frozen.swap_remove(i);
        self.fields.swap_remove(i);
        self.invalidate();
    }
    pub fn resize(&mut self, n: usize) {
        while self.len() > n {
            self.remove(self.len() - 1)
        }
        while self.len() < n {
            let mut sample = || self.rng.random_range(-1.0..1.0);
            let x = DVec3::new(sample(), sample(), sample()) * self.cfg.half;
            let v = DVec3::new(sample(), sample(), sample());
            self.add(26 + self.len() % 2, x, v);
        }
    }
    pub fn stats(&mut self) -> Stats {
        self.try_stats().expect("unable to measure world")
    }
    /// Fallible measurement for user-supplied configurations.
    pub fn try_stats(&mut self) -> anyhow::Result<Stats> {
        self.forces()?;
        let mut s = Stats {
            time: self.time,
            count: self.len(),
            rebuilds: self.neighbors.rebuilds,
            ..Stats::default()
        };
        for i in 0..self.len() {
            s.kinetic += self.kinetic(i);
            s.potential += self.fields[i].u;
            s.momentum += self.p[i];
            s.charge += self.charge[i];
            s.pairs += self.fields[i].pairs;
            s.max_speed = s.max_speed.max(self.velocity(i).length());
        }
        s.pairs /= 2;
        Ok(s)
    }
    fn forces(&mut self) -> anyhow::Result<()> {
        let cfg = self.cfg;
        if self.cached == Some(cfg) {
            return Ok(());
        }
        let rc = cfg.radius();
        if cfg.pairs() || cfg.reactions || cfg.elastic {
            let contact = if cfg.elastic || cfg.reactions {
                (0..40).map(|k| 2. * species(k).radius).fold(0., f64::max)
            } else {
                0.
            };
            self.neighbors.ensure(
                &self.x,
                cfg.half,
                cfg.periodic,
                contact.max(if cfg.pairs() { rc } else { 0. }),
            )?;
        }
        let rc2 = rc * rc;
        let eps2 = cfg.soft * cfg.soft;
        let ic = 1. / (rc2 + eps2).sqrt();
        let ic3 = ic * ic * ic;
        let a = 1. / (cfg.range * cfg.range);
        let gc = cfg.strong * (-0.5 * rc2 * a).exp();
        let fill = |(b, out): (usize, &mut [Field])| {
            for (local, field) in out.iter_mut().enumerate() {
                let i = b * BLOCK + local;
                let x = self.x[i];
                let q = self.charge[i];
                let m = self.mass[i];
                let mut f = cfg.electric * q;
                let mut u = -f.dot(x);
                let mut pairs = 0;
                if cfg.gm != 0. {
                    let d = x - cfg.center;
                    let inv2 = 1. / (d.length_squared() + eps2);
                    let pot = -cfg.gm * m * inv2.sqrt();
                    f += d * (pot * inv2);
                    u += pot;
                }
                if cfg.pairs() {
                    for &j in self.neighbors.blocks[b].row(local) {
                        let j = j as usize;
                        let d = image(x - self.x[j], cfg.half, cfg.periodic);
                        let r2 = d.length_squared();
                        if r2 >= rc2 {
                            continue;
                        }
                        let k = cfg.coulomb * q * self.charge[j] - cfg.gravity * m * self.mass[j];
                        let inv = 1. / (r2 + eps2).sqrt();
                        let mut coef = k * (inv * inv * inv - ic3);
                        let mut pot = k * (inv - ic + 0.5 * (r2 - rc2) * ic3);
                        if cfg.strong != 0. && m > 0. && self.mass[j] > 0. {
                            let g = cfg.strong * (-0.5 * r2 * a).exp();
                            coef -= (g - gc) * a;
                            pot += gc - g - 0.5 * (r2 - rc2) * gc * a;
                        }
                        f += d * coef;
                        u += 0.5 * pot;
                        pairs += 1;
                    }
                }
                *field = Field { f, u, pairs };
            }
        };
        if self.len() >= 4096 {
            self.fields.par_chunks_mut(BLOCK).enumerate().for_each(fill)
        } else {
            self.fields.chunks_mut(BLOCK).enumerate().for_each(fill)
        }
        self.cached = Some(cfg);
        Ok(())
    }

    pub fn step(&mut self) {
        self.try_step().expect("unable to integrate world");
    }
    /// Reset or reload the world after a failed drift. A rejected force
    /// rebuild can occur partway through a step.
    pub fn try_step(&mut self) -> anyhow::Result<()> {
        // Limit travel per contact check. This resolves fast head-on passes,
        // though arbitrarily grazing impacts still require refinement.
        let dt = self.cfg.dt;
        let checks = if self.cfg.elastic || self.cfg.reactions {
            let vmax = if self.cfg.relativistic {
                C
            } else {
                (0..self.len())
                    .map(|i| self.velocity(i).length())
                    .fold(0., f64::max)
            };
            (vmax * dt / 0.025).ceil().clamp(1., 4096.) as usize
        } else {
            1
        };
        for _ in 0..checks {
            self.advance(dt / checks as f64)?;
        }
        self.steps += 1;
        self.time += dt;
        Ok(())
    }
    fn advance(&mut self, dt: f64) -> anyhow::Result<()> {
        self.forces()?;
        let c = self.cfg;
        let h = dt * 0.5;
        let magnet = c.magnetic != DVec3::ZERO;
        let drag = (-h * c.drag).exp();
        let mut lost = false;
        self.removed.resize(self.len(), false);
        self.removed.fill(false);
        for i in 0..self.len() {
            if self.frozen[i] {
                continue;
            }
            let mut p = self.p[i] * drag + self.fields[i].f * h;
            let m = self.mass[i];
            let v = velocity(p, m, c.relativistic);
            if magnet && self.charge[i] != 0. {
                // Symmetric half drifts around a Boris rotation. |p| is invariant.
                let t = c.magnetic * (h * self.charge[i] / inertia(p, m, c.relativistic));
                p += (p + p.cross(t)).cross(t) * (2. / (1. + t.length_squared()));
                self.x[i] += (v + velocity(p, m, c.relativistic)) * h;
            } else {
                self.x[i] += v * dt;
            }
            let x = &mut self.x[i];
            if x.abs().max_element() > c.half {
                if c.detector {
                    self.events.hits += 1;
                    self.p[i] = p;
                    self.events.detected_energy += self.kinetic(i);
                    self.removed[i] = true;
                    lost = true;
                    continue;
                }
                for k in 0..3 {
                    if x[k].abs() > c.half {
                        let y = (x[k] + c.half).rem_euclid(4. * c.half);
                        if c.periodic {
                            x[k] = y.rem_euclid(2. * c.half) - c.half
                        } else if y > 2. * c.half {
                            x[k] = 3. * c.half - y;
                            p[k] = -p[k]
                        } else {
                            x[k] = y - c.half
                        }
                    }
                }
            }
            if c.gm > 0. && x.distance_squared(c.center) < (2. * c.gm / (C * C)).powi(2) {
                self.events.captures += 1;
                self.removed[i] = true;
                lost = true;
            }
            self.p[i] = p;
        }
        if lost {
            self.compact();
            self.removed.truncate(self.len());
            self.removed.fill(false);
        }
        self.cached = None;
        self.forces()?;
        for i in 0..self.len() {
            if !self.frozen[i] {
                self.p[i] = (self.p[i] + self.fields[i].f * h) * drag;
            }
        }
        self.flashes.retain_mut(|(_, life)| {
            *life -= 5. * dt;
            *life > 0.
        });
        if c.elastic || c.reactions || c.decays {
            self.contacts(dt);
        }
        Ok(())
    }
    fn compact(&mut self) {
        for i in (0..self.len()).rev() {
            if self.removed[i] {
                self.remove(i)
            }
        }
    }
    fn contacts(&mut self, dt: f64) {
        let c = self.cfg;
        for i in 0..self.len() {
            if self.removed[i] || self.frozen[i] {
                continue;
            }
            if c.decays
                && c.relativistic
                && let Some(children) = reaction::decay(self.kind[i], self.p[i], dt, &mut self.rng)
            {
                self.events.decays += 1;
                self.removed[i] = true;
                self.products
                    .extend(children.into_iter().map(|(k, p)| (k, self.x[i], p)));
                continue;
            }
            if !c.elastic && !c.reactions {
                continue;
            }
            for &j in self.neighbors.blocks[i / BLOCK].row(i % BLOCK) {
                let j = j as usize;
                if j <= i || self.removed[j] || self.frozen[j] {
                    continue;
                }
                let d = image(self.x[i] - self.x[j], c.half, c.periodic);
                let (a, b) = (self.kind[i], self.kind[j]);
                if d.length_squared() > (species(a).radius + species(b).radius).powi(2) {
                    continue;
                }
                let relative = self.velocity(i) - self.velocity(j);
                if d.dot(relative) <= 0.
                    && c.reactions
                    && c.relativistic
                    && let Some(children) =
                        reaction::collide(a, b, self.p[i], self.p[j], &mut self.rng)
                {
                    if species(a).lepton_num != 0 || species(a).baryon_num != 0 {
                        self.events.annihilations += 1
                    } else {
                        self.events.inelastic += 1
                    }
                    self.removed[i] = true;
                    self.removed[j] = true;
                    let mut center = self.x[i] - 0.5 * d;
                    if c.periodic {
                        center = image(center, c.half, true)
                    }
                    self.flashes.push((center, 1.));
                    self.products
                        .extend(children.into_iter().map(|(k, p)| (k, center, p)));
                    break;
                }
                if c.elastic && self.mass[i] > 0. && self.mass[j] > 0. {
                    let n = d.normalize_or(-relative.normalize_or_zero());
                    let impulse = if c.relativistic {
                        crate::elastic::impulse(self.p[i], self.p[j], self.mass[i], self.mass[j], n)
                    } else {
                        -2. * n.dot(relative) / (self.mass[i].recip() + self.mass[j].recip())
                    };
                    if impulse <= 0. {
                        continue;
                    }
                    self.p[i] += n * impulse;
                    self.p[j] -= n * impulse;
                    self.events.elastic += 1;
                }
            }
        }
        if !self.products.is_empty() {
            self.compact();
            while let Some((k, x, p)) = self.products.pop() {
                self.push(k, x, p);
            }
        }
    }
}

/// Constant number density of 1 per cubic unit. Equal masses and opposite charges.
pub fn plasma(n: usize, seed: u64) -> World {
    let cfg = Config {
        half: 0.5 * (n as f64).cbrt().max(4.),
        periodic: true,
        cutoff: 1.5,
        coulomb: 0.25,
        soft: 0.25,
        ..Config::default()
    };
    let mut w = World::new(cfg, seed);
    w.resize(n);
    w
}
