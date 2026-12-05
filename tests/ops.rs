mod common;

use common::{registry, stack, stash_inv};
use gridstash::*;

type Inv = Inventory<()>;

fn p(x: u16, y: u16) -> Pos {
    Pos::new(x, y)
}

/// Runs `op`, asserts it failed with an error matching `check`, and that the
/// inventory and its event buffer are untouched.
fn assert_rejected<T: Clone + PartialEq + std::fmt::Debug, R: std::fmt::Debug>(
    inv: &mut Inventory<T>,
    op: impl FnOnce(&mut Inventory<T>) -> Result<R>,
    check: impl FnOnce(&Error) -> bool,
) {
    let before = inv.clone();
    let events = inv.events().len();
    let err = op(inv).expect_err("operation should fail");
    assert!(check(&err), "unexpected error: {err:?}");
    assert_eq!(*inv, before, "failed op mutated state");
    assert_eq!(inv.events().len(), events, "failed op emitted events");
    inv.verify_integrity().unwrap();
}

// ----- insert ---------------------------------------------------------------

#[test]
fn insert_places_item_and_emits_added() {
    let (mut inv, s) = stash_inv::<()>();
    let id = inv
        .insert(s, stack("rifle", 1), (1, 2), Rotation::R0)
        .unwrap();
    let v = inv.item(id).unwrap();
    assert_eq!(v.placement.pos, p(1, 2));
    assert_eq!(v.count, 1);
    let c = inv.container(s).unwrap();
    assert_eq!(c.cell((1, 2)), Some(id));
    assert_eq!(c.cell((4, 3)), Some(id));
    assert_eq!(c.cell((5, 2)), None);
    assert_eq!(c.free_cells(), 48 - 8);
    assert_eq!(
        inv.drain_events(),
        vec![Event::Added {
            item: id,
            def: "rifle".into(),
            count: 1,
            at: Placement {
                container: s,
                pos: p(1, 2),
                rotation: Rotation::R0
            }
        }]
    );
    inv.verify_integrity().unwrap();
}

#[test]
fn insert_rejections() {
    let (mut inv, s) = stash_inv::<()>();
    let rifle = inv
        .insert(s, stack("rifle", 1), (0, 0), Rotation::R0)
        .unwrap();
    assert_rejected(
        &mut inv,
        |i| i.insert(s, stack("nope", 1), (5, 5), Rotation::R0),
        |e| matches!(e, Error::UnknownDef(d) if d.as_str() == "nope"),
    );
    assert_rejected(
        &mut inv,
        |i| {
            i.insert(
                ContainerId::from_raw(99),
                stack("ammo", 1),
                (0, 0),
                Rotation::R0,
            )
        },
        |e| matches!(e, Error::UnknownContainer(_)),
    );
    assert_rejected(
        &mut inv,
        |i| i.insert(s, stack("ammo", 0), (5, 5), Rotation::R0),
        |e| *e == Error::ZeroCount,
    );
    assert_rejected(
        &mut inv,
        |i| i.insert(s, stack("ammo", 61), (5, 5), Rotation::R0),
        |e| {
            matches!(
                e,
                Error::CountExceedsMaxStack {
                    count: 61,
                    max: 60,
                    ..
                }
            )
        },
    );
    assert_rejected(
        &mut inv,
        |i| i.insert(s, stack("rifle", 1), (5, 0), Rotation::R0),
        |e| matches!(e, Error::OutOfBounds { pos, .. } if *pos == p(5, 0)),
    );
    assert_rejected(
        &mut inv,
        |i| i.insert(s, stack("rifle", 1), (0, 4), Rotation::R90),
        |e| matches!(e, Error::OutOfBounds { .. }),
    );
    assert_rejected(
        &mut inv,
        |i| i.insert(s, stack("ammo", 1), (3, 1), Rotation::R0),
        |e| matches!(e, Error::Overlap { cell, occupant, .. } if *cell == p(3, 1) && *occupant == rifle),
    );
}

#[test]
fn rotation_changes_footprint() {
    let reg = registry();
    let mut inv: Inv = Inventory::new(reg);
    let c = inv.create_container(ContainerSpec::new(2, 4));
    assert!(matches!(
        inv.can_insert(c, &stack("rifle", 1), (0, 0), Rotation::R0),
        Err(Error::OutOfBounds { .. })
    ));
    let id = inv
        .insert(c, stack("rifle", 1), (0, 0), Rotation::R90)
        .unwrap();
    assert_eq!(inv.container(c).unwrap().free_cells(), 0);
    assert!(matches!(inv.rotate(id), Err(Error::OutOfBounds { .. })));
}

#[test]
fn irregular_shapes_interlock() {
    // pistol: ###
    //         #..
    let (mut inv, s) = stash_inv::<()>();
    let a = inv
        .insert(s, stack("pistol", 1), (0, 0), Rotation::R0)
        .unwrap();
    // The empty cells (1,1) and (2,1) are usable by other items.
    let ammo = inv
        .insert(s, stack("ammo", 5), (1, 1), Rotation::R0)
        .unwrap();
    inv.insert(s, stack("ammo", 5), (2, 1), Rotation::R0)
        .unwrap();
    assert!(matches!(
        inv.insert(s, stack("ammo", 5), (0, 1), Rotation::R0),
        Err(Error::Overlap { occupant, .. }) if occupant == a
    ));
    // Rotated pistol (##/.#/.#) at (3,0) uses (3,0),(4,0),(4,1),(4,2).
    let b = inv
        .insert(s, stack("pistol", 1), (3, 0), Rotation::R90)
        .unwrap();
    let c = inv.container(s).unwrap();
    assert_eq!(c.cell((3, 1)), None);
    assert_eq!(c.cell((4, 2)), Some(b));
    assert_eq!(c.cell((1, 1)), Some(ammo));
    inv.verify_integrity().unwrap();
}

