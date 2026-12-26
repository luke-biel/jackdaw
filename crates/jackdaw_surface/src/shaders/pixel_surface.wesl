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
// pixels. A second noise, from its own field, turns the cell's hue and scales
// its saturation.
//
// With `vertex_light` set, the vertex colour is light in lux falling on the
// surface: it leaves the base colour alone and is reflected beside the scene's.

import bevy_render::bindless::{bindless_samplers_filtering, bindless_textures_2d};
import bevy_render::maths::PI;
import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions,
    pbr_bindings,
    pbr_types,
    mesh_bindings::mesh,
    mesh_view_bindings::view,
};

@if(MATERIAL_OIT_ENABLED)
import bevy_core_pipeline::oit::draw::oit_draw;

const MAX_NOISE_OCTAVES: u32 = 6u;

// `PixelSample::index`.
const SAMPLE_CENTRE: u32 = 0u;
const SAMPLE_AVERAGE: u32 = 1u;
const SAMPLE_RANDOM: u32 = 2u;
// Points along each side of a cell `SAMPLE_AVERAGE` reads.
const AVERAGE_SAMPLES: u32 = 4u;

struct PixelSurfaceUniform {
    pixel_size: f32,
    noise_strength: f32,
    noise_scale: f32,
    noise_light_cutoff: f32,
    noise_dark_cutoff: f32,
    noise_octaves: u32,
    hue_shift: f32,
    hue_saturation: f32,
    hue_scale: f32,
    hue_octaves: u32,
    sample: u32,
    vertex_light: u32,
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

// A point of the cell around `centre`, the same for the cell every frame:
// within half a cell of the centre along the cut axes.
fn cell_random_point(centre: vec3<f32>, axes: vec3<f32>) -> vec3<f32> {
    let size = pixel.pixel_size;
    let words = pcg3d(bitcast<vec3<u32>>(vec3<i32>(floor(centre / size))));
    let jitter = vec3<f32>(words) * (1.0 / 4294967295.0) - 0.5;
    return centre + jitter * size * axes;
}

// The two world axes a face with these cut axes is cut along.
fn cut_basis(axes: vec3<f32>) -> array<vec3<f32>, 2> {
    if axes.x == 0.0 {
        return array<vec3<f32>, 2>(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 0.0, 1.0));
    }
    if axes.y == 0.0 {
        return array<vec3<f32>, 2>(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0));
    }
    return array<vec3<f32>, 2>(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0));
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

// The noise field turned off the world's axes, Euler XYZ (0.6, 0.9, 0.3)
// radians: cell centres sit on a grid along those axes, and a grid of the same
// spacing as the noise's lattice, or a multiple of it, would read every cell at
// the same point of a lattice cell, all one value. Blender's preview turns its
// noise by the same angles.
const NOISE_TURN: mat3x3<f32> = mat3x3<f32>(
    vec3<f32>(0.593847, 0.183698, -0.783327),
    vec3<f32>(0.178642, 0.919182, 0.350987),
    vec3<f32>(0.784496, -0.348367, 0.513037),
);

