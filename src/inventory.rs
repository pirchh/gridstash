//! The [`Inventory`] type: state, queries, validation and primitive mutations.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use crate::def::{ContainerSpec, DefId, ItemDef, ItemRegistry};
use crate::error::{ContentsProblem, Error, Result};
use crate::event::Event;
use crate::fit::{AutoPlace, FitFail, Footprint, GridView};
use crate::geom::{Pos, Rotation, Shape};
use crate::item::{ContainerId, ItemId, ItemStack, Placement, StoredItem};

/// Default value of [`Inventory::max_depth`].
pub const DEFAULT_MAX_DEPTH: u32 = 3;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ContainerState {
    pub spec: ContainerSpec,
    pub owner: Option<ItemId>,
    pub cells: Vec<Option<ItemId>>,
    pub items: BTreeSet<ItemId>,
}

impl ContainerState {
    fn new(spec: ContainerSpec, owner: Option<ItemId>) -> Self {
        Self {
            cells: vec![None; spec.cell_count()],
            spec,
            owner,
            items: BTreeSet::new(),
        }
    }

    pub(crate) fn view(&self) -> GridView<'_> {
        GridView {
            cells: &self.cells,
            w: self.spec.width,
            h: self.spec.height,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ItemRecord<T> {
    pub def: DefId,
    pub count: u32,
    pub data: T,
    pub at: Placement,
    pub child: Option<ContainerId>,
}

/// One reversible primitive change.
#[derive(Clone, Debug)]
pub(crate) enum Journal<T> {
    Added(ItemId),
    Removed(ItemId, ItemRecord<T>),
    Moved(ItemId, Placement),
    Count(ItemId, u32),
    ContainerCreated(ContainerId),
    ContainerRemoved(ContainerId, ContainerSpec, Option<ItemId>),
}

/// A borrowed view of one item in an inventory.
#[derive(Debug)]
pub struct ItemView<'a, T> {
    /// The item's id.
    pub id: ItemId,
    /// Its definition.
    pub def: &'a ItemDef,
    /// Stack size.
    pub count: u32,
    /// Your per-instance data.
    pub data: &'a T,
    /// Where it sits.
    pub placement: Placement,
    /// The grid inside it, for container items.
    pub contents: Option<ContainerId>,
}

impl<T> Clone for ItemView<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for ItemView<'_, T> {}

/// A borrowed view of one container grid.
#[derive(Debug, Clone, Copy)]
pub struct ContainerView<'a> {
    /// The container's id.
    pub id: ContainerId,
    /// Size and rules.
    pub spec: &'a ContainerSpec,
    /// The container item owning this grid, `None` for root containers.
    pub owner: Option<ItemId>,
    cells: &'a [Option<ItemId>],
    items: &'a BTreeSet<ItemId>,
}

impl<'a> ContainerView<'a> {
    /// The item covering `pos`, if any (`None` for out-of-range positions too).
    pub fn cell(&self, pos: impl Into<Pos>) -> Option<ItemId> {
        let p = pos.into();
        if p.x >= self.spec.width || p.y >= self.spec.height {
            return None;
        }
        self.cells[p.y as usize * self.spec.width as usize + p.x as usize]
    }

    /// Ids of the items directly in this grid, in ascending id order.
    pub fn item_ids(&self) -> impl Iterator<Item = ItemId> + 'a {
        self.items.iter().copied()
    }

    /// Number of items directly in this grid.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// `true` if the grid holds no items.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Number of unoccupied cells.
    pub fn free_cells(&self) -> usize {
        self.cells.iter().filter(|c| c.is_none()).count()
    }
}

/// What [`Inventory::add`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AddReport {
    /// Existing stacks that received units, with the number added to each.
    pub merged: Vec<(ItemId, u32)>,
    /// New stacks that were placed.
    pub placed: Vec<ItemId>,
}

/// What [`Inventory::merge`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MergeReport {
    /// Units moved into the target stack.
    pub moved: u32,
    /// Units left in the source stack (0 means the source was removed).
    pub source_remaining: u32,
}

#[derive(Clone, Copy)]
struct Mark {
    journal_len: usize,
    events_len: usize,
    drain_epoch: u64,
    next_item: u64,
    next_container: u32,
}

/// A tree of container grids holding items.
///
/// An inventory owns any number of *root* containers (a stash, a player's
/// pockets, a loot crate...). Container items (backpacks, rigs, cases) carry
/// their own grids, which appear as additional containers owned by that item.
///
/// `T` is your per-item data. Read-only queries work for any `T`; mutating
/// operations need `T: Clone` (splitting a stack copies its data, undo keeps
/// copies), and stacking operations need `T: PartialEq` as well (two stacks
/// merge only when their data is equal).
///
/// # Guarantees
///
/// * Every mutating method validates completely before touching any state.
///   On `Err`, nothing changed and no events were emitted.
/// * Items never overlap and never leave their grid's bounds.
/// * Item and container ids are never reused.
///
/// # Example
///
/// ```
/// use gridstash::{AutoPlace, ContainerSpec, Inventory, ItemDef, ItemRegistry, ItemStack};
///
/// let registry = ItemRegistry::from_defs([
///     ItemDef::new("ammo", 1, 1).max_stack(60).tag("ammo"),
///     ItemDef::new("rifle", 4, 2).tag("weapon"),
/// ])?;
/// let mut inv: Inventory = Inventory::new(registry);
/// let stash = inv.create_container(ContainerSpec::new(10, 4));
///
/// let rifle = inv.insert(stash, ItemStack::new("rifle", 1), (0, 0), gridstash::Rotation::R0)?;
/// let report = inv.add(stash, ItemStack::new("ammo", 90), AutoPlace::FIRST_FIT)?;
/// assert_eq!(report.placed.len(), 2); // 60 + 30
/// assert_eq!(inv.count_of("ammo"), 90);
/// assert_eq!(inv.item(rifle).unwrap().placement.pos, (0, 0).into());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct Inventory<T = ()> {
    pub(crate) registry: Arc<ItemRegistry>,
    pub(crate) containers: BTreeMap<ContainerId, ContainerState>,
    pub(crate) items: BTreeMap<ItemId, ItemRecord<T>>,
    pub(crate) next_item: u64,
    pub(crate) next_container: u32,
    pub(crate) max_depth: u32,
    events: Vec<Event>,
    drain_epoch: u64,
    journal: Vec<Journal<T>>,
    replaying: bool,
    tx_depth: u32,
    undo_limit: usize,
    undo_stack: VecDeque<Vec<Journal<T>>>,
}

