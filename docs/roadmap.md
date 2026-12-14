# Laboratory roadmap

## Implementation and evidence

The pilot covers all ten areas. The evidence below describes the scope of each check. Reproducing a published measurement from raw detector records and independent laboratory qualification remain open.

| Area | Implemented and checked | Remaining validation |
|---|---|---|
| 1 · [Reference spectrum](validation.md) | CMS Open Data record 700, pinned input hash, cutflow, JSON and SVG. All ten Z-window bins match the supplied mass reference. | This educational CSV shares events with its reference. A published raw-data analysis needs independent inputs and systematics. |
| 2 · [Event records](generator.md) | HepMC3 ASCII subset, unit handling, ancestry, weights and strict scaled sandbox conversion. | Extend coverage to other producer conventions and unsupported attributes. |
| 3 · [Generation](generator.md) | PYTHIA 8 dimuon fixture, 1,000 events; rate, multiplicity and muon pT regression before and after round-trip. | Independent process and tune validation. |
| 4 · [Optics](optics.md) | First-order magnets, longitudinal field slices, Gaussian envelopes, luminosity. Six stations checked against Xsuite. | Higher-order and coupled maps, measured machine fields. |
| 5 · [Detector](detector.md) | Geant4 step CSV interface, layer geometry, thresholds, efficiency and smearing, synthetic silicon response tests. | Measured calibration and external material-transport validation. |
| 6 · [Reconstruction](reconstruction.md) | Helix fits, beam-constrained vertices, pair mass, truth efficiency and bias by pT. Synthetic detector chain recovers 1.35726384 GeV. | Pattern recognition without supplied track IDs, displaced vertices and calibrated data. |
| 7 · [Uncertainty](uncertainty.md) | Fixed-time refinements, repeated seeds, paired sweeps, covariance and tolerance checks for scenarios. | Propagate correlated experimental errors through physical-unit workflows. |
| 8 · [Recovery](experiments.md) | Editable scenarios, exact solver checkpoints, input and binary hashes, replay tests. A 119 + 182 step stochastic split matches all 301 uninterrupted steps byte-for-byte. | Reproducibility across architectures or different builds is outside this guarantee. |
| 9 · [Visualization](../README.md#workspace) | Scalar legends, slices, scale bars, ID-linked selection, solver timeline, PNG sequences, linked hit/fit/truth report. | Exhaustive point and bin comparisons across all exports and devices. |
| 10 · [Performance and packaging](releases.md) | Dense, sparse and reactive 100k CPU benchmarks and [GPU plasma](compute.md) validation. Headless packaging workflow for Linux, macOS and Windows. | Sustained graphics frame profiling, native matrix runs and independent installation on laboratory hardware. |

## Original acceptance criteria

1. **Reference measurement.** Specify dataset identifiers, selections, bins, reference uncertainties and agreement criteria before comparing. Reproduce a published plot from raw inputs in CI.
2. **Physical units and event records.** Preserve GeV, mm, ns, frame, weights, signed PDG codes and ancestry in a HepMC3 or ROOT adapter. Round-trip a reference event and reject unsupported IDs in strict mode.
3. **Validated collision generation.** Use a versioned generator such as PYTHIA 8 through event files. Check rates, multiplicity and transverse momentum spectra against its reference run.
4. **Beam optics and field maps.** Represent bunch phase space, emittance, energy spread and magnet fields. Reproduce a reference Xsuite lattice's orbit and beam envelopes to agreed tolerances.
5. **Material and detector response.** Connect a documented Geant4 geometry and digitization chain. Compare energy deposition, resolution and hit efficiencies with calibration data.
6. **Reconstruction and analysis.** Fit tracks and vertices, match truth and reconstruct invariant mass from measurements. Publish efficiency, bias and resolution as functions of momentum.
7. **Numerical and statistical uncertainty.** Automate convergence scans, independent seeds and systematic variations. Report confidence intervals, covariance, failed tolerances and model limits with each comparison.
8. **Reproducible runs and recovery.** Archive commit, environment, input hashes, RNG state, IDs and counters. Verify that a checkpointed stochastic run matches an uninterrupted one on the same build.
9. **Linked scientific visualization.** Add calibrated legends, scale bars, orthogonal slices, event timelines, linked track picking, and synchronized truth/reconstruction views. Verify every selected point and plot bin against exported data. Add high-resolution cinematic sequence export using the same recorded states.
10. **Production performance and distribution.** Test sustained dense, sparse and reactive workloads at 100k and above, recording peak memory, rebuild latency and GPU frame times. Ship versioned builds after independent installation and reproduction on lab hardware.
