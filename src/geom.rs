//! Grid geometry: positions, rotations and item shapes.

use core::fmt;

/// A cell coordinate inside a container grid.
///
/// `x` grows to the right, `y` grows downwards, and `(0, 0)` is the top-left
/// cell. When used as an item's placement it is the top-left corner of the
/// item's (rotated) bounding box.
///
/// Most APIs accept `impl Into<Pos>`, so a `(u16, u16)` tuple works too:
///
/// ```
/// use gridstash::Pos;
/// assert_eq!(Pos::new(3, 1), Pos::from((3, 1)));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Pos {
    /// Column, starting at 0 on the left.
    pub x: u16,
    /// Row, starting at 0 at the top.
    pub y: u16,
}

impl Pos {
    /// Creates a position from a column and a row.
    pub const fn new(x: u16, y: u16) -> Self {
        Self { x, y }
    }
}

impl From<(u16, u16)> for Pos {
    fn from((x, y): (u16, u16)) -> Self {
        Self { x, y }
    }
}

impl fmt::Display for Pos {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({}, {})", self.x, self.y)
    }
}

/// How an item is turned inside the grid.
///
/// Only the two orientations that matter for grid inventories are modelled:
/// upright and turned a quarter turn clockwise. A rotated `W x H` item occupies
/// `H x W` cells.
///
/// ```
/// use gridstash::Rotation;
/// assert_eq!(Rotation::R0.toggled(), Rotation::R90);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Rotation {
    /// Upright, as defined by the item's [`Shape`].
    #[default]
    R0,
    /// Turned 90 degrees clockwise.
    R90,
}

impl Rotation {
    /// Returns the other orientation.
    pub const fn toggled(self) -> Self {
        match self {
            Rotation::R0 => Rotation::R90,
            Rotation::R90 => Rotation::R0,
        }
    }
}

/// Reasons a [`Shape`] could not be built.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ShapeError {
    /// Width or height is zero.
    ZeroSize,
    /// The mask length is not `width * height`.
    MaskLength {
        /// `width * height`.
        expected: usize,
        /// Length of the mask that was given.
        actual: usize,
    },
    /// The mask has no filled cell.
    Empty,
    /// A row or column at the edge of the bounding box is completely empty,
    /// so the bounding box is not tight.
    NotTight,
    /// [`Shape::parse`] found a character other than `#`, `X`, `x`, `.`, `_` or space.
    InvalidChar(char),
}

impl fmt::Display for ShapeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ShapeError::ZeroSize => f.write_str("shape width and height must be non-zero"),
            ShapeError::MaskLength { expected, actual } => {
                write!(f, "shape mask has {actual} cells, expected {expected}")
            }
            ShapeError::Empty => f.write_str("shape mask has no filled cells"),
            ShapeError::NotTight => {
                f.write_str("shape mask has an empty edge row or column (bounding box not tight)")
            }
            ShapeError::InvalidChar(c) => write!(f, "invalid shape character {c:?}"),
        }
    }
}

impl std::error::Error for ShapeError {}

/// The footprint of an item: a `width x height` bounding box with an optional
/// mask for irregular (non-rectangular) items.
///
/// ```
/// use gridstash::{Rotation, Shape};
///
/// let rifle = Shape::rect(4, 2);
/// assert_eq!(rifle.cell_count(), 8);
/// assert_eq!(rifle.rotated(Rotation::R90).width(), 2);
///
/// // An L-shaped item.
/// let l = Shape::parse("#.\n##").unwrap();
/// assert_eq!(l.cell_count(), 3);
/// assert!(!l.contains(1, 0));
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Shape {
    width: u16,
    height: u16,
    /// Row-major mask, `None` for a full rectangle.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    mask: Option<Vec<bool>>,
}

impl Shape {
    /// A solid `width x height` rectangle.
    ///
    /// # Panics
    ///
    /// Panics if `width` or `height` is zero.
    pub fn rect(width: u16, height: u16) -> Self {
        assert!(
            width > 0 && height > 0,
            "Shape::rect: width and height must be non-zero"
        );
        Self {
            width,
            height,
            mask: None,
        }
    }