/// Compares contents only: containers, items (ids, placements, counts, data)
/// and the depth limit. Event buffers, undo history and id counters are
/// ignored.
impl<T: PartialEq> PartialEq for Inventory<T> {
    fn eq(&self, other: &Self) -> bool {
        self.max_depth == other.max_depth
            && self.containers == other.containers
            && self.items == other.items
    }
}

// ---------------------------------------------------------------------------
// Construction and read-only queries (no bounds on T).
// ---------------------------------------------------------------------------
impl<T> Inventory<T> {
    /// An empty inventory using `registry` for item definitions.
    ///
    /// Pass an `Arc<ItemRegistry>` to share one registry between several
    /// inventories.
    pub fn new(registry: impl Into<Arc<ItemRegistry>>) -> Self {
        Self {
            registry: registry.into(),
            containers: BTreeMap::new(),
            items: BTreeMap::new(),
            next_item: 1,
            next_container: 0,
            max_depth: DEFAULT_MAX_DEPTH,
            events: Vec::new(),
            drain_epoch: 0,
            journal: Vec::new(),
            replaying: false,
            tx_depth: 0,
            undo_limit: 0,
            undo_stack: VecDeque::new(),
        }
    }

    /// Sets the maximum container nesting depth (default
    /// [`DEFAULT_MAX_DEPTH`]). Root containers are depth 0, the grid of a
    /// backpack in a root container is depth 1, and so on.
    ///
    /// Only future operations are checked against the new limit.
    pub fn with_max_depth(mut self, max_depth: u32) -> Self {
        self.max_depth = max_depth;
        self
    }

    /// The maximum container nesting depth.
    pub fn max_depth(&self) -> u32 {
        self.max_depth
    }

    /// The item definitions in use.
    pub fn registry(&self) -> &Arc<ItemRegistry> {
        &self.registry
    }

