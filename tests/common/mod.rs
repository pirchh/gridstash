#![allow(dead_code)]

use std::sync::Arc;

use gridstash::*;

/// A small item catalogue shared by the integration tests.
pub fn registry() -> Arc<ItemRegistry> {
    Arc::new(
        ItemRegistry::from_defs([
            ItemDef::new("ammo", 1, 1)
                .max_stack(60)
                .weight(10)
                .tag("ammo"),
            ItemDef::new("med", 1, 2)
                .max_stack(3)
                .weight(300)
                .tag("medical"),
            ItemDef::new("rifle", 4, 2).weight(3_500).tag("weapon"),
            ItemDef::with_shape("pistol", Shape::parse("###\n#..").unwrap())
                .weight(900)
                .tag("weapon"),
            ItemDef::new("armor", 3, 3).weight(8_000).tag("armor"),
            ItemDef::new("backpack", 3, 3)
                .weight(1_000)
                .tag("backpack")
                .container(ContainerSpec::new(4, 4).with_rules(Rules::new().deny("backpack"))),
            ItemDef::new("pouch", 1, 1)
                .weight(50)
                .tag("pouch")
                .container(
                    ContainerSpec::new(2, 2)
                        .with_rules(Rules::new().allow("ammo").allow("medical").max_weight(500)),
                ),
            ItemDef::new("case", 2, 2)
                .weight(200)
                .tag("case")
                .container(ContainerSpec::new(3, 3)),
        ])
        .unwrap(),
    )
}

pub fn stack<T: Default>(def: &str, count: u32) -> ItemStack<T> {
    ItemStack::new(def, count)
}

/// Inventory with one 8x6 root stash.
pub fn stash_inv<T: Clone>() -> (Inventory<T>, ContainerId) {
    let mut inv = Inventory::new(registry());
    let stash = inv.create_container(ContainerSpec::new(8, 6));
    inv.clear_events();
    (inv, stash)
}