// ----- move / rotate / swap -------------------------------------------------

#[test]
fn move_within_and_between_containers() {
    let (mut inv, s) = stash_inv::<()>();
    let other = inv.create_container(ContainerSpec::new(4, 4));
    let med = inv
        .insert(s, stack("med", 2), (0, 0), Rotation::R0)
        .unwrap();
    inv.drain_events();

    inv.move_item(med, s, (7, 4), Rotation::R0).unwrap();
    assert_eq!(inv.container(s).unwrap().cell((7, 5)), Some(med));
    assert_eq!(inv.container(s).unwrap().cell((0, 0)), None);

    inv.move_item(med, other, (0, 0), Rotation::R90).unwrap();
    assert_eq!(inv.container(other).unwrap().cell((1, 0)), Some(med));
    assert!(inv.container(s).unwrap().is_empty());

    let ev = inv.drain_events();
    assert_eq!(ev.len(), 2);
    assert!(
        matches!(ev[1], Event::Moved { from, to, .. } if from.container == s && to.container == other)
    );

    // Moving onto the same spot is a no-op without events.
    inv.move_item(med, other, (0, 0), Rotation::R90).unwrap();
    assert!(inv.events().is_empty());
    inv.verify_integrity().unwrap();
}

#[test]
fn move_rejections() {
    let (mut inv, s) = stash_inv::<()>();
    let a = inv
        .insert(s, stack("armor", 1), (0, 0), Rotation::R0)
        .unwrap();
    let r = inv
        .insert(s, stack("rifle", 1), (3, 0), Rotation::R0)
        .unwrap();
    assert_rejected(
        &mut inv,
        |i| i.move_item(r, s, (2, 0), Rotation::R0),
        |e| matches!(e, Error::Overlap { occupant, .. } if *occupant == a),
    );
    assert_rejected(
        &mut inv,
        |i| i.move_item(r, s, (5, 0), Rotation::R0),
        |e| matches!(e, Error::OutOfBounds { .. }),
    );
    let bogus = ItemId::from_raw(12345).unwrap();
    assert_rejected(
        &mut inv,
        |i| i.move_item(bogus, s, (0, 0), Rotation::R0),
        |e| *e == Error::UnknownItem(bogus),
    );
    // Overlapping only itself is fine (shift by one).
    inv.move_item(r, s, (4, 0), Rotation::R0).unwrap();
    assert!(inv.can_move(r, s, (3, 1), Rotation::R0).is_ok());
}

#[test]
fn move_auto_and_rotate() {
    let (mut inv, s) = stash_inv::<()>();
    let small = inv.create_container(ContainerSpec::new(2, 5));
    let r = inv
        .insert(s, stack("rifle", 1), (2, 2), Rotation::R0)
        .unwrap();
    let at = inv.move_auto(r, s, AutoPlace::FIRST_FIT).unwrap();
    assert_eq!((at.pos, at.rotation), (p(0, 0), Rotation::R0));
    let at = inv.move_auto(r, small, AutoPlace::FIRST_FIT).unwrap();
    assert_eq!(at.rotation, Rotation::R90);
    assert_rejected(
        &mut inv,
        |i| i.move_auto(r, small, AutoPlace::FIRST_FIT.without_rotation()),
        |e| matches!(e, Error::NoSpace { .. }),
    );
    inv.move_item(r, s, (0, 0), Rotation::R0).unwrap();
    inv.rotate(r).unwrap();
    assert_eq!(inv.item(r).unwrap().placement.rotation, Rotation::R90);
    assert_eq!(inv.container(s).unwrap().cell((1, 3)), Some(r));
}

#[test]
fn swap_items() {
    let (mut inv, s) = stash_inv::<()>();
    let other = inv.create_container(ContainerSpec::new(3, 3));
    let a = inv
        .insert(s, stack("ammo", 7), (0, 0), Rotation::R0)
        .unwrap();
    let m = inv
        .insert(s, stack("med", 1), (5, 0), Rotation::R0)
        .unwrap();
    inv.swap(a, m).unwrap();
    assert_eq!(inv.item(a).unwrap().placement.pos, p(5, 0));
    assert_eq!(inv.item(m).unwrap().placement.pos, p(0, 0));

    let armor = inv
        .insert(other, stack("armor", 1), (0, 0), Rotation::R0)
        .unwrap();
    inv.swap(armor, m).unwrap();
    assert_eq!(inv.item(armor).unwrap().placement.container, s);
    assert_eq!(inv.item(m).unwrap().placement.container, other);
    inv.verify_integrity().unwrap();

    // The rifle would stick out of the grid at the ammo's spot.
    let (mut inv, s) = stash_inv::<()>();
    let r = inv
        .insert(s, stack("rifle", 1), (1, 1), Rotation::R0)
        .unwrap();
    let x = inv
        .insert(s, stack("ammo", 1), (5, 0), Rotation::R0)
        .unwrap();
    assert_rejected(
        &mut inv,
        |i| i.swap(r, x),
        |e| matches!(e, Error::OutOfBounds { .. }),
    );
    // Same container, the two new footprints would overlap each other:
    // the rifle at (0,1) would cover (1,1), where the ammo would go.
    let y = inv
        .insert(s, stack("ammo", 1), (0, 1), Rotation::R0)
        .unwrap();
    assert_rejected(
        &mut inv,
        |i| i.swap(r, y),
        |e| matches!(e, Error::Overlap { occupant, .. } if *occupant == r),
    );
    assert_rejected(&mut inv, |i| i.swap(r, r), |e| *e == Error::SameItem(r));
}

