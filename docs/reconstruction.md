# Track reconstruction

The `reconstruction` subcommand fits truth-associated detector hits in a uniform
axial magnetic field. Run, from the repository root:

```sh
cargo run --no-default-features -- reconstruction \
  --hits examples/reconstruction/hits.csv --bz 2 \
  --truth examples/reconstruction/truth.csv --output reconstruction.json --display event.html
```

Open `event.html` offline. Select an event and click a track, hit or momentum marker to link the transverse fit, layer measurements and truth/reconstructed pT. Truth-only tracks remain selectable. Truth has no spatial coordinates; the arc is a fit to the measured hits. The HTML embeds all events, so use a small input for interactive inspection.

The hit CSV has the exact header `event,track,layer,x,y,z,energy,time`;
coordinates are mm, energy deposits are GeV and time is ns. Each row is one
layer crossing. Event, track and layer IDs are nonnegative integers, every
`(event,track,layer)` is unique, and numeric fields must be finite. Energy
deposits must be nonnegative. Energy is validated but does not determine a
track's momentum or particle identity. A track needs three or more distinct
transverse positions and strictly increasing, unambiguous times.

The fitter sorts by time, fits a circle using an algebraic seed and geometric
Gauss-Newton refinement, then unwraps consecutive angles (each turn must be
under pi) and fits z linearly against transverse arc length. The JSON reports
per-hit radial and longitudinal residuals and their in-fit RMS values. This
minimal model assumes one outward crossing per layer, correctly associated
hits, and a uniform solenoid with `Bz` in tesla. It does not estimate detector
uncertainty; in-fit residuals are not independent resolution measurements.

With right-handed `q v × B`, inferred charge is
`q/e = -sign(turn) sign(Bz)`. Transverse momentum is
`pT = 0.000299792458 |Bz| R` GeV/c for radius `R` in mm; the fitted z slope
sets longitudinal momentum. At zero field the geometric fit remains available,
but charge and momentum are JSON `null` and no mass candidates are made. No hit
particle ID is available: opposite-charge pairs use the same mass hypothesis,
defaulting to the muon mass. Their invariant mass uses fitted momenta and a
stable expression for highly boosted tracks.

For each event with at least two tracks whose circles have a defined beam-axis
approach, the prompt vertex is `(0,0,mean(z_at_beam))`; the report includes its
z spread and the RMS transverse miss of the track circles. Circles centered on
the beam axis have no preferred beam approach and do not contribute to the
vertex. This is a beam-constrained prompt vertex, not a displaced-vertex fit.
Opposite-charge pairs of successful same-event fits are listed once.

Optional truth CSV has exact header `event,track,pt_gev`. It is the eligible
track roster, including tracks lost before the first hit; IDs must match the
hit association and truth pT must be finite and positive. The report gives
observed fit counts, truth efficiencies with 95% Wilson intervals, and pT-binned
relative bias and sample resolution. Empty fractions and resolutions with
fewer than two matched tracks are JSON `null`. This is a supplied-ID validation,
not detector pattern recognition. Without a truth roster, only successful fits
over observed hit groups can be counted.

The synthetic example contains two opposite-charge helices, each with
`pT=0.599584916 GeV/c` and `pz=0.299792458 GeV/c`, produced at
`(0,0,7 mm)`. At `Bz=2 T`, it reconstructs a dimuon candidate near
`1.3572638383 GeV/c²`.
