//! Lights a model's glTF file carries (`KHR_lights_punctual`), which Bevy's glTF loader spawns
//! with the model, set right where the loader reads the file differently from its authoring tool.

use bevy::asset::LoadContext;
use bevy::ecs::world::EntityWorldMut;
use bevy::gltf::extensions::{
    ErasedGltfExtensionHandler, GltfExtensionHandler, GltfExtensionHandlers,
};
use bevy::gltf::gltf::Node;
use bevy::prelude::*;

/// The custom property on a light that turns its shadows off: `shadows` set to `false` or `0` on
/// the light's data in Blender, exported with Include > Custom Properties.
pub const SHADOWS_PROPERTY: &str = "shadows";

/// Hands [`GltfLightFixes`] to the glTF loader, in the editor and the game alike. Added before or
/// after Bevy's `GltfPlugin`: the loader reads its handlers when the app finishes.
pub struct GltfLightsPlugin;

impl Plugin for GltfLightsPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .get_resource_or_init::<GltfExtensionHandlers>()
            .0
            .write_blocking()
            .push(Box::new(GltfLightFixes));
    }
}

/// Sets a point or spot light from a glTF file as its author lit it.
///
/// - It casts shadows, unless the light's [`SHADOWS_PROPERTY`] turns them off. glTF has no
///   shadow flag and Bevy's loader leaves them off, so a lamp would shine through floors and
///   catch the normal-mapped backs of the surfaces between.
/// - A spot shines from a point. Bevy's loader sets a spot's `radius`, the size of its source, to
///   its `range`, so a spot reaching 10 m would shine from a ball 10 m across. glTF carries no
///   source size, so the light gets Bevy's own.
#[derive(Clone)]
struct GltfLightFixes;

impl GltfExtensionHandler for GltfLightFixes {
    fn dyn_clone(&self) -> Box<dyn ErasedGltfExtensionHandler> {
        Box::new(self.clone())
    }

    fn on_spawn_light_point(
        &mut self,
        _: &mut LoadContext<'_>,
        node: &Node,
        entity: &mut EntityWorldMut,
    ) {
        let shadows = casts_shadows(node);
        if let Some(mut point) = entity.get_mut::<PointLight>() {
            point.shadow_maps_enabled = shadows;
        }
    }

    fn on_spawn_light_spot(
        &mut self,
        _: &mut LoadContext<'_>,
        node: &Node,
        entity: &mut EntityWorldMut,
    ) {
        let shadows = casts_shadows(node);
        if let Some(mut spot) = entity.get_mut::<SpotLight>() {
            spot.shadow_maps_enabled = shadows;
            spot.radius = SpotLight::default().radius;
        }
    }
}

/// Whether the light on `node` casts shadows: yes, unless its extras set [`SHADOWS_PROPERTY`] to
/// `false` or `0`.
fn casts_shadows(node: &Node) -> bool {
    let Some(extras) = node.light().and_then(|light| light.extras().clone()) else {
        return true;
    };
    shadows_in(extras.get())
}

/// [`SHADOWS_PROPERTY`] read from a light's extras, `json`: on unless it is `false` or `0`.
fn shadows_in(json: &str) -> bool {
    let Ok(serde_json::Value::Object(extras)) = serde_json::from_str(json) else {
        return true;
    };
    match extras.get(SHADOWS_PROPERTY) {
        Some(serde_json::Value::Bool(on)) => *on,
        Some(serde_json::Value::Number(n)) => n.as_f64() != Some(0.0),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_light_casts_shadows_unless_its_property_turns_them_off() {
        assert!(shadows_in("{}"));
        assert!(shadows_in(r#"{"other": 0}"#));
        assert!(shadows_in(r#"{"shadows": true}"#));
        assert!(shadows_in(r#"{"shadows": 1}"#));
        assert!(!shadows_in(r#"{"shadows": false}"#));
        assert!(!shadows_in(r#"{"shadows": 0}"#));
        assert!(shadows_in("not json"));
    }
}
