//! The material files of every kind, as the Materials panel lists, previews,
//! creates and edits them.
//!
//! [`MaterialRegistry`] holds standard materials alone, since a brush face and
//! a terrain slot take no other. A mesh wears any [`WornMaterial`], so the
//! panel lists the registry's entries together with the files of the other
//! kinds, and edits each through the rows its reflected value has, which are
//! the fields its `.bsn` file holds.
//!
//! An edit made on the panel is written to the material's file as soon as the
//! gesture making it ends.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui_widgets::ValueChange;
use jackdaw_feathers::{
    button::{ButtonOperatorCall, ButtonProps, ButtonVariant, button},
    number_input::{NumberInputPrecision, ScrubNumberInput, ScrubNumberInputValue},
    text_edit::{self, TextEditProps, TextEditValue},
    tokens,
};
use jackdaw_surface::{
    FoliageMaterial, LayeredSurfaceMaterial, PixelSize, PixelSurfaceMaterial, WaterMaterial,
};

use crate::asset_index::AssetIndex;
use crate::definition_assets::{
    DefinitionAssetEdit, FOLIAGE_KIND, LAYERED_SURFACE_KIND, MATERIAL_KIND, OpenDefinition,
    PIXEL_SURFACE_KIND, WATER_KIND,
};
use crate::inspector::InspectorDirty;
use crate::material_assets::{MATERIALS_DIR, MaterialRegistry};
use crate::material_preview::MaterialPreviewState;
use crate::prelude::*;
use crate::worn_material::WornMaterial;

/// The kinds of material file, with what the panel calls each.
const KINDS: [(&str, &str); 5] = [
    (MATERIAL_KIND, "Standard"),
    (PIXEL_SURFACE_KIND, "Pixel Surface"),
    (LAYERED_SURFACE_KIND, "Layered Surface"),
    (FOLIAGE_KIND, "Foliage"),
    (WATER_KIND, "Water"),
];

/// Whether files of this kind hold a material.
pub(crate) fn is_material_kind(kind: &str) -> bool {
    KINDS.iter().any(|(known, _)| *known == kind)
}

/// What the panel titles the values of a material.
pub(crate) fn kind_title(material: &WornMaterial) -> &'static str {
    match material {
        WornMaterial::Standard(_) => "Standard Material",
        WornMaterial::Pixel(_) => "Pixel Surface",
        WornMaterial::Layered(_) => "Layered Surface",
        WornMaterial::Foliage(_) => "Foliage",
        WornMaterial::Water(_) => "Water",
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<MaterialForm>()
        .init_resource::<EditedFiles>()
        .add_observer(fill_new_material_row)
        .add_observer(fill_pixel_size_row)
        .add_observer(on_pixel_size_change)
        .add_systems(
            Update,
            (show_pixel_size, write_edited_files).run_if(in_state(crate::AppState::Editor)),
        );
}

pub(crate) fn add_to_extension(ctx: &mut ExtensionContext) {
    ctx.register_operator::<MaterialNewOp>();
}

// -- Listing ------------------------------------------------------------------

/// One material the panel lists.
pub(crate) struct ListedMaterial {
    pub name: String,
    pub material: WornMaterial,
    pub saved: bool,
}

/// Every material the panel lists: the empty one, then the files of every kind
/// by name, then the materials with no file. `hidden` names the ones to leave
/// out of the last.
pub(crate) fn listed_materials(
    registry: &MaterialRegistry,
    index: Option<&AssetIndex>,
    hidden: &BTreeSet<String>,
) -> Vec<ListedMaterial> {
    let mut listed: Vec<ListedMaterial> = registry
        .entries
        .iter()
        .filter(|entry| entry.saved || !hidden.contains(&entry.name))
        .map(|entry| ListedMaterial {
            name: entry.name.clone(),
            material: WornMaterial::Standard(entry.handle.clone()),
            saved: entry.saved,
        })
        .collect();
    let others = index
        .into_iter()
        .flat_map(AssetIndex::iter)
        .filter(|entry| is_material_kind(&entry.kind) && entry.kind != MATERIAL_KIND);
    listed.extend(others.filter_map(|entry| {
        Some(ListedMaterial {
            name: entry.name(),
            material: WornMaterial::of_handle(entry.value.handle()?.clone())?,
            saved: true,
        })
    }));
    listed.sort_by(|one, other| {
        let rank = |listed: &ListedMaterial| (!listed.material.is_default(), !listed.saved);
        rank(one)
            .cmp(&rank(other))
            .then_with(|| one.name.cmp(&other.name))
    });
    listed
}

