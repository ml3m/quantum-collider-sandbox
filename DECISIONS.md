# Rust port decisions

1. Start with a closed, periodic charged gas. A useful performance result includes neighbor discovery, forces, integration, actual interacting pair counts and drift. Keep rendering and file I/O separately measurable.
2. Use CPU f64 positions and momenta, flat reusable arrays, Rayon and a Verlet list built from uniform cells. This makes small direct-sum comparisons possible on any host. Optimize for bounded density and finite range. Keep the range explicit because truncation changes the physics.
3. Use the separation of occupancy, compact draw data and GPU shading from Vibrant's line renderer. Reuse its egui / wgpu / glam approach. Point deposition only needs one cell per sample, so capsule traversal and a light transport hierarchy would add cost here.
