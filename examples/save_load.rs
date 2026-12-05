//! Save an inventory tree (with custom per-item data) to JSON and load it
//! back. Run with `cargo run --example save_load --features serde`.

use std::sync::Arc;

use gridstash::save::SaveData;
use gridstash::*;
use serde::{Deserialize, Serialize};

/// Per-item data your game might keep.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Data {
    durability: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<String>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Definitions are game data, not save data: both sides load the same set.
    let registry = Arc::new(ItemRegistry::from_defs([
        ItemDef::new("rifle", 4, 2).weight(3_500).tag("weapon"),
        ItemDef::new("ammo", 1, 1)
            .max_stack(60)
            .weight(10)
            .tag("ammo"),
        ItemDef::new("backpack", 3, 3)
            .weight(1_000)
            .container(ContainerSpec::new(4, 4).with_rules(Rules::new().max_weight(10_000))),
    ])?);

    let mut inv: Inventory<Data> = Inventory::new(registry.clone());
    let stash = inv.create_container(ContainerSpec::new(8, 4));
    let bag = inv.insert(stash, ItemStack::new("backpack", 1), (0, 0), Rotation::R0)?;
    let grid = inv.item(bag).unwrap().contents.unwrap();
    let rifle = inv.insert(
        grid,
        ItemStack::with_data(
            "rifle",
            1,
            Data {
                durability: 87,
                label: Some("grandpa's".into()),
            },
        ),
        (0, 0),
        Rotation::R0,
    )?;
    inv.add(grid, ItemStack::new("ammo", 75), AutoPlace::FIRST_FIT)?;

    let json = serde_json::to_string_pretty(&inv.to_save())?;
    println!("{json}");

    let save: SaveData<Data> = serde_json::from_str(&json)?;
    let loaded = Inventory::from_save(registry, save)?;
    assert_eq!(loaded, inv);
    // Ids survive the round trip, so references held elsewhere stay valid.
    let r = loaded.item(rifle).unwrap();
    println!(
        "\nloaded {} items; rifle {} is in {} with durability {} ({:?})",
        loaded.len(),
        rifle,
        r.placement.container,
        r.data.durability,
        r.data.label.as_deref().unwrap_or("")
    );
    Ok(())
}
