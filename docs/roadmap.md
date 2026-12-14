# Laboratory roadmap

Initial target for a laboratory pilot: reproduce one published opposite-sign dimuon mass spectrum using a versioned public dataset. The following are proposed acceptance criteria, not achieved capabilities.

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
