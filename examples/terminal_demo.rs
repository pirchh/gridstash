//! Terminal walkthrough: auto-placement, rotation, a nested backpack, rules,
//! stacking and compaction, printed as ASCII grids.
//!
//! Run with `cargo run --example terminal_demo`.

use gridstash::*;

/// One letter per item instance so neighbouring items are distinguishable.
fn glyph(id: ItemId) -> char {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    ALPHABET[(id.get() as usize - 1) % ALPHABET.len()] as char
}

fn show(inv: &Inventory, container: ContainerId, title: &str) {
    let spec = inv.container(container).unwrap().spec;
    println!(
        "{title} ({}x{}, weight {} g)",
        spec.width,
        spec.height,
        inv.total_weight(container).unwrap()
    );
    let grid = inv.ascii(container, |v| glyph(v.id)).unwrap();
    for line in grid.lines() {
        let spaced: Vec<String> = line.chars().map(|c| c.to_string()).collect();
        println!("  {}", spaced.join(" "));
    }
    let legend: Vec<String> = inv
        .items_in(container)
        .map(|v| {
            let rot = if v.placement.rotation == Rotation::R90 {
                " (rotated)"
            } else {
                ""
            };
            format!("{}={} x{}{}", glyph(v.id), v.def.id(), v.count, rot)
        })
        .collect();
    if !legend.is_empty() {
        println!("  {}", legend.join(", "));
    }
    println!();
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let registry = ItemRegistry::from_defs([
        ItemDef::new("ak74", 5, 2).weight(3_300).tag("weapon"),
        ItemDef::with_shape("pistol", Shape::parse("###\n#..")?)
            .weight(900)
            .tag("weapon"),
        ItemDef::new("ammo_545", 1, 1)
            .max_stack(60)
            .weight(10)
            .tag("ammo"),
        ItemDef::new("medkit", 2, 2).weight(600).tag("medical"),
        ItemDef::new("bandage", 1, 1)
            .max_stack(5)
            .weight(50)
            .tag("medical"),
        ItemDef::new("water", 1, 2).weight(1_000).tag("food"),
        ItemDef::new("helmet", 2, 2).weight(1_400).tag("armor"),
        ItemDef::new("backpack", 3, 3)
            .weight(1_200)
            .tag("backpack")
            .container(
                ContainerSpec::new(4, 5)
                    .with_rules(Rules::new().deny("backpack").max_weight(15_000)),
            ),
        ItemDef::new("ammo_box", 2, 1)
            .weight(150)
            .tag("case")
            .container(ContainerSpec::new(3, 2).with_rules(Rules::new().allow("ammo"))),
    ])?;

    let mut inv: Inventory = Inventory::new(registry);
    let stash = inv.create_container(ContainerSpec::new(10, 6));

    // 1. Auto-place a loot pile (first fit).
    println!("== 1. auto-place loot (first fit) ==\n");
    for (def, count) in [
        ("ak74", 1),
        ("medkit", 1),
        ("water", 1),
        ("pistol", 1),
        ("ammo_545", 140),
        ("bandage", 7),
        ("helmet", 1),
    ] {
        let report = inv.add(stash, ItemStack::new(def, count), AutoPlace::FIRST_FIT)?;
        println!(
            "  add {count} x {def}: {} new stack(s)",
            report.placed.len()
        );
    }
    println!();
    show(&inv, stash, "stash");

    // 2. Rotation: the rifle cannot turn in place, but auto-placement into a
    //    narrow weapon rack stands it up on its own.
    println!("== 2. rotate ==\n");
    let rifle = inv
        .items_with_tag("weapon")
        .find(|v| v.def.id().as_str() == "ak74")
        .unwrap()
        .id;
    let err = inv.rotate(rifle).unwrap_err();
    println!("  rotate in place: {err}");
    let rack =
        inv.create_container(ContainerSpec::new(2, 6).with_rules(Rules::new().allow("weapon")));
    let at = inv.move_auto(rifle, rack, AutoPlace::FIRST_FIT)?;
    println!(
        "  moved rifle to the rack at {} as {:?}\n",
        at.pos, at.rotation
    );
    show(&inv, rack, "weapon rack");
    // With the rifle gone there is room to lay the water bottle flat.
    let water = inv.items_with_tag("food").next().unwrap().id;
    inv.move_item(water, stash, (0, 0), Rotation::R90)?;
    println!("  water bottle laid flat at (0, 0)\n");
    show(&inv, stash, "stash");

    // 3. Nested containers: a backpack with an ammo box inside.
    println!("== 3. nested backpack ==\n");
    let bag = inv.insert_auto(stash, ItemStack::new("backpack", 1), AutoPlace::BEST_FIT)?;
    let bag_grid = inv.item(bag).unwrap().contents.unwrap();
    let ammo_box = inv.insert(
        bag_grid,
        ItemStack::new("ammo_box", 1),
        (0, 0),
        Rotation::R0,
    )?;
    let box_grid = inv.item(ammo_box).unwrap().contents.unwrap();

    // Move all loose ammo into the ammo box, merging stacks on the way.
    let ammo: Vec<ItemId> = inv
        .items_with_tag_in(stash, "ammo")
        .iter()
        .map(|v| v.id)
        .collect();
    for id in ammo {
        if inv.item(id).unwrap().placement.container == stash {
            inv.move_auto(id, box_grid, AutoPlace::FIRST_FIT)?;
        }
    }
    inv.consolidate_stacks(box_grid)?;
    let medkit = inv
        .items_with_tag("medical")
        .find(|v| v.def.id().as_str() == "medkit")
        .unwrap()
        .id;
    inv.move_auto(medkit, bag_grid, AutoPlace::BEST_FIT)?;

    show(&inv, stash, "stash");
    show(&inv, bag_grid, "backpack grid");
    show(&inv, box_grid, "ammo box grid");

    // 4. Rules are enforced and failures change nothing.
    println!("== 4. rules ==\n");
    let pistol = inv
        .items_with_tag("weapon")
        .find(|v| v.def.id().as_str() == "pistol")
        .unwrap()
        .id;
    for (what, result) in [
        (
            "backpack into its own grid",
            inv.move_auto(bag, bag_grid, AutoPlace::FIRST_FIT)
                .map(|_| ()),
        ),
        (
            "backpack into the ammo box",
            inv.move_auto(bag, box_grid, AutoPlace::FIRST_FIT)
                .map(|_| ()),
        ),
        (
            "pistol into the ammo box",
            inv.move_auto(pistol, box_grid, AutoPlace::FIRST_FIT)
                .map(|_| ()),
        ),
        ("second backpack inside", {
            let r = inv.insert_auto(
                bag_grid,
                ItemStack::new("backpack", 1),
                AutoPlace::FIRST_FIT,
            );
            r.map(|_| ())
        }),
    ] {
        println!("  {what}: {}", result.unwrap_err());
    }
    println!();

    // 5. Compact the stash and report the events a UI would receive.
    println!("== 5. compact ==\n");
    inv.drain_events();
    inv.compact(stash)?;
    show(&inv, stash, "stash (compacted)");
    let moved = inv
        .drain_events()
        .iter()
        .filter(|e| matches!(e, Event::Moved { .. }))
        .count();
    println!("  compaction emitted {moved} Moved events");
    println!(
        "  total: {} stacks, {} rounds of 5.45, {} g",
        inv.len(),
        inv.count_of("ammo_545"),
        inv.total_weight(stash).unwrap()
    );
    Ok(())
}