// ----- stacks ---------------------------------------------------------------

#[test]
fn split_and_merge() {
    let (mut inv, s) = stash_inv::<()>();
    let a = inv
        .insert(s, stack("ammo", 50), (0, 0), Rotation::R0)
        .unwrap();
    let b = inv.split(a, 20, s, (1, 0), Rotation::R0).unwrap();
    assert_eq!(inv.item(a).unwrap().count, 30);
    assert_eq!(inv.item(b).unwrap().count, 20);
    assert_eq!(inv.count_of("ammo"), 50);

    let c = inv.split_auto(b, 5, s, AutoPlace::FIRST_FIT).unwrap();
    assert_eq!(inv.item(c).unwrap().placement.pos, p(2, 0));

    // Partial merge: a has 30, room for 30; b has 15 -> all moves, b removed.
    let r = inv.merge(b, a).unwrap();
    assert_eq!(
        r,
        MergeReport {
            moved: 15,
            source_remaining: 0
        }
    );
    assert!(inv.item(b).is_none());
    assert_eq!(inv.item(a).unwrap().count, 45);
    let big = inv
        .insert(s, stack("ammo", 60), (5, 5), Rotation::R0)
        .unwrap();
    let r = inv.merge(big, a).unwrap();
    assert_eq!(
        r,
        MergeReport {
            moved: 15,
            source_remaining: 45
        }
    );
    assert_eq!(inv.count_of("ammo"), 110);
    inv.verify_integrity().unwrap();

    assert_rejected(
        &mut inv,
        |i| i.merge(c, a),
        |e| *e == Error::StackFull { item: a },
    );
    assert_rejected(&mut inv, |i| i.merge(a, a), |e| *e == Error::SameItem(a));
    assert_rejected(
        &mut inv,
        |i| i.split(a, 60, s, (6, 0), Rotation::R0),
        |e| {
            matches!(
                e,
                Error::InvalidSplit {
                    amount: 60,
                    count: 60,
                    ..
                }
            )
        },
    );
    assert_rejected(
        &mut inv,
        |i| i.split(a, 0, s, (6, 0), Rotation::R0),
        |e| matches!(e, Error::InvalidSplit { .. }),
    );
    assert_rejected(
        &mut inv,
        |i| i.split(c, 1, s, (0, 0), Rotation::R0),
        |e| matches!(e, Error::Overlap { .. }),
    );
    let m = inv
        .insert(s, stack("med", 1), (7, 0), Rotation::R0)
        .unwrap();
    assert_rejected(
        &mut inv,
        |i| i.merge(m, a),
        |e| matches!(e, Error::IncompatibleStacks { .. }),
    );
}

#[test]
fn stacks_with_different_data_do_not_merge() {
    let (mut inv, s) = stash_inv::<u32>();
    let a = inv
        .insert(s, ItemStack::with_data("ammo", 10, 1), (0, 0), Rotation::R0)
        .unwrap();
    let b = inv
        .insert(s, ItemStack::with_data("ammo", 10, 2), (1, 0), Rotation::R0)
        .unwrap();
    assert!(matches!(
        inv.merge(b, a),
        Err(Error::IncompatibleStacks { .. })
    ));
    let rep = inv
        .add(s, ItemStack::with_data("ammo", 5, 2), AutoPlace::FIRST_FIT)
        .unwrap();
    assert_eq!(rep.merged, vec![(b, 5)]);
    let c = inv.split_auto(b, 3, s, AutoPlace::FIRST_FIT).unwrap();
    assert_eq!(*inv.item(c).unwrap().data, 2);
}

#[test]
fn take_and_remove() {
    let (mut inv, s) = stash_inv::<()>();
    let a = inv
        .insert(s, stack("ammo", 40), (0, 0), Rotation::R0)
        .unwrap();
    let got = inv.take(a, 15).unwrap();
    assert_eq!(got, stack("ammo", 15));
    assert_eq!(inv.item(a).unwrap().count, 25);
    assert_rejected(
        &mut inv,
        |i| i.take(a, 26),
        |e| {
            matches!(
                e,
                Error::NotEnough {
                    requested: 26,
                    available: 25,
                    ..
                }
            )
        },
    );
    assert_rejected(&mut inv, |i| i.take(a, 0), |e| *e == Error::ZeroCount);
    let got = inv.take(a, 25).unwrap();
    assert_eq!(got.count, 25);
    assert!(inv.item(a).is_none());
    assert!(inv.is_empty());
    assert_rejected(&mut inv, |i| i.remove(a), |e| *e == Error::UnknownItem(a));
}

