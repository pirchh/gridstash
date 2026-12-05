#![cfg(feature = "serde")]

mod common;

use common::{registry, stack};
use gridstash::save::{FORMAT_VERSION, LoadError, SaveData};
use gridstash::*;

fn sample() -> Inventory<String> {
    let mut inv = Inventory::new(registry());
    let s = inv.create_container(ContainerSpec::new(8, 6));
    let bag = inv
        .insert(
            s,
            ItemStack::with_data("backpack", 1, "blue".into()),
            (0, 0),
            Rotation::R0,
        )
        .unwrap();
    let grid = inv.item(bag).unwrap().contents.unwrap();
    inv.add(
        grid,
        ItemStack::with_data("ammo", 75, String::new()),
        AutoPlace::FIRST_FIT,
    )
    .unwrap();
    inv.insert(
        s,
        ItemStack::with_data("pistol", 1, "engraved".into()),
        (3, 0),
        Rotation::R90,
    )
    .unwrap();
    inv
}

#[test]
fn json_round_trip_preserves_ids_and_data() {
    let inv = sample();
    let json = serde_json::to_string_pretty(&inv.to_save()).unwrap();
    let loaded: Inventory<String> =
        Inventory::from_save(registry(), serde_json::from_str(&json).unwrap()).unwrap();
    assert_eq!(loaded, inv);
    assert!(loaded.events().is_empty());
    // Id counters continue where they left off.
    let mut a = inv.clone();
    let mut b = loaded;
    let s = a.root_containers().next().unwrap();
    let ia = a
        .insert(
            s,
            ItemStack::with_data("ammo", 1, String::new()),
            (7, 5),
            Rotation::R0,
        )
        .unwrap();
    let ib = b
        .insert(
            s,
            ItemStack::with_data("ammo", 1, String::new()),
            (7, 5),
            Rotation::R0,
        )
        .unwrap();
    assert_eq!(ia, ib);
}

#[test]
fn format_is_readable_and_stable() {
    let mut inv: Inventory = Inventory::new(registry());
    let s = inv.create_container(ContainerSpec::new(2, 2));
    inv.insert(s, stack("ammo", 3), (1, 0), Rotation::R0)
        .unwrap();
    let json = serde_json::to_value(inv.to_save()).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "format": 1,
            "max_depth": 3,
            "next_item_id": 2,
            "next_container_id": 1,
            "containers": [{
                "id": 0,
                "spec": { "width": 2, "height": 2, "rules": { "allow": [], "deny": [], "max_weight": null } },
                "items": [{
                    "id": 1, "def": "ammo", "count": 3,
                    "pos": { "x": 1, "y": 0 }, "rotation": "R0", "data": null
                }]
            }]
        })
    );
}

fn edit(f: impl FnOnce(&mut SaveData<String>)) -> Result<Inventory<String>, LoadError> {
    let mut save = sample().to_save();
    f(&mut save);
    Inventory::from_save(registry(), save)
}

#[test]
fn load_rejects_bad_saves() {
    assert_eq!(
        edit(|s| s.format = 99).unwrap_err(),
        LoadError::UnsupportedFormat(99)
    );
    let e = edit(|s| s.containers[0].items[1].pos = Pos::new(0, 0)).unwrap_err();
    assert!(
        matches!(
            e,
            LoadError::InvalidItem {
                error: Error::Overlap { .. },
                ..
            }
        ),
        "{e:?}"
    );
    let e = edit(|s| s.containers[0].items[1].def = "unicorn".into()).unwrap_err();
    assert!(matches!(
        e,
        LoadError::InvalidItem {
            error: Error::UnknownDef(_),
            ..
        }
    ));
    let e = edit(|s| s.containers[0].items[0].contents = None).unwrap_err();
    assert!(matches!(e, LoadError::MissingContents(_)));
    let e = edit(|s| {
        let dup = s.containers[0].items[0].id;
        s.containers[0].items[1].id = dup;
    })
    .unwrap_err();
    assert!(matches!(e, LoadError::DuplicateItem(_)));
    let e = edit(|s| {
        let grid = s.containers[0].items[0].contents.as_mut().unwrap();
        grid.items[0].count = 500;
    })
    .unwrap_err();
    assert!(matches!(
        e,
        LoadError::InvalidItem {
            error: Error::CountExceedsMaxStack { .. },
            ..
        }
    ));
    let e = edit(|s| s.containers[0].spec.rules.max_weight = Some(10)).unwrap_err();
    assert!(matches!(e, LoadError::Overweight { .. }));
    assert!(!e.to_string().is_empty());
}

#[test]
fn definitions_and_events_serialize() {
    let def = ItemDef::with_shape("l", Shape::parse("#.\n##").unwrap())
        .max_stack(2)
        .tag("x");
    let json = serde_json::to_string(&def).unwrap();
    let back: ItemDef = serde_json::from_str(&json).unwrap();
    assert_eq!(back, def);
    // Minimal hand-written definition: defaults fill in.
    let d: ItemDef =
        serde_json::from_str(r#"{"id":"gem","shape":{"width":1,"height":1}}"#).unwrap();
    assert_eq!(d.stack_limit(), 1);
    let mut reg = ItemRegistry::new();
    let bad: ItemDef =
        serde_json::from_str(r#"{"id":"bad","shape":{"width":2,"height":1,"mask":[true]}}"#)
            .unwrap();
    assert!(matches!(
        reg.register(bad),
        Err(RegistryError::InvalidShape(..))
    ));

    let mut inv = sample();
    let events = inv.drain_events();
    let json = serde_json::to_string(&events).unwrap();
    let back: Vec<Event> = serde_json::from_str(&json).unwrap();
    assert_eq!(back, events);
    assert_eq!(FORMAT_VERSION, 1);
}
