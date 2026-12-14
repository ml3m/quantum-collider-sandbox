# First-order beam optics

Run the headless Gaussian lattice example from the repository root:

```sh
cargo run --locked --release --no-default-features -- optics examples/optics/fodo.json
```

The command writes a JSON report to stdout. Pass `--output report.json` to
create a new report file instead. `collider optics --help` shows the command
options.

## Lattice format (version 1)

All input is a strict JSON object: unknown fields are errors. Distances are in
metres, angles in radians, momentum in GeV/c, and field and gradient in tesla
and tesla/metre. `pdg` must identify a massive, charged species in the built-in
particle catalog. The example uses a 100 GeV/c proton beam. Rigidity includes
the sign of the species charge.

Each element has a `kind`, nonempty `name` and positive `length_m`:

| `kind` | Additional fields | Model |
| --- | --- | --- |
| `drift` | — | `Kx = Ky = 0`. |
| `quadrupole` | `k1_per_m2` | `Kx = k1`, `Ky = -k1`; gradient is `k1 Bρ`. |
| `bend` | `angle_rad` | Hard-edge sector bend, `h = angle/length`, `Kx = h²`, `Ky = 0`, horizontal field `h Bρ`. |
| `field` | `by_t`, `gradient_t_per_m` | One longitudinal field slice: `h = By/Bρ`, `k1 = gradient/Bρ`, `Kx = k1 + h²`, `Ky = −k1`. |

Use consecutive `field` elements for a piecewise-constant map along the reference orbit. The horizontal dispersion solves `D″ + Kx D = h` in each slice. This model excludes transverse nonlinearities, fringe fields and coupling.

Here `Bρ = p / (0.299792458 q)` T·m for momentum `p` and charge `q` in
elementary-charge units. Bends have no edge focusing. The map in each plane is
`[[C,S],[-KS,C]]`; positive `K` uses trigonometric functions and negative `K`
hyperbolic functions. The bend's inhomogeneous horizontal dispersion kick is
`(2 sin²(angle/2)/h, sin(angle))`, with a zero-angle limit of zero.

Each bunch requires a unique `id`, positive integer `population`, positive
`sigma_z_m`, nonnegative `sigma_delta`, and `x` and `y` plane inputs. Each
plane requires `normalized_emittance_m_rad` and positive `beta_m`; `alpha`,
`position_m`, `slope_rad`, `dispersion_m` and `dispersion_prime` default to zero.
Normalized emittance is converted to geometric rms emittance using
`ε = εn/(βrel γrel)`. Its initial betatron covariance is
`ε [[β,−α], [−α,(1+α²)/β]]`. The momentum error is constant through the line;
its dispersion is propagated independently in each plane and contributes
`sigma_delta² DDᵀ` to projected covariance. Input `mean_delta` defaults to zero
and shifts the bunch centroid along dispersion. The mean and rms slopes must
stay within the 0.1 rad paraxial limit; `sigma_delta` and `|mean_delta|` are
limited to 0.1.

The report includes an entrance station and each element's exit, with `s_m`,
hard-edge field and gradient, centroids, slopes, dispersion, rms sizes and
divergences. `intrinsic_emittance_m_rad` is betatron-only; `projected_...`
includes momentum spread. These are exact moments of the first-order Gaussian
model, not macro-particle estimates.

Optional `collisions` name bunches `a` and `b`, a positive number of colliding
`pairs`, and positive `revolution_hz`. They are assumed head-on at the end of
the lattice with Gaussian transverse profiles and their shared momentum-error
correlation. The report gives each contribution and the summed luminosity in
cm⁻²s⁻¹. Hourglass, crossing-angle, collective and beam-beam effects are not
included. Luminosity is an overlap calculation, not a calibrated event-rate
prediction.

The included lattice has an analytic regression target: at its 5 m exit,
`Dx = 0.329332257 m`, `D'x = 0.164640873`, `σx = 0.432300961 mm` and
`σy = 0.378112829 mm`. Its centered identical-bunch luminosity is
`4.86835818 × 10²⁹ cm⁻²s⁻¹`.

The independent [Xsuite reference](../examples/optics/xsuite_reference.py) uses Xsuite 0.70.0 / xtrack 0.120.0, open-line 4D Twiss and `bend-kick-bend` sector transport. The default adaptive bend introduced a 54 pm offset even at zero launch. The test compares x/y centroids from a (+1, −1) µm launch and centered rms sizes and dispersion at all six stations. Absolute tolerances are 10 pm for orbit, 1 nm for sizes and 1 µm for horizontal dispersion. Regenerate with `uv run --no-project --with xsuite==0.70.0 python examples/optics/xsuite_reference.py`.