// The noise at a world position, 0..1, octaves summed and their weights
// normalised so more octaves add detail without widening the range.
fn noise_at(position: vec3<f32>, scale: f32, octaves: u32) -> f32 {
    var sum = 0.0;
    var weight = 1.0;
    var total = 0.0;
    var at = NOISE_TURN * position / scale;
    for (var octave = 0u; octave < MAX_NOISE_OCTAVES; octave += 1u) {
        if octave >= octaves {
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

// The hue noise's field: the light and dark noise's, moved far off, so the two
// do not follow each other.
const HUE_FIELD: vec3<f32> = vec3<f32>(311.7, -127.3, 89.1);

fn rgb_to_hsv(c: vec3<f32>) -> vec3<f32> {
    let high = max(c.r, max(c.g, c.b));
    let low = min(c.r, min(c.g, c.b));
    let span = high - low;
    var h = 0.0;
    if span > 0.0 {
        if high == c.r {
            h = (c.g - c.b) / span;
        } else if high == c.g {
            h = 2.0 + (c.b - c.r) / span;
        } else {
            h = 4.0 + (c.r - c.g) / span;
        }
        h = fract(h / 6.0);
    }
    var s = 0.0;
    if high > 0.0 {
        s = span / high;
    }
    return vec3<f32>(h, s, high);
}

fn hsv_to_rgb(c: vec3<f32>) -> vec3<f32> {
    let k = vec3<f32>(1.0, 2.0 / 3.0, 1.0 / 3.0);
    let p = abs(fract(vec3<f32>(c.x) + k) * 6.0 - 3.0);
    return c.z * mix(vec3<f32>(1.0), clamp(p - 1.0, vec3<f32>(0.0), vec3<f32>(1.0)), c.y);
}

// The colour with its hue turned and its saturation scaled by the hue noise
// reading `value`. `PixelHue::shift_at` and `saturation_at` compute the same.
fn shift_hue(colour: vec3<f32>, value: f32) -> vec3<f32> {
    let spread = 2.0 * value - 1.0;
    var hsv = rgb_to_hsv(colour);
    hsv.x = fract(hsv.x + pixel.hue_shift * spread);
    hsv.y = clamp(hsv.y * max(1.0 + pixel.hue_saturation * spread, 0.0), 0.0, 1.0);
    return hsv_to_rgb(hsv);
}

// The base colour texture's mean over the cell around `centre`, read on a grid
// of points, each moved to UVs as the fragment's own are. White when the
// material binds no base colour texture.
fn average_base_colour(
    in: VertexOutput,
    centre: vec3<f32>,
    axes: vec3<f32>,
    dx: vec3<f32>,
    dy: vec3<f32>,
    du: vec2<f32>,
    dv: vec2<f32>,
    uv: vec2<f32>,
    flags: u32,
    uv_transform: mat3x3<f32>,
) -> vec4<f32> {
    if (flags & pbr_types::STANDARD_MATERIAL_FLAGS_BASE_COLOR_TEXTURE_BIT) == 0u {
        return vec4<f32>(1.0);
    }
    let slot = mesh[in.instance_index].material_and_lightmap_bind_group_slot & 0xffffu;
    @if(BINDLESS)
    let texture = bindless_textures_2d[pbr_bindings::material_indices[slot].base_color_texture];
    @else
    let texture = pbr_bindings::base_color_texture;
    @if(BINDLESS)
    let sampler_ = bindless_samplers_filtering[pbr_bindings::material_indices[slot].base_color_sampler];
    @else
    let sampler_ = pbr_bindings::base_color_sampler;
    let basis = cut_basis(axes);
    let size = pixel.pixel_size;
    let world_position = in.world_position.xyz;
    var sum = vec4<f32>(0.0);
    for (var i = 0u; i < AVERAGE_SAMPLES; i += 1u) {
        for (var j = 0u; j < AVERAGE_SAMPLES; j += 1u) {
            let along = (vec2<f32>(f32(i), f32(j)) + 0.5) / f32(AVERAGE_SAMPLES) - 0.5;
            let point = centre + (basis[0] * along.x + basis[1] * along.y) * size;
            let steps = screen_steps(point - world_position, dx, dy);
            let at = uv + steps.x * du + steps.y * dv;
            let coords = (uv_transform * vec3<f32>(at, 1.0)).xy;
            sum += textureSampleLevel(texture, sampler_, coords, 0.0);
        }
    }
    return sum / f32(AVERAGE_SAMPLES * AVERAGE_SAMPLES);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    @if(VISIBILITY_RANGE_DITHER)
    pbr_functions::visibility_range_dither(in.position, in.visibility_range_dither);

    let world_position = in.world_position.xyz;
    // Derivatives sit in uniform control flow, before anything branches.
    let dx = dpdx(world_position);
    let dy = dpdy(world_position);

    let axes = cut_axes(in.world_normal);
    var cell = world_position;
    var read_at = world_position;
    var steps = vec2<f32>(0.0);
    if pixel.pixel_size > 0.0 {
        cell = cell_centre(world_position, axes);
        read_at = cell;
        if pixel.sample == SAMPLE_RANDOM {
            read_at = cell_random_point(cell, axes);
        }
        steps = screen_steps(read_at - world_position, dx, dy);
    }

    var moved = in;
    var baked = vec3<f32>(0.0);
    @if(VERTEX_COLORS) {
        if pixel.vertex_light != 0u {
            baked = in.color.rgb;
            moved.color = vec4<f32>(1.0);
        }
    }
    var du = vec2<f32>(0.0);
    var dv = vec2<f32>(0.0);
    @if(VERTEX_UVS_A) {
        du = dpdx(in.uv);
        dv = dpdy(in.uv);
        moved.uv = in.uv + steps.x * du + steps.y * dv;
    }
    @if(VERTEX_UVS_B) {
        let du_b = dpdx(in.uv_b);
        let dv_b = dpdy(in.uv_b);
        moved.uv_b = in.uv_b + steps.x * du_b + steps.y * dv_b;
    }
    var pbr_input = pbr_input_from_standard_material(moved, is_front);

    // The base colour's texture averaged over the cell, in place of its read
    // at the centre: the factor, and the vertex colour, as the standard
    // material applies them.
    @if(VERTEX_UVS_A && !STANDARD_MATERIAL_BASE_COLOR_UV_B) {
        if pixel.sample == SAMPLE_AVERAGE && pixel.pixel_size > 0.0 {
            let slot = mesh[in.instance_index].material_and_lightmap_bind_group_slot & 0xffffu;
            @if(BINDLESS)
            let factor = pbr_bindings::material_array[pbr_bindings::material_indices[slot].material].base_color;
            @else
            let factor = pbr_bindings::material.base_color;
            var colour = factor;
            @if(VERTEX_COLORS) {
                colour *= moved.color;
            }
            pbr_input.material.base_color = colour * average_base_colour(
                in,
                cell,
                axes,
                dx,
                dy,
                du,
                dv,
                in.uv,
                pbr_input.material.flags,
                pbr_input.material.uv_transform,
            );
        }
    }

    if pixel.noise_strength != 0.0 {
        let factor = noise_factor(noise_at(cell, pixel.noise_scale, pixel.noise_octaves));
        pbr_input.material.base_color = vec4<f32>(
            pbr_input.material.base_color.rgb * factor,
            pbr_input.material.base_color.a,
        );
    }

    if pixel.hue_shift != 0.0 || pixel.hue_saturation != 0.0 {
        let value = noise_at(cell + HUE_FIELD, pixel.hue_scale, pixel.hue_octaves);
        pbr_input.material.base_color = vec4<f32>(
            shift_hue(pbr_input.material.base_color.rgb, value),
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
    // Baked light has no direction left to glint by, so a metal reflects it as
    // evenly as any other surface.
    let reflected = pbr_input.material.base_color.rgb * baked * (view.exposure / PI);
    out.color = vec4<f32>(out.color.rgb + reflected, out.color.a);
    out.color = pbr_functions::main_pass_post_lighting_processing(pbr_input, out.color);

    // With order-independent transparency on, a see-through fragment goes to its
    // buffer, as in the standard material: the pipeline does not blend it.
    @if(MATERIAL_OIT_ENABLED) {
        let alpha_mode = pbr_input.material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_RESERVED_BITS;
        if alpha_mode == pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_BLEND {
            oit_draw(in.position, vec4<f32>(out.color.rgb * out.color.a, out.color.a));
            discard;
        }
        // These are premultiplied already.
        if alpha_mode == pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_PREMULTIPLIED
            || alpha_mode == pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_ADD {
            oit_draw(in.position, out.color);
            discard;
        }
    }
    return out;
}
