//! Public mutating operations on [`Inventory`].

use core::cmp::Ordering;

use crate::def::ContainerSpec;
use crate::error::{Error, Result};
use crate::fit::{AutoPlace, Footprint, GridView, stamp};
use crate::geom::{Pos, Rotation};
use crate::inventory::{AddReport, Inventory, ItemRecord, ItemView, MergeReport};
use crate::item::{ContainerId, ItemId, ItemStack, Placement, StoredItem};

/// Placeholder id used to mark planned cells in scratch grids.
fn planned() -> ItemId {
    ItemId::from_raw(u64::MAX).expect("non-zero")
}

impl<T: Clone> Inventory<T> {
    /// Creates a new, empty root container (stash, pockets, loot crate...).
    ///
    /// # Panics
    ///
    /// Panics if the spec has a zero width or height.
    pub fn create_container(&mut self, spec: ContainerSpec) -> ContainerId {
        assert!(
            spec.width > 0 && spec.height > 0,
            "container width and height must be non-zero"
        );
        let id = self.alloc_container();
        self.raw_create_container(id, spec, None);
        self.commit();
        id
    }

    /// Removes a root container and returns its contents (with their
    /// positions), container items carrying their own contents.
    pub fn remove_container(&mut self, container: ContainerId) -> Result<Vec<StoredItem<T>>> {
        let st = self.cstate(container)?;
        if st.owner.is_some() {
            return Err(Error::NotRootContainer(container));
        }
        let ids: Vec<ItemId> = st.items.iter().copied().collect();
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            let at = self.items[&id].at;
            let stack = self.remove_tree(id);
            out.push(StoredItem {
                pos: at.pos,
                rotation: at.rotation,
                stack,
            });
        }
        self.raw_remove_container(container);
        self.commit();
        Ok(out)
    }

    /// Puts a stack (with any nested contents) at an exact position.
    ///
    /// Fails if the definition is unknown, the count is 0 or above
    /// `max_stack`, the footprint is out of bounds or overlaps, the
    /// container's tag or weight rules reject it, nesting gets too deep, or the
    /// contents are invalid.
    ///
    /// ```
    /// # use gridstash::*;
    /// let reg = ItemRegistry::from_defs([ItemDef::new("rifle", 4, 2)])?;
    /// let mut inv: Inventory = Inventory::new(reg);
    /// let c = inv.create_container(ContainerSpec::new(6, 6));
    /// inv.insert(c, ItemStack::new("rifle", 1), (0, 0), Rotation::R90)?; // occupies 2x4
    /// let err = inv.insert(c, ItemStack::new("rifle", 1), (3, 0), Rotation::R0).unwrap_err();
    /// assert!(matches!(err, Error::OutOfBounds { .. }));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn insert(
        &mut self,
        container: ContainerId,
        stack: ItemStack<T>,
        pos: impl Into<Pos>,
        rotation: Rotation,
    ) -> Result<ItemId> {
        let pos = pos.into();
        self.check_insert(container, &stack, pos, rotation)?;
        let id = self.insert_tree(
            Placement {
                container,
                pos,
                rotation,
            },
            stack,
        );
        self.commit();
        Ok(id)
    }

    /// Puts a stack as one new item wherever it fits, without merging into
    /// existing stacks. See [`add`](Self::add) for the merging variant.
    pub fn insert_auto(
        &mut self,
        container: ContainerId,
        stack: ItemStack<T>,
        auto: AutoPlace,
    ) -> Result<ItemId> {
        let weight = self.validate_new_stack(container, &stack)?;
        self.check_weight(&[(container, weight as i128)])?;
        let def = self.get_def(&stack.def)?;
        let fps = Footprint::candidates(def.shape(), auto.allow_rotation);
        let (pos, i) = self.containers[&container]
            .view()
            .find(&fps, auto.strategy, &[])
            .ok_or(Error::NoSpace { container })?;
        let id = self.insert_tree(
            Placement {
                container,
                pos,
                rotation: fps[i].rotation,
            },
            stack,
        );
        self.commit();
        Ok(id)
    }

    /// Moves an item to an exact position, within its container or into
    /// another one (including the grid of a container item).
    ///
    /// Fails with [`Error::WouldContainItself`] when moving a container item
    /// into its own grid or anything nested in it.
    pub fn move_item(
        &mut self,
        item: ItemId,
        container: ContainerId,
        pos: impl Into<Pos>,
        rotation: Rotation,
    ) -> Result<()> {
        let pos = pos.into();
        self.check_move(item, container, pos, rotation)?;
        let to = Placement {
            container,
            pos,
            rotation,
        };
        if self.items[&item].at != to {
            self.raw_move(item, to);
        }
        self.commit();
        Ok(())
    }

    /// Moves an item to wherever it fits in `container` (its current cells
    /// count as free when moving within the same container). Returns the new
    /// placement.
    pub fn move_auto(
        &mut self,
        item: ItemId,
        container: ContainerId,
        auto: AutoPlace,
    ) -> Result<Placement> {
        self.check_move_meta(item, container)?;
        let def = self.def_of(&self.items[&item]);
        let fps = Footprint::candidates(def.shape(), auto.allow_rotation);
        let (pos, i) = self.containers[&container]
            .view()
            .find(&fps, auto.strategy, &[item])
            .ok_or(Error::NoSpace { container })?;
        let to = Placement {
            container,
            pos,
            rotation: fps[i].rotation,
        };
        if self.items[&item].at != to {
            self.raw_move(item, to);
        }
        self.commit();
        Ok(to)
    }

    /// Toggles an item's rotation, keeping its top-left cell.
    pub fn rotate(&mut self, item: ItemId) -> Result<()> {
        let at = self.rec(item)?.at;
        self.move_item(item, at.container, at.pos, at.rotation.toggled())
    }

    /// Exchanges the positions of two items: `a` moves to `b`'s top-left cell
    /// (and container) and vice versa. Each keeps its own rotation.
    ///
    /// ```
    /// # use gridstash::*;
    /// let reg = ItemRegistry::from_defs([ItemDef::new("a", 1, 1), ItemDef::new("b", 1, 1)])?;
    /// let mut inv: Inventory = Inventory::new(reg);
    /// let c = inv.create_container(ContainerSpec::new(2, 1));
    /// let a = inv.insert(c, ItemStack::new("a", 1), (0, 0), Rotation::R0)?;
    /// let b = inv.insert(c, ItemStack::new("b", 1), (1, 0), Rotation::R0)?;
    /// inv.swap(a, b)?;
    /// assert_eq!(inv.container(c).unwrap().cell((0, 0)), Some(b));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn swap(&mut self, a: ItemId, b: ItemId) -> Result<()> {
        if a == b {
            return Err(Error::SameItem(a));
        }
        let ra = self.rec(a)?;
        let rb = self.rec(b)?;
        let (pa, pb) = (ra.at, rb.at);
        let (da, db) = (self.def_of(ra), self.def_of(rb));
        for (id, rec, dest) in [(a, ra, pb.container), (b, rb, pa.container)] {
            if rec.child.is_some() {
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
        }
        if pa.container != pb.container {
            self.check_tags(pb.container, da)?;
            self.check_tags(pa.container, db)?;
        }
        self.check_fit(pb.container, da.shape(), pb.pos, pa.rotation, &[a, b])?;
        self.check_fit(pa.container, db.shape(), pa.pos, pb.rotation, &[a, b])?;
        if pa.container == pb.container {
            let fa = Footprint::new(da.shape(), pa.rotation);
            let fb = Footprint::new(db.shape(), pb.rotation);
            let a_cells: Vec<(u32, u32)> = fa
                .cells
                .iter()
                .map(|&(x, y)| (pb.pos.x as u32 + x as u32, pb.pos.y as u32 + y as u32))
                .collect();
            for &(x, y) in &fb.cells {
                let cell = (pa.pos.x as u32 + x as u32, pa.pos.y as u32 + y as u32);
                if a_cells.contains(&cell) {
                    return Err(Error::Overlap {
                        container: pa.container,
                        cell: Pos::new(cell.0 as u16, cell.1 as u16),
                        occupant: a,
                    });
                }
            }
        } else {
            let wa = self.item_weight_inner(a) as i128;
            let wb = self.item_weight_inner(b) as i128;
            self.check_weight(&[(pa.container, wb - wa), (pb.container, wa - wb)])?;
        }
        self.raw_move(
            a,
            Placement {
                container: pb.container,
                pos: pb.pos,
                rotation: pa.rotation,
            },
        );
        self.raw_move(
            b,
            Placement {
                container: pa.container,
                pos: pa.pos,
                rotation: pb.rotation,
            },
        );
        self.commit();
        Ok(())
    }

    fn check_split(&self, item: ItemId, amount: u32, dest: ContainerId) -> Result<u64> {
        let r = self.rec(item)?;
        self.cstate(dest)?;
        if amount == 0 || amount >= r.count {
            return Err(Error::InvalidSplit {
                item,
                amount,
                count: r.count,
            });
        }
        let def = self.def_of(r);
        let w = def.unit_weight() as u64 * amount as u64;
        if dest != r.at.container {
            self.check_tags(dest, def)?;
            self.check_weight(&[(r.at.container, -(w as i128)), (dest, w as i128)])?;
        }
        Ok(w)
    }

    fn apply_split(&mut self, item: ItemId, amount: u32, to: Placement) -> ItemId {
        let r = &self.items[&item];
        let (count, def, data) = (r.count, r.def.clone(), r.data.clone());
        self.raw_set_count(item, count - amount);
        let id = self.alloc_item();
        self.raw_insert(
            id,
            ItemRecord {
                def,
                count: amount,
                data,
                at: to,
                child: None,
            },
        );
        self.commit();
        id
    }

    /// Moves `amount` units of a stack into a new stack at an exact position.
    /// The new stack gets a clone of the data. `amount` must be in
    /// `1..count`.
    pub fn split(
        &mut self,
        item: ItemId,
        amount: u32,
        container: ContainerId,
        pos: impl Into<Pos>,
        rotation: Rotation,
    ) -> Result<ItemId> {
        let pos = pos.into();
        self.check_split(item, amount, container)?;
        let def = self.def_of(&self.items[&item]);
        self.check_fit(container, def.shape(), pos, rotation, &[])?;
        Ok(self.apply_split(
            item,
            amount,
            Placement {
                container,
                pos,
                rotation,
            },
        ))
    }

    /// Like [`split`](Self::split) but places the new stack automatically.
    pub fn split_auto(
        &mut self,
        item: ItemId,
        amount: u32,
        container: ContainerId,
        auto: AutoPlace,
    ) -> Result<ItemId> {
        self.check_split(item, amount, container)?;
        let def = self.def_of(&self.items[&item]);
        let fps = Footprint::candidates(def.shape(), auto.allow_rotation);
        let (pos, i) = self.containers[&container]
            .view()
            .find(&fps, auto.strategy, &[])
            .ok_or(Error::NoSpace { container })?;
        Ok(self.apply_split(
            item,
            amount,
            Placement {
                container,
                pos,
                rotation: fps[i].rotation,
            },
        ))
    }

    /// Takes `count` units out of a stack and returns them as a detached
    /// stack (with cloned data). Taking the whole stack removes the item (and
    /// its contents, for container items).
    pub fn take(&mut self, item: ItemId, count: u32) -> Result<ItemStack<T>> {
        let r = self.rec(item)?;
        if count == 0 {
            return Err(Error::ZeroCount);
        }
        if count > r.count {
            return Err(Error::NotEnough {
                item,
                requested: count,
                available: r.count,
            });
        }
        let out = if count == r.count {
            self.remove_tree(item)
        } else {
            let stack = ItemStack::with_data(r.def.clone(), count, r.data.clone());
            let left = r.count - count;
            self.raw_set_count(item, left);
            stack
        };
        self.commit();
        Ok(out)
    }

    /// Removes an item (with all its contents) and returns it.
    pub fn remove(&mut self, item: ItemId) -> Result<ItemStack<T>> {
        self.rec(item)?;
        let out = self.remove_tree(item);
        self.commit();
        Ok(out)
    }

    /// Re-packs a container: items are ordered by `cmp` and placed one by one
    /// with the given strategy into an empty copy of the grid. Ties keep id
    /// order. Fails with [`Error::NoSpace`] (changing nothing) if the
    /// heuristic cannot fit everything, which can happen even though the
    /// current layout fits.
    pub fn sort_by(
        &mut self,
        container: ContainerId,
        auto: AutoPlace,
        mut cmp: impl FnMut(&ItemView<'_, T>, &ItemView<'_, T>) -> Ordering,
    ) -> Result<()> {
        let st = self.cstate(container)?;
        let (w, h) = (st.spec.width, st.spec.height);
        let mut views: Vec<ItemView<'_, T>> = self.items_in(container).collect();
        views.sort_by(|a, b| cmp(a, b));
        let mut scratch = vec![None; st.spec.cell_count()];
        let mut plan = Vec::with_capacity(views.len());
        for v in &views {
            let fps = Footprint::candidates(v.def.shape(), auto.allow_rotation);
            let grid = GridView {
                cells: &scratch,
                w,
                h,
            };
            let (pos, i) = grid
                .find(&fps, auto.strategy, &[])
                .ok_or(Error::NoSpace { container })?;
            stamp(&mut scratch, w, &fps[i], pos, v.id);
            plan.push((
                v.id,
                Placement {
                    container,
                    pos,
                    rotation: fps[i].rotation,
                },
            ));
        }
        for (id, to) in plan {
            if self.items[&id].at != to {
                self.raw_move(id, to);
            }
        }
        self.commit();
        Ok(())
    }

    /// Sorts a container largest-first (by cell count, then definition id)
    /// using first fit, packing items towards the top-left. See
    /// [`sort_by`](Self::sort_by) for failure behaviour.
    pub fn compact(&mut self, container: ContainerId) -> Result<()> {
        self.sort_by(container, AutoPlace::FIRST_FIT, |a, b| {
            b.def
                .shape()
                .cell_count()
                .cmp(&a.def.shape().cell_count())
                .then_with(|| a.def.id().cmp(b.def.id()))
        })
    }
}

