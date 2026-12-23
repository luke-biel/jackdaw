//! A standard material drawn in coarse world-space pixels, with blotches of
//! noise lightening and darkening it.
//!
//! [`PixelSurface`] extends [`StandardMaterial`]. Each face is cut into square
//! cells [`PixelSurface::pixel_size`] metres across, on the two world axes the
//! face lies most along, and every texture the base material binds is read once
//! per cell, where [`PixelSample`] says: at the cell's centre, at a random point
//! of it, or, for the base colour, averaged over it. The pixels therefore keep
//! one size in the world whatever the mesh's UVs, and line up across
//! neighbouring faces.
//!
//! [`PixelNoise`] then multiplies the base colour by a factor read from
//! 3D Perlin noise at the cell's centre, so the blotches are made of whole
//! pixels too. [`PixelNoise::factor`] is the whole of that decision and is
//! shared with the shader, which computes the same expression.
//!
//! [`PixelHue`] reads a second noise, of its own size, at the same cell centre
//! and turns the cell's hue and scales its saturation by it, so patches drift
//! warmer and cooler. [`PixelHue::shift_at`] and [`PixelHue::saturation_at`]
//! are what the shader computes.
//!
//! [`PixelSurface::vertex_light`] reads the mesh's vertex colours as light
//! baked into it instead of a tint.

use bevy::asset::embedded_asset;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{AsBindGroup, AsBindGroupShaderType, ShaderType};
use bevy::render::texture::GpuImage;
use bevy::shader::ShaderRef;

const SHADER_PATH: &str = "embedded://jackdaw_surface/shaders/pixel_surface.wesl";

/// The most octaves of noise the shader sums.
pub const MAX_NOISE_OCTAVES: u32 = 6;

/// The material an entity wears to be drawn in world-space pixels.
pub type PixelSurfaceMaterial = ExtendedMaterial<StandardMaterial, PixelSurface>;

/// Where in its cell a pixel reads the textures.
#[derive(Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[reflect(Default, Clone, PartialEq)]
pub enum PixelSample {
    /// Every map at the cell's centre: pixels repeat the texture's pattern.
    #[default]
    Centre,
    /// The base colour averaged over the cell, on a grid of
    /// [`AVERAGE_SAMPLES`] by [`AVERAGE_SAMPLES`] points; the other maps at its
    /// centre. Softer pixels that hold the texture's mean colour.
    Average,
    /// Every map at one point of the cell, the same each frame, picked by a
    /// hash of where the cell is: pixels lose the texture's pattern.
    Random,
}

impl PixelSample {
    /// The number the shader reads for this way.
    pub fn index(self) -> u32 {
        match self {
            Self::Centre => 0,
            Self::Average => 1,
            Self::Random => 2,
        }
    }
}

/// How many points along each side of a cell [`PixelSample::Average`] reads.
pub const AVERAGE_SAMPLES: u32 = 4;

/// How the noise lightens and darkens a surface.
///
/// The noise reads `0..1` at each cell, `0.5` on average and rarely past
/// `0.2..0.8`. A cell reading `n` has its base colour multiplied by
/// `1 + strength * (2n - 1)`, unless `n` is past either cutoff.
#[derive(Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Default, Clone, PartialEq)]
pub struct PixelNoise {
    /// How far the noise moves the colour, `0..1`: at `0.3` the darkest cells
    /// take 70% of their colour and the lightest 130%. `0` turns the noise off.
    pub strength: f32,
    /// Metres across one blotch of the coarsest octave.
    pub scale: f32,
    /// Layers of finer noise summed over the coarsest, `1..=6`; each is half the
    /// size and half the weight of the one before.
    pub octaves: u32,
    /// Cells whose noise reads above this keep their own colour. `1` cuts none.
    pub light_cutoff: f32,
    /// Cells whose noise reads below this keep their own colour. `0` cuts none.
    pub dark_cutoff: f32,
}

impl Default for PixelNoise {
    fn default() -> Self {
        Self {
            strength: 0.2,
            scale: 0.5,
            octaves: 2,
            light_cutoff: 1.0,
            dark_cutoff: 0.0,
        }
    }
}

impl PixelNoise {
    /// What a cell whose noise reads `value`, `0..1`, multiplies its base
    /// colour by. The shader computes this same expression.
    pub fn factor(&self, value: f32) -> f32 {
        if value > self.light_cutoff || value < self.dark_cutoff {
            return 1.0;
        }
        1.0 + self.strength * (2.0 * value - 1.0)
    }
}

/// How a second noise turns the colour's hue.
///
/// The noise reads `0..1` at each cell, as [`PixelNoise`]'s does but from its
/// own field. A cell reading `n` has its hue turned by `shift * (2n - 1)`
/// degrees and its saturation multiplied by `1 + saturation * (2n - 1)`, in
/// HSV over the linear base colour; its value, the brightest channel, is kept.
#[derive(Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Default, Clone, PartialEq)]
pub struct PixelHue {
    /// The most degrees a cell's hue turns either way. `0` turns the hue off.
    pub shift: f32,
    /// How far the same noise moves the saturation, `0..1`: at `0.3` cells
    /// take 70% to 130% of their saturation. `0` leaves it.
    pub saturation: f32,
    /// Metres across one patch of the coarsest octave.
    pub scale: f32,
    /// Layers of finer noise, `1..=6`, as [`PixelNoise::octaves`].
    pub octaves: u32,
}