/// Whether a material file already names one of these textures, given as paths
/// under the assets folder.
pub(crate) fn a_material_file_names(index: &AssetIndex, textures: &[String]) -> bool {
    textures.iter().any(|texture| {
        index
            .referrers(Path::new(texture))
            .iter()
            .filter_map(|document| index.get(document))
            .any(|entry| is_material_kind(&entry.kind))
    })
}

/// The materials of every kind, for what a tile shows of one.
#[derive(SystemParam)]
pub(crate) struct MaterialValues<'w> {
    standard: Res<'w, Assets<StandardMaterial>>,
    layered: Option<Res<'w, Assets<LayeredSurfaceMaterial>>>,
    foliage: Option<Res<'w, Assets<FoliageMaterial>>>,
    water: Option<Res<'w, Assets<WaterMaterial>>>,
    pixel: Option<Res<'w, Assets<PixelSurfaceMaterial>>>,
}

impl MaterialValues<'_> {
    /// The standard material this is, or the one it extends.
    pub(crate) fn base(&self, material: &WornMaterial) -> Option<&StandardMaterial> {
        match material {
            WornMaterial::Standard(handle) => self.standard.get(handle),
            WornMaterial::Layered(handle) => Some(&self.layered.as_ref()?.get(handle)?.base),
            WornMaterial::Foliage(handle) => Some(&self.foliage.as_ref()?.get(handle)?.base),
            WornMaterial::Water(handle) => Some(&self.water.as_ref()?.get(handle)?.base),
            WornMaterial::Pixel(handle) => Some(&self.pixel.as_ref()?.get(handle)?.base),
        }
    }
}

// -- The form -----------------------------------------------------------------

/// The entity editing the previewed material's file for the Materials panel,
/// while that material has a file and the panel is up.
#[derive(Resource, Default)]
pub(crate) struct MaterialForm(Option<Entity>);

/// The part of the panel holding the form's rows.
#[derive(Component)]
pub(crate) struct MaterialFormBody;

/// The entity the Materials panel edits a material file through, if it is.
pub(crate) fn form_edit(world: &World) -> Option<Entity> {
    world.get_resource::<MaterialForm>()?.0
}

fn form_path(world: &World) -> Option<PathBuf> {
    let edit = world.get::<DefinitionAssetEdit>(form_edit(world)?)?;
    Some(edit.path.clone())
}

/// The file behind a material, as the index keys it.
pub(crate) fn file_of(index: &AssetIndex, material: &WornMaterial) -> Option<PathBuf> {
    index
        .by_handle(&material.untyped())
        .map(|entry| entry.path.clone())
}

/// The material a file holds.
fn material_at(world: &World, path: &Path) -> Option<WornMaterial> {
    let entry = world.get_resource::<AssetIndex>()?.get(path)?;
    WornMaterial::of_handle(entry.value.handle()?.clone())
}

/// Keep the form on the file of the previewed material, and the panel and the
/// inspector on one material file: opening one in the inspector previews it
/// here, and previewing another here closes the inspector's card.
///
/// Rows name the type they edit and not the file, so two files of one kind
/// open at once would take each other's edits.
pub(crate) fn follow_previewed_material(
    world: &mut World,
    panels: &mut QueryState<(), With<crate::material_browser::MaterialBrowserPanel>>,
    mut seen_open: Local<Option<Entity>>,
) {
    let mounted = panels.iter(world).next().is_some();
    let open = world
        .get_resource::<OpenDefinition>()
        .and_then(|open| open.0);
    let open_path = open
        .and_then(|open| world.get::<DefinitionAssetEdit>(open))
        .filter(|edit| is_material_kind(&edit.kind))
        .map(|edit| edit.path.clone());
    let just_opened = open != *seen_open;
    if mounted {
        *seen_open = open;
    }

    let previewed = world
        .resource::<MaterialPreviewState>()
        .active_material
        .clone()
        .filter(|material| !material.is_default());
    let mut wanted = mounted
        .then(|| file_of(world.get_resource::<AssetIndex>()?, previewed.as_ref()?))
        .flatten();
    if mounted && open_path.is_some() && open_path != wanted {
        if just_opened && let Some(opened) = open_path.as_deref() {
            if let Some(material) = material_at(world, opened) {
                world.resource_mut::<MaterialPreviewState>().show(material);
                wanted = open_path;
            }
        } else {
            crate::definition_assets::close_open_definition(world);
            *seen_open = None;
        }
    } else if mounted
        && wanted.is_none()
        && previewed.is_some_and(|material| material.standard().is_none())
    {
        // Only a standard material is offered without a file, so this one's
        // file has gone.
        world.resource_mut::<MaterialPreviewState>().active_material = None;
    }

    if form_path(world) == wanted {
        if world.is_resource_changed::<AssetIndex>()
            && let Some(form) = form_edit(world)
            && let Some(mut edit) = world.get_mut::<DefinitionAssetEdit>(form)
        {
            // A file read back from disk leaves the rows showing what it was.
            edit.set_changed();
        }
        return;
    }
    if let Some(form) = world.resource_mut::<MaterialForm>().0.take() {
        world.despawn(form);
    }
    let Some(entry) = wanted.and_then(|path| world.resource::<AssetIndex>().get(&path).cloned())
    else {
        return;
    };
    let form = world
        .spawn(DefinitionAssetEdit {
            kind: entry.kind.clone(),
            name: entry.name(),
            type_path: entry.type_path,
            path: entry.path,
            dirty: false,
        })
        .id();
    world.resource_mut::<MaterialForm>().0 = Some(form);
}