    /// Number of item instances (stacks), nested ones included.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// `true` if there are no items.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Root containers in creation order.
    pub fn root_containers(&self) -> impl Iterator<Item = ContainerId> + '_ {
        self.containers
            .iter()
            .filter(|(_, c)| c.owner.is_none())
            .map(|(id, _)| *id)
    }

    /// All containers, nested grids included, in ascending id order.
    pub fn containers(&self) -> impl Iterator<Item = ContainerView<'_>> + '_ {
        self.containers.iter().map(|(id, c)| Self::cview(*id, c))
    }

    fn cview(id: ContainerId, c: &ContainerState) -> ContainerView<'_> {
        ContainerView {
            id,
            spec: &c.spec,
            owner: c.owner,
            cells: &c.cells,
            items: &c.items,
        }
    }

    /// Looks up a container.
    pub fn container(&self, id: ContainerId) -> Option<ContainerView<'_>> {
        self.containers.get(&id).map(|c| Self::cview(id, c))
    }

    /// Looks up an item.
    pub fn item(&self, id: ItemId) -> Option<ItemView<'_, T>> {
        self.items.get(&id).map(|r| self.view(id, r))
    }

    fn view<'a>(&'a self, id: ItemId, r: &'a ItemRecord<T>) -> ItemView<'a, T> {
        ItemView {
            id,
            def: self.def_of(r),
            count: r.count,
            data: &r.data,
            placement: r.at,
            contents: r.child,
        }
    }

    /// Mutable access to an item's custom data.
    ///
    /// Changes made through this reference are not journaled: undo and
    /// transaction rollback do not revert them, and no event is emitted.
    pub fn data_mut(&mut self, id: ItemId) -> Option<&mut T> {
        self.items.get_mut(&id).map(|r| &mut r.data)
    }

    /// All items, nested ones included, in ascending id order.
    pub fn items(&self) -> impl Iterator<Item = ItemView<'_, T>> + '_ {
        self.items.iter().map(|(id, r)| self.view(*id, r))
    }

    /// Items directly inside `container` (not nested ones), in ascending id
    /// order. Empty for unknown containers.
    pub fn items_in(&self, container: ContainerId) -> impl Iterator<Item = ItemView<'_, T>> + '_ {
        self.containers
            .get(&container)
            .into_iter()
            .flat_map(|c| c.items.iter())
            .map(|id| self.view(*id, &self.items[id]))
    }

    /// Items inside `container` and, recursively, inside every container item
    /// in it (depth-first).
    pub fn items_in_tree(&self, container: ContainerId) -> Vec<ItemView<'_, T>> {
        let mut out = Vec::new();
        self.collect_tree(container, &mut out);
        out
    }

    fn collect_tree<'a>(&'a self, container: ContainerId, out: &mut Vec<ItemView<'a, T>>) {
        for v in self.items_in(container) {
            out.push(v);
            if let Some(child) = v.contents {
                self.collect_tree(child, out);
            }
        }
    }

    /// Every item (nested ones included) whose definition has `tag`.
    ///
    /// ```
    /// # use gridstash::*;
    /// # let reg = ItemRegistry::from_defs([ItemDef::new("bandage", 1, 1).tag("medical")]).unwrap();
    /// # let mut inv: Inventory = Inventory::new(reg);
    /// # let c = inv.create_container(ContainerSpec::new(2, 2));
    /// inv.insert_auto(c, ItemStack::new("bandage", 1), AutoPlace::FIRST_FIT)?;
    /// assert_eq!(inv.items_with_tag("medical").count(), 1);
    /// # Ok::<(), gridstash::Error>(())
    /// ```
    pub fn items_with_tag<'a>(
        &'a self,
        tag: &'a str,
    ) -> impl Iterator<Item = ItemView<'a, T>> + 'a {
        self.items().filter(move |v| v.def.has_tag(tag))
    }

    /// Items with `tag` inside `container`, recursively.
    pub fn items_with_tag_in(&self, container: ContainerId, tag: &str) -> Vec<ItemView<'_, T>> {
        let mut v = self.items_in_tree(container);
        v.retain(|i| i.def.has_tag(tag));
        v
    }

    /// Total units of `def` across the whole inventory.
    pub fn count_of(&self, def: &str) -> u64 {
        self.items
            .values()
            .filter(|r| r.def.as_str() == def)
            .map(|r| r.count as u64)
            .sum()
    }

    /// Total weight of everything in `container`, nested contents included.
    pub fn total_weight(&self, container: ContainerId) -> Option<u64> {
        self.containers
            .contains_key(&container)
            .then(|| self.container_weight(container))
    }

    /// Weight of an item stack, including the contents of a container item.
    pub fn item_weight(&self, item: ItemId) -> Option<u64> {
        self.items
            .contains_key(&item)
            .then(|| self.item_weight_inner(item))
    }

    /// Nesting depth of a container (roots are 0).
    pub fn container_depth(&self, container: ContainerId) -> Option<u32> {
        self.containers
            .contains_key(&container)
            .then(|| self.depth_of(container))
    }

    /// Finds where an item of definition `def` could be auto-placed in
    /// `container`, without changing anything. Only geometry is considered,
    /// not rules or weight.
    pub fn find_space(
        &self,
        container: ContainerId,
        def: &str,
        auto: AutoPlace,
    ) -> Option<(Pos, Rotation)> {
        let c = self.containers.get(&container)?;
        let d = self.registry.get(def)?;
        let fps = Footprint::candidates(d.shape(), auto.allow_rotation);
        c.view()
            .find(&fps, auto.strategy, &[])
            .map(|(p, i)| (p, fps[i].rotation))
    }

    /// Checks whether [`insert`](Self::insert) would succeed, without
    /// changing anything. Handy for drag-and-drop previews.
    pub fn can_insert(
        &self,
        container: ContainerId,
        stack: &ItemStack<T>,
        pos: impl Into<Pos>,
        rotation: Rotation,
    ) -> Result<()> {
        self.check_insert(container, stack, pos.into(), rotation)
            .map(|_| ())
    }

    /// Checks whether [`move_item`](Self::move_item) would succeed, without
    /// changing anything.
    pub fn can_move(
        &self,
        item: ItemId,
        container: ContainerId,
        pos: impl Into<Pos>,
        rotation: Rotation,
    ) -> Result<()> {
        self.check_move(item, container, pos.into(), rotation)
    }

    // ----- events -----------------------------------------------------------

    /// Events recorded since the last drain, oldest first.
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// Takes all recorded events, oldest first.
    ///
    /// Events accumulate until drained; drain them regularly (e.g. once per
    /// frame) or call [`clear_events`](Self::clear_events) if you do not use
    /// them.
    pub fn drain_events(&mut self) -> Vec<Event> {
        self.drain_epoch += 1;
        std::mem::take(&mut self.events)
    }

    /// Discards all recorded events.
    pub fn clear_events(&mut self) {
        self.drain_epoch += 1;
        self.events.clear();
    }

    // ----- undo configuration ----------------------------------------------

    /// Enables undo history keeping up to `limit` operations (0 disables it
    /// and discards the history). Disabled by default.
    ///
    /// With undo enabled, every successful operation records how to revert
    /// itself, which costs a clone of any removed item's data.
    pub fn set_undo_limit(&mut self, limit: usize) {
        self.undo_limit = limit;
        while self.undo_stack.len() > limit {
            self.undo_stack.pop_front();
        }
    }

    /// The configured undo limit.
    pub fn undo_limit(&self) -> usize {
        self.undo_limit
    }

    /// Number of operations that can currently be undone.
    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    /// Drops the undo history.
    pub fn clear_undo(&mut self) {
        self.undo_stack.clear();
    }

    // ----- debugging helpers ------------------------------------------------

    /// Renders a container as text, one line per row, using `glyph` to pick a
    /// character for each item and `.` for free cells.
    ///
    /// ```
    /// # use gridstash::*;
    /// # let reg = ItemRegistry::from_defs([ItemDef::new("rifle", 3, 1)]).unwrap();
    /// # let mut inv: Inventory = Inventory::new(reg);
    /// let c = inv.create_container(ContainerSpec::new(4, 2));
    /// inv.insert(c, ItemStack::new("rifle", 1), (1, 0), Rotation::R0)?;
    /// assert_eq!(inv.ascii(c, |_| 'R').unwrap(), ".RRR\n....\n");
    /// # Ok::<(), gridstash::Error>(())
    /// ```
    pub fn ascii(
        &self,
        container: ContainerId,
        mut glyph: impl FnMut(ItemView<'_, T>) -> char,
    ) -> Option<String> {
        let c = self.containers.get(&container)?;
        let mut s = String::with_capacity((c.spec.width as usize + 1) * c.spec.height as usize);
        for y in 0..c.spec.height {
            for x in 0..c.spec.width {
                match c.cells[y as usize * c.spec.width as usize + x as usize] {
                    None => s.push('.'),
                    Some(id) => s.push(glyph(self.view(id, &self.items[&id]))),
                }
            }
            s.push('\n');
        }
        Some(s)
    }

    /// Exhaustively checks internal invariants: grids match item footprints,
    /// nothing overlaps or leaves its grid, stack sizes are within limits,
    /// container ownership is consistent, depth, tag and weight rules hold.
    ///
    /// Operations maintain these invariants; this is meant for tests and for
    /// debugging. Returns a description of the first violation found.
    pub fn verify_integrity(&self) -> core::result::Result<(), String> {
        let mut expected: BTreeMap<ContainerId, Vec<Option<ItemId>>> = self
            .containers
            .iter()
            .map(|(id, c)| (*id, vec![None; c.spec.cell_count()]))
            .collect();
        for (&id, r) in &self.items {
            let def = self
                .registry
                .get(r.def.as_str())
                .ok_or_else(|| format!("item {id}: unknown def {}", r.def))?;
            if r.count == 0 || r.count > def.stack_limit() {
                return Err(format!("item {id}: count {} out of range", r.count));
            }
            let c = self
                .containers
                .get(&r.at.container)
                .ok_or_else(|| format!("item {id}: unknown container"))?;
            if !c.items.contains(&id) {
                return Err(format!("item {id}: missing from its container's item set"));
            }
            if c.spec.rules.check_tags(def).is_err() {
                return Err(format!(
                    "item {id}: violates the tag rules of its container"
                ));
            }
            let grid = expected.get_mut(&r.at.container).expect("container exists");
            let (w, h) = def.shape().size(r.at.rotation);
            if r.at.pos.x as u32 + w as u32 > c.spec.width as u32
                || r.at.pos.y as u32 + h as u32 > c.spec.height as u32
            {
                return Err(format!("item {id}: out of bounds"));
            }
            for (dx, dy) in def.shape().cells(r.at.rotation) {
                let idx = (r.at.pos.y as usize + dy as usize) * c.spec.width as usize
                    + r.at.pos.x as usize
                    + dx as usize;
                if let Some(other) = grid[idx] {
                    return Err(format!("items {other} and {id} overlap"));
                }
                grid[idx] = Some(id);
            }
            match (def.container_spec(), r.child) {
                (Some(spec), Some(child)) => {
                    let cs = self
                        .containers
                        .get(&child)
                        .ok_or_else(|| format!("item {id}: child grid missing"))?;
                    if cs.owner != Some(id) || &cs.spec != spec {
                        return Err(format!("item {id}: child grid inconsistent"));
                    }
                }
                (None, None) => {}
                _ => return Err(format!("item {id}: child grid mismatch with definition")),
            }
        }
        for (&cid, c) in &self.containers {
            if c.cells != expected[&cid] {
                return Err(format!("{cid}: occupancy grid out of sync"));
            }
            for id in &c.items {
                if self.items.get(id).map(|r| r.at.container) != Some(cid) {
                    return Err(format!("{cid}: lists item {id} which is elsewhere"));
                }
            }
            if let Some(owner) = c.owner {
                if self.items.get(&owner).and_then(|r| r.child) != Some(cid) {
                    return Err(format!("{cid}: owner {owner} does not point back"));
                }
            }
            let depth = self.depth_of(cid);
            if depth > self.max_depth {
                return Err(format!("{cid}: depth {depth} > max {}", self.max_depth));
            }
            if let Some(limit) = c.spec.rules.max_weight {
                let w = self.container_weight(cid);
                if w > limit {
                    return Err(format!("{cid}: weight {w} > limit {limit}"));
                }
            }
        }
        Ok(())
    }

    // ----- internal lookups -------------------------------------------------

    pub(crate) fn def_of(&self, r: &ItemRecord<T>) -> &ItemDef {
        self.registry
            .get(r.def.as_str())
            .expect("items always reference registered definitions")
    }

    pub(crate) fn cstate(&self, c: ContainerId) -> Result<&ContainerState> {
        self.containers.get(&c).ok_or(Error::UnknownContainer(c))
    }

    pub(crate) fn rec(&self, id: ItemId) -> Result<&ItemRecord<T>> {
        self.items.get(&id).ok_or(Error::UnknownItem(id))
    }

    pub(crate) fn get_def(&self, def: &DefId) -> Result<&ItemDef> {
        self.registry
            .get(def.as_str())
            .ok_or_else(|| Error::UnknownDef(def.clone()))
    }

    /// The container item that owns `c`'s grid, and that item's container.
    fn parent_of(&self, c: ContainerId) -> Option<(ItemId, ContainerId)> {
        let owner = self.containers[&c].owner?;
        Some((owner, self.items[&owner].at.container))
    }

    pub(crate) fn depth_of(&self, c: ContainerId) -> u32 {
        let mut d = 0;
        let mut cur = c;
        while let Some((_, up)) = self.parent_of(cur) {
            d += 1;
            cur = up;
        }
        d
    }

    /// Levels of container grids below (and including) an item's own grid.
    pub(crate) fn item_height(&self, id: ItemId) -> u32 {
        match self.items[&id].child {
            None => 0,
            Some(c) => {
                1 + self.containers[&c]
                    .items
                    .iter()
                    .map(|i| self.item_height(*i))
                    .max()
                    .unwrap_or(0)
            }
        }
    }

    /// Whether container `c` lies inside `item` (is its grid or nested in it).
    pub(crate) fn is_within(&self, c: ContainerId, item: ItemId) -> bool {
        let mut cur = c;
        while let Some((owner, up)) = self.parent_of(cur) {
            if owner == item {
                return true;
            }
            cur = up;
        }
        false
    }

    pub(crate) fn item_weight_inner(&self, id: ItemId) -> u64 {
        let r = &self.items[&id];
        let own = self.def_of(r).unit_weight() as u64 * r.count as u64;
        own + r.child.map_or(0, |c| self.container_weight(c))
    }

    pub(crate) fn container_weight(&self, c: ContainerId) -> u64 {
        self.containers[&c]
            .items
            .iter()
            .map(|i| self.item_weight_inner(*i))
            .sum()
    }

    // ----- validation -------------------------------------------------------

    pub(crate) fn check_tags(&self, c: ContainerId, def: &ItemDef) -> Result<()> {
        self.cstate(c)?
            .spec
            .rules
            .check_tags(def)
            .map_err(|tag| match tag {
                Some(tag) => Error::TagDenied {
                    container: c,
                    def: def.id().clone(),
                    tag,
                },
                None => Error::TagNotAllowed {
                    container: c,
                    def: def.id().clone(),
                },
            })
    }

    /// Checks weight caps after applying signed weight deltas to containers.
    /// Each delta propagates to every ancestor container.
    pub(crate) fn check_weight(&self, deltas: &[(ContainerId, i128)]) -> Result<()> {
        let mut acc: Vec<(ContainerId, i128)> = Vec::new();
        for &(c, d) in deltas {
            if d == 0 {
                continue;
            }
            let mut cur = c;
            loop {
                match acc.iter_mut().find(|(id, _)| *id == cur) {
                    Some((_, v)) => *v += d,
                    None => acc.push((cur, d)),
                }
                match self.parent_of(cur) {
                    Some((_, up)) => cur = up,
                    None => break,
                }
            }
        }
        for (c, net) in acc {
            if net <= 0 {
                continue;
            }
            if let Some(limit) = self.containers[&c].spec.rules.max_weight {
                let would_be = (self.container_weight(c) as i128 + net) as u64;
                if would_be > limit {
                    return Err(Error::WeightLimit {
                        container: c,
                        limit,
                        would_be,
                    });
                }
            }
        }
        Ok(())
    }

    pub(crate) fn check_fit(
        &self,
        c: ContainerId,
        shape: &Shape,
        pos: Pos,
        rotation: Rotation,
        ignore: &[ItemId],
    ) -> Result<()> {
        let st = self.cstate(c)?;
        let fp = Footprint::new(shape, rotation);
        st.view().check(&fp, pos, ignore).map_err(|f| match f {
            FitFail::OutOfBounds => Error::OutOfBounds { container: c, pos },
            FitFail::Overlap(cell, occupant) => Error::Overlap {
                container: c,
                cell,
                occupant,
            },
        })
    }

    /// Validates a new stack (definition, count, contents, depth, tags) for
    /// `container`. Returns its total weight.
    pub(crate) fn validate_new_stack(&self, c: ContainerId, stack: &ItemStack<T>) -> Result<u64> {
        self.cstate(c)?;
        let def = self.get_def(&stack.def)?;
        if stack.count == 0 {
            return Err(Error::ZeroCount);
        }
        if stack.count > def.stack_limit() {
            return Err(Error::CountExceedsMaxStack {
                def: stack.def.clone(),
                count: stack.count,
                max: def.stack_limit(),
            });
        }
        self.check_tags(c, def)?;
        let mut weight = def.unit_weight() as u64 * stack.count as u64;
        match def.container_spec() {
            Some(spec) => {
                let depth = self.depth_of(c) + 1;
                if depth > self.max_depth {
                    return Err(Error::DepthExceeded {
                        max: self.max_depth,
                        would_be: depth,
                    });
                }
                weight += self.validate_contents(spec, &stack.contents, depth, &mut Vec::new())?;
            }
            None if !stack.contents.is_empty() => {
                return Err(Error::InvalidContents {
                    path: Vec::new(),
                    problem: ContentsProblem::NotAContainer(stack.def.clone()),
                });
            }
            None => {}
        }
        Ok(weight)
    }

    /// Validates the contents of a new container item whose grid would sit at
    /// `depth`. Returns the contents' total weight.
    fn validate_contents(
        &self,
        spec: &ContainerSpec,
        contents: &[StoredItem<T>],
        depth: u32,
        path: &mut Vec<usize>,
    ) -> Result<u64> {
        let mut grid: Vec<Option<usize>> = vec![None; spec.cell_count()];
        let mut total = 0u64;
        for (i, si) in contents.iter().enumerate() {
            path.push(i);
            let err = |path: &Vec<usize>, problem| Error::InvalidContents {
                path: path.clone(),
                problem,
            };
            let Some(def) = self.registry.get(si.stack.def.as_str()) else {
                return Err(err(path, ContentsProblem::UnknownDef(si.stack.def.clone())));
            };
            if si.stack.count == 0 {
                return Err(err(path, ContentsProblem::ZeroCount));
            }
            if si.stack.count > def.stack_limit() {
                return Err(err(
                    path,
                    ContentsProblem::CountExceedsMaxStack {
                        def: si.stack.def.clone(),
                        count: si.stack.count,
                        max: def.stack_limit(),
                    },
                ));
            }
            match spec.rules.check_tags(def) {
                Ok(()) => {}
                Err(Some(tag)) => return Err(err(path, ContentsProblem::TagDenied { tag })),
                Err(None) => return Err(err(path, ContentsProblem::TagNotAllowed)),
            }
            let (w, h) = def.shape().size(si.rotation);
            if si.pos.x as u32 + w as u32 > spec.width as u32
                || si.pos.y as u32 + h as u32 > spec.height as u32
            {
                return Err(err(path, ContentsProblem::OutOfBounds));
            }
            for (dx, dy) in def.shape().cells(si.rotation) {
                let idx = (si.pos.y as usize + dy as usize) * spec.width as usize
                    + si.pos.x as usize
                    + dx as usize;
                if let Some(other) = grid[idx] {
                    return Err(err(path, ContentsProblem::Overlap { other }));
                }
                grid[idx] = Some(i);
            }
            let mut weight = def.unit_weight() as u64 * si.stack.count as u64;
            match def.container_spec() {
                Some(sub) => {
                    if depth + 1 > self.max_depth {
                        return Err(err(
                            path,
                            ContentsProblem::DepthExceeded {
                                max: self.max_depth,
                            },
                        ));
                    }
                    weight += self.validate_contents(sub, &si.stack.contents, depth + 1, path)?;
                }
                None if !si.stack.contents.is_empty() => {
                    return Err(err(
                        path,
                        ContentsProblem::NotAContainer(si.stack.def.clone()),
                    ));
                }
                None => {}
            }
            total += weight;
            path.pop();
        }
        if let Some(limit) = spec.rules.max_weight {
            if total > limit {
                return Err(Error::InvalidContents {
                    path: path.clone(),
                    problem: ContentsProblem::WeightLimit {
                        limit,
                        would_be: total,
                    },
                });
            }
        }
        Ok(total)
    }

    pub(crate) fn check_insert(
        &self,
        c: ContainerId,
        stack: &ItemStack<T>,
        pos: Pos,
        rotation: Rotation,
    ) -> Result<u64> {
        let weight = self.validate_new_stack(c, stack)?;
        let def = self.get_def(&stack.def)?;
        self.check_fit(c, def.shape(), pos, rotation, &[])?;
        self.check_weight(&[(c, weight as i128)])?;
        Ok(weight)
    }

    /// Everything about a move except the exact cells: existence, self
    /// containment, depth, tags and weight.
    pub(crate) fn check_move_meta(&self, id: ItemId, dest: ContainerId) -> Result<()> {
        let r = self.rec(id)?;
        self.cstate(dest)?;
        let def = self.def_of(r);
        if r.child.is_some() {
            if self.is_within(dest, id) {
                return Err(Error::WouldContainItself {
                    item: id,
                    container: dest,
                });
            }
            let depth = self.depth_of(dest) + self.item_height(id);
            if depth > self.max_depth {
                return Err(Error::DepthExceeded {
                    max: self.max_depth,
                    would_be: depth,
                });
            }
        }
        let src = r.at.container;
        if dest != src {
            self.check_tags(dest, def)?;
            let w = self.item_weight_inner(id) as i128;
            self.check_weight(&[(src, -w), (dest, w)])?;
        }
        Ok(())
    }

    pub(crate) fn check_move(
        &self,
        id: ItemId,
        dest: ContainerId,
        pos: Pos,
        rotation: Rotation,
    ) -> Result<()> {
        self.check_move_meta(id, dest)?;
        let def = self.def_of(&self.items[&id]);
        self.check_fit(dest, def.shape(), pos, rotation, &[id])
    }

    // ----- journal ----------------------------------------------------------

    fn recording(&self) -> bool {
        !self.replaying && (self.undo_limit > 0 || self.tx_depth > 0)
    }

    pub(crate) fn emit(&mut self, e: Event) {
        self.events.push(e);
    }

    pub(crate) fn alloc_item(&mut self) -> ItemId {
        let id = ItemId::from_raw(self.next_item).expect("item id counter starts at 1");
        self.next_item += 1;
        id
    }

    pub(crate) fn alloc_container(&mut self) -> ContainerId {
        let id = ContainerId(self.next_container);
        self.next_container = self
            .next_container
            .checked_add(1)
            .expect("container id space exhausted");
        id
    }

    /// Finalises one public operation: at the outermost level, moves the
    /// journal into the undo history (or drops it).
    pub(crate) fn commit(&mut self) {
        if self.tx_depth > 0 {
            return;
        }
        let group = std::mem::take(&mut self.journal);
        if self.undo_limit > 0 && !group.is_empty() {
            self.undo_stack.push_back(group);
            while self.undo_stack.len() > self.undo_limit {
                self.undo_stack.pop_front();
            }
        }
    }

    fn mark(&self) -> Mark {
        Mark {
            journal_len: self.journal.len(),
            events_len: self.events.len(),
            drain_epoch: self.drain_epoch,
            next_item: self.next_item,
            next_container: self.next_container,
        }
    }
}

