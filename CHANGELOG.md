# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - unreleased

Initial release.

### Added

- `ItemDef`, `ItemRegistry`, `Shape` (rectangles and irregular masks),
  `ContainerSpec` and `Rules` (tag allow/deny lists, weight caps).
- `Inventory<T>` with root containers and nested container items, depth
  limit and self-containment protection.
- Operations: `insert`, `insert_auto`, `add` (auto-stack then auto-place),
  `move_item`, `move_auto`, `rotate`, `swap`, `split`, `split_auto`, `merge`,
  `take`, `remove`, `consolidate_stacks`, `sort_by`, `compact`,
  `create_container`, `remove_container`.
- Auto-placement strategies: first fit and best fit (contact scoring).
- Queries: `item`, `container`, `items_in`, `items_in_tree`,
  `items_with_tag`, `count_of`, `total_weight`, `find_space`, `can_insert`,
  `can_move`, `ascii`, `verify_integrity`.
- All-or-nothing validation, nested `transaction`s and bounded `undo`.
- Change `Event`s for UI and network sync.
- `serde` feature: serde support for public types and a versioned, validated
  save format (`save` module).
- `bevy` feature: `GridInventory<T>` component, `InventoryChanged` message
  and `GridstashPlugin<T>` (Bevy 0.20).
- Examples `terminal_demo` and `save_load`, criterion benchmark
  `auto_place`, unit, integration and property tests.
