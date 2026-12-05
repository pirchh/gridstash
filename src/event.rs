//! Change notifications for UI and network synchronisation.

use crate::def::DefId;
use crate::item::{ContainerId, ItemId, Placement};

/// A single change applied to an inventory.
///
/// Every successful mutating call appends events to the inventory's buffer;
/// read them with [`Inventory::drain_events`](crate::Inventory::drain_events).
/// Replaying the events in order on a mirror of the previous state reproduces
/// the new state, which is what a UI or a network client needs.
///
/// Events describe the *net effect* of primitive changes. For example adding a
/// backpack with contents emits `Added` (backpack), `ContainerCreated`
/// (its grid) and one `Added` per content item. Undo and transaction
/// rollback emit the inverse events (see
/// [`Inventory::transaction`](crate::Inventory::transaction) for the exception).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum Event {
    /// A new item instance appeared.
    Added {
        /// New item id.
        item: ItemId,
        /// Its definition.
        def: DefId,
        /// Stack size.
        count: u32,
        /// Where it was placed.
        at: Placement,
    },
    /// An item instance left the inventory (removed, fully merged, or its
    /// parent container item was removed).
    Removed {
        /// Removed item id.
        item: ItemId,
        /// Its definition.
        def: DefId,
        /// Where it was.
        from: Placement,
    },
    /// An item changed position, rotation or container.
    Moved {
        /// The item.
        item: ItemId,
        /// Old placement.
        from: Placement,
        /// New placement.
        to: Placement,
    },
    /// An item's stack size changed.
    StackChanged {
        /// The item.
        item: ItemId,
        /// Previous count.
        old: u32,
        /// New count.
        new: u32,
    },
    /// A container grid was created (root, or the grid of a new container item).
    ContainerCreated {
        /// The grid.
        container: ContainerId,
        /// The container item owning it, `None` for roots.
        owner: Option<ItemId>,
    },
    /// A container grid was destroyed (its owner item was removed, or a root
    /// was removed).
    ContainerRemoved {
        /// The grid.
        container: ContainerId,
        /// The container item that owned it, `None` for roots.
        owner: Option<ItemId>,
    },
}