// ---------------------------------------------------------------------------
// Primitive mutations. They assume validation already happened.
// ---------------------------------------------------------------------------
impl<T: Clone> Inventory<T> {
    pub(crate) fn raw_insert(&mut self, id: ItemId, rec: ItemRecord<T>) {
        let reg = Arc::clone(&self.registry);
        let def = rec.def.clone();
        let shape = reg.get(def.as_str()).expect("registered").shape();
        let c = self
            .containers
            .get_mut(&rec.at.container)
            .expect("container exists");
        let w = c.spec.width as usize;
        for (dx, dy) in shape.cells(rec.at.rotation) {
            let idx =
                (rec.at.pos.y as usize + dy as usize) * w + rec.at.pos.x as usize + dx as usize;
            c.cells[idx] = Some(id);
        }
        c.items.insert(id);
        self.emit(Event::Added {
            item: id,
            def,
            count: rec.count,
            at: rec.at,
        });
        self.items.insert(id, rec);
        if self.recording() {
            self.journal.push(Journal::Added(id));
        }
    }

    fn clear_cells(&mut self, id: ItemId, shape: &Shape, at: Placement) {
        let c = self
            .containers
            .get_mut(&at.container)
            .expect("container exists");
        let w = c.spec.width as usize;
        for (dx, dy) in shape.cells(at.rotation) {
            let idx = (at.pos.y as usize + dy as usize) * w + at.pos.x as usize + dx as usize;
            if c.cells[idx] == Some(id) {
                c.cells[idx] = None;
            }
        }
        c.items.remove(&id);
    }