/// Put the form's rows in `body`.
pub(crate) fn fill_form(world: &mut World, body: Entity) {
    let Some(form) = form_edit(world) else {
        return;
    };
    let Ok(mut section) = world.get_entity_mut(body) else {
        return;
    };
    section.despawn_children().insert(MaterialFormBody);
    crate::inspector::definition_card::fill_definition_rows(world, body, form);
}

/// Build the form's rows again once an edit has changed which rows there are.
pub(crate) fn refill_dirty_form(
    form: Res<MaterialForm>,
    dirty: Query<(), With<InspectorDirty>>,
    bodies: Query<Entity, With<MaterialFormBody>>,
    mut commands: Commands,
) {
    if !form.0.is_some_and(|form| dirty.contains(form)) {
        return;
    }
    for body in &bodies {
        commands.queue(move |world: &mut World| fill_form(world, body));
    }
}

/// The material files the panel has edited since the project opened, and the
/// ones of those holding edits not on disk yet.
///
/// A file stays in the first once edited here, so an undo reaching it after
/// the panel has moved on is written out too.
#[derive(Resource, Default)]
struct EditedFiles {
    by_panel: BTreeSet<PathBuf>,
    unwritten: BTreeSet<PathBuf>,
}

/// Take note of an edit to an asset file, for one the panel is editing.
pub(crate) fn note_edited(world: &mut World, path: &Path) {
    let on_form = form_path(world).as_deref() == Some(path);
    let Some(mut edited) = world.get_resource_mut::<EditedFiles>() else {
        return;
    };
    if on_form {
        edited.by_panel.insert(path.to_path_buf());
    }
    if edited.by_panel.contains(path) {
        edited.unwritten.insert(path.to_path_buf());
    }
}

/// Write out what the panel edited, once no drag is under way.
fn write_edited_files(world: &mut World) {
    if world.resource::<EditedFiles>().unwritten.is_empty()
        || crate::definition_assets::drag_in_progress(world)
    {
        return;
    }
    let edited = std::mem::take(&mut world.resource_mut::<EditedFiles>().unwritten);
    for path in edited {
        crate::definition_assets::save_indexed_asset(world, &path);
    }
}

// -- Creating -----------------------------------------------------------------

/// The panel's row for creating a material: a name, and a button per kind.
#[derive(Component)]
pub struct NewMaterialRow;

/// The name the next material created from the panel takes.
#[derive(Component)]
struct NewMaterialName;

fn fill_new_material_row(event: On<Add<NewMaterialRow>>, mut commands: Commands) {
    let row = event.entity;
    commands.spawn((
        Node {
            width: Val::Percent(100.0),
            ..default()
        },
        ChildOf(row),
        children![(
            NewMaterialName,
            text_edit::text_edit(
                TextEditProps::default()
                    .with_placeholder("Name of a new material, then its kind")
                    .allow_empty()
            )
        )],
    ));
    for (kind, label) in KINDS {
        commands.spawn((
            button(ButtonProps::new(format!("+ {label}")).with_variant(ButtonVariant::Ghost)),
            ButtonOperatorCall::new(MaterialNewOp::ID).with_param("kind", kind),
            ChildOf(row),
        ));
    }
}