#[test]
fn add_tops_up_then_places() {
    let (mut inv, s) = stash_inv::<()>();
    let a = inv
        .insert(s, stack("ammo", 50), (0, 0), Rotation::R0)
        .unwrap();
    let b = inv
        .insert(s, stack("ammo", 55), (1, 0), Rotation::R0)
        .unwrap();
    let rep = inv
        .add(s, stack("ammo", 150), AutoPlace::FIRST_FIT)
        .unwrap();
    assert_eq!(rep.merged, vec![(a, 10), (b, 5)]);
    assert_eq!(rep.placed.len(), 3); // 60 + 60 + 15
    let counts: Vec<u32> = rep
        .placed
        .iter()
        .map(|id| inv.item(*id).unwrap().count)
        .collect();
    assert_eq!(counts, vec![60, 60, 15]);
    assert_eq!(inv.count_of("ammo"), 255);
    // Non-stackable items each get their own slot.
    let rep = inv.add(s, stack("med", 3), AutoPlace::FIRST_FIT).unwrap();
    assert_eq!(rep.placed.len(), 1);
    inv.verify_integrity().unwrap();
}

#[test]
fn add_is_all_or_nothing() {
    let reg = registry();
    let mut inv: Inv = Inventory::new(reg);
    let c = inv.create_container(ContainerSpec::new(2, 1));
    inv.insert(c, stack("ammo", 59), (0, 0), Rotation::R0)
        .unwrap();
    // 1 tops up, 60 fill the free cell, 1 more has nowhere to go.
    assert_rejected(
        &mut inv,
        |i| i.add(c, stack("ammo", 62), AutoPlace::FIRST_FIT),
        |e| matches!(e, Error::NoSpace { .. }),
    );
    inv.add(c, stack("ammo", 61), AutoPlace::FIRST_FIT).unwrap();
    assert_eq!(inv.count_of("ammo"), 120);
}

#[test]
fn consolidate_merges_partial_stacks() {
    let (mut inv, s) = stash_inv::<()>();
    for x in 0..4 {
        inv.insert(s, stack("ammo", 25), (x, 0), Rotation::R0)
            .unwrap();
    }
    let removed = inv.consolidate_stacks(s).unwrap();
    assert_eq!(removed, 2);
    let counts: Vec<u32> = inv.items_in(s).map(|v| v.count).collect();
    assert_eq!(counts, vec![60, 40]);
    inv.verify_integrity().unwrap();
}

// ----- auto placement ---------------------------------------------------------

#[test]
fn first_fit_vs_best_fit() {
    let reg = registry();
    let mut inv: Inv = Inventory::new(reg);
    let c = inv.create_container(ContainerSpec::new(3, 2));
    inv.insert(c, stack("ammo", 1), (0, 0), Rotation::R0)
        .unwrap();
    let ff = inv.find_space(c, "med", AutoPlace::FIRST_FIT.without_rotation());
    let bf = inv.find_space(c, "med", AutoPlace::BEST_FIT.without_rotation());
    assert_eq!(ff, Some((p(1, 0), Rotation::R0)));
    // Against the right wall leaves a 1x2 hole next to the ammo instead of
    // two separated single cells.
    assert_eq!(bf, Some((p(2, 0), Rotation::R0)));
    // With rotation, lying flat along the top row is even better.
    assert_eq!(
        inv.find_space(c, "med", AutoPlace::BEST_FIT),
        Some((p(1, 0), Rotation::R90))
    );
    let id = inv
        .insert_auto(c, stack("med", 1), AutoPlace::BEST_FIT.without_rotation())
        .unwrap();
    assert_eq!(inv.item(id).unwrap().placement.pos, p(2, 0));
}

#[test]
fn insert_auto_reports_no_space() {
    let reg = registry();
    let mut inv: Inv = Inventory::new(reg);
    let c = inv.create_container(ContainerSpec::new(3, 3));
    inv.insert_auto(c, stack("armor", 1), AutoPlace::FIRST_FIT)
        .unwrap();
    assert_rejected(
        &mut inv,
        |i| i.insert_auto(c, stack("ammo", 1), AutoPlace::BEST_FIT),
        |e| *e == Error::NoSpace { container: c },
    );
    assert_rejected(
        &mut inv,
        |i| i.insert_auto(c, stack("ammo", 61), AutoPlace::FIRST_FIT),
        |e| matches!(e, Error::CountExceedsMaxStack { .. }),
    );
}

// ----- rules ------------------------------------------------------------------

#[test]
fn tag_rules() {
    let (mut inv, s) = stash_inv::<()>();
    let pouch = inv
        .insert(s, stack("pouch", 1), (0, 0), Rotation::R0)
        .unwrap();
    let grid = inv.item(pouch).unwrap().contents.unwrap();
    inv.insert(grid, stack("ammo", 10), (0, 0), Rotation::R0)
        .unwrap();
    assert_rejected(
        &mut inv,
        |i| i.insert(grid, stack("pistol", 1), (0, 0), Rotation::R0),
        |e| matches!(e, Error::TagNotAllowed { container, .. } if *container == grid),
    );
    let bag = inv
        .insert(s, stack("backpack", 1), (1, 0), Rotation::R0)
        .unwrap();
    let bag_grid = inv.item(bag).unwrap().contents.unwrap();
    let bag2 = inv
        .insert(s, stack("backpack", 1), (4, 0), Rotation::R0)
        .unwrap();
    assert_rejected(
        &mut inv,
        |i| i.move_item(bag2, bag_grid, (0, 0), Rotation::R0),
        |e| matches!(e, Error::TagDenied { tag, .. } if tag == "backpack"),
    );
    // Moving within the same container does not re-check tags.
    let pistol = inv
        .insert(s, stack("pistol", 1), (0, 4), Rotation::R0)
        .unwrap();
    assert_rejected(
        &mut inv,
        |i| i.move_item(pistol, grid, (0, 0), Rotation::R0),
        |e| matches!(e, Error::TagNotAllowed { .. }),
    );
}

