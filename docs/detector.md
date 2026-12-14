# Detector step digitization

The detector module replays recorded Geant4 energy deposits through a small,
versioned response model. It keeps physical detector coordinates and energies
separate from the sandbox's reduced-unit particle dynamics. Geant4 supplies
material transport; this command does not simulate particles or infer energy
loss. Each run consumes one step CSV and writes one hit CSV.

## Geant4 input

Use the following CSV header in the given order.

```text
event,track,layer,x_mm,y_mm,z_mm,edep_GeV,time_ns
```

Use unsigned 64-bit event and track IDs and the sensitive volume's unsigned 32-bit layer copy
number. Export world-coordinate positions in mm, `GetTotalEnergyDeposit()` in
GeV, and pre-step global time in ns. This example assumes that
`G4VSensitiveDetector::ProcessHits` has access to the event ID and a CSV stream.

```cpp
const auto* pre = step->GetPreStepPoint();
const auto* touchable = pre->GetTouchable();
const auto id = touchable->GetCopyNumber();
const auto position = (pre->GetPosition() + step->GetPostStepPoint()->GetPosition()) / 2.;
csv << eventId << ',' << step->GetTrack()->GetTrackID() << ',' << id << ','
    << position.x() / mm << ',' << position.y() / mm << ',' << position.z() / mm << ','
    << step->GetTotalEnergyDeposit() / GeV << ',' << pre->GetGlobalTime() / ns << '\n';
```

The step midpoint approximates the deposit position. If a
nested geometry reuses copy numbers, map the full touchable path to unique
stable layer IDs before export. Keep a run to one CSV so IDs remain unambiguous.
Record the Geant4 release, physics list, production cuts, geometry revision,
transport seed, input hash, and calibration provenance with the run, alongside
the exported step file. The versioned response JSON records calibration
provenance; do not edit it after the run. Geant4's internal energy unit is MeV;
divide by `GeV` exactly once in the adapter. Never reapply stopping power to
`GetTotalEnergyDeposit()`.

## Geometry and calibration

The strict JSON schema has version `1`, a nonempty provenance note, and a
nonempty list of sensitive layers. Each layer has a unique integer `id`,
material label, world-frame `center_mm`, full `size_mm`, and a `response` object.
All triples follow the x, y, z order in the same right-handed frame.

| Response field | Meaning |
| --- | --- |
| `efficiency` | Intrinsic crossing acceptance, from 0 to 1 |
| `gain` | Positive multiplier on summed deposited energy |
| `noise_gev` | Additive Gaussian energy width in GeV |
| `fractional_resolution` | Gaussian energy width as a fraction of signal |
| `threshold_gev` | Keep positive measured energy at or above this threshold |
| `sigma_mm` | Independent Gaussian world-coordinate widths |
| `sigma_ns` | Gaussian timing width in ns |

All inputs must be finite. Widths, threshold and deposits must be nonnegative.
Layer dimensions and gain must be positive. Axis-aligned layer boxes cannot
overlap. Step midpoints must fall within their declared box. Touching faces
are allowed. A calibration should identify its source, run conditions,
selection, and uncertainty. The illustrative response in `silicon.json` must
not be treated as an experiment's measured efficiency or resolution.

## Crossing and digitization model

This minimal truth-associated model assumes at most one crossing per
event/track/layer. It groups positive step deposits by that key, sums energy,
uses the deposit-weighted position, and takes the earliest step time. This
combines transport substeps before efficiency and threshold decisions. If a
track re-enters a layer, add a crossing ID or define a documented time window
before using this approximation. It does not model shared channels, pileup,
electronics shaping, or noise-only channels; noise contributes to a deposited
signal only. Measured positions and times are unclipped and can fall outside
the active volume or before the crossing time.

For each group in stable key order, a seeded RNG applies intrinsic efficiency,
then measures energy with mean `gain * deposit` and width
`hypot(noise, fractional_resolution * mean)`. Nonpositive readings and positive
readings below threshold are discarded. Accepted hits receive independent
Gaussian position and time smearing. The seed belongs to digitization and is
separate from the Geant4 transport seed. Output rows are ordered by
event/track/layer. The exact output columns are
`event,track,layer,x,y,z,energy,time`, in mm, GeV, and ns. A header-only input
or a run with zero survivors still produces the hit header. Output files must be
new. Use the same build, step order, configuration and seed for exact replay.

Standard output reports JSON with seed, provenance, and per-layer `crossings`,
`hits`, `deposited_gev` and `measured_gev`. The ratio `hits / crossings` measures
acceptance conditional on a positive deposit. To measure full efficiency, count
all independent fiducial crossings including misses. For calibration, compare
raw deposits, hit fractions, and measured residual means and widths to matching
reference samples with uncertainties, separating layers and incidence angles.
Estimate gain and widths well above threshold to avoid truncation bias.

## Run the examples

Run the synthetic silicon example from the repository root.

```sh
out=$(mktemp -d)
cargo run --no-default-features -- detector \
  --config examples/detector/silicon.json \
  --steps examples/detector/silicon.csv \
  --output "$out/silicon-hits.csv" --seed 42
cat "$out/silicon-hits.csv"
```

The first silicon crossing uses a normal-incidence minimum-ionizing scale.
The PDG value of 3.876 MeV/cm times 0.030 cm is about 0.00011628 GeV.
Two equal steps of 0.00005814 GeV are combined before applying the 0.0001 GeV
threshold. Expect the first hit at `(0, 0, 10)` mm at 1 ns with 0.00011628 GeV.
The second layer shows illustrative nonzero response widths.

`curved.csv` gives two six-layer, oppositely curved trajectories in a synthetic
2 T axial field. It uses the reconstruction reference's circle radius of
1000 mm, longitudinal slopes of ±0.5 and opposite charge signs. Generate the
hits and fit them with the included truth roster.

```sh
out=$(mktemp -d)
cargo run --no-default-features -- detector \
  --config examples/detector/curved.json --steps examples/detector/curved.csv \
  --output "$out/curved-hits.csv"
cargo run --no-default-features -- reconstruction \
  --hits "$out/curved-hits.csv" --bz 2 \
  --truth examples/detector/truth.csv
```

For signs `d = ±1` and angles `t = 0.1, 0.2, …, 0.6` radians, the hit positions
are `(d 1000 sin t, 1000 (cos t − 1), 7 + d 500 t)` mm. Expect 12 hits, two
tracks with transverse momentum 0.599584916 GeV/c each and a beam-axis vertex
at z = 7 mm. The synthetic samples check interchange and numerical response.
Validation against measured detector data remains separate.

## Focused checks

Detector unit tests cover combined threshold response, seeded replay, event and
track isolation, invalid configuration and step rejection, statistical checks
of efficiency and calibrated Gaussian widths, and preservation of the curved
reference hits. Run the focused tests with Cargo.

```sh
cargo test --no-default-features detector::
```

The silicon reference scale comes from the [PDG silicon material
table](https://pdg.lbl.gov/2024/AtomicNuclearProperties/HTML/silicon_Si.html).
Geant4 transport, sensitive detector guidance and digitization concepts are
documented in its [unit system](https://geant4.web.cern.ch/documentation/dev/bfad_html/ForApplicationDevelopers/Fundamentals/unitSystem.html)
and [digitization guide](https://geant4.web.cern.ch/documentation/dev/bfad_html/ForApplicationDevelopers/Detector/digitization.html).
