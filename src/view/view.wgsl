struct Camera {
    rotation: mat3x3f,
    scale: vec3f,
    world_per_point: f32,
    cinematic: f32,
    distance: f32,
    viewport: vec2f,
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
    @location(0) @interpolate(linear) uv: vec2f,
    @location(1) color: vec4f,
    @location(2) size: f32,
}

const QUAD = array(vec2f(-1, -1), vec2f(1, -1), vec2f(1, 1),
                   vec2f(-1, -1), vec2f(1, 1), vec2f(-1, 1));
const LIGHT = vec3f(-0.44, 0.66, 0.61);

fn orthographic(p: vec3f) -> vec4f {
    return vec4f(p * camera.scale + vec3f(0, 0, 0.5), 1);
}

// w is one at the origin, so camera.scale still sets the focal scale there.
// An infinite far plane keeps tracks continuous outside the simulation box.
const NEAR = 0.02;
fn project(p: vec3f) -> vec4f {
    if camera.cinematic > 0.5 {
        let w = 1.0 - p.z / camera.distance;
        return vec4f(p.xy * camera.scale.xy, w - NEAR, w);
    }
    return orthographic(p);
}

// Species and palette colors are display RGB, as in egui.
fn output_color(rgb: vec3f, alpha: f32) -> vec4f {
    if srgb_target {
        if camera.cinematic > 0.5 {
            let c = saturate(rgb);
            let linear = select(c / 12.92, pow((c + 0.055) / 1.055, vec3f(2.4)), c > vec3f(0.04045));
            return vec4f(linear, alpha);
        }
        return vec4f(pow(max(rgb, vec3f(0)), vec3f(2.2)), alpha);
    }
    return vec4f(rgb, alpha);
}

struct SkyVertex {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex fn fullscreen(@builtin(vertex_index) i: u32) -> SkyVertex {
    let uv = array(vec2f(-1, -1), vec2f(3, -1), vec2f(-1, 3))[i];
    return SkyVertex(vec4f(uv, 1, 1), uv);
}

// One candidate per cell, in logical points so the sky stays still on zoom.
fn stars(p: vec2f) -> vec3f {
    let cell = p / 54.0;
    var seed = fract(floor(cell).xyx * vec3f(0.1031, 0.1030, 0.0973));
    seed += dot(seed, seed.yzx + 33.33);
    let random = fract((seed.xxy + seed.yzz) * seed.zyx);
    let d = (fract(cell) - mix(vec2f(0.07), vec2f(0.93), random.xy)) * 54.0;
    let intensity = smoothstep(0.65, 1.0, random.z);
    let light = exp2(-dot(d, d) * (3.8 - 2.5 * intensity));
    let tint = mix(vec3f(0.55, 0.73, 1.0), vec3f(1.0, 0.86, 0.68), random.x);
    return tint * light * intensity * (0.15 + 0.38 * pow(intensity, 12.0));
}

@fragment fn sky(v: SkyVertex) -> @location(0) vec4f {
    let uv = v.uv;
    let p = uv * camera.viewport * 0.5;
    let vignette = exp2(-1.65 * dot(uv, uv));
    let tint = mix(vec3f(0.045, 0.020, 0.052), vec3f(0.018, 0.048, 0.095),
                   saturate(0.58 + 0.42 * uv.y - 0.32 * uv.x));
    // Break up banding in the near-black gradient with sub-level dither.
    let noise = fract(52.982 * fract(dot(floor(v.position.xy), vec2f(0.06711, 0.00584))));
    let base = vec3f(0.013, 0.017, 0.034) + tint * vignette + (noise - 0.5) / 255.0;
    return output_color(base + stars(p), 1.0);
}

struct Sprite {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) color: vec4f,
    @location(2) size: f32,
    @location(3) eye: vec3f,
    @location(4) scalar: f32,
}