impl Default for PixelHue {
    fn default() -> Self {
        Self {
            shift: 0.0,
            saturation: 0.0,
            scale: 1.0,
            octaves: 2,
        }
    }
}

impl PixelHue {
    /// The degrees a cell whose hue noise reads `value`, `0..1`, turns its hue.
    pub fn shift_at(&self, value: f32) -> f32 {
        self.shift * (2.0 * value - 1.0)
    }

    /// What a cell whose hue noise reads `value` multiplies its saturation by.
    pub fn saturation_at(&self, value: f32) -> f32 {
        (1.0 + self.saturation * (2.0 * value - 1.0)).max(0.0)
    }
}

/// World-space pixels and noise over a standard material.
#[derive(Asset, AsBindGroup, Reflect, Clone, Debug)]
#[reflect(Default, Clone)]
#[uniform(100, PixelSurfaceUniform)]
pub struct PixelSurface {
    /// Metres across one pixel: `0.02` is a 2 cm pixel. `0` reads the textures
    /// as the base material does.
    pub pixel_size: f32,
    /// Where in its cell each pixel reads the textures.
    pub sample: PixelSample,
    pub noise: PixelNoise,
    pub hue: PixelHue,
    /// Whether the mesh's vertex colours are light falling on it, in lux, that
    /// the surface reflects on top of the scene's own, rather than a tint of
    /// its colour. A mesh with no vertex colours is not changed.
    pub vertex_light: bool,
}

impl Default for PixelSurface {
    fn default() -> Self {
        Self {
            pixel_size: 0.02,
            sample: PixelSample::default(),
            noise: PixelNoise::default(),
            hue: PixelHue::default(),
            vertex_light: false,
        }
    }
}

/// The pixel half of the material's bind group, as the shader reads it.
#[derive(Clone, Default, ShaderType)]
pub struct PixelSurfaceUniform {
    pub pixel_size: f32,
    pub noise_strength: f32,
    pub noise_scale: f32,
    pub noise_light_cutoff: f32,
    pub noise_dark_cutoff: f32,
    pub noise_octaves: u32,
    /// Turns of the hue, a turn being 360 degrees.
    pub hue_shift: f32,
    pub hue_saturation: f32,
    pub hue_scale: f32,
    pub hue_octaves: u32,
    /// [`PixelSample::index`].
    pub sample: u32,
    /// 1 where the vertex colours are light, 0 where they tint.
    pub vertex_light: u32,
}

impl PixelSurface {
    /// The dials as the shader reads them, each held in the range it can draw.
    fn uniform(&self) -> PixelSurfaceUniform {
        PixelSurfaceUniform {
            pixel_size: self.pixel_size.max(0.0),
            noise_strength: self.noise.strength,
            // A blotch smaller than nothing would divide by zero.
            noise_scale: self.noise.scale.max(0.001),
            noise_light_cutoff: self.noise.light_cutoff,
            noise_dark_cutoff: self.noise.dark_cutoff,
            noise_octaves: self.noise.octaves.clamp(1, MAX_NOISE_OCTAVES),
            hue_shift: self.hue.shift / 360.0,
            hue_saturation: self.hue.saturation,
            hue_scale: self.hue.scale.max(0.001),
            hue_octaves: self.hue.octaves.clamp(1, MAX_NOISE_OCTAVES),
            sample: self.sample.index(),
            vertex_light: u32::from(self.vertex_light),
        }
    }
}

impl AsBindGroupShaderType<PixelSurfaceUniform> for PixelSurface {
    fn as_bind_group_shader_type(&self, _images: &RenderAssets<GpuImage>) -> PixelSurfaceUniform {
        self.uniform()
    }
}

impl MaterialExtension for PixelSurface {
    fn fragment_shader() -> ShaderRef {
        SHADER_PATH.into()
    }
}

/// Registers the pixel material, its shader and its reflected types, so a scene
/// naming one renders it.
pub struct PixelSurfacePlugin;