    pub(crate) fn raw_remove(&mut self, id: ItemId) -> ItemRecord<T> {
        let rec = self.items.remove(&id).expect("item exists");
        let reg = Arc::clone(&self.registry);
        let shape = reg.get(rec.def.as_str()).expect("registered").shape();
        self.clear_cells(id, shape, rec.at);
        self.emit(Event::Removed {
            item: id,
            def: rec.def.clone(),
            from: rec.at,
        });
        if self.recording() {
            self.journal.push(Journal::Removed(id, rec.clone()));
        }
        rec
    }

    pub(crate) fn raw_move(&mut self, id: ItemId, to: Placement) {
        let from = self.items[&id].at;
        let reg = Arc::clone(&self.registry);
        let shape = reg
            .get(self.items[&id].def.as_str())
            .expect("registered")
            .shape();
        self.clear_cells(id, shape, from);
        let c = self
            .containers
            .get_mut(&to.container)
            .expect("container exists");
        let w = c.spec.width as usize;
        for (dx, dy) in shape.cells(to.rotation) {
            let idx = (to.pos.y as usize + dy as usize) * w + to.pos.x as usize + dx as usize;
            c.cells[idx] = Some(id);
        }
        c.items.insert(id);
        self.items.get_mut(&id).expect("item exists").at = to;
        self.emit(Event::Moved { item: id, from, to });
        if self.recording() {
            self.journal.push(Journal::Moved(id, from));
        }
    }

