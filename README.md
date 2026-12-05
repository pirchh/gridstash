# gridstash

[![CI](https://github.com/pirchh/gridstash/actions/workflows/ci.yml/badge.svg)](https://github.com/pirchh/gridstash/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

An engine-agnostic **spatial ("Tetris") inventory** for Rust games: items occupy
`W x H` cells in container grids, can be rotated, stacked, split, nested in
backpacks, and every change is reported as an event.

DayZ, Escape from Tarkov, Resident Evil, Diablo, and countless survival and
extraction games all use this kind of inventory, and almost every one of them
writes it from scratch: footprint collision, rotation, "find me a free spot",
stack merging, bags inside bags (but not inside themselves), weight limits,
and the edge cases that come with them. gridstash packages that logic as a
small, dependency-free, well-tested library you can drive from any engine,
server or UI.

```text
stash (10x6, compacted)               backpack grid (4x5)
  K K K J J D D D C H                   L L B B
  K K K J J D I . C .                   . . B B
  K K K . . . . . . .                   . . . .
  . . . . . . . . . .                   . . . .
  . . . . . . . . . .                   . . . .
  . . . . . . . . . .

K=backpack  J=helmet  D=pistol (irregular)  C=water  H, I=bandages
L=ammo box (itself a container)  B=medkit
```

(output of `cargo run --example terminal_demo`)

## Features

- **Shapes**: rectangles or irregular masks (`Shape::parse("###\n#..")`),
  upright or rotated 90 degrees.
- **Containers**: any number of root grids (stash, pockets, loot crate) plus
  container items with their own grids, nested to a configurable depth.
  A container can never end up inside itself.
- **Rules** per grid: tag allow/deny lists and a weight cap that includes
  nested contents and is enforced up the whole chain of parents.
- **Operations**: place, move (within or between grids), auto-move, rotate,
  swap, split, merge, take, remove, auto-place (first fit / best fit),
  auto-stack-then-place, consolidate stacks, sort / compact, queries by tag,
  unit counts and weights.
- **All-or-nothing**: every operation validates fully before mutating. An
  `Err` means nothing changed. Multi-step `transaction`s roll back as a unit.
- **Undo** history (optional, bounded).
- **Events** (`Added`, `Moved`, `Removed`, `StackChanged`, ...) for UI and
  network sync. Replaying them on a mirror reproduces the state; this is
  property-tested.
- **Generic item data** `T` (durability, attachments, owner...).
- Optional **serde** save format (versioned, ids preserved, validated on
  load) and a tiny optional **Bevy** plugin.
- No dependencies by default, `#![forbid(unsafe_code)]`.

## Quick start

```toml
[dependencies]
gridstash = "0.1"
```

```rust
use gridstash::*;

let registry = ItemRegistry::from_defs([
    ItemDef::new("ammo_9mm", 1, 1).max_stack(50).weight(8).tag("ammo"),
    ItemDef::new("rifle", 5, 2).weight(3_300).tag("weapon"),
    ItemDef::with_shape("pistol", Shape::parse("###\n#..")?).weight(900).tag("weapon"),
])?;

let mut inv: Inventory = Inventory::new(registry); // Inventory<()>: no custom data
let stash = inv.create_container(ContainerSpec::new(10, 6));

// Exact placement, with rotation.
let rifle = inv.insert(stash, ItemStack::new("rifle", 1), (0, 0), Rotation::R0)?;

// Pick-up semantics: top up existing stacks, then auto-place the rest.
let report = inv.add(stash, ItemStack::new("ammo_9mm", 120), AutoPlace::FIRST_FIT)?;
assert_eq!(report.placed.len(), 3); // 50 + 50 + 20

// Drag and drop: preview, then commit.
if inv.can_move(rifle, stash, (0, 2), Rotation::R0).is_ok() {
    inv.move_item(rifle, stash, (0, 2), Rotation::R0)?;
}

// Failed operations change nothing and say why.
let err = inv.insert(stash, ItemStack::new("pistol", 1), (1, 3), Rotation::R0).unwrap_err();
println!("{err}"); // cell (1, 3) of container 0 is occupied by item #1

for event in inv.drain_events() {
    // forward to your UI / network layer
}
```

### Concepts

| Type | What it is |
| --- | --- |
| `ItemDef` | A kind of item: id, `Shape`, `max_stack`, per-unit weight (integer, e.g. grams), tags, optional `ContainerSpec` |
| `ItemRegistry` | All definitions; add-only so placed items always stay valid. Share it via `Arc` |
| `ItemStack<T>` | An item outside the inventory: def, count, your data `T`, and contents for bags |
| `Inventory<T>` | Root containers, nested grids and placed items |
| `ItemId` / `ContainerId` | Stable ids, never reused, preserved by save/load |
| `Placement` | Container + top-left `Pos` + `Rotation` |
| `AutoPlace` | `FIRST_FIT` or `BEST_FIT`, optionally `.without_rotation()` |

Positions are the top-left cell of the item's rotated bounding box; `x` grows
right, `y` grows down.

## Nested containers

A definition with `.container(spec)` carries its own grid. Inserting the item
creates the grid; `inv.item(id).unwrap().contents` gives its `ContainerId`,
which works with every operation.

```rust
let bag = inv.insert(stash, ItemStack::new("backpack", 1), (0, 0), Rotation::R0)?;
let bag_grid = inv.item(bag).unwrap().contents.unwrap();
inv.add(bag_grid, ItemStack::new("ammo_9mm", 40), AutoPlace::BEST_FIT)?;

// Moving the bag moves its contents. Putting it inside itself is refused:
assert!(matches!(
    inv.move_auto(bag, bag_grid, AutoPlace::FIRST_FIT),
    Err(Error::WouldContainItself { .. })
));

// Removing the bag returns the whole tree, which can be inserted again
// (e.g. dropped in the world and picked up later).
let tree: ItemStack = inv.remove(bag)?;
inv.insert(stash, tree, (4, 2), Rotation::R0)?;
```

Nesting depth is limited (`Inventory::with_max_depth`, default 3: root grid
= 0, backpack grid = 1, case in backpack = 2, pouch in case = 3).

## Rules

```rust
let pouch = ItemDef::new("ammo_pouch", 1, 2)
    .tag("pouch")
    .container(ContainerSpec::new(2, 2).with_rules(
        Rules::new().allow("ammo").deny("explosive").max_weight(2_000),
    ));
```

- Deny wins: any denied tag rejects the item (`Error::TagDenied`).
- A non-empty allow list requires at least one matching tag
  (`Error::TagNotAllowed`).
- `max_weight` caps the total weight of everything inside, nested contents
  included, and is checked for every ancestor grid too (adding a round to a
  pouch inside an overloaded rig fails with the rig's `WeightLimit`).

## Events, transactions and undo

Every successful mutation appends `Event`s to a buffer: read them with
`drain_events()` (and drain regularly, or call `clear_events()` if you
do not use them). Failed operations emit nothing.

```rust
inv.transaction(|inv| {
    let half = inv.split_auto(ammo, 25, vest, AutoPlace::FIRST_FIT)?;
    inv.move_item(rifle, vest, (0, 0), Rotation::R90)?; // fails -> split is rolled back
    Ok::<_, Error>(())
})?;

inv.set_undo_limit(64);
inv.rotate(rifle)?;
inv.undo(); // emits the inverse events
```

## Serde

Enable the `serde` feature for `Serialize`/`Deserialize` on all data types
(definitions, events, stacks, ids) and a versioned save format:

```rust
let json = serde_json::to_string(&inv.to_save())?;
let loaded: Inventory<MyData> = Inventory::from_save(registry.clone(), serde_json::from_str(&json)?)?;
assert_eq!(loaded, inv);
```

The registry is not part of the save (definitions are game data). Loading
re-validates everything (bounds, overlaps, tags, stack sizes, depth, weight,
duplicate ids) and returns a `LoadError` instead of a corrupt inventory. See
`cargo run --example save_load --features serde`.

## Bevy

Enable the `bevy` feature (targets Bevy 0.20 with `default-features = false`,
so it adds no rendering or audio dependencies):

```rust
use bevy::prelude::*;
use gridstash::bevy_plugin::{GridInventory, GridstashPlugin, InventoryChanged};

app.add_plugins(GridstashPlugin::<()>::default());
commands.spawn(GridInventory(inventory));

fn refresh_ui(mut changes: MessageReader<InventoryChanged>) {
    for change in changes.read() { /* change.entity, change.event */ }
}
```

`GridInventory<T>` derefs to `Inventory<T>`. The plugin drains each
inventory's events in `PostUpdate` into `InventoryChanged` messages, without
tripping change detection. Note: `bevy::prelude` also exports an `Event`
trait, so with both globs imported refer to `gridstash::Event` explicitly.

## Performance

`cargo bench --bench auto_place`: 500 mixed item stacks (ammo, bandages,
grenades, medkits, irregular pistols, helmets, rifles, armor, backpacks;
deterministic) added one by one with `add` (auto-stack, then auto-place) into
an empty 10x40 stash. All 500 fit, ending as 184 stacks with 42 of 400 cells
free.

| Benchmark | Time (i9-12900K, Windows, Rust 1.98) |
| --- | --- |
| 500 `add`s, first fit | 1.30 ms (about 2.6 us per item) |
| 500 `add`s, best fit | 2.18 ms (about 4.4 us per item) |
| one `find_space` in the nearly full stash, first fit | 2.1 us |
| one `find_space` in the nearly full stash, best fit | 4.1 us |

The search is a straightforward scan (every cell x both rotations), which is
plenty for player-sized grids; it is not designed for grids of many
thousands of cells.

## Limitations

- Rotation is 0 or 90 degrees only (no 180/270 or mirroring), which matches
  most games; an irregular shape that needs four orientations has to be
  modelled as separate definitions.
- One item per footprint cell; no "partial" overlap like attachments
  sticking out.
- Tag rules apply to the item being inserted, not recursively to the
  contents of a container item placed inside.
- `add` is all-or-nothing; there is no partial pick-up variant yet (do it
  with `take` + `add` in a loop if you need it).
- `compact` / `sort_by` use a greedy heuristic and can fail (with no changes)
  on layouts that do fit, notably with interlocking irregular shapes.
- Weight totals are recomputed on demand (O(items in the subtree)); weight
  caps on huge, deeply nested trees cost proportionally.
- Changes made through `data_mut` are not journaled (no undo, no event).
- Events are buffered until drained.
- MSRV is declared as 1.85 for the core and `serde` feature (checked in CI);
  the `bevy` feature needs whatever Bevy 0.20 needs (currently 1.95).

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.

Unless you explicitly state otherwise, any contribution intentionally
submitted for inclusion in the work by you, as defined in the Apache-2.0
license, shall be dual licensed as above, without any additional terms or
conditions.
