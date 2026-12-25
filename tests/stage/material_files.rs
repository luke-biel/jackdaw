//! The Materials panel over material files of every kind: it lists them,
//! creates them, and edits each through the fields its file holds.

use std::path::Path;

use bevy::prelude::*;
use bevy::ui_widgets::ValueChange;
use jackdaw::asset_index::AssetIndex;
use jackdaw::commands::CommandHistory;
use jackdaw::definition_assets::OpenDefinition;
use jackdaw::material_browser::MaterialBrowserGrid;
use jackdaw::material_preview::MaterialPreviewState;
use jackdaw::selection::Selection;
use jackdaw::worn_material::WornMaterial;
use jackdaw_api::prelude::*;
use jackdaw_runtime::{game_settings_file, read_pixel_size};
use jackdaw_scene_types::PropertyValue;
use jackdaw_surface::{PixelSize, PixelSurfaceMaterial};

use crate::util::{self, OperatorResultExt as _};

const PIXEL_KINDS: &str = "bevy_pbr::extended_material::ExtendedMaterial<\
    bevy_pbr::pbr_material::StandardMaterial, jackdaw_surface::pixel::PixelSurface>";

/// A project holding the textures `moss_color` and `slate_color`, and `files`
/// under `assets/materials`, in the editor's own layout, which shows the
/// Materials panel and the inspector.
fn editor(files: &[(&str, String)]) -> (App, tempfile::TempDir) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let assets = tmp.path().join("assets");
    std::fs::create_dir_all(assets.join("materials")).expect("the folders");
    std::fs::create_dir_all(assets.join("textures")).expect("the folders");
    for texture in ["moss_color", "slate_color"] {
        image::RgbaImage::from_pixel(1, 1, image::Rgba([90, 120, 60, 255]))
            .save(assets.join(format!("textures/{texture}.png")))
            .expect("a texture");
    }
    for (name, text) in files {
        std::fs::write(assets.join(format!("materials/{name}.bsn")), text).expect("a material");
    }
    let mut app = util::editor_test_app_reading(&assets);
    app.world_mut()
        .insert_resource(jackdaw::project::ProjectRoot {
            root: tmp.path().to_path_buf(),
            config: default(),
        });
    app.world_mut()
        .resource_mut::<NextState<jackdaw::AppState>>()
        .set(jackdaw::AppState::Editor);
    app.update();
    settle(&mut app);
    (app, tmp)
}

fn pixel_surface(name: &str) -> String {
    jackdaw::asset_files::asset_file_text(
        PIXEL_KINDS,
        &format!(
            "#{name}\n{PIXEL_KINDS} {{\n    \
             base: bevy_pbr::pbr_material::StandardMaterial {{\n        \
             base_color_texture: \"textures/{name}_color.png\",\n    }},\n    \
             extension: jackdaw_surface::pixel::PixelSurface {{\n        \
             sample: jackdaw_surface::pixel::PixelSample::Random,\n    }},\n}}\n"
        ),
    )
}

/// Long enough for the texture walk on the IO pool to land and be listed.
fn settle(app: &mut App) {
    for _ in 0..20 {
        app.update();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[track_caller]
fn call(app: &mut App, id: &'static str, params: &[(&'static str, PropertyValue)]) {
    let mut call = app.world_mut().operator(id);
    for (key, value) in params {
        call = call.param(*key, value.clone());
    }
    call.call()
        .expect("the operator dispatches")
        .assert_finished();
    for _ in 0..4 {
        app.update();
    }
}

/// The names the panel's tiles show.
fn tiles(app: &mut App) -> Vec<String> {
    let grid = app
        .world_mut()
        .query_filtered::<Entity, With<MaterialBrowserGrid>>()
        .single(app.world())
        .expect("one grid");
    let mut below = vec![grid];
    let mut names = Vec::new();
    while let Some(entity) = below.pop() {
        if let Some(text) = app.world().get::<Text>(entity) {
            names.push(text.0.clone());
        }
        if let Some(children) = app.world().get::<Children>(entity) {
            below.extend(children.iter().collect::<Vec<_>>());
        }
    }
    names.sort();
    names
}