    pub(crate) fn raw_set_count(&mut self, id: ItemId, new: u32) {
        let r = self.items.get_mut(&id).expect("item exists");
        let old = std::mem::replace(&mut r.count, new);
        self.emit(Event::StackChanged { item: id, old, new });
        if self.recording() {
            self.journal.push(Journal::Count(id, old));
        }
    }

    pub(crate) fn raw_create_container(
        &mut self,
        id: ContainerId,
        spec: ContainerSpec,
        owner: Option<ItemId>,
    ) {
        self.containers.insert(id, ContainerState::new(spec, owner));
        self.emit(Event::ContainerCreated {
            container: id,
            owner,
        });
        if self.recording() {
            self.journal.push(Journal::ContainerCreated(id));
        }
    }

    pub(crate) fn raw_remove_container(&mut self, id: ContainerId) {
        let c = self.containers.remove(&id).expect("container exists");
        debug_assert!(c.items.is_empty(), "removed container must be empty");
        self.emit(Event::ContainerRemoved {
            container: id,
            owner: c.owner,
        });
        if self.recording() {
            self.journal
                .push(Journal::ContainerRemoved(id, c.spec, c.owner));
        }
    }

    /// Inserts a validated stack tree, allocating ids.
    pub(crate) fn insert_tree(&mut self, at: Placement, stack: ItemStack<T>) -> ItemId {
        let id = self.alloc_item();
        let spec = self
            .registry
            .get(stack.def.as_str())
            .expect("validated")
            .container_spec()
            .cloned();
        let child = spec.as_ref().map(|_| self.alloc_container());
        self.raw_insert(
            id,
            ItemRecord {
                def: stack.def,
                count: stack.count,
                data: stack.data,
                at,
                child,
            },
        );
        if let (Some(cid), Some(spec)) = (child, spec) {
            self.raw_create_container(cid, spec, Some(id));
            for si in stack.contents {
                self.insert_tree(
                    Placement {
                        container: cid,
                        pos: si.pos,
                        rotation: si.rotation,
                    },
                    si.stack,
                );
            }
        }
        id
    }