impl Plugin for PixelSurfacePlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "shaders/pixel_surface.wesl");
        app.add_plugins(MaterialPlugin::<PixelSurfaceMaterial>::default())
            .register_type::<PixelSurface>()
            .register_type::<PixelNoise>()
            .register_type::<PixelHue>()
            .register_type::<PixelSample>()
            .register_asset_reflect::<PixelSurfaceMaterial>()
            .register_type_data::<PixelSurfaceMaterial, bevy::reflect::std_traits::ReflectDefault>(
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shader source, for the textual binding checks below: it is WESL with
    /// shader flags and cannot be compiled here.
    const SHADER_SOURCE: &str = include_str!("shaders/pixel_surface.wesl");

    #[test]
    fn the_uniform_is_declared_in_the_shader_at_its_derive_index() {
        assert!(SHADER_SOURCE.contains(
            "@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> pixel: PixelSurfaceUniform;"
        ));
    }

    /// The uniform is one buffer built from [`PixelSurfaceUniform`]'s fields in
    /// declaration order, so the WGSL struct has to list them in the same order.
    #[test]
    fn the_uniform_struct_matches_the_rust_field_order() {
        let start = SHADER_SOURCE
            .find("struct PixelSurfaceUniform {")
            .expect("PixelSurfaceUniform is declared");
        let body = &SHADER_SOURCE[start..];
        let body = &body[..body.find('}').expect("PixelSurfaceUniform is closed")];
        let mut at = 0usize;
        for field in [
            "pixel_size: f32",
            "noise_strength: f32",
            "noise_scale: f32",
            "noise_light_cutoff: f32",
            "noise_dark_cutoff: f32",
            "noise_octaves: u32",
            "hue_shift: f32",
            "hue_saturation: f32",
            "hue_scale: f32",
            "hue_octaves: u32",
            "sample: u32",
            "vertex_light: u32",
        ] {
            let found = body[at..].find(field).unwrap_or_else(|| {
                panic!("the shader declares `{field}` after the field above it")
            });
            at += found + field.len();
        }
    }

    #[test]
    fn the_shader_caps_the_octaves_where_the_material_does() {
        assert!(SHADER_SOURCE.contains(&format!(
            "const MAX_NOISE_OCTAVES: u32 = {MAX_NOISE_OCTAVES}u;"
        )));
    }

    #[test]
    fn the_shader_reads_the_sampling_ways_by_their_numbers() {
        assert!(
            SHADER_SOURCE.contains(&format!("const AVERAGE_SAMPLES: u32 = {AVERAGE_SAMPLES}u;"))
        );
        for (way, name) in [
            (PixelSample::Centre, "SAMPLE_CENTRE"),
            (PixelSample::Average, "SAMPLE_AVERAGE"),
            (PixelSample::Random, "SAMPLE_RANDOM"),
        ] {
            assert!(
                SHADER_SOURCE.contains(&format!("const {name}: u32 = {}u;", way.index())),
                "{name}"
            );
        }
    }

    #[test]
    fn noise_at_its_middle_leaves_the_colour_alone() {
        assert_eq!(PixelNoise::default().factor(0.5), 1.0);
    }

    #[test]
    fn strength_spreads_the_factor_both_ways() {
        let noise = PixelNoise {
            strength: 0.3,
            ..default()
        };
        assert!((noise.factor(0.0) - 0.7).abs() < 1e-6);
        assert!((noise.factor(1.0) - 1.3).abs() < 1e-6);
    }

    #[test]
    fn cells_past_a_cutoff_keep_their_own_colour() {
        let noise = PixelNoise {
            strength: 0.5,
            light_cutoff: 0.7,
            dark_cutoff: 0.4,
            ..default()
        };
        assert_eq!(noise.factor(0.8), 1.0);
        assert_eq!(noise.factor(0.3), 1.0);
        assert!(noise.factor(0.6) > 1.0);
        assert!(noise.factor(0.45) < 1.0);
    }

    #[test]
    fn the_uniform_keeps_the_dials_in_range() {
        let surface = PixelSurface {
            pixel_size: -1.0,
            sample: PixelSample::Centre,
            noise: PixelNoise {
                scale: 0.0,
                octaves: 40,
                ..default()
            },
            hue: PixelHue {
                shift: 90.0,
                scale: -1.0,
                octaves: 0,
                ..default()
            },
            vertex_light: false,
        };
        let uniform = surface.uniform();
        assert_eq!(uniform.pixel_size, 0.0);
        assert!(uniform.noise_scale > 0.0);
        assert_eq!(uniform.noise_octaves, MAX_NOISE_OCTAVES);
        assert_eq!(uniform.hue_shift, 0.25);
        assert!(uniform.hue_scale > 0.0);
        assert_eq!(uniform.hue_octaves, 1);
    }

    #[test]
    fn the_hue_turns_both_ways_and_rests_at_the_middle() {
        let hue = PixelHue {
            shift: 20.0,
            saturation: 0.4,
            ..default()
        };
        assert_eq!(hue.shift_at(0.5), 0.0);
        assert!((hue.shift_at(0.0) + 20.0).abs() < 1e-6);
        assert!((hue.shift_at(1.0) - 20.0).abs() < 1e-6);
        assert_eq!(hue.saturation_at(0.5), 1.0);
        assert!((hue.saturation_at(1.0) - 1.4).abs() < 1e-6);
    }

    #[test]
    fn saturation_never_goes_below_grey() {
        let hue = PixelHue {
            saturation: 3.0,
            ..default()
        };
        assert_eq!(hue.saturation_at(0.0), 0.0);
    }
}
