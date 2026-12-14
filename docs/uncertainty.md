# Numerical and statistical uncertainty

The `uncertainty` subcommand runs the same versioned experiment at three
timesteps, `dt`, `dt/2`, and `dt/4`, while keeping the elapsed time fixed. It
also repeats each level for independent seeds and can run matched parameter
sweeps.

```sh
cargo run --locked --release --no-default-features -- uncertainty \
  --experiment examples/uncertainty/ensemble.json \
  --seeds 11,22,33,44 \
  --observables kinetic,potential,energy,px,py,pz \
  --sweep soft=0.20,0.25,0.30 \
  --output uncertainty.json
```

The input is the existing versioned experiment format. A version-1 manifest
uses `demo`; a version-2 preset manifest uses `preset`. An explicit `.qcs`
keeps initial particles and hold flags fixed and varies the stochastic solver stream. The simulator rebuilds
every seed from step zero, so the seed controls both initial random draws and
later stochastic events. Duplicate seeds are rejected.

## Report contents

The JSON report contains:

- endpoint vectors, means, sample covariance, covariance of the mean, standard
  errors, and marginal 95% Student intervals for every seed ensemble;
- paired medium-minus-coarse and fine-minus-medium changes;
- a refinement order estimate `p = log2(|a-b|/|b-c|)` and the second-order
  fine-error estimate `|b-c|/3` when the changes shrink consistently;
- per-seed paired shifts for every sweep value and each setting's effective
  periodic cutoff, `min(cutoff, half)`;
- central slopes when a symmetric pair of settings brackets the baseline;
- tolerance results and explicit statuses for unresolved, oscillating,
  non-shrinking, event-sensitive, and other-order comparisons;
- model limits and the reduced-unit labels for selected observables.

With one seed, sampling covariance and confidence intervals are omitted. A
zero observed spread is reported as zero rather than treated as evidence that
the model has no uncertainty. Use `--strict` to return an error when any
fine-versus-medium change exceeds `--atol + --rtol * abs(fine_mean)`.

Supported observables are `kinetic`, `potential`, `energy`, `px`, `py`, `pz`,
`count`, `max-speed`, `charge`, `hits`, `decays`, `elastic`, `annihilations`,
and `inelastic`. Sweeps currently support the scalar configuration fields
`soft`, `cutoff`, `range`, `half`, `coulomb`, `gravity`, `strong`, `gm`, and
`drag`; values are comma-separated and each `--sweep` is independent.

These are numerical and across-seed uncertainties in the sandbox's reduced
model. They are not calibrated cross-section, detector, or physical-input
uncertainties. Contact substeps, wall crossings, reactions, decays, captures,
and changing random event paths can mask timestep convergence.
