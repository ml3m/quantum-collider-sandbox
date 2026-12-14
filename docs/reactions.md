# Particle reactions

The [catalog](../src/catalog.json) keeps all 40 simulation IDs and 83 decay
entries from the original Python `pdg_table.py`. Each decay entry gives a
relative branching weight and a list of simulation IDs. `from_pdg` uses exact
signed PDG codes and returns `None` for species outside the catalog.

`species` divides the mass in MeV/c² by 938.27208816 and the lifetime in
seconds by 10⁻⁷. A null lifetime denotes a stable particle. Photons and
gluons have zero rest mass. Neutrinos retain the table's small placeholder
mass. The gluon's listed two-pion decay is kinematically closed at any lab
momentum because the gluon has zero invariant mass.

## Sampling

For a particle with mean proper lifetime τ, `decay` uses the lab step `dt`
and probability `1 − exp(−dt / (γ τ))`, with `γ = E / (m c²)`. The momentum
is held fixed during that step. The calculation includes special-relativistic
time dilation only.

`collide` accepts a pair selected by the simulation. A supported pair reacts
whenever a channel is open. Otherwise it returns `None` so the simulation
can apply its elastic collision rule. The model has no cross sections.

| Incoming pair | Products |
| --- | --- |
| Lepton and matching antilepton, including neutrinos | Two photons |
| Proton and antiproton, or neutron and antineutron | Five pions |
| π⁺ and π⁻ | Four pions |
| Two photons | Electron and positron |

These are sandbox approximations, including the neutrino rule inherited from
the Python antiparticle handling. Pion combinations are weighted by the
number of possible charge orderings and shuffled before assigning momenta.

Only channels with two to five daughters that conserve electric charge,
baryon number and total lepton number are eligible. Strangeness may change
in weak decays. The daughter rest masses must sum to at most the available
invariant mass. The sampler normalizes weights over eligible channels. For
example, a sufficiently energetic π⁺π⁻ pair can produce four neutral pions
before it has enough energy to include charged pions.

## Kinematics

The [reaction code](../src/reaction.rs) uses momentum units throughout,
with `c = 30` and `E/c = sqrt(|p|² + (m c)²)`. A pair has invariant mass
given by `(M c)² = (Σ E/c)² − |Σ p|²`. The implementation evaluates an
equivalent expression using the difference of the two velocities divided by
`c` to avoid cancellation for nearly parallel beams. Exactly parallel photons
have no invariant mass available for pair production.

Each split produces back-to-back momenta of equal magnitude in the current
cluster's rest frame. The direction is isotropic. A Lorentz boost gives the
first daughter's lab momentum, and the remaining momentum belongs to the
recoiling cluster. For three or more remaining daughters the sampler draws
the recoil mass uniformly between the sum of the remaining rest masses and
the largest mass the split allows. Repeating this procedure conserves local
four-momentum up to floating-point rounding. This simplified mass sampling
depends on daughter order and omits phase-space weighting, spin correlations
and matrix elements. Energy accounting here covers rest and kinetic energy
at the interaction, excluding changes to external or pair potentials.

Run `cargo test --release --lib catalog` and `cargo test --release --lib reaction`
to check the catalog, thresholds, time dilation and conservation.
