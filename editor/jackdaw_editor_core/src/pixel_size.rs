//! The project's pixel size: one size for every pixel surface, kept where the
//! game reads it and set from the Materials panel.

use std::path::PathBuf;

use bevy::prelude::*;
use jackdaw_runtime::{PIXEL_SIZE_KEY, game_settings_file, read_pixel_size};
use jackdaw_surface::PixelSize;

use crate::prelude::*;
use crate::project::ProjectRoot;
use crate::project_settings::{Section, store_section_at};

pub(crate) fn plugin(app: &mut App) {
    app.add_systems(Update, load_project_pixel_size);
}

pub(crate) fn add_to_extension(ctx: &mut ExtensionContext) {
    ctx.register_operator::<ProjectSetPixelSizeOp>();
}

/// Read the open project's pixel size, once per project opened.
fn load_project_pixel_size(
    project: Option<Res<ProjectRoot>>,
    mut size: ResMut<PixelSize>,
    mut loaded_root: Local<Option<PathBuf>>,
) {
    let Some(project) = project else {
        return;
    };
    if loaded_root.as_ref() == Some(&project.root) {
        return;
    }
    *loaded_root = Some(project.root.clone());
    *size = read_pixel_size(&game_settings_file(&project.root));
}

/// Set how large the pixels of every pixel surface are. The editor redraws at
/// once; the game reads the size at startup from the project's
/// `assets/jackdaw_game.json`. A project setting, so no history entry.
#[operator(
    id = "project.set_pixel_size",
    writes_disk = true,
    label = "Set Pixel Size",
    description = "Set the size of a pixel on every Pixel Surface of the project.",
    allows_undo = false,
    params(size(f64, doc = "Metres across one pixel; 0 draws no pixels."))
)]
pub(crate) fn project_set_pixel_size(
    params: In<OperatorParameters>,
    mut pixel_size: ResMut<PixelSize>,
    project: Option<Res<ProjectRoot>>,
) -> OperatorResult {
    let Some(size) = params
        .as_float("size")
        .filter(|size| size.is_finite() && *size >= 0.0)
    else {
        warn!("project.set_pixel_size: 'size' must be metres, 0 or more");
        return OperatorResult::Cancelled;
    };
    if let Some(project) = project {
        store_section_at(
            &game_settings_file(&project.root),
            Section::Key(PIXEL_SIZE_KEY),
            &size,
        );
    }
    *pixel_size = PixelSize(size as f32);
    OperatorResult::Finished
}
