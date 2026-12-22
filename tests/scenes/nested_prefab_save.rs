//! What a save writes for a scene placing a prefab that nests another: the
//! instance and its overrides, none of the nodes it inherits.

use crate::util::{self, OperatorResultExt as _};

use bevy::prelude::*;
use jackdaw::boot_ops::run_op_clause;

const INNER: &str = "\
jackdaw::prefab::components::Prefab
jackdaw::prefab::components::PrefabEntityId(0)
#inner
bevy_transform::components::transform::Transform
bevy_ecs::hierarchy::Children [
    #part
    bevy_transform::components::transform::Transform {
        translation: glam::Vec3 { x: 0.0, y: 1.0, z: 0.0 },
    }
    jackdaw::prefab::components::PrefabEntityId(1)
]
";

const OUTER: &str = "\
jackdaw::prefab::components::Prefab
jackdaw::prefab::components::PrefabEntityId(0)
#outer
bevy_transform::components::transform::Transform
bevy_ecs::hierarchy::Children [
    jackdaw::prefab::components::IsA {
        source: \"prefabs/inner.bsn\",
    }
    bevy_transform::components::transform::Transform {
        translation: glam::Vec3 { x: 0.0, y: -0.5, z: 0.0 },
    }
    jackdaw::prefab::components::PrefabEntityId(1)
    --
    #anchor
    bevy_transform::components::transform::Transform {
        translation: glam::Vec3 { x: 0.0, y: 0.0, z: 5.0 },
    }
    jackdaw::prefab::components::PrefabEntityId(2)
]
";

const SCENE: &str = "\
bevy_ecs::hierarchy::Children [
    #group
    bevy_transform::components::transform::Transform {
        translation: glam::Vec3 { x: 0.0, y: 0.0, z: -10.0 },
    }
    jackdaw_scene_types::node_id::SceneNodeId(822343429673707226)
    bevy_ecs::hierarchy::Children [
        jackdaw::prefab::components::IsA {
            source: \"prefabs/outer.bsn\",
            deleted: [],
        }
        bevy_transform::components::transform::Transform {
            translation: glam::Vec3 { x: 0.0, y: 0.0, z: 0.0 },
        }
        jackdaw_scene_types::node_id::SceneNodeId(822343429673707228)
        jackdaw::prefab::components::PrefabEntityId(0)
    ]
]
";

/// The scene as an earlier save wrote it, with an entry for every node the
/// instance inherits, nested instance included.
const SCENE_WITH_ENTRIES: &str = "\
bevy_ecs::hierarchy::Children [
    #group
    bevy_transform::components::transform::Transform {
        translation: glam::Vec3 { x: 0.0, y: 0.0, z: -10.0 },
    }
    jackdaw_scene_types::node_id::SceneNodeId(822343429673707226)
    bevy_ecs::hierarchy::Children [
        jackdaw::prefab::components::IsA {
            source: \"prefabs/outer.bsn\",
            deleted: [],
        }
        bevy_transform::components::transform::Transform {
            translation: glam::Vec3 { x: 0.0, y: 0.0, z: 0.0 },
        }
        jackdaw_scene_types::node_id::SceneNodeId(822343429673707228)
        jackdaw::prefab::components::PrefabEntityId(0)
        bevy_ecs::hierarchy::Children [
            jackdaw::prefab::components::IsA {
                source: \"prefabs/inner.bsn\",
                deleted: [],
            }
            jackdaw::prefab::components::PrefabEntityId(1)
            bevy_ecs::hierarchy::Children [
                jackdaw::prefab::components::PrefabEntityId(1)
            ]
            --
            jackdaw::prefab::components::PrefabEntityId(2)
        ]
    ]
]
";

/// What a save writes for either scene: the instance and nothing below it.
const SAVED: &str = "\
#group
bevy_transform::components::transform::Transform {
    translation: glam::Vec3 { x: 0.0, y: 0.0, z: -10.0 },
}
jackdaw_scene_types::node_id::SceneNodeId(822343429673707226)
bevy_ecs::hierarchy::Children [
    jackdaw::prefab::components::IsA {
        source: \"prefabs/outer.bsn\",
        deleted: [],
    }
    bevy_transform::components::transform::Transform {
        translation: glam::Vec3 { x: 0.0, y: 0.0, z: 0.0 },
    }
    jackdaw_scene_types::node_id::SceneNodeId(822343429673707228)
    jackdaw::prefab::components::PrefabEntityId(0)
]
";

/// `scene` opened from a project holding the two prefabs, then saved.
fn open_and_save(scene: &str) -> String {
    let tmp = tempfile::tempdir().expect("tempdir");
    let assets = tmp.path().join("assets");
    std::fs::create_dir_all(assets.join("prefabs")).expect("prefabs folder");
    std::fs::write(assets.join("prefabs/inner.bsn"), INNER).expect("inner prefab");
    std::fs::write(assets.join("prefabs/outer.bsn"), OUTER).expect("outer prefab");
    std::fs::write(assets.join("scene.bsn"), scene).expect("scene");

    let mut app = util::editor_test_app();
    app.world_mut()
        .insert_resource(jackdaw::project::ProjectRoot {
            root: tmp.path().to_path_buf(),
            config: default(),
        });
    app.world_mut()
        .resource_mut::<NextState<jackdaw::AppState>>()
        .set(jackdaw::AppState::Editor);
    app.update();
    run_op_clause(app.world_mut(), "scene.open path=assets/scene.bsn")
        .expect("the scene opens")
        .assert_finished();
    app.update();
    assert!(jackdaw::scene_io::save_scene(app.world_mut()));
    std::fs::read_to_string(assets.join("scene.bsn")).expect("the saved scene")
}

#[test]
fn an_untouched_instance_of_a_prefab_nesting_another_saves_as_it_was_read() {
    let saved = open_and_save(SCENE);
    assert_eq!(
        super::save_baseline::entity_blocks(&saved),
        super::save_baseline::entity_blocks(SAVED),
        "{saved}"
    );
}

#[test]
fn the_entries_an_earlier_save_wrote_for_inherited_nodes_are_not_saved_again() {
    let saved = open_and_save(SCENE_WITH_ENTRIES);
    assert_eq!(
        super::save_baseline::entity_blocks(&saved),
        super::save_baseline::entity_blocks(SAVED),
        "{saved}"
    );
}