#[test]
fn weight_limits_including_ancestors() {
    let reg = registry();
    let mut inv: Inv = Inventory::new(reg);
    let rig =
        inv.create_container(ContainerSpec::new(6, 6).with_rules(Rules::new().max_weight(1_420)));
    let pouch = inv
        .insert(rig, stack("pouch", 1), (0, 0), Rotation::R0)
        .unwrap();
    let pg = inv.item(pouch).unwrap().contents.unwrap();
    // pouch limit 500: 3 meds weigh 900.
    assert_rejected(
        &mut inv,
        |i| i.insert(pg, stack("med", 3), (0, 0), Rotation::R0),
        |e| matches!(e, Error::WeightLimit { container, limit: 500, would_be: 900 } if *container == pg),
    );
    inv.insert(pg, stack("ammo", 45), (0, 0), Rotation::R0)
        .unwrap(); // 450
    assert_eq!(inv.total_weight(pg), Some(450));
    assert_eq!(inv.item_weight(pouch), Some(500));
    // rig: pouch 500 + med 300*3 = 1400 ok; 5 more ammo in the pouch -> 1450 > 1420.
    inv.insert(rig, stack("med", 3), (1, 0), Rotation::R0)
        .unwrap();
    assert_eq!(inv.total_weight(rig), Some(1_400));
    // Adding into the pouch (within its own limit) still breaks the rig's.
    assert_rejected(
        &mut inv,
        |i| i.insert(pg, stack("ammo", 5), (1, 0), Rotation::R0),
        |e| matches!(e, Error::WeightLimit { container, limit: 1_420, would_be: 1_450 } if *container == rig),
    );
    // Moving weight from the pouch to the rig itself is neutral for the rig.
    let ammo = inv.items_in(pg).next().unwrap().id;
    inv.move_item(ammo, rig, (5, 5), Rotation::R0).unwrap();
    assert_eq!(inv.total_weight(rig), Some(1_400));
    inv.verify_integrity().unwrap();
}

// ----- nesting ----------------------------------------------------------------

#[test]
fn nested_containers_and_weight() {
    let (mut inv, s) = stash_inv::<()>();
    let bag = inv
        .insert(s, stack("backpack", 1), (0, 0), Rotation::R0)
        .unwrap();
    let grid = inv.item(bag).unwrap().contents.unwrap();
    assert_eq!(inv.container(grid).unwrap().owner, Some(bag));
    assert_eq!(inv.container_depth(grid), Some(1));
    inv.add(grid, stack("ammo", 100), AutoPlace::FIRST_FIT)
        .unwrap();
    let case = inv
        .insert(grid, stack("case", 1), (2, 2), Rotation::R0)
        .unwrap();
    let case_grid = inv.item(case).unwrap().contents.unwrap();
    inv.insert(case_grid, stack("med", 2), (0, 0), Rotation::R0)
        .unwrap();
    assert_eq!(inv.container_depth(case_grid), Some(2));
    assert_eq!(inv.total_weight(s), Some(1_000 + 1_000 + 200 + 600));
    assert_eq!(inv.items_in_tree(s).len(), 5);
    assert_eq!(inv.items_in(s).count(), 1);
    assert_eq!(inv.items_with_tag("medical").count(), 1);
    assert_eq!(inv.items_with_tag_in(grid, "ammo").len(), 2);
    assert_eq!(inv.count_of("ammo"), 100);
    // Moving the backpack moves everything inside it.
    inv.move_item(bag, s, (5, 3), Rotation::R0).unwrap();
    assert_eq!(inv.total_weight(s), Some(2_800));
    inv.verify_integrity().unwrap();
}

#[test]
fn container_cannot_contain_itself() {
    let (mut inv, s) = stash_inv::<()>();
    let bag = inv
        .insert(s, stack("backpack", 1), (0, 0), Rotation::R0)
        .unwrap();
    let grid = inv.item(bag).unwrap().contents.unwrap();
    let case = inv
        .insert(grid, stack("case", 1), (0, 0), Rotation::R0)
        .unwrap();
    let case_grid = inv.item(case).unwrap().contents.unwrap();
    assert_rejected(
        &mut inv,
        |i| i.move_item(case, case_grid, (0, 0), Rotation::R0),
        |e| matches!(e, Error::WouldContainItself { item, .. } if *item == case),
    );
    // The backpack is denied by tag in its own grid, but the case inside it
    // is the deeper trap: bag -> case grid.
    assert_rejected(
        &mut inv,
        |i| i.move_item(bag, case_grid, (0, 0), Rotation::R0),
        |e| matches!(e, Error::WouldContainItself { item, .. } if *item == bag),
    );
    assert_rejected(
        &mut inv,
        |i| i.move_auto(bag, grid, AutoPlace::FIRST_FIT),
        |e| matches!(e, Error::WouldContainItself { .. }),
    );
    // Swapping a container with something inside it is the same trap.
    let ammo = inv
        .insert(case_grid, stack("ammo", 1), (2, 2), Rotation::R0)
        .unwrap();
    assert_rejected(
        &mut inv,
        |i| i.swap(case, ammo),
        |e| matches!(e, Error::WouldContainItself { .. }),
    );
}