    /// Removes an item and everything inside it, returning it as a stack tree.
    pub(crate) fn remove_tree(&mut self, id: ItemId) -> ItemStack<T> {
        let mut contents = Vec::new();
        if let Some(cid) = self.items[&id].child {
            let ids: Vec<ItemId> = self.containers[&cid].items.iter().copied().collect();
            for inner in ids {
                let at = self.items[&inner].at;
                let stack = self.remove_tree(inner);
                contents.push(StoredItem {
                    pos: at.pos,
                    rotation: at.rotation,
                    stack,
                });
            }
            self.raw_remove_container(cid);
        }
        let rec = self.raw_remove(id);
        ItemStack {
            def: rec.def,
            count: rec.count,
            data: rec.data,
            contents,
        }
    }

    fn revert(&mut self, op: Journal<T>) {
        match op {
            Journal::Added(id) => {
                self.raw_remove(id);
            }
            Journal::Removed(id, rec) => self.raw_insert(id, rec),
            Journal::Moved(id, from) => self.raw_move(id, from),
            Journal::Count(id, old) => self.raw_set_count(id, old),
            Journal::ContainerCreated(c) => self.raw_remove_container(c),
            Journal::ContainerRemoved(c, spec, owner) => self.raw_create_container(c, spec, owner),
        }
    }