impl<T: Clone + PartialEq> Inventory<T> {
    fn stacks_with(r: &ItemRecord<T>, other: &ItemRecord<T>) -> bool {
        r.def == other.def && r.data == other.data
    }

    /// Picks up a stack the way games usually do: first tops up existing
    /// compatible stacks in `container` (same definition, equal data; oldest
    /// first), then places the remainder as new stacks of at most `max_stack`
    /// using `auto`.
    ///
    /// All or nothing: if the whole amount cannot be stored, nothing changes
    /// and [`Error::NoSpace`] is returned. Counts above `max_stack` are fine
    /// here. A container item (or a stack with contents) is placed as a single
    /// item without merging.
    ///
    /// ```
    /// # use gridstash::*;
    /// let reg = ItemRegistry::from_defs([ItemDef::new("ammo", 1, 1).max_stack(50)])?;
    /// let mut inv: Inventory = Inventory::new(reg);
    /// let c = inv.create_container(ContainerSpec::new(4, 1));
    /// let first = inv.insert(c, ItemStack::new("ammo", 40), (0, 0), Rotation::R0)?;
    /// let report = inv.add(c, ItemStack::new("ammo", 70), AutoPlace::FIRST_FIT)?;
    /// assert_eq!(report.merged, vec![(first, 10)]);
    /// assert_eq!(report.placed.len(), 2); // 50 + 10
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add(
        &mut self,
        container: ContainerId,
        stack: ItemStack<T>,
        auto: AutoPlace,
    ) -> Result<AddReport> {
        let st = self.cstate(container)?;
        let def = self.get_def(&stack.def)?;
        if def.container_spec().is_some() || !stack.contents.is_empty() {
            let id = self.insert_auto(container, stack, auto)?;
            return Ok(AddReport {
                merged: Vec::new(),
                placed: vec![id],
            });
        }
        if stack.count == 0 {
            return Err(Error::ZeroCount);
        }
        self.check_tags(container, def)?;
        let weight = def.unit_weight() as u64 * stack.count as u64;
        self.check_weight(&[(container, weight as i128)])?;

        let max = def.stack_limit();
        let mut remaining = stack.count;
        let mut merged = Vec::new();
        if max > 1 {
            for &id in &st.items {
                let r = &self.items[&id];
                if r.def == stack.def && r.count < max && r.data == stack.data {
                    let n = (max - r.count).min(remaining);
                    merged.push((id, n));
                    remaining -= n;
                    if remaining == 0 {
                        break;
                    }
                }
            }
        }
        let mut placements = Vec::new();
        if remaining > 0 {
            let fps = Footprint::candidates(def.shape(), auto.allow_rotation);
            let (w, h) = (st.spec.width, st.spec.height);
            let mut scratch = st.cells.clone();
            while remaining > 0 {
                let chunk = remaining.min(max);
                let grid = GridView {
                    cells: &scratch,
                    w,
                    h,
                };
                let (pos, i) = grid
                    .find(&fps, auto.strategy, &[])
                    .ok_or(Error::NoSpace { container })?;
                stamp(&mut scratch, w, &fps[i], pos, planned());
                placements.push((pos, fps[i].rotation, chunk));
                remaining -= chunk;
            }
        }
        for &(id, n) in &merged {
            let c = self.items[&id].count;
            self.raw_set_count(id, c + n);
        }
        let mut placed = Vec::with_capacity(placements.len());
        let ItemStack {
            def: def_id, data, ..
        } = stack;
        let last = placements.len().saturating_sub(1);
        let mut data = Some(data);
        for (i, (pos, rotation, count)) in placements.into_iter().enumerate() {
            let d = if i == last {
                data.take().expect("data moved once")
            } else {
                data.as_ref().expect("data present").clone()
            };
            placed.push(self.insert_tree(
                Placement {
                    container,
                    pos,
                    rotation,
                },
                ItemStack::with_data(def_id.clone(), count, d),
            ));
        }
        self.commit();
        Ok(AddReport { merged, placed })
    }

