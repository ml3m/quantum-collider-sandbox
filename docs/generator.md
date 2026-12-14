# HepMC3 generator interchange

`collider generator INPUT.hepmc` reads one uncompressed HepMC3 Asciiv3 listing
as a stream of events. Run tools, attributes, event weights, signed PDG codes,
particle statuses, compressed vertices, and ancestry are retained in each
event report. The input must end with `HepMC::Asciiv3-END_EVENT_LISTING`.
Particle/vertex IDs and references are checked; events are limited to two
million objects and 64 MiB. Supported momentum/length units are GeV or MeV
and mm or cm. Four-position `ct` is converted to ns using
`c = 299.792458 mm/ns`; unset positions inherit from the first incoming
particle, then from the event origin.

## Generate and check the fixed PYTHIA sample

The committed sample is generated with PYTHIA 8.318.3, pyhepmc 2.16.1,
NumPy 2.5.5, and seed 314159. The run card enables the electroweak
`e+e- -> gamma*/Z -> mu+mu-` channel at `sqrt(s) = 91.1876 GeV`. Exactly
1,000 accepted events are written. The settings, package versions, attempt
and failure counts, and SHA-256 of the HepMC file are in
[`examples/generator/manifest.json`](../examples/generator/manifest.json).
Native PYTHIA final-state rates, multiplicities, muon pT bins, sum of weights,
sum of squared weights, and cross section/error are in
[`examples/generator/reference.json`](../examples/generator/reference.json).
The cross section is a PYTHIA running estimate (not a sum over events).

With `uv` installed, regenerate an independent 1,000-event run:

```sh
uv run examples/generator/pythia.py /tmp/qcs-generator-run
```

Check the committed HepMC sample against its reference and write JSON:

```sh
cargo run --no-default-features -- generator examples/generator/dimuon.hepmc \
  --event 0
```

The reference contains 1,000 events, so compare it with the complete checked-in
listing (or a regenerated run), not the one-event inspection fixture:

```sh
cargo run --no-default-features -- generator examples/generator/events.hepmc \
  --reference examples/generator/reference.json
```

The sample is a single event from the same seeded run. Round-trip the complete
listing and read it independently with pyhepmc:

```sh
cargo run --no-default-features -- generator /tmp/qcs-generator-run/events.hepmc \
  --round-trip /tmp/qcs-round-trip.hepmc
uv run --with pyhepmc python -c 'import pyhepmc; f=pyhepmc.open("/tmp/qcs-round-trip.hepmc"); print(sum(1 for _ in f))'
```

Spectrum checks use final-state (`status == 1`) particle multiplicity and
inclusive muon `pT = hypot(px,py)` in GeV/c. Half-open bins start at
`[0,10,20,30,40,50,60,80,120]` GeV/c (last bin extends to infinity); exact
entry counts, sumw and sumw2 are compared to the reference. The HepMC3
`GenCrossSection` value and error are compared with serialization-rounding
tolerance. These checks validate generator serialization and analysis, not
agreement with a measured cross section.

## Inspect physical records and project one event into World

Select an event by zero-based input order to print its full parsed record:

```sh
cargo run --no-default-features -- generator examples/generator/dimuon.hepmc --event 0
```

Status-1 particles can be projected into a sandbox CSV/HDF5 event file with
explicit scales. Sandbox momenta are in reduced mass-times-speed units and
positions use the simulation length unit. For a one-femtometre simulation
length unit, use `length/mm = 1e-12`; for GeV/c use
`momentum/GeV = 30*1000/938.27208816 = 31.9736677437`. The default world is
centred at the origin with half-width 12, so reduce the position scale if
needed.

```sh
cargo run --no-default-features -- generator examples/generator/dimuon.hepmc \
  --event 0 --world /tmp/qcs-world.csv \
  --length-per-mm 1e-12 --momentum-per-gev 31.973667743683553
```

Projection is intentionally strict: every selected signed PDG ID must map
exactly through the built-in catalog; unsupported particles fail rather than
being aliased to protons. World particle IDs are assigned in output order and
the JSON report includes the corresponding HepMC particle-ID vector. The
export is an initial-state mapping at each particle's production position,
not physical transport; energies, times, weights and ancestry remain in the
JSON event record.
