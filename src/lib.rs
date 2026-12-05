//! # gridstash
//!
//! An engine-agnostic spatial ("Tetris") inventory: items occupy `W x H`
//! cells of container grids, the way DayZ, Escape from Tarkov, Resident
//! Evil and Diablo inventories work.
//!
//! * [`ItemDef`] / [`ItemRegistry`]: kinds of items, with size or irregular
//!   [`Shape`], stack limit, weight, tags, and an optional grid for bags.
//! * [`Inventory`]: root containers plus nested container items, with
//!   placement, rotation, moves, swaps, split/merge, auto-placement
//!   (first fit and best fit), auto-stacking, tag/weight rules, sorting,
//!   transactions, undo and change [`Event`]s.
//!
//! Every operation validates before it mutates: on `Err` nothing changed.
//!
//! ## Quick start
//!
//! ```
//! use gridstash::*;
//!
//! let registry = ItemRegistry::from_defs([
//!     ItemDef::new("ammo_9mm", 1, 1).max_stack(50).weight(8).tag("ammo"),
//!     ItemDef::new("pistol", 2, 1).weight(900).tag("weapon"),
//!     ItemDef::new("backpack", 2, 2)
//!         .weight(1_200)
//!         .tag("backpack")
//!         .container(ContainerSpec::new(4, 4).with_rules(Rules::new().deny("backpack"))),
//! ])?;
//!
//! let mut inv: Inventory = Inventory::new(registry);
//! let stash = inv.create_container(ContainerSpec::new(6, 4));
//!
//! let bag = inv.insert(stash, ItemStack::new("backpack", 1), (0, 0), Rotation::R0)?;
//! let bag_grid = inv.item(bag).unwrap().contents.unwrap();
//!
//! inv.add(bag_grid, ItemStack::new("ammo_9mm", 120), AutoPlace::FIRST_FIT)?;
//! let pistol = inv.insert_auto(stash, ItemStack::new("pistol", 1), AutoPlace::BEST_FIT)?;
//! inv.rotate(pistol)?;
//!
//! // A backpack cannot go inside itself.
//! assert!(matches!(
//!     inv.move_item(bag, bag_grid, (2, 2), Rotation::R0),
//!     Err(Error::WouldContainItself { .. })
//! ));
//!
//! assert_eq!(inv.total_weight(stash), Some(1_200 + 120 * 8 + 900));
//! for event in inv.drain_events() {
//!     println!("{event:?}"); // sync your UI / network here
//! }
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! ## Cargo features
//!
//! * `serde`: `Serialize`/`Deserialize` for the public data types and a
//!   versioned save format (the `save` module).
//! * `bevy`: a small Bevy plugin (the `bevy_plugin` module) wrapping an
//!   inventory in a component and forwarding its events as Bevy messages.
//!
//! No feature is enabled by default and the core has no dependencies.
#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]
#![forbid(unsafe_code)]

mod def;
mod error;
mod event;
mod fit;
mod geom;
mod inventory;
mod item;
mod ops;

#[cfg(feature = "serde")]
pub mod save;

#[cfg(feature = "bevy")]
pub mod bevy_plugin;

pub use def::{ContainerSpec, DefId, ItemDef, ItemRegistry, RegistryError, Rules};
pub use error::{ContentsProblem, Error, Result};
pub use event::Event;
pub use fit::{AutoPlace, FitStrategy};
pub use geom::{Pos, Rotation, Shape, ShapeError};
pub use inventory::{
    AddReport, ContainerView, DEFAULT_MAX_DEPTH, Inventory, ItemView, MergeReport,
};
pub use item::{ContainerId, ItemId, ItemStack, Placement, StoredItem};
