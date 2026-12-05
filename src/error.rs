//! The error type returned by inventory operations.

use core::fmt;

use crate::def::DefId;
use crate::geom::Pos;
use crate::item::{ContainerId, ItemId};

/// Shorthand for `Result<T, gridstash::Error>`.
pub type Result<T, E = Error> = core::result::Result<T, E>;

/// Why an operation was rejected.
///
/// Every mutating operation validates fully before changing anything, so when
/// an `Err` is returned the inventory is exactly as it was before the call.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// No container with this id.
    UnknownContainer(ContainerId),
    /// No item with this id.
    UnknownItem(ItemId),
    /// The registry has no definition with this id.
    UnknownDef(DefId),
    /// The footprint would extend past the grid edge.
    OutOfBounds {
        /// Target container.
        container: ContainerId,
        /// Requested top-left cell.
        pos: Pos,
    },
    /// A target cell is occupied by another item.
    Overlap {
        /// Target container.
        container: ContainerId,
        /// First conflicting cell.
        cell: Pos,
        /// Item occupying it.
        occupant: ItemId,
    },
    /// Automatic placement found no free spot.
    NoSpace {
        /// Target container.
        container: ContainerId,
    },
    /// The container's rules deny one of the item's tags.
    TagDenied {
        /// Target container.
        container: ContainerId,
        /// Item definition.
        def: DefId,
        /// The denied tag.
        tag: String,
    },
    /// The container has an allow list and the item has none of those tags.
    TagNotAllowed {
        /// Target container.
        container: ContainerId,
        /// Item definition.
        def: DefId,
    },
    /// The container (or one of its ancestors) would exceed its weight cap.
    WeightLimit {
        /// The container whose cap would be exceeded.
        container: ContainerId,
        /// Its cap.
        limit: u64,
        /// Total weight after the operation.
        would_be: u64,
    },
    /// A container item would end up inside its own grid (directly or nested).
    WouldContainItself {
        /// The container item being moved.
        item: ItemId,
        /// The target container, which lies inside `item`.
        container: ContainerId,
    },
    /// Container nesting would exceed the inventory's maximum depth.
    DepthExceeded {
        /// Configured maximum depth.
        max: u32,
        /// Depth the operation would create.
        would_be: u32,
    },
    /// A count of zero was given.
    ZeroCount,
    /// A stack larger than the definition's `max_stack` was given.
    CountExceedsMaxStack {
        /// Item definition.
        def: DefId,
        /// Requested count.
        count: u32,
        /// The definition's limit.
        max: u32,
    },
    /// More units were requested than the stack holds.
    NotEnough {
        /// The stack.
        item: ItemId,
        /// Requested units.
        requested: u32,
        /// Units available.
        available: u32,
    },
    /// A split must leave at least one unit behind and move at least one.
    InvalidSplit {
        /// The stack.
        item: ItemId,
        /// Requested amount.
        amount: u32,
        /// Current stack size.
        count: u32,
    },
    /// The two stacks have different definitions or different data.
    IncompatibleStacks {
        /// Source stack.
        source: ItemId,
        /// Target stack.
        target: ItemId,
    },
    /// The target stack is already full.
    StackFull {
        /// The full stack.
        item: ItemId,
    },
    /// The same item was given twice where two different items are needed.
    SameItem(ItemId),
    /// The container is the grid of an item, not a root container.
    NotRootContainer(ContainerId),
    /// The `contents` of a stack (or nested contents) are invalid.
    InvalidContents {
        /// Index path from the outer stack to the offending content, e.g.
        /// `[2, 0]` is the first item inside the third item.
        path: Vec<usize>,
        /// What is wrong.
        problem: ContentsProblem,
    },
}