#[test]
fn nesting_depth_limit() {
    let reg = registry();
    let mut inv: Inv = Inventory::new(reg).with_max_depth(1);
    let s = inv.create_container(ContainerSpec::new(8, 8));
    let bag = inv
        .insert(s, stack("backpack", 1), (0, 0), Rotation::R0)
        .unwrap();
    let grid = inv.item(bag).unwrap().contents.unwrap();
    assert_rejected(
        &mut inv,
        |i| i.insert(grid, stack("case", 1), (0, 0), Rotation::R0),
        |e| {
            *e == Error::DepthExceeded {
                max: 1,
                would_be: 2,
            }
        },
    );
    // A case holding a case is fine at the root, but cannot go into the bag.
    let case = inv
        .insert(s, stack("case", 1), (4, 0), Rotation::R0)
        .unwrap();
    assert_rejected(
        &mut inv,
        |i| i.move_item(case, grid, (0, 0), Rotation::R0),
        |e| matches!(e, Error::DepthExceeded { .. }),
    );
    // Plain items are fine at any container depth.
    inv.insert(grid, stack("ammo", 1), (0, 0), Rotation::R0)
        .unwrap();
}

#[test]
fn remove_container_item_returns_tree_and_reinserts() {
    let (mut inv, s) = stash_inv::<()>();
    let bag = inv
        .insert(s, stack("backpack", 1), (0, 0), Rotation::R0)
        .unwrap();
    let grid = inv.item(bag).unwrap().contents.unwrap();
    inv.insert(grid, stack("ammo", 30), (3, 3), Rotation::R0)
        .unwrap();
    inv.insert(grid, stack("med", 2), (0, 0), Rotation::R90)
        .unwrap();
    inv.drain_events();

    let tree = inv.remove(bag).unwrap();
    assert!(inv.is_empty());
    assert!(inv.container(grid).is_none());
    assert_eq!(tree.tree_len(), 3);
    let ev = inv.drain_events();
    assert_eq!(
        ev.iter()
            .filter(|e| matches!(e, Event::Removed { .. }))
            .count(),
        3
    );
    assert!(ev.contains(&Event::ContainerRemoved {
        container: grid,
        owner: Some(bag)
    }));

    // Put it back elsewhere: new ids, same contents layout.
    let again = inv.insert(s, tree.clone(), (5, 3), Rotation::R0).unwrap();
    assert_ne!(again, bag);
    let g2 = inv.item(again).unwrap().contents.unwrap();
    assert_eq!(inv.items_in(g2).count(), 2);
    assert_eq!(inv.count_of("ammo"), 30);
    let ev = inv.drain_events();
    assert!(matches!(ev[0], Event::Added { item, .. } if item == again));
    assert!(matches!(ev[1], Event::ContainerCreated { owner: Some(o), .. } if o == again));
    assert_eq!(ev.len(), 4);
    inv.verify_integrity().unwrap();
}

#[test]
fn invalid_contents_are_rejected() {
    let (mut inv, s) = stash_inv::<()>();
    let overlap = stack("backpack", 1)
        .with_content(StoredItem::new((0, 0), Rotation::R0, stack("med", 1)))
        .with_content(StoredItem::new((0, 1), Rotation::R0, stack("ammo", 1)));
    assert_rejected(
        &mut inv,
        |i| i.insert(s, overlap, (0, 0), Rotation::R0),
        |e| {
            *e == Error::InvalidContents {
                path: vec![1],
                problem: ContentsProblem::Overlap { other: 0 },
            }
        },
    );
    let nested_bad = stack("backpack", 1).with_content(StoredItem::new(
        (0, 0),
        Rotation::R0,
        stack("case", 1).with_content(StoredItem::new((2, 2), Rotation::R0, stack("med", 1))),
    ));
    assert_rejected(
        &mut inv,
        |i| i.insert(s, nested_bad, (0, 0), Rotation::R0),
        |e| {
            *e == Error::InvalidContents {
                path: vec![0, 0],
                problem: ContentsProblem::OutOfBounds,
            }
        },
    );
    let not_container =
        stack("ammo", 1).with_content(StoredItem::new((0, 0), Rotation::R0, stack("ammo", 1)));
    assert_rejected(
        &mut inv,
        |i| i.insert(s, not_container, (0, 0), Rotation::R0),
        |e| {
            matches!(
                e,
                Error::InvalidContents {
                    problem: ContentsProblem::NotAContainer(_),
                    ..
                }
            )
        },
    );
    let bag_in_bag = stack("backpack", 1).with_content(StoredItem::new(
        (0, 0),
        Rotation::R0,
        stack("backpack", 1),
    ));
    assert_rejected(
        &mut inv,
        |i| i.insert(s, bag_in_bag, (0, 0), Rotation::R0),
        |e| {
            matches!(
                e,
                Error::InvalidContents {
                    problem: ContentsProblem::TagDenied { .. },
                    ..
                }
            )
        },
    );
    let heavy_pouch =
        stack("pouch", 1).with_content(StoredItem::new((0, 0), Rotation::R0, stack("ammo", 60)));
    assert_rejected(
        &mut inv,
        |i| i.insert(s, heavy_pouch, (0, 0), Rotation::R0),
        |e| {
            matches!(
                e,
                Error::InvalidContents {
                    problem: ContentsProblem::WeightLimit {
                        limit: 500,
                        would_be: 600
                    },
                    ..
                }
            )
        },
    );
}

