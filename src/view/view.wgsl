struct Camera {
    rotation: mat3x3f,
    scale: vec3f,
    world_per_point: f32,
}
@group(0) @binding(0) var<uniform> camera: Camera;
override srgb_target: bool = false;

struct Instance {
    @builtin(vertex_index) vertex: u32,
    @location(0) center_size: vec4f,
    @location(1) end: vec3f,
    @location(2) color: vec4f,
}

struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) color: vec4f,
    @location(2) size: f32,
}

const QUAD = array(vec2f(-1, -1), vec2f(1, -1), vec2f(1, 1),
                   vec2f(-1, -1), vec2f(1, 1), vec2f(-1, 1));
const LIGHT = vec3f(-0.44, 0.66, 0.61);

fn project(p: vec3f) -> vec4f {
    return vec4f(p * camera.scale + vec3f(0, 0, 0.5), 1);
}

// Species and palette colors are display RGB, as in egui.
fn output_color(rgb: vec3f, alpha: f32) -> vec4f {
    if srgb_target {
        return vec4f(pow(max(rgb, vec3f(0)), vec3f(2.2)), alpha);
    }
    return vec4f(rgb, alpha);
}

@vertex fn sprite(inst: Instance) -> Vertex {
    let size = inst.center_size.w;
    let uv = QUAD[inst.vertex];
    let p = camera.rotation * inst.center_size.xyz + vec3f(uv * abs(size), 0);
    return Vertex(project(p), uv, inst.color, size);
}

struct Hit {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
}

@fragment fn sphere(v: Vertex) -> Hit {
    let r2 = dot(v.uv, v.uv);
    let aa = min(1.0, fwidth(r2));
    if r2 >= 1.0 { discard; }
    let n = vec3f(v.uv, sqrt(1.0 - r2));
    let diffuse = max(0.0, dot(n, LIGHT));
    let spec = pow(max(0.0, dot(n, normalize(LIGHT + vec3f(0, 0, 1)))), 24.0);
    let rim = (1.0 - n.z) * (1.0 - n.z);
    let color = v.color.rgb * (0.52 + 0.66 * diffuse) + vec3f(0.52 * spec + 0.23 * rim);
    let coverage = 1.0 - smoothstep(1.0 - aa, 1.0, r2);
    // The hemisphere projects toward the camera (+Z), so overlapping
    // billboards intersect at their true surfaces, even for unequal radii.
    let depth = v.position.z + n.z * v.size * camera.scale.z;
    return Hit(output_color(color, coverage), clamp(depth, 0.0, 1.0));
}

// With a parallel projection the same three faces are visible for every cube.
@vertex fn cube(inst: Instance) -> Vertex {
    let face = inst.vertex / 6u;
    let axis = camera.rotation[face];
    let normal = select(-axis, axis, axis.z >= 0.0);
    let uv = QUAD[inst.vertex % 6u];
    let offset = normal + camera.rotation[(face + 1u) % 3u] * uv.x
                        + camera.rotation[(face + 2u) % 3u] * uv.y;
    let p = camera.rotation * inst.center_size.xyz + offset * inst.center_size.w;
    let shade = 0.71 + 0.37 * dot(normal, LIGHT);
    return Vertex(project(p), uv, vec4f(inst.color.rgb * shade, 1), 0.0);
}

@fragment fn surface(v: Vertex) -> @location(0) vec4f {
    let edge = smoothstep(0.89, 1.0, max(abs(v.uv.x), abs(v.uv.y)));
    return output_color(v.color.rgb + vec3f(0.09 * edge), 1.0);
}

@vertex fn line(inst: Instance) -> Vertex {
    let a = camera.rotation * inst.center_size.xyz;
    let b = camera.rotation * inst.end;
    let delta = b.xy - a.xy;
    let side = vec2f(-delta.y, delta.x) * inverseSqrt(max(dot(delta, delta), 1e-20));
    let uv = QUAD[inst.vertex];
    let width = 0.5 * (inst.center_size.w + 1.0);
    let p = select(a, b, uv.x > 0.0) + vec3f(side * width * camera.world_per_point * uv.y, 0);
    return Vertex(project(p), uv, inst.color, width);
}

@fragment fn stroke(v: Vertex) -> @location(0) vec4f {
    let coverage = clamp((1.0 - abs(v.uv.y)) * v.size, 0.0, 1.0);
    return output_color(v.color.rgb, v.color.a * coverage);
}

@fragment fn effect(v: Vertex) -> @location(0) vec4f {
    let r = length(v.uv);
    if v.size < 0.0 {
        let distance = (1.0 - r) * abs(v.size) / camera.world_per_point;
        let ring = 1.0 - smoothstep(0.5, 1.5, abs(distance - 2.0));
        return output_color(v.color.rgb, ring);
    }
    let core = exp(-10.0 * r * r);
    let halo = 1.0 - smoothstep(0.0, 0.1, abs(r - 0.79));
    return output_color(mix(v.color.rgb, vec3f(1.0), core), v.color.a * (core + 0.54 * halo));
}
