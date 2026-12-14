# Check the CMS dimuon mass spectrum

`collider validation` streams muon pairs, reconstructs invariant mass, and compares the resulting counts to a reference histogram. The default check covers the Z peak in a CMS educational dataset. It tests the CSV reader, kinematics, selection and binning. It does not establish the sandbox's predictive accuracy or reproduce a published measurement from raw detector data.

## Reproduce the CERN check

From the repository root on Linux, download the full CSV into a temporary directory and check its SHA-256 before running. The command embeds [cms-z.json](../examples/validation/cms-z.json) by default.

```sh
set -e
cargo build --release --locked --no-default-features --bin collider
work=$(mktemp -d)
curl -fLsS https://opendata.cern.ch/record/700/files/MuRun2010B.csv -o "$work/MuRun2010B.csv"
printf '%s  %s\n' 47d09d16c01db9a45ce349c9730f032fdd22bf27980ecf524e7fb1fd84572cdb "$work/MuRun2010B.csv" | sha256sum -c -
target/release/collider validation --input "$work/MuRun2010B.csv" --output "$work/report.json" --plot "$work/spectrum.svg"
cat "$work/report.json"
```

The verified run had **100,000 pairs**, including 63,946 opposite-sign pairs. Of those, 63,277 fell below 60 GeV, 669 were in range and none reached 110 GeV. All ten bins matched exactly. The highest bin, [90, 95) GeV, held 185 pairs with estimated counting error √185 ≈ 13.6.

The report includes the reference, counts after each cut, bin contents, uncertainties, signed differences (observed minus reference) and `passed`. A failed criterion produces the report and exits nonzero. Malformed data, empty comparisons and undefined statistics are errors. Omit `--output` to write JSON to standard output. A named output must be a new file.

### Provenance and reference calculation

Thomas McCauley (2014), *Dimuon event information derived from the Run2010B public Mu dataset*, [CERN Open Data record 700](https://opendata.cern.ch/record/700), [DOI 10.7483/OPENDATA.CMS.CB8H.MFFA](https://doi.org/10.7483/OPENDATA.CMS.CB8H.MFFA), [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/). The [CERN metadata](https://opendata.cern.ch/api/records/700) lists 15,164,517 bytes and Adler-32 `19050705` for `MuRun2010B.csv`. Use the full file alone. The numbered files split the same data. CERN selected exactly two muons, at least one global muon, with pair mass between 2 and 110 GeV.

The bundled counts were derived from the supplied `M` column. Recreate them independently with the following command. The first three output fields are rows, opposite-sign pairs and underflow, followed by ten bin counts and overflow.

```sh
LC_ALL=C awk -F, 'NR > 1 && $11 != $20 {
  os++; m = $21 + 0
  if (m < 60) under++
  else if (m >= 110) over++
  else bins[int((m - 60) / 5)]++
} END {
  printf "%d %d %d", NR-1, os, under
  for (i=0; i<10; i++) printf " %d", bins[i]
  printf " %d\n", over
}' "$work/MuRun2010B.csv"
```

For `same_events`, every count and cutflow field must match exactly. Each bin gets the unit-weight counting error √N on each side. The measurements share events, so pulls and chi-square are `null`. The supplied and reconstructed masses may differ due to rounding. For example, run 146710 event 187751760 has `M = 5.00265` GeV and reconstructs to 4.99615 GeV. Exact agreement in the Z window does not imply agreement for every binning.

## Use another reference

Pass `--reference FILE` to set both the cuts and bins. The input requires a header and one pair per row. For each suffix `1` and `2`, supply `E`, `px`, `py`, `pz`, `pt` in GeV (c = 1), pseudorapidity `eta`, and integer charge `Q` of ±1. Names ignore ASCII case and surrounding whitespace. Extra columns including `M` are ignored. Rows carry unit weight. The reader checks all required data before applying cuts and retains only the current record and histogram.

1. Sum the two four-vectors and take `sqrt(E² − |p|²)` in GeV. A negative pair mass squared beyond floating-point roundoff is an error. The rounded track components need not individually satisfy a mass constraint.
2. Require opposite charges. Both supplied `pt` values must be at least `min_pt_gev`. Both absolute `eta` values must be at most `max_abs_eta` when set. `null` disables the eta cut.
3. Use increasing `edges_gev`, one more edge than `counts`. Each interval includes its lower edge and excludes its upper edge. Underflow and overflow are reported separately.

## Try an independent comparison offline

This synthetic input yields 25 and 49 entries after selection. The [toy reference](../examples/validation/toy.json) predicts 27 and 44 with errors 4 and 3. The resulting χ² is `4/41 + 25/58 ≈ 0.529` for two degrees of freedom. The example passes its limit of 1 per degree of freedom.

```sh
awk 'BEGIN {
  print "E1,px1,py1,pz1,pt1,eta1,Q1,E2,px2,py2,pz2,pt2,eta2,Q2"
  for (i=0; i<25; i++) print "40,40,0,0,40,0,1,40,-40,0,0,40,0,-1"
  for (i=0; i<49; i++) print "46,46,0,0,46,0,1,46,-46,0,0,46,0,-1"
}' | target/release/collider validation --input - --reference examples/validation/toy.json
cargo test --locked --no-default-features --bin collider validation::
```

Use `independent` for samples with sufficient counts, independent errors and fixed normalization. Supply one nonnegative reference error `sigma` per bin in count units. The pull is `(observed − reference) / hypot(√observed, sigma)`. The program sums squared pulls and counts one degree of freedom per contributing bin. A zero-variance bin contributes nothing when counts agree and raises an error otherwise. The comparison passes when χ²/dof ≤ `max_chi2_per_dof`. Choose the threshold and ensure consistent units, cuts and exposure before comparing. This diagonal approximation omits correlated systematic uncertainties, fitted parameters and low-count corrections.
