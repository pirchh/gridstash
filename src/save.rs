//! Versioned save format (requires the `serde` feature).
//!
//! [`Inventory::to_save`] turns an inventory into a plain [`SaveData`] tree
//! that any serde format can store; [`Inventory::from_save`] rebuilds and
//! fully re-validates it against an [`ItemRegistry`]. Item and container ids
//! are preserved, so ids held by your game (or a network peer) stay valid
//! across a save/load cycle.
//!
//! The registry itself is not saved: definitions live in your game data.
//! Nested grids take their size and rules from the *current* definition of
//! their container item, so a save made before a backpack grew still loads,
//! and one whose items no longer fit is rejected with a [`LoadError`].
//!
//! # Format stability
//!
//! Field names and shapes of the types in this module form format version
//! [`FORMAT_VERSION`]. Incompatible changes will bump the version, and older
//! versions will keep loading where practical.
//!
//! ```
//! use gridstash::*;
//!
//! let reg = std::sync::Arc::new(ItemRegistry::from_defs([ItemDef::new("coin", 1, 1).max_stack(100)])?);
//! let mut inv: Inventory = Inventory::new(reg.clone());
//! let c = inv.create_container(ContainerSpec::new(3, 3));
//! inv.add(c, ItemStack::new("coin", 250), AutoPlace::FIRST_FIT)?;
//!
//! let json = serde_json::to_string(&inv.to_save())?;
//! let loaded: Inventory = Inventory::from_save(reg, serde_json::from_str(&json)?)?;
//! assert_eq!(loaded, inv);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use core::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::def::{ContainerSpec, DefId, ItemRegistry};
use crate::error::Error;
use crate::geom::{Pos, Rotation};
use crate::inventory::{Inventory, ItemRecord};
use crate::item::{ContainerId, ItemId, Placement};

/// The current save format version.
pub const FORMAT_VERSION: u32 = 1;

/// A whole inventory in serializable form.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SaveData<T> {
    /// Format version, [`FORMAT_VERSION`] when written by this crate version.
    pub format: u32,
    /// Maximum container nesting depth.
    pub max_depth: u32,
    /// Next item id to allocate.
    pub next_item_id: u64,
    /// Next container id to allocate.
    pub next_container_id: u32,
    /// Root containers in id order.
    pub containers: Vec<SavedRoot<T>>,
}

/// A root container and its items.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedRoot<T> {
    /// Container id.
    pub id: ContainerId,
    /// Size and rules.
    pub spec: ContainerSpec,
    /// Items directly inside, in id order.
    pub items: Vec<SavedItem<T>>,
}

/// One item and, for container items, its grid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedItem<T> {
    /// Item id.
    pub id: ItemId,
    /// Definition id.
    pub def: DefId,
    /// Stack size.
    pub count: u32,
    /// Top-left cell.
    pub pos: Pos,
    /// Orientation.
    pub rotation: Rotation,
    /// Custom data.
    pub data: T,
    /// The item's grid, present exactly for container items.
    #[serde(default = "no_grid", skip_serializing_if = "Option::is_none")]
    pub contents: Option<SavedGrid<T>>,
}

fn no_grid<T>() -> Option<SavedGrid<T>> {
    None
}

/// The grid inside a container item.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedGrid<T> {
    /// Container id of the grid.
    pub id: ContainerId,
    /// Items directly inside, in id order.
    pub items: Vec<SavedItem<T>>,
}

/// Why [`Inventory::from_save`] rejected a save.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LoadError {
    /// The save was written in a format this version cannot read.
    UnsupportedFormat(u32),
    /// A root container has a zero dimension.
    InvalidSpec(ContainerId),
    /// A container id appears twice.
    DuplicateContainer(ContainerId),
    /// An item id appears twice.
    DuplicateItem(ItemId),
    /// A container item has no `contents` grid.
    MissingContents(ItemId),
    /// A non-container item has a `contents` grid.
    UnexpectedContents(ItemId),
    /// An item violates a rule (unknown definition, bounds, overlap, tags,
    /// stack size, depth...).
    InvalidItem {
        /// The offending item.
        item: ItemId,
        /// What is wrong.
        error: Error,
    },
    /// A container is over its weight cap.
    Overweight {
        /// The container.
        container: ContainerId,
        /// Its cap.
        limit: u64,
        /// Its loaded weight.
        weight: u64,
    },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::UnsupportedFormat(v) => write!(
                f,
                "unsupported save format {v} (this version reads {FORMAT_VERSION})"
            ),
            LoadError::InvalidSpec(c) => write!(f, "{c} has a zero dimension"),
            LoadError::DuplicateContainer(c) => write!(f, "duplicate {c}"),
            LoadError::DuplicateItem(i) => write!(f, "duplicate item {i}"),
            LoadError::MissingContents(i) => write!(f, "container item {i} has no grid"),
            LoadError::UnexpectedContents(i) => {
                write!(f, "item {i} is not a container but has a grid")
            }
            LoadError::InvalidItem { item, error } => write!(f, "item {item}: {error}"),
            LoadError::Overweight {
                container,
                limit,
                weight,
            } => write!(f, "{container} weighs {weight}, above its limit of {limit}"),
        }
    }
}