@vertex fn sprite(inst: Instance) -> Sprite {
    let size = inst.center_size.w;
    let center = camera.rotation * inst.center_size.xyz;
    let eye = vec3f(0, 0, camera.distance) - center;
    var uv = QUAD[inst.vertex];
    if camera.cinematic > 0.5 {
        // Bound the projected sphere by the tangent rays in XZ and YZ.
        // Off axis its silhouette can extend past the center-plane square.
        let q = eye.z * eye.z - size * size;
        if q > 0.001 * size * size {
            let extent = eye.z * sqrt(eye.xy * eye.xy + q) / q;
            let pad = camera.world_per_point * eye.z / (camera.distance * abs(size));
            uv = center.xy * abs(size) / q + uv * (extent + pad);
        } else {
            // Tangent bounds become unbounded at the eye plane. Test only
            // the rays through the viewport when a sphere straddles it.
            let half_span = (eye.z / camera.distance) / camera.scale.xy;
            uv = (uv * half_span - center.xy) / abs(size);
        }
    }
    let p = center + vec3f(uv * abs(size), 0);
    return Sprite(project(p), uv, inst.color, size, eye, inst.end.x);
}

struct Hit {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
}

// Closest point on this pixel's ray, relative to the center in sphere radii.
fn closest(v: Sprite, view: vec3f) -> vec3f {
    let offset = vec3f(v.uv, 0);
    return offset - view * dot(view, offset);
}

fn lit_sphere(v: Sprite) -> Hit {
    let view = normalize(v.eye - vec3f(v.uv * v.size, 0));
    let foot = closest(v, view);
    let r2 = dot(foot, foot);
    let aa = clamp(0.5 * fwidth(r2), 0.00001, 1.0);
    // Broaden subpixel glints to avoid flicker on distant particles.
    let gloss = 165.0 / (1.0 + 9.0 * dot(dpdx(foot), dpdx(foot)));
    if r2 >= 1.0 + aa { discard; }
    let facing = sqrt(max(0.0, 1.0 - r2));
    let n = normalize(foot + facing * view);
    let w = (v.eye.z - n.z * v.size) / camera.distance;
    if w <= NEAR { discard; }

    // Warm grazing key, blue bounce from below and a thin counter-light.
    let key = normalize(vec3f(0.86, 0.47, 0.22));
    let ndl = dot(n, key);
    let diffuse = smoothstep(-0.32, 1.0, ndl);
    let bounce = saturate(dot(n, vec3f(-0.68, -0.67, 0.25)));
    let albedo = v.color.rgb;
    var color = albedo * (vec3f(0.195, 0.204, 0.288) + vec3f(1.0, 0.96, 0.88) * diffuse);
    color += albedo * vec3f(0.10, 0.16, 0.30) * bounce * bounce;
    let rim = pow(1.0 - facing, 2.6);
    let edge = mix(vec3f(0.42, 0.63, 1.0), vec3f(1.0, 0.92, 0.76), diffuse);
    color += rim * (albedo * 0.40 + edge * (0.12 + 0.32 * abs(ndl)));

    // A broad satin reflection surrounds the small white glint.
    let h = saturate(dot(n, normalize(key + view)));
    color += mix(albedo, vec3f(1), 0.52) * (0.23 * pow(h, 19.0));
    color += vec3f(1.0, 0.98, 0.94) * (0.72 * sqrt(gloss / 165.0) * pow(h, gloss));
    // A narrow cool strip light catches the edge opposite the warm key.
    let strip = saturate(dot(n, normalize(vec3f(-0.92, 0.16, 0.33))));
    color += mix(albedo, vec3f(0.59, 0.84, 1.0), 0.65) * (0.42 * pow(strip, 12.0));
    color *= 1.0 - 0.28 * smoothstep(0.92, 1.94, w);
    color = mix(color, albedo, 0.8 * v.scalar);
    let coverage = 1.0 - smoothstep(1.0 - aa, 1.0 + aa, r2);
    return Hit(output_color(color, coverage), 1.0 - NEAR / w);
}

@fragment fn sphere(v: Sprite) -> Hit {
    if camera.cinematic > 0.5 { return lit_sphere(v); }
    let r2 = dot(v.uv, v.uv);
    let aa = clamp(0.65 * fwidth(r2), 0.00001, 1.0);
    if r2 >= 1.0 { discard; }
    let n = vec3f(v.uv, sqrt(1.0 - r2));
    let diffuse = max(0.0, dot(n, LIGHT));
    let spec = pow(max(0.0, dot(n, normalize(LIGHT + vec3f(0, 0, 1)))), 24.0);
    let rim = (1.0 - n.z) * (1.0 - n.z);
    let bounce = saturate(dot(n, vec3f(0.67, -0.67, 0.32)));
    let shaded = v.color.rgb * (0.44 + 0.78 * diffuse) + vec3f(0.50 * spec + 0.24 * rim)
        + vec3f(0.12, 0.19, 0.35) * pow(bounce, 5.0);
    let color = mix(shaded, v.color.rgb, 0.8 * v.scalar);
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
    let shade = 0.88 + 0.16 * dot(normal, LIGHT);
    return Vertex(orthographic(p), uv, vec4f(inst.color.rgb * shade, inst.color.a), f32(face));
}