    /// Moves as many units as fit from `source` into `target` (same
    /// definition, equal data). The source is removed if it empties.
    pub fn merge(&mut self, source: ItemId, target: ItemId) -> Result<MergeReport> {
        if source == target {
            return Err(Error::SameItem(source));
        }
        let rs = self.rec(source)?;
        let rt = self.rec(target)?;
        if !Self::stacks_with(rs, rt) {
            return Err(Error::IncompatibleStacks { source, target });
        }
        let def = self.def_of(rt);
        let max = def.stack_limit();
        if rt.count >= max {
            return Err(Error::StackFull { item: target });
        }
        let moved = rs.count.min(max - rt.count);
        if rs.at.container != rt.at.container {
            let w = def.unit_weight() as i128 * moved as i128;
            self.check_weight(&[(rs.at.container, -w), (rt.at.container, w)])?;
        }
        let (sc, tc) = (rs.count, rt.count);
        self.raw_set_count(target, tc + moved);
        if moved == sc {
            self.raw_remove(source);
        } else {
            self.raw_set_count(source, sc - moved);
        }
        self.commit();
        Ok(MergeReport {
            moved,
            source_remaining: sc - moved,
        })
    }

    /// Merges compatible partial stacks inside one container (older stacks
    /// are filled first). Returns how many stacks disappeared.
    pub fn consolidate_stacks(&mut self, container: ContainerId) -> Result<usize> {
        let ids: Vec<ItemId> = self.cstate(container)?.items.iter().copied().collect();
        let mut removed = 0;
        for (i, &target) in ids.iter().enumerate() {
            if !self.items.contains_key(&target) {
                continue;
            }
            let max = self.def_of(&self.items[&target]).stack_limit();
            for &source in &ids[i + 1..] {
                let tc = self.items[&target].count;
                if tc >= max {
                    break;
                }
                let Some(rs) = self.items.get(&source) else {
                    continue;
                };
                if !Self::stacks_with(rs, &self.items[&target]) {
                    continue;
                }
                let sc = rs.count;
                let moved = sc.min(max - tc);
                self.raw_set_count(target, tc + moved);
                if moved == sc {
                    self.raw_remove(source);
                    removed += 1;
                } else {
                    self.raw_set_count(source, sc - moved);
                }
            }
        }
        self.commit();
        Ok(removed)
    }
}
