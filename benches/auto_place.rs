//! Auto-placement of 500 mixed items (auto-stacking first) into an empty
//! 10x40 stash, with first fit and best fit.
//!
//! Run with `cargo bench --bench auto_place`.

use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use gridstash::*;

fn registry() -> ItemRegistry {
    ItemRegistry::from_defs([
        ItemDef::new("ammo", 1, 1)
            .max_stack(60)
            .weight(10)
            .tag("ammo"),
        ItemDef::new("bandage", 1, 1)
            .max_stack(5)
            .weight(50)
            .tag("medical"),
        ItemDef::new("medkit", 1, 2)
            .max_stack(3)
            .weight(400)
            .tag("medical"),
        ItemDef::new("grenade", 1, 1)
            .max_stack(4)
            .weight(600)
            .tag("explosive"),
        ItemDef::with_shape("pistol", Shape::parse("###\n#..").unwrap())
            .weight(900)
            .tag("weapon"),
        ItemDef::new("helmet", 2, 2).weight(1_400).tag("armor"),
        ItemDef::new("water", 1, 2).weight(1_000).tag("food"),
        ItemDef::new("rifle", 5, 2).weight(3_300).tag("weapon"),
        ItemDef::new("armor", 3, 3).weight(8_000).tag("armor"),
        ItemDef::new("backpack", 3, 3)
            .weight(1_200)
            .container(ContainerSpec::new(4, 5)),
    ])
    .unwrap()
}

/// 500 deterministic pseudo-random item stacks.
fn loot() -> Vec<ItemStack> {
    let mut seed: u64 = 0x5EED;
    let mut next = move || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as u32
    };
    (0..500)
        .map(|_| {
            let roll = next() % 100;
            let (def, count) = match roll {
                0..=49 => ("ammo", 1 + next() % 30),
                50..=74 => ("bandage", 1 + next() % 3),
                75..=82 => ("grenade", 1),
                83..=89 => ("medkit", 1),
                90..=92 => ("water", 1),
                93..=94 => ("pistol", 1),
                95..=96 => ("helmet", 1),
                97 => ("rifle", 1),
                98 => ("armor", 1),
                _ => ("backpack", 1),
            };
            ItemStack::new(def, count)
        })
        .collect()
}

fn fill(
    reg: &std::sync::Arc<ItemRegistry>,
    loot: &[ItemStack],
    auto: AutoPlace,
) -> (usize, usize, usize) {
    let mut inv: Inventory = Inventory::new(reg.clone());
    let stash = inv.create_container(ContainerSpec::new(10, 40));
    let mut rejected = 0;
    for stack in loot {
        if inv.add(stash, stack.clone(), auto).is_err() {
            rejected += 1;
        }
    }
    inv.clear_events();
    let free = inv.container(stash).unwrap().free_cells();
    (inv.len(), rejected, free)
}

fn bench(c: &mut Criterion) {
    let reg = std::sync::Arc::new(registry());
    let loot = loot();
    for (name, auto) in [
        ("first_fit", AutoPlace::FIRST_FIT),
        ("best_fit", AutoPlace::BEST_FIT),
    ] {
        let (stacks, rejected, free) = fill(&reg, &loot, auto);
        eprintln!(
            "[{name}] 500 adds -> {stacks} stacks in the stash, {rejected} rejected (no space), {free}/400 cells free"
        );
    }

    let mut group = c.benchmark_group("add_500_mixed_into_10x40");
    for (name, auto) in [
        ("first_fit", AutoPlace::FIRST_FIT),
        ("best_fit", AutoPlace::BEST_FIT),
    ] {
        group.bench_function(name, |b| {
            b.iter_batched(
                || loot.clone(),
                |loot| {
                    let mut inv: Inventory = Inventory::new(reg.clone());
                    let stash = inv.create_container(ContainerSpec::new(10, 40));
                    for stack in loot {
                        let _ = black_box(inv.add(stash, stack, auto));
                    }
                    inv
                },
                BatchSize::SmallInput,
            )
        });
    }
    group.finish();

    // A single auto-placement into a nearly full stash (the expensive case).
    let mut inv: Inventory = Inventory::new(reg.clone());
    let stash = inv.create_container(ContainerSpec::new(10, 40));
    for stack in &loot {
        let _ = inv.add(stash, stack.clone(), AutoPlace::FIRST_FIT);
    }
    let mut group = c.benchmark_group("find_space_nearly_full_10x40");
    for (name, auto) in [
        ("first_fit", AutoPlace::FIRST_FIT),
        ("best_fit", AutoPlace::BEST_FIT),
    ] {
        group.bench_function(name, |b| {
            b.iter(|| black_box(inv.find_space(stash, black_box("medkit"), auto)))
        });
    }
    group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