/// Create a material file of any kind and preview it.
#[operator(
    id = "material.new",
    writes_disk = true,
    label = "New Material File",
    description = "Create a material file of a kind in assets/materials and open it in the \
                   Materials panel.",
    allows_undo = false,
    params(
        kind(
            String,
            doc = "Kind to create: material (a standard one), pixel_surface, layered_surface, \
                   foliage or water."
        ),
        name(
            String,
            doc = "Name to create it under. Defaults to the name typed on the panel, else the \
                   next free one."
        )
    )
)]
pub(crate) fn material_new(
    params: In<OperatorParameters>,
    typed: Query<(Entity, &TextEditValue), With<NewMaterialName>>,
    mut commands: Commands,
) -> OperatorResult {
    let kind = params.as_str("kind").unwrap_or(MATERIAL_KIND).to_owned();
    if !is_material_kind(&kind) {
        warn!("material.new: '{kind}' is no kind of material");
        return OperatorResult::Cancelled;
    }
    let typed = typed.iter().next();
    let name = params
        .as_str("name")
        .or(typed.map(|(_, text)| text.0.as_str()))
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned);
    let field = typed.map(|(field, _)| field);
    commands.queue(move |world: &mut World| {
        let Some(folder) = crate::asset_index::assets_dir(world).map(|dir| dir.join(MATERIALS_DIR))
        else {
            warn_caller(world, "material.new: no project is open");
            return;
        };
        let created = crate::definition_assets::create_definition(
            world,
            &kind,
            name.as_deref(),
            Some(&folder),
        );
        let Some((_, name, path)) = created else {
            crate::status_bar::notify_error(
                world,
                match name {
                    Some(name) => format!("no material '{name}' could be created"),
                    None => "no material could be created".to_string(),
                },
            );
            return;
        };
        if let Some(material) = material_at(world, &path) {
            world.resource_mut::<MaterialPreviewState>().show(material);
        }
        if let Some(field) = field {
            clear_text(world, field);
        }
        report_to_caller(world, name);
    });
    OperatorResult::Finished
}

/// Empty a text field, wherever under `field` its entry sits.
fn clear_text(world: &mut World, field: Entity) {
    let mut below = vec![field];
    while let Some(entity) = below.pop() {
        if let Some(mut editable) = world.get_mut::<bevy::text::EditableText>(entity) {
            text_edit::set_text_input_value(&mut editable, String::new());
            return;
        }
        if let Some(children) = world.get::<Children>(entity) {
            below.extend(children.iter());
        }
    }
}

// -- The project's pixel size -------------------------------------------------

/// The panel's row for the size every pixel surface is cut to.
#[derive(Component)]
pub struct PixelSizeRow;

/// The number on a [`PixelSizeRow`].
#[derive(Component)]
struct PixelSizeInput;

/// How many decimals the pixel size shows: whole millimetres.
const PIXEL_SIZE_DECIMALS: i32 = 3;

fn fill_pixel_size_row(event: On<Add<PixelSizeRow>>, size: Res<PixelSize>, mut commands: Commands) {
    let row = event.entity;
    commands.spawn((
        Text::new("Pixel size, every Pixel Surface (m)"),
        TextFont {
            font_size: tokens::TEXT_SIZE_SM,
            ..default()
        },
        TextColor(tokens::TEXT_SECONDARY),
        Node {
            flex_grow: 1.0,
            ..default()
        },
        ChildOf(row),
    ));
    let mut input = commands.spawn_scene(bsn! { @ScrubNumberInput });
    input.insert((
        PixelSizeInput,
        ScrubNumberInputValue::F64(f64::from(size.0)),
        NumberInputPrecision(PIXEL_SIZE_DECIMALS),
        ChildOf(row),
    ));
}

/// Draw the size being dragged, and store it once the drag ends.
fn on_pixel_size_change(
    event: On<ValueChange<f64>>,
    inputs: Query<(), With<PixelSizeInput>>,
    mut size: ResMut<PixelSize>,
    mut commands: Commands,
) {
    if !inputs.contains(event.source) {
        return;
    }
    let wanted = event.value.max(0.0);
    size.0 = wanted as f32;
    if event.is_final {
        commands
            .operator(crate::pixel_size::ProjectSetPixelSizeOp::ID)
            .param("size", wanted)
            .call();
    }
}

fn show_pixel_size(
    size: Res<PixelSize>,
    inputs: Query<Entity, With<PixelSizeInput>>,
    mut commands: Commands,
) {
    if !size.is_changed() {
        return;
    }
    for input in &inputs {
        commands
            .entity(input)
            .insert(ScrubNumberInputValue::F64(f64::from(size.0)));
    }
}
