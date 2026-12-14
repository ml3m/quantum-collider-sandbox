# Physics reference

The [integrator](../src/sim.rs) evolves particle positions **x** and mechanical
momenta **p** in one lab frame. Relativistic kinematics coexist with
instantaneous pair forces. The model omits field propagation, radiation and
quantum dynamics.

## Reduced units and kinematics

The [catalog](../src/catalog.rs) divides masses by 938.27208816 MeV/c² and
proper lifetimes by 10⁻⁷ s. Charge is in elementary charges. With simulation
length L and time T, velocity is in L/T, momentum in proton masses × L/T and
energy in proton masses × (L/T)². The speed of light is `c = 30`. Couplings,
contact radii and box dimensions are sandbox parameters. [Event files](events.md)
use these reduced momentum units.

For momentum `p` and total particle energy `E`, define `μ = E/c²` in
relativistic mode.

```text
μ = sqrt(m² + |p|²/c²)       v = p / μ       K = |p|² / (μ + m)
```

Here `K = E − mc²` excludes rest energy. In classical mode, massive particles
use `μ = m`, giving `K = |p|²/(2m)` with no speed limit. In either mode a
massless particle with nonzero momentum travels at `c` and has `K = c|p|`.

## Pair forces

Let `d = x_i − x_j` point from j to i and `r = |d|`. The cube has side
`2 × half`. Periodic pairs use the nearest image and `R = min(cutoff, half)`.
Otherwise `R = cutoff`. The [buffered neighbor list](../src/neighbors.rs)
only selects candidates. Both pair terms vanish for `r ≥ R`, with no sum
over distant images.

For `r < R`, define `s(r) = 1/sqrt(r² + soft²)` and `s_R = s(R)`. The
combined Coulomb and gravitational potential and force on i are

```text
A = coulomb × q_i q_j − gravity × m_i m_j
U = A [s(r) − s_R + (r² − R²) s_R³ / 2]
F = A [s(r)³ − s_R³] d
```

For two positive rest masses, add a Gaussian with `a = range`,
`g(r) = strong × exp(−r²/(2a²))` and `g_R = g(R)`.

```text
U_G = g_R − g(r) − (r² − R²) g_R / (2a²)
F_G = −[g(r) − g_R] d / a²
```

Each potential subtracts its tangent as a function of **r²** at the cutoff.
Thus both `U` and `F = −∇_i U` go continuously to zero there. With positive
couplings, like charges repel, opposite charges attract, and both gravity
and the Gaussian attract. The Gaussian applies to all massive species
regardless of quark content and has no QCD interpretation.

## External fields and stepping

With `D = x − center`, the external potential uses the box coordinates
directly, without a pair cutoff or minimum-image correction.

```text
U_ext = −q electric · x − gm × m × s(|D|)
dx/dt = v
dp/dt = Σ_(j ≠ i) F_ij − ∇U_ext + q (v × magnetic) − drag × p
```

The symmetric kick–drift–kick update splits off exponential momentum damping.
A Boris rotation between half drifts preserves momentum magnitude in a pure
magnetic field up to rounding, while the rotation angle has timestep error.
Frozen particles source forces but do not move or participate in contacts
or decays.

Walls reflect the normal momentum or wrap positions periodically. An enabled
detector instead removes exiting particles. Positive `gm` also removes
particles inside `2 gm/c²` of `center`. This capture rule accompanies a
softened Newtonian potential and does not model spacetime curvature.

Contacts use summed catalog radii. Substepping helps resolve fast encounters,
but grazing and simultaneous contacts remain sensitive to timing and order.
Elastic impulses act along the contact normal for massive pairs. Optional
[reactions and decays](reactions.md) require relativistic mode and use local
four-momentum. Contact geometry and channel weights do not predict measured
cross sections or event rates.

## Observables and convergence

- `Stats` sums kinetic energy, momentum and charge over particles present,
  including frozen entries. Potential energy counts each pair once plus each
  external potential. `energy()` is kinetic plus potential. Reactions can
  exchange rest and kinetic energy and change potentials at the event.
- `pairs` counts unordered pairs inside the force cutoff when pair forces
  are enabled, even if a coefficient vanishes. `rebuilds` counts neighbor
  list builds. Event counters separately track collisions, decays, captures,
  detector hits and detected kinetic energy.
- For a closed, mobile system with only pair forces, monitor total momentum
  and the excursion of `energy()` from its initial value. Walls can exchange
  momentum, drag removes energy, and wrapping can jump the external potential.
- Compare runs at equal elapsed time with `dt`, `dt/2` and `dt/4`. For smooth
  resolved motion, successive trajectory differences should shrink by about
  four. [Reference tests](../tests/reference.rs) check a circular orbit,
  magnetic rotation and agreement with direct pair sums. For stochastic runs,
  compare distributions across seeds. Vary `soft`, `cutoff` and box size
  separately to distinguish model sensitivity from integration error.

## Numerical methods

- L. Verlet (1967), [Computer “Experiments” on Classical Fluids. I](https://doi.org/10.1103/PhysRev.159.98).
- J. P. Boris (1970), *Relativistic Plasma Simulation—Optimization of a Hybrid Code*,
  Proceedings of the Fourth Conference on Numerical Simulation of Plasmas, pp. 3–67.