/// Detail of an [`Error::InvalidContents`]. Mirrors the top-level errors, but
/// without container ids since the nested grids do not exist yet.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ContentsProblem {
    /// Contents were given for an item that is not a container, or for a
    /// stack with more than one unit.
    NotAContainer(DefId),
    /// Unknown definition.
    UnknownDef(DefId),
    /// Zero count.
    ZeroCount,
    /// Count above `max_stack`.
    CountExceedsMaxStack {
        /// Definition.
        def: DefId,
        /// Count given.
        count: u32,
        /// Limit.
        max: u32,
    },
    /// Item extends past the parent grid.
    OutOfBounds,
    /// Item overlaps the content at this index of the same parent.
    Overlap {
        /// Index of the other content item.
        other: usize,
    },
    /// Parent grid denies a tag.
    TagDenied {
        /// The tag.
        tag: String,
    },
    /// Parent grid's allow list is not satisfied.
    TagNotAllowed,
    /// Parent grid's weight cap is exceeded.
    WeightLimit {
        /// Cap.
        limit: u64,
        /// Total weight of the contents.
        would_be: u64,
    },
    /// Nesting too deep.
    DepthExceeded {
        /// Configured maximum.
        max: u32,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::UnknownContainer(c) => write!(f, "unknown {c}"),
            Error::UnknownItem(i) => write!(f, "unknown item {i}"),
            Error::UnknownDef(d) => write!(f, "unknown item definition {d:?}"),
            Error::OutOfBounds { container, pos } => {
                write!(f, "item at {pos} would extend outside {container}")
            }
            Error::Overlap {
                container,
                cell,
                occupant,
            } => write!(
                f,
                "cell {cell} of {container} is occupied by item {occupant}"
            ),
            Error::NoSpace { container } => write!(f, "no free space in {container}"),
            Error::TagDenied {
                container,
                def,
                tag,
            } => write!(
                f,
                "{container} does not accept {def} (tag {tag:?} is denied)"
            ),
            Error::TagNotAllowed { container, def } => {
                write!(f, "{container} does not accept {def} (no allowed tag)")
            }
            Error::WeightLimit {
                container,
                limit,
                would_be,
            } => write!(
                f,
                "{container} would weigh {would_be}, above its limit of {limit}"
            ),
            Error::WouldContainItself { item, container } => {
                write!(
                    f,
                    "item {item} cannot be put into {container}, which is inside it"
                )
            }
            Error::DepthExceeded { max, would_be } => {
                write!(
                    f,
                    "container nesting depth {would_be} exceeds the maximum of {max}"
                )
            }
            Error::ZeroCount => f.write_str("count must be at least 1"),
            Error::CountExceedsMaxStack { def, count, max } => {
                write!(f, "stack of {count} {def} exceeds max stack {max}")
            }
            Error::NotEnough {
                item,
                requested,
                available,
            } => write!(
                f,
                "item {item} has {available} units, {requested} requested"
            ),
            Error::InvalidSplit {
                item,
                amount,
                count,
            } => write!(
                f,
                "cannot split {amount} off item {item} holding {count} (must be 1..{count})"
            ),
            Error::IncompatibleStacks { source, target } => {
                write!(f, "items {source} and {target} cannot stack together")
            }
            Error::StackFull { item } => write!(f, "stack {item} is full"),
            Error::SameItem(i) => write!(f, "item {i} was given twice"),
            Error::NotRootContainer(c) => write!(f, "{c} is not a root container"),
            Error::InvalidContents { path, problem } => {
                write!(f, "invalid contents at {path:?}: {problem}")
            }
        }
    }
}

impl fmt::Display for ContentsProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ContentsProblem::NotAContainer(d) => write!(f, "{d} cannot hold contents"),
            ContentsProblem::UnknownDef(d) => write!(f, "unknown item definition {d:?}"),
            ContentsProblem::ZeroCount => f.write_str("count must be at least 1"),
            ContentsProblem::CountExceedsMaxStack { def, count, max } => {
                write!(f, "stack of {count} {def} exceeds max stack {max}")
            }
            ContentsProblem::OutOfBounds => f.write_str("item extends outside the parent grid"),
            ContentsProblem::Overlap { other } => write!(f, "item overlaps content #{other}"),
            ContentsProblem::TagDenied { tag } => write!(f, "tag {tag:?} is denied"),
            ContentsProblem::TagNotAllowed => f.write_str("no allowed tag"),
            ContentsProblem::WeightLimit { limit, would_be } => {
                write!(f, "contents weigh {would_be}, above the limit of {limit}")
            }
            ContentsProblem::DepthExceeded { max } => {
                write!(f, "nesting exceeds the maximum depth of {max}")
            }
        }
    }
}

impl std::error::Error for Error {}