    fn rollback(&mut self, m: Mark) {
        let ops: Vec<_> = self.journal.drain(m.journal_len..).collect();
        self.replaying = true;
        for op in ops.into_iter().rev() {
            self.revert(op);
        }
        self.replaying = false;
        if self.drain_epoch == m.drain_epoch {
            // Nobody has seen the events of the failed transaction: drop them
            // (and the inverse events the rollback just produced).
            self.events.truncate(m.events_len);
            self.next_item = m.next_item;
            self.next_container = m.next_container;
        }
    }

    /// Runs several operations as one atomic unit.
    ///
    /// If `f` returns `Err`, every change it made is reverted and the error is
    /// returned. If it returns `Ok`, the changes stay and count as a single
    /// step for [`undo`](Self::undo). Transactions can be nested.
    ///
    /// Events of a rolled-back transaction are discarded, unless they were
    /// drained inside `f`, in which case inverse events are emitted instead so
    /// listeners stay in sync.
    ///
    /// If `f` panics the inventory is left in an unspecified (but memory
    /// safe) state.
    ///
    /// ```
    /// use gridstash::*;
    ///
    /// let reg = ItemRegistry::from_defs([ItemDef::new("crate", 2, 2)]).unwrap();
    /// let mut inv: Inventory = Inventory::new(reg);
    /// let c = inv.create_container(ContainerSpec::new(2, 2));
    ///
    /// // The second insert fails, so the first one is rolled back too.
    /// let result = inv.transaction(|inv| {
    ///     inv.insert(c, ItemStack::new("crate", 1), (0, 0), Rotation::R0)?;
    ///     inv.insert(c, ItemStack::new("crate", 1), (0, 0), Rotation::R0)
    /// });
    /// assert!(result.is_err());
    /// assert!(inv.is_empty());
    /// ```
    pub fn transaction<R, E>(
        &mut self,
        f: impl FnOnce(&mut Self) -> core::result::Result<R, E>,
    ) -> core::result::Result<R, E> {
        let mark = self.mark();
        self.tx_depth += 1;
        let result = f(self);
        self.tx_depth -= 1;
        match result {
            Ok(v) => {
                self.commit();
                Ok(v)
            }
            Err(e) => {
                self.rollback(mark);
                Err(e)
            }
        }
    }

    /// Reverts the most recent operation (or committed transaction) recorded
    /// in the undo history. Returns `false` if there was nothing to undo or if
    /// called inside a transaction.
    ///
    /// Undo emits the inverse events. Ids of items that come back are the
    /// original ones. Undo cannot itself be undone. Successful operations that
    /// changed nothing (moving an item onto its own spot, compacting an
    /// already compact grid) are not recorded.
    ///
    /// ```
    /// use gridstash::*;
    ///
    /// let reg = ItemRegistry::from_defs([ItemDef::new("gem", 1, 1)]).unwrap();
    /// let mut inv: Inventory = Inventory::new(reg);
    /// inv.set_undo_limit(16);
    /// let c = inv.create_container(ContainerSpec::new(3, 3));
    /// let gem = inv.insert(c, ItemStack::new("gem", 1), (1, 1), Rotation::R0)?;
    /// inv.move_item(gem, c, (2, 2), Rotation::R0)?;
    /// assert!(inv.undo());
    /// assert_eq!(inv.item(gem).unwrap().placement.pos, Pos::new(1, 1));
    /// # Ok::<(), gridstash::Error>(())
    /// ```
    pub fn undo(&mut self) -> bool {
        if self.tx_depth > 0 {
            return false;
        }
        let Some(group) = self.undo_stack.pop_back() else {
            return false;
        };
        self.replaying = true;
        for op in group.into_iter().rev() {
            self.revert(op);
        }
        self.replaying = false;
        true
    }
}