/// The control writing `field` of a pixel surface, wherever it is mounted.
fn rows(app: &mut App, field: &str) -> Vec<Entity> {
    let entities: Vec<Entity> = app
        .world_mut()
        .query::<Entity>()
        .iter(app.world())
        .collect();
    entities
        .into_iter()
        .filter(|&entity| {
            jackdaw::inspector::field_edited_by(app.world(), entity)
                .is_some_and(|(_, edited)| edited == field)
        })
        .collect()
}

fn previewed(app: &App) -> Option<WornMaterial> {
    app.world()
        .resource::<MaterialPreviewState>()
        .active_material
        .clone()
}

fn held(app: &App, name: &str) -> WornMaterial {
    app.world()
        .resource::<AssetIndex>()
        .get(Path::new(&format!("materials/{name}.bsn")))
        .and_then(|entry| WornMaterial::of_handle(entry.value.handle()?.clone()))
        .expect("the project holds the material")
}

fn strength(app: &App, name: &str) -> f32 {
    let WornMaterial::Pixel(handle) = held(app, name) else {
        panic!("{name} is a pixel surface");
    };
    app.world()
        .resource::<Assets<PixelSurfaceMaterial>>()
        .get(&handle)
        .expect("it is loaded")
        .extension
        .noise
        .strength
}

fn on_disk(tmp: &tempfile::TempDir, name: &str) -> String {
    std::fs::read_to_string(tmp.path().join(format!("assets/materials/{name}.bsn")))
        .expect("the file reads")
}

const STRENGTH: &str = "extension.noise.strength";

fn set_strength(app: &mut App, value: f64, is_final: bool) {
    let row = rows(app, STRENGTH)[0];
    app.world_mut().trigger(ValueChange {
        source: row,
        value,
        is_final,
    });
    for _ in 0..3 {
        app.update();
    }
}

#[test]
fn a_material_of_another_kind_is_listed_and_its_textures_are_not_offered_again() {
    let (mut app, _tmp) = editor(&[("moss", pixel_surface("moss"))]);

    assert_eq!(
        tiles(&mut app),
        ["None", "moss", "slate"],
        "moss once, as its file, and slate as the texture set no file names"
    );
}

#[test]
fn every_field_of_the_file_is_edited_on_the_panel_and_written_to_it() {
    let (mut app, tmp) = editor(&[("moss", pixel_surface("moss"))]);
    let mesh = app.world_mut().spawn(Transform::default()).id();
    jackdaw::selection::select_only(app.world_mut(), mesh);
    call(
        &mut app,
        "material.select",
        &[("material", "materials/moss.bsn".into())],
    );
    for field in [
        STRENGTH,
        "extension.hue.saturation",
        "extension.vertex_light",
        "base.perceptual_roughness",
        "base.double_sided",
    ] {
        assert_eq!(rows(&mut app, field).len(), 1, "one row for {field}");
    }
    let before = strength(&app, "moss");
    let file = on_disk(&tmp, "moss");

    set_strength(&mut app, 0.4, false);
    set_strength(&mut app, 0.6, false);
    assert_eq!(strength(&app, "moss"), 0.6, "a drag is drawn as it goes");
    assert_eq!(on_disk(&tmp, "moss"), file, "and not written until it ends");

    set_strength(&mut app, 0.7, true);
    assert_eq!(strength(&app, "moss"), 0.7);
    assert!(
        on_disk(&tmp, "moss").contains("strength: 0.7"),
        "{}",
        on_disk(&tmp, "moss")
    );
    assert_eq!(
        app.world().resource::<Selection>().primary(),
        Some(mesh),
        "editing a material leaves the scene's selection alone"
    );

    app.world_mut()
        .resource_scope(|world, mut history: Mut<CommandHistory>| history.undo(world));
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(
        strength(&app, "moss"),
        before,
        "one undo takes the drag back"
    );
    assert!(!on_disk(&tmp, "moss").contains("strength: 0.7"));
}

