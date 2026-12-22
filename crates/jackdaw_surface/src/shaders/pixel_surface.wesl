// Pixel surface shading: a standard material read in coarse world-space pixels,
// its base colour lightened and darkened by blotches of Perlin noise.
//
// Each face is cut into square cells on the two world axes it lies most along.
// The fragment's UVs are moved to the UVs at its cell's centre before the
// standard material reads its textures, so every map is read once per cell.
// The move is found from the screen-space derivatives of the world position and
// the UVs, which are constant across a flat triangle: it is exact on any planar
// face whatever its UV layout.
//
// The noise is read at the cell's centre too, so its blotches are made of whole
// pixels.

import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions,
};

const MAX_NOISE_OCTAVES: u32 = 6u;

struct PixelSurfaceUniform {
    pixel_size: f32,
    noise_strength: f32,
    noise_scale: f32,
    noise_light_cutoff: f32,
    noise_dark_cutoff: f32,
    noise_octaves: u32,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> pixel: PixelSurfaceUniform;

// 1 on the two world axes a face with this normal is cut along, 0 on the axis it
// faces. A face lying exactly on a cell boundary of its facing axis would
// otherwise flicker between two cells.
fn cut_axes(normal: vec3<f32>) -> vec3<f32> {
    let a = abs(normal);
    if a.x >= a.y && a.x >= a.z {
        return vec3<f32>(0.0, 1.0, 1.0);
    }
    if a.y >= a.z {
        return vec3<f32>(1.0, 0.0, 1.0);
    }
    return vec3<f32>(1.0, 1.0, 0.0);
}

// The centre of the cell `position` falls in, along the cut axes only.
fn cell_centre(position: vec3<f32>, axes: vec3<f32>) -> vec3<f32> {
    let size = pixel.pixel_size;
    let centre = (floor(position / size) + 0.5) * size;
    return mix(position, centre, axes);
}

// How far along the screen's x and y a fragment moves to cover `offset` in the
// world, as a least-squares solve over the triangle's plane. Zero where the
// plane is seen edge-on and the solve has no answer.
fn screen_steps(offset: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>) -> vec2<f32> {
    let xx = dot(dx, dx);
    let xy = dot(dx, dy);
    let yy = dot(dy, dy);
    let det = xx * yy - xy * xy;
    if abs(det) < 1e-20 {
        return vec2<f32>(0.0);
    }
    let bx = dot(dx, offset);
    let by = dot(dy, offset);
    return vec2<f32>(yy * bx - xy * by, xx * by - xy * bx) / det;
}

// Jarzynski and Olano's PCG3D: three well-mixed 32-bit words from three.
fn pcg3d(seed: vec3<u32>) -> vec3<u32> {
    var v = seed * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> vec3<u32>(16u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return v;
}

// The gradient at a lattice corner, each component in -1..1.
fn corner_gradient(corner: vec3<f32>) -> vec3<f32> {
    let words = pcg3d(bitcast<vec3<u32>>(vec3<i32>(corner)));
    return vec3<f32>(words) * (2.0 / 4294967295.0) - 1.0;
}

fn corner_dot(lattice: vec3<f32>, corner: vec3<f32>, local: vec3<f32>) -> f32 {
    return dot(corner_gradient(lattice + corner), local - corner);
}

// Classic 3D Perlin noise, about -1..1.
fn perlin(position: vec3<f32>) -> f32 {
    let lattice = floor(position);
    let local = position - lattice;
    let fade = local * local * local * (local * (local * 6.0 - 15.0) + 10.0);
    let c000 = corner_dot(lattice, vec3<f32>(0.0, 0.0, 0.0), local);
    let c100 = corner_dot(lattice, vec3<f32>(1.0, 0.0, 0.0), local);
    let c010 = corner_dot(lattice, vec3<f32>(0.0, 1.0, 0.0), local);
    let c110 = corner_dot(lattice, vec3<f32>(1.0, 1.0, 0.0), local);
    let c001 = corner_dot(lattice, vec3<f32>(0.0, 0.0, 1.0), local);
    let c101 = corner_dot(lattice, vec3<f32>(1.0, 0.0, 1.0), local);
    let c011 = corner_dot(lattice, vec3<f32>(0.0, 1.0, 1.0), local);
    let c111 = corner_dot(lattice, vec3<f32>(1.0, 1.0, 1.0), local);
    let x00 = mix(c000, c100, fade.x);
    let x10 = mix(c010, c110, fade.x);
    let x01 = mix(c001, c101, fade.x);
    let x11 = mix(c011, c111, fade.x);
    return mix(mix(x00, x10, fade.y), mix(x01, x11, fade.y), fade.z);
}

// The noise at a world position, 0..1, octaves summed and their weights
// normalised so more octaves add detail without widening the range.
fn noise_at(position: vec3<f32>) -> f32 {
    var sum = 0.0;
    var weight = 1.0;
    var total = 0.0;
    var at = position / pixel.noise_scale;
    for (var octave = 0u; octave < MAX_NOISE_OCTAVES; octave += 1u) {
        if octave >= pixel.noise_octaves {
            break;
        }
        sum += perlin(at) * weight;
        total += weight;
        weight *= 0.5;
        // Off the lattice of the octave before, so their corners do not align.
        at = at * 2.0 + vec3<f32>(17.31, 5.77, 41.13);
    }
    return clamp(0.5 + 0.5 * sum / total, 0.0, 1.0);
}

// What a cell whose noise reads `value` multiplies its base colour by.
// `PixelNoise::factor` on the Rust side computes the same expression.
fn noise_factor(value: f32) -> f32 {
    if value > pixel.noise_light_cutoff || value < pixel.noise_dark_cutoff {
        return 1.0;
    }
    return 1.0 + pixel.noise_strength * (2.0 * value - 1.0);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    let world_position = in.world_position.xyz;
    // Derivatives sit in uniform control flow, before anything branches.
    let dx = dpdx(world_position);
    let dy = dpdy(world_position);

    var cell = world_position;
    var steps = vec2<f32>(0.0);
    if pixel.pixel_size > 0.0 {
        cell = cell_centre(world_position, cut_axes(in.world_normal));
        steps = screen_steps(cell - world_position, dx, dy);
    }

    var moved = in;
    @if(VERTEX_UVS_A) {
        let du = dpdx(in.uv);
        let dv = dpdy(in.uv);
        moved.uv = in.uv + steps.x * du + steps.y * dv;
    }
    @if(VERTEX_UVS_B) {
        let du_b = dpdx(in.uv_b);
        let dv_b = dpdy(in.uv_b);
        moved.uv_b = in.uv_b + steps.x * du_b + steps.y * dv_b;
    }
    var pbr_input = pbr_input_from_standard_material(moved, is_front);

    if pixel.noise_strength != 0.0 {
        let factor = noise_factor(noise_at(cell));
        pbr_input.material.base_color = vec4<f32>(
            pbr_input.material.base_color.rgb * factor,
            pbr_input.material.base_color.a,
        );
    }

    pbr_input.material.base_color = pbr_functions::alpha_discard(
        pbr_input.material.flags,
        pbr_input.material.alpha_cutoff,
        pbr_input.material.base_color,
    );

    var out: FragmentOutput;
    out.color = pbr_functions::apply_pbr_lighting(pbr_input);
    out.color = pbr_functions::main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