#[test]
fn root_containers() {
    let (mut inv, s) = stash_inv::<()>();
    let crate_ = inv.create_container(ContainerSpec::new(2, 2));
    inv.insert(crate_, stack("ammo", 5), (1, 1), Rotation::R0)
        .unwrap();
    let bag = inv
        .insert(s, stack("backpack", 1), (0, 0), Rotation::R0)
        .unwrap();
    let grid = inv.item(bag).unwrap().contents.unwrap();
    assert_eq!(inv.root_containers().collect::<Vec<_>>(), vec![s, crate_]);
    assert_eq!(inv.containers().count(), 3);
    assert_rejected(
        &mut inv,
        |i| i.remove_container(grid),
        |e| *e == Error::NotRootContainer(grid),
    );
    let loot = inv.remove_container(crate_).unwrap();
    assert_eq!(loot.len(), 1);
    assert_eq!(loot[0].pos, p(1, 1));
    assert!(inv.container(crate_).is_none());
    assert_eq!(inv.root_containers().count(), 1);
}

// ----- sorting ----------------------------------------------------------------

#[test]
fn compact_packs_items() {
    let (mut inv, s) = stash_inv::<()>();
    inv.insert(s, stack("ammo", 1), (7, 5), Rotation::R0)
        .unwrap();
    let armor = inv
        .insert(s, stack("armor", 1), (4, 2), Rotation::R0)
        .unwrap();
    let rifle = inv
        .insert(s, stack("rifle", 1), (0, 4), Rotation::R0)
        .unwrap();
    inv.compact(s).unwrap();
    assert_eq!(inv.item(armor).unwrap().placement.pos, p(0, 0));
    assert_eq!(inv.item(rifle).unwrap().placement.pos, p(3, 0));
    let text = inv
        .ascii(s, |v| v.def.id().as_str().chars().next().unwrap())
        .unwrap();
    assert_eq!(
        text,
        "aaarrrra\naaarrrr.\naaa.....\n........\n........\n........\n"
    );
    // Custom order: lightest first.
    inv.sort_by(s, AutoPlace::FIRST_FIT, |a, b| {
        a.def.unit_weight().cmp(&b.def.unit_weight())
    })
    .unwrap();
    assert_eq!(
        inv.container(s).unwrap().cell((0, 0)).map(|id| inv
            .item(id)
            .unwrap()
            .def
            .id()
            .as_str()
            .to_owned()),
        Some("ammo".into())
    );
    inv.verify_integrity().unwrap();
}

#[test]
fn compact_failure_changes_nothing() {
    let reg = std::sync::Arc::new(
        ItemRegistry::from_defs([
            ItemDef::with_shape("a_corner", Shape::parse(".#\n##").unwrap()),
            ItemDef::with_shape("b_corner", Shape::parse("##\n#.").unwrap()),
        ])
        .unwrap(),
    );
    let mut inv: Inv = Inventory::new(reg);
    let c = inv.create_container(ContainerSpec::new(3, 2));
    inv.insert(c, stack("b_corner", 1), (0, 0), Rotation::R0)
        .unwrap();
    inv.insert(c, stack("a_corner", 1), (1, 0), Rotation::R0)
        .unwrap();
    assert_eq!(inv.container(c).unwrap().free_cells(), 0);
    assert_rejected(
        &mut inv,
        |i| i.compact(c),
        |e| *e == Error::NoSpace { container: c },
    );
}

// ----- transactions and undo -------------------------------------------------

#[test]
fn transaction_rolls_back_everything() {
    let (mut inv, s) = stash_inv::<()>();
    let a = inv
        .insert(s, stack("ammo", 30), (0, 0), Rotation::R0)
        .unwrap();
    inv.drain_events();
    let before = inv.clone();
    let res: Result<()> = inv.transaction(|inv| {
        inv.move_item(a, s, (3, 3), Rotation::R0)?;
        inv.split(a, 10, s, (0, 0), Rotation::R0)?;
        inv.insert(s, stack("rifle", 1), (0, 0), Rotation::R0)?; // overlaps the split
        Ok(())
    });
    assert!(matches!(res, Err(Error::Overlap { .. })));
    assert_eq!(inv, before);
    assert!(inv.events().is_empty());
    // Ids are not burned by a rolled back transaction.
    let next = inv
        .insert(s, stack("med", 1), (7, 0), Rotation::R0)
        .unwrap();
    assert_eq!(next.get(), a.get() + 1);

    // Nested: inner failure handled, outer commits.
    let res: Result<()> = inv.transaction(|inv| {
        inv.move_item(a, s, (1, 1), Rotation::R0)?;
        let inner: Result<()> = inv.transaction(|inv| {
            inv.take(a, 5)?;
            inv.take(a, 500).map(|_| ())
        });
        assert!(inner.is_err());
        assert_eq!(inv.item(a).unwrap().count, 30);
        Ok(())
    });
    res.unwrap();
    assert_eq!(inv.item(a).unwrap().placement.pos, p(1, 1));
    inv.verify_integrity().unwrap();
}