impl std::error::Error for LoadError {}

impl<T: Clone> Inventory<T> {
    /// Captures the inventory as a serializable tree.
    ///
    /// Events and undo history are not part of the save.
    pub fn to_save(&self) -> SaveData<T> {
        SaveData {
            format: FORMAT_VERSION,
            max_depth: self.max_depth,
            next_item_id: self.next_item,
            next_container_id: self.next_container,
            containers: self
                .root_containers()
                .map(|id| SavedRoot {
                    id,
                    spec: self.containers[&id].spec.clone(),
                    items: self.save_items(id),
                })
                .collect(),
        }
    }

    fn save_items(&self, c: ContainerId) -> Vec<SavedItem<T>> {
        self.containers[&c]
            .items
            .iter()
            .map(|&id| {
                let r = &self.items[&id];
                SavedItem {
                    id,
                    def: r.def.clone(),
                    count: r.count,
                    pos: r.at.pos,
                    rotation: r.at.rotation,
                    data: r.data.clone(),
                    contents: r.child.map(|g| SavedGrid {
                        id: g,
                        items: self.save_items(g),
                    }),
                }
            })
            .collect()
    }

    /// Rebuilds an inventory from a save, validating everything: definitions,
    /// bounds, overlaps, stack sizes, tag rules, depth, weight caps and id
    /// uniqueness. The result has no events and no undo history.
    pub fn from_save(
        registry: impl Into<Arc<ItemRegistry>>,
        data: SaveData<T>,
    ) -> Result<Self, LoadError> {
        if data.format != FORMAT_VERSION {
            return Err(LoadError::UnsupportedFormat(data.format));
        }
        let mut inv = Inventory::new(registry).with_max_depth(data.max_depth);
        let mut max_item = 0u64;
        let mut max_container: Option<u32> = None;
        for root in data.containers {
            if inv.containers.contains_key(&root.id) {
                return Err(LoadError::DuplicateContainer(root.id));
            }
            if root.spec.width == 0 || root.spec.height == 0 {
                return Err(LoadError::InvalidSpec(root.id));
            }
            max_container = max_container.max(Some(root.id.0));
            inv.raw_create_container(root.id, root.spec, None);
            inv.load_items(root.id, root.items, &mut max_item, &mut max_container)?;
        }
        let ids: Vec<ContainerId> = inv.containers.keys().copied().collect();
        for c in ids {
            if let Some(limit) = inv.containers[&c].spec.rules.max_weight {
                let weight = inv.container_weight(c);
                if weight > limit {
                    return Err(LoadError::Overweight {
                        container: c,
                        limit,
                        weight,
                    });
                }
            }
        }
        inv.next_item = data.next_item_id.max(max_item + 1);
        inv.next_container = data
            .next_container_id
            .max(max_container.map_or(0, |m| m.saturating_add(1)));
        inv.clear_events();
        debug_assert_eq!(inv.verify_integrity(), Ok(()));
        Ok(inv)
    }

    fn load_items(
        &mut self,
        c: ContainerId,
        items: Vec<SavedItem<T>>,
        max_item: &mut u64,
        max_container: &mut Option<u32>,
    ) -> Result<(), LoadError> {
        for it in items {
            let id = it.id;
            if self.items.contains_key(&id) {
                return Err(LoadError::DuplicateItem(id));
            }
            let invalid = |error| LoadError::InvalidItem { item: id, error };
            let def = self.get_def(&it.def).map_err(invalid)?;
            if it.count == 0 {
                return Err(invalid(Error::ZeroCount));
            }
            if it.count > def.stack_limit() {
                return Err(invalid(Error::CountExceedsMaxStack {
                    def: it.def.clone(),
                    count: it.count,
                    max: def.stack_limit(),
                }));
            }
            self.check_tags(c, def).map_err(invalid)?;
            self.check_fit(c, def.shape(), it.pos, it.rotation, &[])
                .map_err(invalid)?;
            let spec = def.container_spec().cloned();
            let grid = match (&spec, it.contents) {
                (Some(_), None) => return Err(LoadError::MissingContents(id)),
                (None, Some(_)) => return Err(LoadError::UnexpectedContents(id)),
                (None, None) => None,
                (Some(_), Some(g)) => {
                    let depth = self.depth_of(c) + 1;
                    if depth > self.max_depth {
                        return Err(invalid(Error::DepthExceeded {
                            max: self.max_depth,
                            would_be: depth,
                        }));
                    }
                    if self.containers.contains_key(&g.id) {
                        return Err(LoadError::DuplicateContainer(g.id));
                    }
                    Some(g)
                }
            };
            *max_item = (*max_item).max(id.get());
            self.raw_insert(
                id,
                ItemRecord {
                    def: it.def,
                    count: it.count,
                    data: it.data,
                    at: Placement {
                        container: c,
                        pos: it.pos,
                        rotation: it.rotation,
                    },
                    child: grid.as_ref().map(|g| g.id),
                },
            );
            if let (Some(g), Some(spec)) = (grid, spec) {
                *max_container = (*max_container).max(Some(g.id.0));
                self.raw_create_container(g.id, spec, Some(id));
                self.load_items(g.id, g.items, max_item, max_container)?;
            }
        }
        Ok(())
    }
}