@fragment fn surface(v: Vertex) -> @location(0) vec4f {
    let d = max(abs(v.uv.x), abs(v.uv.y));
    let bevel = clamp(0.75 * fwidth(d), 0.025, 0.18);
    let edge = smoothstep(1.0 - bevel, 1.0, d);
    if v.color.a < 1.0 {
        let face = u32(round(v.size));
        // In local cube coordinates the fragment lies on the entry face.
        // Intersect the parallel ray with the three possible exit planes and
        // attenuate over the distance inside the cell in units of edge length.
        let eye = vec3f(camera.rotation[(face + 1u) % 3u].z,
                        camera.rotation[(face + 2u) % 3u].z,
                        camera.rotation[face].z);
        let chord = vec3f(1.0 + sign(eye.xy) * v.uv, 2.0) / max(abs(eye), vec3f(1e-6));
        let path = max(0.0, 0.5 * min(chord.x, min(chord.y, chord.z)));
        // The three camera-facing faces overlap in projection. Distribute
        // optical depth between them to keep their combined opacity stable.
        let alpha = 1.0 - pow(1.0 - v.color.a, path / 3.0);
        return output_color(v.color.rgb, alpha);
    }
    return output_color(v.color.rgb + vec3f(0.13 * edge), 1.0);
}

@vertex fn line(inst: Instance) -> Vertex {
    let a = camera.rotation * inst.center_size.xyz;
    let b = camera.rotation * inst.end;
    let start = project(a);
    let end = project(b);
    // Screen-space direction without division at the eye plane. Extrude in
    // points after projection so thin tracks stay legible at long range.
    let delta = b.xy * start.w - a.xy * end.w;
    let side = vec2f(-delta.y, delta.x) * inverseSqrt(max(dot(delta, delta), 1e-20));
    let uv = QUAD[inst.vertex];
    var width = 0.5 * (inst.center_size.w + 1.0);
    let trail = inst.center_size.w < 0.0;
    if trail {
        width = -0.5 * inst.center_size.w * (0.28 + 0.92 * sqrt(inst.color.a)) + 5.0;
    }
    let p = select(start, end, uv.x > 0.0);
    let offset = side * width * camera.world_per_point * uv.y * p.w * camera.scale.xy;
    return Vertex(p + vec4f(offset, 0, 0), uv, inst.color, select(width, -width, trail));
}

@fragment fn stroke(v: Vertex) -> @location(0) vec4f {
    if v.size < 0.0 {
        let d = abs(v.uv.y) * -v.size;
        let radius = -v.size - 5.0;
        let core = saturate(radius + 0.5 - d) - saturate(0.5 - radius - d);
        let halo = exp2(-0.68 * d * d) * 0.34 + exp2(-0.145 * d * d) * 0.16;
        let brightness = sqrt(v.color.a);
        let color = mix(v.color.rgb, vec3f(1), 0.46 * core * brightness);
        return output_color(color, saturate((core + halo) * v.color.a));
    }
    let coverage = clamp((1.0 - abs(v.uv.y)) * v.size, 0.0, 1.0);
    return output_color(v.color.rgb, v.color.a * coverage);
}

@fragment fn effect(v: Sprite) -> @location(0) vec4f {
    var r = length(v.uv);
    var radius = abs(v.size) / camera.world_per_point;
    if camera.cinematic > 0.5 {
        let view = normalize(v.eye - vec3f(v.uv * abs(v.size), 0));
        r = length(closest(v, view));
        radius *= camera.distance / v.eye.z;
    }
    if v.size < 0.0 {
        let distance = (1.0 - r) * radius;
        let ring = 1.0 - smoothstep(0.5, 1.5, abs(distance - 2.0));
        return output_color(v.color.rgb, ring);
    }
    let core = exp(-10.0 * r * r);
    let halo = 1.0 - smoothstep(0.0, 0.1, abs(r - 0.79));
    return output_color(mix(v.color.rgb, vec3f(1.0), core), v.color.a * (core + 0.54 * halo));
}
