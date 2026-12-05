//! Placement search: fit checks, first-fit and best-fit.

use crate::geom::{Pos, Rotation, Shape};
use crate::item::ItemId;

/// Which heuristic automatic placement uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FitStrategy {
    /// The first free spot in reading order (top row first, left to right).
    /// At each spot the upright orientation is tried before the rotated one.
    /// Fast and predictable; this is what most games do.
    #[default]
    FirstFit,
    /// Scores every free spot by how much of the item's outline touches the
    /// grid edge or other items, and picks the highest score (ties go to the
    /// first spot in reading order). Packs items into corners and against each
    /// other, leaving larger contiguous free areas for big items later.
    BestFit,
}

/// Options for automatic placement.
///
/// ```
/// use gridstash::{AutoPlace, FitStrategy};
/// let auto = AutoPlace::BEST_FIT.without_rotation();
/// assert_eq!(auto.strategy, FitStrategy::BestFit);
/// assert!(!auto.allow_rotation);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AutoPlace {
    /// The search heuristic.
    pub strategy: FitStrategy,
    /// Whether the rotated orientation may be used.
    pub allow_rotation: bool,
}

impl AutoPlace {
    /// First fit, rotation allowed.
    pub const FIRST_FIT: AutoPlace = AutoPlace {
        strategy: FitStrategy::FirstFit,
        allow_rotation: true,
    };
    /// Best fit, rotation allowed.
    pub const BEST_FIT: AutoPlace = AutoPlace {
        strategy: FitStrategy::BestFit,
        allow_rotation: true,
    };

    /// Same strategy, upright orientation only.
    pub const fn without_rotation(mut self) -> Self {
        self.allow_rotation = false;
        self
    }
}

impl Default for AutoPlace {
    fn default() -> Self {
        Self::FIRST_FIT
    }
}

/// A shape materialised for one rotation.
pub(crate) struct Footprint {
    pub rotation: Rotation,
    pub w: u16,
    pub h: u16,
    pub cells: Vec<(u16, u16)>,
    /// Row-major membership of the rotated bounding box.
    mask: Vec<bool>,
}

impl Footprint {
    pub fn new(shape: &Shape, rotation: Rotation) -> Self {
        let (w, h) = shape.size(rotation);
        let cells: Vec<_> = shape.cells(rotation).collect();
        let mut mask = vec![false; w as usize * h as usize];
        for &(x, y) in &cells {
            mask[y as usize * w as usize + x as usize] = true;
        }
        Self {
            rotation,
            w,
            h,
            cells,
            mask,
        }
    }

    /// Footprints to try for automatic placement, upright first.
    pub fn candidates(shape: &Shape, allow_rotation: bool) -> Vec<Footprint> {
        let mut v = vec![Footprint::new(shape, Rotation::R0)];
        if allow_rotation && shape.rotation_matters() {
            v.push(Footprint::new(shape, Rotation::R90));
        }
        v
    }

    fn has(&self, x: i32, y: i32) -> bool {
        x >= 0
            && y >= 0
            && (x as u32) < self.w as u32
            && (y as u32) < self.h as u32
            && self.mask[y as usize * self.w as usize + x as usize]
    }
}

/// A borrowed view of a container's occupancy grid.
pub(crate) struct GridView<'a> {
    pub cells: &'a [Option<ItemId>],
    pub w: u16,
    pub h: u16,
}

pub(crate) enum FitFail {
    OutOfBounds,
    Overlap(Pos, ItemId),
}

impl GridView<'_> {
    #[inline]
    fn at(&self, x: u32, y: u32) -> Option<ItemId> {
        self.cells[y as usize * self.w as usize + x as usize]
    }

    /// Checks bounds and overlap. Cells occupied by `ignore` count as free.
    pub fn check(&self, fp: &Footprint, pos: Pos, ignore: &[ItemId]) -> Result<(), FitFail> {
        if pos.x as u32 + fp.w as u32 > self.w as u32 || pos.y as u32 + fp.h as u32 > self.h as u32
        {
            return Err(FitFail::OutOfBounds);
        }
        for &(dx, dy) in &fp.cells {
            let (x, y) = (pos.x as u32 + dx as u32, pos.y as u32 + dy as u32);
            if let Some(occ) = self.at(x, y) {
                if !ignore.contains(&occ) {
                    return Err(FitFail::Overlap(Pos::new(x as u16, y as u16), occ));
                }
            }
        }
        Ok(())
    }

    fn free(&self, fp: &Footprint, x: u16, y: u16, ignore: &[ItemId]) -> bool {
        fp.cells.iter().all(|&(dx, dy)| {
            self.at(x as u32 + dx as u32, y as u32 + dy as u32)
                .is_none_or(|o| ignore.contains(&o))
        })
    }

    fn contact_score(&self, fp: &Footprint, x: u16, y: u16, ignore: &[ItemId]) -> u32 {
        let mut score = 0;
        for &(dx, dy) in &fp.cells {
            let (cx, cy) = (dx as i32, dy as i32);
            for (nx, ny) in [(cx - 1, cy), (cx + 1, cy), (cx, cy - 1), (cx, cy + 1)] {
                if fp.has(nx, ny) {
                    continue;
                }
                let (gx, gy) = (x as i32 + nx, y as i32 + ny);
                let outside = gx < 0 || gy < 0 || gx >= self.w as i32 || gy >= self.h as i32;
                if outside
                    || self
                        .at(gx as u32, gy as u32)
                        .is_some_and(|o| !ignore.contains(&o))
                {
                    score += 1;
                }
            }
        }
        score
    }

    /// Finds a spot for one of the footprints, returning `(pos, index)`.
    pub fn find(
        &self,
        fps: &[Footprint],
        strategy: FitStrategy,
        ignore: &[ItemId],
    ) -> Option<(Pos, usize)> {
        let mut best: Option<(u32, Pos, usize)> = None;
        for y in 0..self.h {
            for x in 0..self.w {
                for (i, fp) in fps.iter().enumerate() {
                    if x as u32 + fp.w as u32 > self.w as u32
                        || y as u32 + fp.h as u32 > self.h as u32
                    {
                        continue;
                    }
                    if !self.free(fp, x, y, ignore) {
                        continue;
                    }
                    match strategy {
                        FitStrategy::FirstFit => return Some((Pos::new(x, y), i)),
                        FitStrategy::BestFit => {
                            let s = self.contact_score(fp, x, y, ignore);
                            if best.is_none_or(|(b, _, _)| s > b) {
                                best = Some((s, Pos::new(x, y), i));
                            }
                        }
                    }
                }
            }
        }
        best.map(|(_, p, i)| (p, i))
    }
}

/// Writes `id` into every cell of `fp` at `pos` (assumes it fits).
pub(crate) fn stamp(cells: &mut [Option<ItemId>], w: u16, fp: &Footprint, pos: Pos, id: ItemId) {
    for &(dx, dy) in &fp.cells {
        let idx = (pos.y as usize + dy as usize) * w as usize + pos.x as usize + dx as usize;
        cells[idx] = Some(id);
    }
}
