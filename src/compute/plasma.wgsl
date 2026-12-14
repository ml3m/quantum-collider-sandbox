struct Params {
    count: u32,
    side: u32,
    half_box: f32,
    dt: f32,
    cutoff2: f32,
    soft2: f32,
    coulomb: f32,
    c2: f32,
}

@group(0) @binding(0) var<uniform> cfg: Params;
@group(0) @binding(1) var<storage, read_write> positions: array<vec4f>; // xyz, charge
@group(0) @binding(2) var<storage, read_write> momenta: array<vec4f>;   // xyz, mass
@group(0) @binding(3) var<storage, read_write> fields: array<vec4f>;    // force, potential
@group(0) @binding(4) var<storage, read_write> heads: array<atomic<u32>>;
@group(0) @binding(5) var<storage, read_write> links: array<u32>;

// Also wraps a drift: c * dt is smaller than the shortest plasma box.
fn image(d: vec3f) -> vec3f {
    let h = vec3f(cfg.half_box);
    return select(d, d - sign(d) * (2.0 * h), abs(d) > h);
}

fn cell(x: vec3f) -> vec3u {
    let scaled = (x + cfg.half_box) * (f32(cfg.side) / (2.0 * cfg.half_box));
    return min(vec3u(max(scaled, vec3f(0.0))), vec3u(cfg.side - 1u));
}

fn index(c: vec3u) -> u32 {
    return c.x + cfg.side * (c.y + cfg.side * c.z);
}

@compute @workgroup_size(128)
fn drift(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i >= cfg.count { return; }
    let x = positions[i];
    let p = momenta[i];
    let mid = p.xyz + (0.5 * cfg.dt) * fields[i].xyz;
    let velocity = mid * inverseSqrt(p.w * p.w + dot(mid, mid) / cfg.c2);
    positions[i] = vec4f(image(x.xyz + cfg.dt * velocity), x.w);
    momenta[i] = vec4f(mid, p.w);
}

@compute @workgroup_size(128)
fn clear_heads(@builtin(global_invocation_id) id: vec3u) {
    if id.x < cfg.side * cfg.side * cfg.side {
        atomicStore(&heads[id.x], 0u);
    }
}

// One-based links reserve zero for the end of a chain. No occupancy cap.
@compute @workgroup_size(128)
fn insert(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i >= cfg.count { return; }
    let slot = index(cell(positions[i].xyz));
    links[i] = atomicExchange(&heads[slot], i + 1u);
}

fn gather(i: u32) -> vec4f {
    let x = positions[i];
    let ic = inverseSqrt(cfg.cutoff2 + cfg.soft2);
    let ic3 = ic * ic * ic;
    let start = cell(x.xyz) + vec3u(cfg.side - 1u);
    // On two-cell axes both periodic neighbors are the same cell.
    let width = min(cfg.side, 3u);
    var result = vec4f(0.0);
    for (var z = 0u; z < width; z++) {
        for (var y = 0u; y < width; y++) {
            for (var a = 0u; a < width; a++) {
                let c = (start + vec3u(a, y, z)) % vec3u(cfg.side);
                var link = atomicLoad(&heads[index(c)]);
                while link != 0u {
                    let j = link - 1u;
                    link = links[j];
                    if j == i { continue; }
                    let other = positions[j];
                    let d = image(x.xyz - other.xyz);
                    let r2 = dot(d, d);
                    if r2 >= cfg.cutoff2 { continue; }
                    let inv = inverseSqrt(r2 + cfg.soft2);
                    let k = cfg.coulomb * x.w * other.w;
                    let force = d * (k * (inv * inv * inv - ic3));
                    let potential = k * (inv - ic + 0.5 * (r2 - cfg.cutoff2) * ic3);
                    result += vec4f(force, 0.5 * potential);
                }
            }
        }
    }
    return result;
}

@compute @workgroup_size(128)
fn initial_force(@builtin(global_invocation_id) id: vec3u) {
    if id.x < cfg.count { fields[id.x] = gather(id.x); }
}

@compute @workgroup_size(128)
fn finish_step(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i >= cfg.count { return; }
    let field = gather(i);
    let p = momenta[i];
    fields[i] = field;
    momenta[i] = vec4f(p.xyz + (0.5 * cfg.dt) * field.xyz, p.w);
}
