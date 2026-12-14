---
name: Bug report
about: Report a problem with the simulation, desktop app, or CLI
title: ''
labels: bug
assignees: ''

---

**What happened?**
What did you expect, and what did you observe instead?

**How can we reproduce it?**
Paste the exact command, including any Cargo feature flags, and list any steps
you took in the desktop app. For simulation issues, include the preset, seed,
particle count, and first step where the problem appears, if known.

**Environment**
- OS and version:
- Collider version or Git commit:
- Rust version (`rustc -Vv` if built from source):
- GPU and driver (for rendering issues):
- HDF5 version (for HDF5 issues):

**Evidence**
Include relevant error output, a screenshot, or a minimal input file you can
share. For a panic, rerun with `RUST_BACKTRACE=1` and include the backtrace.