#[test]
fn rollback_after_drain_emits_inverse_events() {
    let (mut inv, s) = stash_inv::<()>();
    let res: Result<()> = inv.transaction(|inv| {
        inv.insert(s, stack("ammo", 1), (0, 0), Rotation::R0)?;
        let seen = inv.drain_events();
        assert_eq!(seen.len(), 1);
        Err(Error::ZeroCount)
    });
    assert!(res.is_err());
    assert!(inv.is_empty());
    assert!(matches!(inv.drain_events()[..], [Event::Removed { .. }]));
}

#[test]
fn undo_reverts_operations() {
    let (mut inv, s) = stash_inv::<()>();
    inv.set_undo_limit(100);
    let snapshots = {
        let mut snaps = vec![inv.clone()];
        let a = inv
            .insert(s, stack("ammo", 40), (0, 0), Rotation::R0)
            .unwrap();
        snaps.push(inv.clone());
        let bag = inv
            .insert(s, stack("backpack", 1), (2, 0), Rotation::R0)
            .unwrap();
        snaps.push(inv.clone());
        let grid = inv.item(bag).unwrap().contents.unwrap();
        inv.move_item(a, grid, (1, 1), Rotation::R0).unwrap();
        snaps.push(inv.clone());
        let b = inv.split_auto(a, 15, grid, AutoPlace::FIRST_FIT).unwrap();
        snaps.push(inv.clone());
        inv.merge(b, a).unwrap();
        snaps.push(inv.clone());
        inv.rotate(bag).unwrap();
        snaps.push(inv.clone());
        inv.remove(bag).unwrap();
        snaps.push(inv.clone());
        snaps
    };
    assert_eq!(inv.undo_len(), snapshots.len() - 1);
    for expected in snapshots.iter().rev().skip(1) {
        assert!(inv.undo());
        assert_eq!(&inv, expected);
        inv.verify_integrity().unwrap();
    }
    assert!(!inv.undo());
    assert!(inv.is_empty());
}

#[test]
fn undo_limit_and_transaction_grouping() {
    let (mut inv, s) = stash_inv::<()>();
    inv.set_undo_limit(2);
    for x in 0..4 {
        inv.insert(s, stack("ammo", 1), (x, 0), Rotation::R0)
            .unwrap();
    }
    assert_eq!(inv.undo_len(), 2);
    let r: Result<()> = inv.transaction(|inv| {
        inv.insert(s, stack("ammo", 1), (0, 1), Rotation::R0)?;
        inv.insert(s, stack("ammo", 1), (1, 1), Rotation::R0)?;
        Ok(())
    });
    r.unwrap();
    assert_eq!(inv.len(), 6);
    assert!(inv.undo());
    assert_eq!(inv.len(), 4);
    inv.set_undo_limit(0);
    assert!(!inv.undo());
}

// ----- misc -------------------------------------------------------------------

#[test]
fn queries_do_not_mutate() {
    let (mut inv, s) = stash_inv::<()>();
    inv.insert(s, stack("armor", 1), (0, 0), Rotation::R0)
        .unwrap();
    let before = inv.clone();
    assert!(
        inv.can_insert(s, &stack("armor", 1), (0, 0), Rotation::R0)
            .is_err()
    );
    assert!(
        inv.can_insert(s, &stack("armor", 1), (3, 0), Rotation::R0)
            .is_ok()
    );
    assert_eq!(
        inv.find_space(s, "armor", AutoPlace::FIRST_FIT),
        Some((p(3, 0), Rotation::R0))
    );
    assert_eq!(inv.find_space(s, "missing", AutoPlace::FIRST_FIT), None);
    assert_eq!(inv, before);
}

#[test]
fn data_mut_and_custom_data() {
    #[derive(Clone, Debug, PartialEq, Default)]
    struct Durability(u8);
    let (mut inv, s) = stash_inv::<Durability>();
    let r = inv
        .insert(
            s,
            ItemStack::with_data("rifle", 1, Durability(90)),
            (0, 0),
            Rotation::R0,
        )
        .unwrap();
    inv.data_mut(r).unwrap().0 -= 10;
    assert_eq!(inv.item(r).unwrap().data, &Durability(80));
    assert_eq!(inv.remove(r).unwrap().data, Durability(80));
}

#[test]
fn registry_validation() {
    let mut reg = ItemRegistry::new();
    reg.register(ItemDef::new("a", 1, 1)).unwrap();
    assert_eq!(
        reg.register(ItemDef::new("a", 1, 1)),
        Err(RegistryError::Duplicate("a".into()))
    );
    assert_eq!(
        reg.register(ItemDef::new("z", 1, 1).max_stack(0)),
        Err(RegistryError::ZeroMaxStack("z".into()))
    );
    assert_eq!(
        reg.register(
            ItemDef::new("bag", 2, 2)
                .max_stack(5)
                .container(ContainerSpec::new(2, 2))
        ),
        Err(RegistryError::StackableContainer("bag".into()))
    );
    assert_eq!(reg.len(), 1);
}

#[test]
fn errors_display() {
    let e = Error::WeightLimit {
        container: ContainerId::from_raw(2),
        limit: 10,
        would_be: 12,
    };
    assert_eq!(
        e.to_string(),
        "container 2 would weigh 12, above its limit of 10"
    );
    let e: Box<dyn std::error::Error> = Box::new(Error::ZeroCount);
    assert!(!e.to_string().is_empty());
}
