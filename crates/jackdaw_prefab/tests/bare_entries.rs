//! An instance saves as its `IsA` and its overrides: an inherited entry that
//! holds nothing of its own is left out, nested instances included, and
//! resolve fills it in again.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use jackdaw_bsn::{SceneBsnAst, emit_scene, parse_bsn_text};
use jackdaw_prefab::{resolve_scene, sparsify_inherited_descendants};

const INNER: &str = r#"#Inner
jackdaw::prefab::components::Prefab
jackdaw::prefab::components::PrefabEntityId(0)
bevy_ecs::hierarchy::Children [
    #Part
    jackdaw_scene_types::types::Tint { level: 1.0 }
    jackdaw::prefab::components::PrefabEntityId(1)
]
"#;

const OUTER: &str = r#"#Outer
jackdaw::prefab::components::Prefab
jackdaw::prefab::components::PrefabEntityId(0)
bevy_ecs::hierarchy::Children [
    jackdaw::prefab::components::IsA { source: "inner.bsn" }
    jackdaw_scene_types::types::Tint { level: 2.0 }
    jackdaw::prefab::components::PrefabEntityId(1)
    --
    #Anchor
    jackdaw_scene_types::types::Tint { level: 3.0 }
    jackdaw::prefab::components::PrefabEntityId(2)
    --
    #Line
    jackdaw_scene_types::types::Tint { level: 4.0 }
    jackdaw::prefab::components::PrefabEntityId(3)
]
"#;

const PLACED: &str = r#"#Level
jackdaw::prefab::components::IsA { source: "outer.bsn", deleted: [] }
jackdaw::prefab::components::PrefabEntityId(0)
"#;

fn prefabs() -> HashMap<PathBuf, SceneBsnAst> {
    [("inner.bsn", INNER), ("outer.bsn", OUTER)]
        .iter()
        .map(|(path, text)| (PathBuf::from(path), parse_bsn_text(text).unwrap()))
        .collect()
}

/// `scene` resolved, changed by `edit`, then sparsified the way a save does.
fn saved(scene: &str, edit: impl FnOnce(String) -> String) -> String {
    let prefabs = prefabs();
    let get = |p: &Path| prefabs.get(p);
    let resolved = emit_scene(&resolve_scene(&parse_bsn_text(scene).unwrap(), &get).unwrap());
    let mut live = parse_bsn_text(&edit(resolved)).unwrap();
    sparsify_inherited_descendants(&mut live, &get, &|_| None);
    emit_scene(&live)
}

fn resolved(scene: &str) -> String {
    let prefabs = prefabs();
    let get = |p: &Path| prefabs.get(p);
    emit_scene(&resolve_scene(&parse_bsn_text(scene).unwrap(), &get).unwrap())
}

#[test]
fn an_untouched_instance_of_a_prefab_nesting_another_saves_no_entries() {
    let text = saved(PLACED, |live| live);
    assert!(!text.contains("Children"), "{text}");
    assert!(!text.contains("inner.bsn"), "{text}");
    assert_eq!(resolved(&text), resolved(PLACED));
}

#[test]
fn an_override_inside_a_nested_instance_keeps_only_the_entries_leading_to_it() {
    let text = saved(PLACED, |live| live.replace("level: 1.0", "level: 9.0"));
    assert!(text.contains("level: 9.0"), "{text}");
    assert!(
        text.contains("inner.bsn"),
        "the nested instance's entry stays: {text}"
    );
    for inherited in [
        "level: 2.0",
        "level: 3.0",
        "level: 4.0",
        "PrefabEntityId(2)",
        "PrefabEntityId(3)",
    ] {
        assert!(
            !text.contains(inherited),
            "{inherited} is not saved: {text}"
        );
    }
    let reopened = resolved(&text);
    assert!(reopened.contains("level: 9.0"), "{reopened}");
    assert!(
        reopened.contains("#Anchor") && reopened.contains("#Line"),
        "{reopened}"
    );
}

#[test]
fn bare_entries_before_an_override_stay_so_the_children_keep_their_order() {
    let text = saved(PLACED, |live| live.replace("level: 4.0", "level: 8.0"));
    assert!(text.contains("level: 8.0"), "{text}");
    assert!(
        text.contains("PrefabEntityId(1)") && text.contains("PrefabEntityId(2)"),
        "the entries before the overridden one stay: {text}"
    );
    let reopened = resolved(&text);
    let anchor = reopened.find("#Anchor").expect("anchor");
    let line = reopened.find("#Line").expect("line");
    assert!(anchor < line, "{reopened}");
    assert!(!reopened.contains("level: 4.0"), "{reopened}");
}
