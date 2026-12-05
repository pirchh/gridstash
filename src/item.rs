//! Item and container identifiers, placements and detached item stacks.

use core::fmt;
use core::num::NonZeroU64;

use crate::def::DefId;
use crate::geom::{Pos, Rotation};

/// Identifier of an item instance inside an [`Inventory`](crate::Inventory).
///
/// Ids are allocated sequentially and never reused by the same inventory, so
/// they are safe to send over the network or keep in UI state. Serialized as
/// a number.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct ItemId(NonZeroU64);

impl ItemId {
    /// Builds an id from its raw value; `None` for 0.
    pub fn from_raw(raw: u64) -> Option<Self> {
        NonZeroU64::new(raw).map(Self)
    }

    /// The raw numeric value.
    pub fn get(self) -> u64 {
        self.0.get()
    }
}

impl fmt::Debug for ItemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ItemId({})", self.0)
    }
}

impl fmt::Display for ItemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// Identifier of a container grid: a root container created with
/// [`Inventory::create_container`](crate::Inventory::create_container), or the
/// grid inside a container item. Never reused by the same inventory.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct ContainerId(pub(crate) u32);

impl ContainerId {
    /// Builds an id from its raw value.
    pub fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    /// The raw numeric value.
    pub fn get(self) -> u32 {
        self.0
    }
}

impl fmt::Debug for ContainerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ContainerId({})", self.0)
    }
}

impl fmt::Display for ContainerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "container {}", self.0)
    }
}

/// Where an item sits: container, top-left cell and rotation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Placement {
    /// The container grid.
    pub container: ContainerId,
    /// Top-left cell of the rotated bounding box.
    pub pos: Pos,
    /// Orientation.
    pub rotation: Rotation,
}

/// An item that is not (or no longer) inside an inventory: what you pass to
/// insertion methods and get back from [`Inventory::remove`](crate::Inventory::remove).
///
/// For container items, `contents` holds the items inside its grid; it must be
/// empty for every other item.
///
/// ```
/// use gridstash::{ItemStack, Pos, Rotation, StoredItem};
///
/// let ammo: ItemStack = ItemStack::new("ammo_9mm", 30);
/// let bag: ItemStack = ItemStack::new("backpack", 1)
///     .with_content(StoredItem::new((0, 0), Rotation::R0, ammo.clone()));
/// assert_eq!(bag.contents.len(), 1);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ItemStack<T = ()> {
    /// Definition id.
    pub def: DefId,
    /// Number of units, `1..=max_stack`.
    pub count: u32,
    /// Your per-instance data (durability, attachments, owner...).
    pub data: T,
    /// Contents of a container item.
    #[cfg_attr(feature = "serde", serde(default = "Vec::new"))]
    pub contents: Vec<StoredItem<T>>,
}

impl<T> ItemStack<T> {
    /// A stack with default data and no contents.
    pub fn new(def: impl Into<DefId>, count: u32) -> Self
    where
        T: Default,
    {
        Self::with_data(def, count, T::default())
    }

    /// A stack with explicit data and no contents.
    pub fn with_data(def: impl Into<DefId>, count: u32, data: T) -> Self {
        Self {
            def: def.into(),
            count,
            data,
            contents: Vec::new(),
        }
    }

    /// Adds an item to this container item's contents.
    pub fn with_content(mut self, item: StoredItem<T>) -> Self {
        self.contents.push(item);
        self
    }

    /// Total number of stacks in this tree (this one plus all nested contents).
    pub fn tree_len(&self) -> usize {
        1 + self
            .contents
            .iter()
            .map(|c| c.stack.tree_len())
            .sum::<usize>()
    }
}

/// An [`ItemStack`] together with its position inside a parent container
/// item's grid.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct StoredItem<T = ()> {
    /// Top-left cell inside the parent grid.
    pub pos: Pos,
    /// Orientation.
    pub rotation: Rotation,
    /// The item.
    pub stack: ItemStack<T>,
}

impl<T> StoredItem<T> {
    /// Bundles a stack with a position and rotation.
    pub fn new(pos: impl Into<Pos>, rotation: Rotation, stack: ItemStack<T>) -> Self {
        Self {
            pos: pos.into(),
            rotation,
            stack,
        }
    }
}