#[test]
fn a_material_of_each_kind_is_created_by_name_and_put_on_the_panel() {
    let (mut app, tmp) = editor(&[]);
    for (kind, name) in [
        ("material", "plain"),
        ("pixel_surface", "pixels"),
        ("layered_surface", "snowy"),
        ("foliage", "leaves"),
        ("water", "lake"),
    ] {
        call(
            &mut app,
            "material.new",
            &[("kind", kind.into()), ("name", name.into())],
        );
        assert!(
            tmp.path()
                .join(format!("assets/materials/{name}.bsn"))
                .exists(),
            "{name} has a file"
        );
        assert_eq!(previewed(&app), Some(held(&app, name)), "{name} is shown");
        assert!(tiles(&mut app).contains(&name.to_string()));
        let roughness = if kind == "material" {
            "perceptual_roughness"
        } else {
            "base.perceptual_roughness"
        };
        assert_eq!(rows(&mut app, roughness).len(), 1, "{name} has its fields");
    }
}

/// Rows name the type they write and not the file, so the inspector and the
/// panel never hold two materials of one kind.
#[test]
fn the_panel_and_the_inspector_stay_on_one_material_file() {
    let (mut app, _tmp) = editor(&[
        ("moss", pixel_surface("moss")),
        ("slate", pixel_surface("slate")),
    ]);
    call(
        &mut app,
        "asset.open",
        &[("path", "materials/moss.bsn".into())],
    );
    assert_eq!(previewed(&app), Some(held(&app, "moss")));
    assert_eq!(rows(&mut app, STRENGTH).len(), 2, "the card and the form");

    call(
        &mut app,
        "material.select",
        &[("material", "materials/slate.bsn".into())],
    );
    assert!(app.world().resource::<OpenDefinition>().0.is_none());
    assert_eq!(rows(&mut app, STRENGTH).len(), 1);
    let moss = strength(&app, "moss");
    set_strength(&mut app, 0.9, true);
    assert_eq!(strength(&app, "slate"), 0.9);
    assert_eq!(strength(&app, "moss"), moss, "the other file is untouched");
}

#[test]
fn deleting_the_file_on_the_panel_takes_its_tile_and_its_form() {
    let (mut app, tmp) = editor(&[("moss", pixel_surface("moss"))]);
    call(
        &mut app,
        "material.select",
        &[("material", "materials/moss.bsn".into())],
    );
    call(&mut app, "material.delete", &[]);
    let dialog = app
        .world_mut()
        .query_filtered::<Entity, With<jackdaw_feathers::dialog::EditorDialog>>()
        .single(app.world())
        .expect("the delete asks first");
    assert!(tmp.path().join("assets/materials/moss.bsn").exists());

    app.world_mut()
        .trigger(jackdaw_feathers::dialog::DialogActionEvent { entity: dialog });
    settle(&mut app);

    assert!(!tmp.path().join("assets/materials/moss.bsn").exists());
    assert_eq!(previewed(&app), None);
    assert!(rows(&mut app, STRENGTH).is_empty());
}

#[test]
fn the_pixel_size_is_the_project_s_and_is_kept_where_the_game_reads_it() {
    let (mut app, tmp) = editor(&[("moss", pixel_surface("moss"))]);
    call(
        &mut app,
        "project.set_pixel_size",
        &[("size", PropertyValue::Float(0.25))],
    );
    assert_eq!(*app.world().resource::<PixelSize>(), PixelSize(0.25));
    assert_eq!(
        read_pixel_size(&game_settings_file(tmp.path())),
        PixelSize(0.25)
    );
}
