//! Simulate particle trajectories, collisions and decays in a three-dimensional box.
//!
//! Start with a seeded [demo](demo::Demo), build a [world](sim::World) from
//! individual particles, or [load an event](events::load) from CSV or, with
//! the `hdf5` feature, HDF5. The examples run with default features disabled.
//!
//! # Measure a head-on encounter
//!
//! In the minimal demo two protons approach each other at equal speeds.
//! Their repulsion converts kinetic energy into potential energy while their
//! total momentum stays zero. Sample the same world before and after 100
//! [steps](sim::World::step), each lasting [`dt`](sim::Config::dt).
//!
//! ```
//! use collider::demo::Demo;
//!
//! let mut world = Demo::Minimal.build(42, None);
//! let initial = world.stats();
//! for _ in 0..100 {
//!     world.step();
//! }
//! let current = world.stats();
//! assert!(current.kinetic < initial.kinetic);
//! assert!(current.potential > initial.potential);
//! assert!(current.momentum.length() < 1e-12);
//! ```
//!
//! # Supply initial conditions
//!
//! Use [catalog kinds](catalog) such as [`catalog::PROTON`] or look up a signed
//! PDG code with [`catalog::from_pdg`]. [`sim::World::add`] takes a velocity.
//! For a massless particle it uses only the direction and assigns unit momentum.
//! Use [`sim::World::push`] to set momentum explicitly.
//!
//! ```
//! use collider::catalog::PHOTON;
//! use collider::sim::{C, Config, World};
//! use glam::DVec3;
//!
//! let mut world = World::new(Config::default(), 42);
//! let i = world.push(PHOTON, DVec3::ZERO, 2.0 * DVec3::X);
//! assert!((world.velocity(i).length() - C).abs() < 1e-12);
//! assert!((world.kinetic(i) - 2.0 * C).abs() < 1e-12);
//! ```
//!
//! Removals can change array indices. Track a particle across steps by its
//! [`id`](sim::World::id). After editing positions directly, call
//! [`sim::World::invalidate`] before stepping or sampling forces.
//!
//! # Units and interpretation
//!
//! Mass is measured in proton masses, charge in elementary charges and speed
//! in simulation lengths per simulation time unit. The speed of light is
//! [`sim::C`] = 30. With the default relativistic dynamics, massive particles
//! must start below this speed. Momentum has units of mass times speed.
//! [`sim::Stats::energy`] sums kinetic and potential energy in units of mass
//! times speed squared. It excludes rest energy, which can change during a
//! [reaction]. Drag and particle loss can also change the sum.
//!
//! The sandbox uses softened, finite-range pair forces and simplified reaction
//! channels. It provides no calibrated cross sections for predicting event rates.
//!
#![doc = include_str!("../docs/guide.md")]

pub mod catalog;
pub mod demo;
pub mod density;
mod elastic;
pub mod events;
mod neighbors;
pub mod reaction;
pub mod sim;