    /// Builds a shape from a row-major mask (`true` = occupied).
    ///
    /// The mask must have `width * height` entries, at least one occupied cell,
    /// and every edge row/column must contain an occupied cell. A mask that is
    /// all `true` is normalised to a plain rectangle.
    pub fn from_mask(width: u16, height: u16, mask: Vec<bool>) -> Result<Self, ShapeError> {
        let shape = Self {
            width,
            height,
            mask: Some(mask),
        };
        shape.validate()?;
        Ok(shape.normalized())
    }

    /// Parses an ASCII picture: one line per row, `#`/`X`/`x` for filled cells
    /// and `.`/`_`/space for empty ones. Blank leading/trailing lines are
    /// ignored; shorter rows are padded with empty cells.
    ///
    /// ```
    /// use gridstash::Shape;
    /// let t = Shape::parse("###\n.#.").unwrap();
    /// assert_eq!((t.width(), t.height(), t.cell_count()), (3, 2, 4));
    /// ```
    pub fn parse(picture: &str) -> Result<Self, ShapeError> {
        let rows: Vec<&str> = picture
            .lines()
            .map(|l| l.trim_end())
            .skip_while(|l| l.trim().is_empty())
            .collect();
        let rows: Vec<&str> = {
            let mut r = rows;
            while r.last().is_some_and(|l| l.trim().is_empty()) {
                r.pop();
            }
            r
        };
        let height = rows.len();
        let width = rows.iter().map(|r| r.chars().count()).max().unwrap_or(0);
        if width == 0 || height == 0 || width > u16::MAX as usize || height > u16::MAX as usize {
            return Err(ShapeError::ZeroSize);
        }
        let mut mask = vec![false; width * height];
        for (y, row) in rows.iter().enumerate() {
            for (x, c) in row.chars().enumerate() {
                mask[y * width + x] = match c {
                    '#' | 'X' | 'x' => true,
                    '.' | '_' | ' ' => false,
                    other => return Err(ShapeError::InvalidChar(other)),
                };
            }
        }
        Self::from_mask(width as u16, height as u16, mask)
    }

    /// Checks the internal consistency of the shape. Shapes built through the
    /// constructors are always valid; deserialized ones may not be.
    pub fn validate(&self) -> Result<(), ShapeError> {
        if self.width == 0 || self.height == 0 {
            return Err(ShapeError::ZeroSize);
        }
        let Some(mask) = &self.mask else {
            return Ok(());
        };
        let (w, h) = (self.width as usize, self.height as usize);
        if mask.len() != w * h {
            return Err(ShapeError::MaskLength {
                expected: w * h,
                actual: mask.len(),
            });
        }
        if !mask.iter().any(|&b| b) {
            return Err(ShapeError::Empty);
        }
        let row_has = |y: usize| (0..w).any(|x| mask[y * w + x]);
        let col_has = |x: usize| (0..h).any(|y| mask[y * w + x]);
        if !row_has(0) || !row_has(h - 1) || !col_has(0) || !col_has(w - 1) {
            return Err(ShapeError::NotTight);
        }
        Ok(())
    }

    fn normalized(mut self) -> Self {
        if self.mask.as_ref().is_some_and(|m| m.iter().all(|&b| b)) {
            self.mask = None;
        }
        self
    }

    /// Bounding-box width in cells.
    pub fn width(&self) -> u16 {
        self.width
    }

    /// Bounding-box height in cells.
    pub fn height(&self) -> u16 {
        self.height
    }

    /// Width and height of the bounding box after applying `rotation`.
    pub fn size(&self, rotation: Rotation) -> (u16, u16) {
        match rotation {
            Rotation::R0 => (self.width, self.height),
            Rotation::R90 => (self.height, self.width),
        }
    }

