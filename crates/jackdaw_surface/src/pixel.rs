//! A standard material drawn in coarse world-space pixels, with blotches of
//! noise lightening and darkening it.
//!
//! [`PixelSurface`] extends [`StandardMaterial`]. Each face is cut into square
//! cells [`PixelSurface::pixel_size`] metres across, on the two world axes the
//! face lies most along, and every texture the base material binds is read once
//! per cell, at the cell's centre. The pixels therefore keep one size in the
//! world whatever the mesh's UVs, and line up across neighbouring faces.
//!
//! [`PixelNoise`] then multiplies the base colour by a factor read from
//! 3D Perlin noise at the cell's centre, so the blotches are made of whole
//! pixels too. [`PixelNoise::factor`] is the whole of that decision and is
//! shared with the shader, which computes the same expression.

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

/// World-space pixels and noise over a standard material.
#[derive(Asset, AsBindGroup, Reflect, Clone, Debug)]
#[reflect(Default, Clone)]
#[uniform(100, PixelSurfaceUniform)]
pub struct PixelSurface {
    /// Metres across one pixel: `0.02` is a 2 cm pixel. `0` reads the textures
    /// as the base material does.
    pub pixel_size: f32,
    pub noise: PixelNoise,
}

impl Default for PixelSurface {
    fn default() -> Self {
        Self {
            pixel_size: 0.02,
            noise: PixelNoise::default(),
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
            noise: PixelNoise {
                scale: 0.0,
                octaves: 40,
                ..default()
            },
        };
        let uniform = surface.uniform();
        assert_eq!(uniform.pixel_size, 0.0);
        assert!(uniform.noise_scale > 0.0);
        assert_eq!(uniform.noise_octaves, MAX_NOISE_OCTAVES);
    }
}
