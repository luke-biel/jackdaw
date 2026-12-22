#![cfg(feature = "render")]
//! Lights in a model's glTF file: a spot shines from a point with the reach the file gives it,
//! and a light casts shadows unless its `shadows` property turns them off.

use bevy::asset::AssetApp;
use bevy::prelude::*;
use bevy::world_serialization::WorldAssetRoot;
use jackdaw_runtime::JackdawPlugin;

/// A glTF holding a spot light that reaches 10 m, and two point lights, the second with its
/// shadows turned off.
const LIGHTS_GLTF: &str = r#"{
  "asset": {"version": "2.0"},
  "extensionsUsed": ["KHR_lights_punctual"],
  "extensions": {"KHR_lights_punctual": {"lights": [
    {"type": "spot", "color": [1, 1, 1], "intensity": 100, "range": 10,
     "spot": {"innerConeAngle": 0.2, "outerConeAngle": 0.5}},
    {"type": "point", "color": [1, 1, 1], "intensity": 100, "name": "Shadowed"},
    {"type": "point", "color": [1, 1, 1], "intensity": 100, "name": "Fill",
     "extras": {"shadows": 0}}
  ]}},
  "scene": 0,
  "scenes": [{"nodes": [0, 1, 2]}],
  "nodes": [
    {"name": "Spot", "extensions": {"KHR_lights_punctual": {"light": 0}}},
    {"name": "Shadowed", "extensions": {"KHR_lights_punctual": {"light": 1}}},
    {"name": "Fill", "extensions": {"KHR_lights_punctual": {"light": 2}}}
  ]
}"#;

/// The lights of [`LIGHTS_GLTF`] once loaded: the spot, and each point light by name.
fn load_lights() -> (SpotLight, Vec<(String, PointLight)>) {
    let project = tempfile::tempdir().expect("tempdir");
    std::fs::write(project.path().join("lamp.gltf"), LIGHTS_GLTF).expect("gltf");
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    app.add_plugins(bevy::transform::TransformPlugin);
    app.add_plugins(bevy::asset::AssetPlugin {
        file_path: project.path().to_string_lossy().into_owned(),
        ..default()
    });
    app.add_plugins(bevy::world_serialization::WorldSerializationPlugin);
    app.init_asset::<Mesh>();
    app.add_plugins(JackdawPlugin);
    app.add_plugins(bevy::gltf::GltfPlugin::default());
    app.finish();
    app.cleanup();

    let scene = app
        .world()
        .resource::<AssetServer>()
        .load("lamp.gltf#Scene0");
    app.world_mut().spawn(WorldAssetRoot(scene));

    for _ in 0..500 {
        app.update();
        let spot = app
            .world_mut()
            .query::<&SpotLight>()
            .iter(app.world())
            .next()
            .cloned();
        let points: Vec<(String, PointLight)> = app
            .world_mut()
            .query::<(&Name, &PointLight)>()
            .iter(app.world())
            .map(|(name, light)| (name.to_string(), *light))
            .collect();
        if let Some(spot) = spot
            && points.len() == 2
        {
            return (spot, points);
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the file's lights did not spawn");
}

#[test]
fn a_spot_light_from_a_gltf_file_shines_from_a_point() {
    let (spot, _) = load_lights();
    assert_eq!(spot.range, 10.0, "it reaches as far as the file says");
    assert_eq!(
        spot.radius,
        SpotLight::default().radius,
        "it shines from a point, not a ball as wide as its reach"
    );
}

#[test]
fn a_light_from_a_gltf_file_casts_shadows_unless_turned_off() {
    let (spot, points) = load_lights();
    assert!(spot.shadow_maps_enabled, "the spot casts shadows");
    let shadows = |name: &str| {
        points
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, light)| light.shadow_maps_enabled)
            .unwrap_or_else(|| panic!("no point light {name}"))
    };
    assert!(shadows("Shadowed"), "a light casts shadows by default");
    assert!(!shadows("Fill"), "`shadows: 0` turns them off");
}