    /// `true` if every cell of the bounding box is occupied.
    pub fn is_rect(&self) -> bool {
        self.mask.is_none()
    }

    /// Whether the cell `(x, y)` of the (unrotated) bounding box is occupied.
    /// Out-of-range coordinates return `false`.
    pub fn contains(&self, x: u16, y: u16) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        match &self.mask {
            None => true,
            Some(m) => m[y as usize * self.width as usize + x as usize],
        }
    }

    /// Number of occupied cells.
    pub fn cell_count(&self) -> usize {
        match &self.mask {
            None => self.width as usize * self.height as usize,
            Some(m) => m.iter().filter(|&&b| b).count(),
        }
    }

    /// Occupied cells (relative to the top-left of the bounding box) after
    /// applying `rotation`, in no particular order.
    pub fn cells(&self, rotation: Rotation) -> impl Iterator<Item = (u16, u16)> + '_ {
        let (w, h) = (self.width, self.height);
        (0..h).flat_map(move |y| {
            (0..w).filter_map(move |x| {
                if !self.contains(x, y) {
                    return None;
                }
                Some(match rotation {
                    Rotation::R0 => (x, y),
                    // Clockwise: (x, y) -> (h - 1 - y, x).
                    Rotation::R90 => (h - 1 - y, x),
                })
            })
        })
    }

    /// Returns the shape turned by `rotation`.
    ///
    /// ```
    /// use gridstash::{Rotation, Shape};
    /// let l = Shape::parse("#.\n##").unwrap();
    /// assert_eq!(l.rotated(Rotation::R90), Shape::parse("##\n#.").unwrap());
    /// ```
    pub fn rotated(&self, rotation: Rotation) -> Shape {
        if rotation == Rotation::R0 || self.mask.is_none() {
            let (width, height) = self.size(rotation);
            return Shape {
                width,
                height,
                mask: self.mask.clone(),
            };
        }
        let (nw, nh) = self.size(rotation);
        let mut mask = vec![false; nw as usize * nh as usize];
        for (x, y) in self.cells(rotation) {
            mask[y as usize * nw as usize + x as usize] = true;
        }
        Shape {
            width: nw,
            height: nh,
            mask: Some(mask),
        }
    }

    /// `true` if rotating the shape produces a different footprint.
    pub fn rotation_matters(&self) -> bool {
        self.rotated(Rotation::R90) != *self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_rotation_swaps_dims() {
        let s = Shape::rect(4, 2);
        assert_eq!(s.size(Rotation::R90), (2, 4));
        let mut cells: Vec<_> = s.cells(Rotation::R90).collect();
        cells.sort();
        assert_eq!(cells.len(), 8);
        assert!(cells.iter().all(|&(x, y)| x < 2 && y < 4));
    }

    #[test]
    fn parse_and_mask_errors() {
        assert_eq!(Shape::parse(""), Err(ShapeError::ZeroSize));
        assert_eq!(Shape::parse("#?"), Err(ShapeError::InvalidChar('?')));
        assert_eq!(Shape::parse("..\n.#"), Err(ShapeError::NotTight));
        assert_eq!(
            Shape::from_mask(2, 2, vec![true]),
            Err(ShapeError::MaskLength {
                expected: 4,
                actual: 1
            })
        );
        assert_eq!(Shape::from_mask(1, 1, vec![false]), Err(ShapeError::Empty));
        assert!(Shape::parse("##\n##").unwrap().is_rect());
    }

    #[test]
    fn irregular_rotation_round_trip() {
        let s = Shape::parse("###\n#..").unwrap();
        let r = s.rotated(Rotation::R90);
        assert_eq!(r, Shape::parse("##\n.#\n.#").unwrap());
        assert_eq!(
            r.rotated(Rotation::R90)
                .rotated(Rotation::R90)
                .rotated(Rotation::R90),
            s
        );
        assert!(s.rotation_matters());
        assert!(!Shape::rect(2, 2).rotation_matters());
    }
}
