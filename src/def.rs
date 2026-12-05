//! Item definitions, container specs, rules and the item registry.

use core::borrow::Borrow;
use core::fmt;
use std::collections::HashMap;
use std::sync::Arc;

use crate::geom::{Shape, ShapeError};

/// Identifier of an item *definition* (a kind of item, e.g. `"ammo_9mm"`).
///
/// Cheap to clone (reference counted). Serialized as a plain string.
///
/// ```
/// use gridstash::DefId;
/// let id = DefId::from("ammo_9mm");
/// assert_eq!(id.as_str(), "ammo_9mm");
/// ```
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DefId(Arc<str>);

impl DefId {
    /// Creates a definition id.
    pub fn new(id: impl AsRef<str>) -> Self {
        Self(Arc::from(id.as_ref()))
    }

    /// The id as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for DefId {
    fn from(s: &str) -> Self {
        Self::new(s)
    }
}

impl From<String> for DefId {
    fn from(s: String) -> Self {
        Self(Arc::from(s))
    }
}

impl From<&DefId> for DefId {
    fn from(d: &DefId) -> Self {
        d.clone()
    }
}

impl Borrow<str> for DefId {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for DefId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for DefId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DefId({:?})", &*self.0)
    }
}

impl fmt::Display for DefId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(feature = "serde")]
impl serde::Serialize for DefId {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for DefId {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = <std::borrow::Cow<'de, str> as serde::Deserialize>::deserialize(d)?;
        Ok(DefId::new(s))
    }
}

/// Per-container acceptance rules: tag allow/deny lists and a weight cap.
///
/// * If an item has **any** tag in the deny list it is rejected.
/// * If the allow list is non-empty, the item must have **at least one** tag
///   in it.
/// * `max_weight` caps the total weight of the container's contents,
///   including everything nested inside container items.
///
/// Rules only look at the item being put directly into the container, not at
/// the contents of a container item (a "no weapons" pouch can still hold a
/// backpack that holds a weapon, unless it denies backpacks too).
///
/// ```
/// use gridstash::Rules;
/// let ammo_box = Rules::new().allow("ammo").max_weight(5_000);
/// let backpack = Rules::new().deny("backpack");
/// # let _ = (ammo_box, backpack);
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct Rules {
    /// If non-empty, items need at least one of these tags.
    pub allow: Vec<String>,
    /// Items with any of these tags are rejected.
    pub deny: Vec<String>,
    /// Maximum total weight of the contents (nested contents included).
    pub max_weight: Option<u64>,
}

impl Rules {
    /// No restrictions.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a tag to the allow list.
    pub fn allow(mut self, tag: impl Into<String>) -> Self {
        self.allow.push(tag.into());
        self
    }

    /// Adds a tag to the deny list.
    pub fn deny(mut self, tag: impl Into<String>) -> Self {
        self.deny.push(tag.into());
        self
    }

    /// Sets the weight cap.
    pub fn max_weight(mut self, max: u64) -> Self {
        self.max_weight = Some(max);
        self
    }

    /// Checks the tag rules against an item definition. Returns the offending
    /// tag for a deny hit, or `Err(None)` when the allow list is not satisfied.
    pub(crate) fn check_tags(&self, def: &ItemDef) -> Result<(), Option<String>> {
        if let Some(t) = def.tags.iter().find(|t| self.deny.contains(t)) {
            return Err(Some(t.clone()));
        }
        if !self.allow.is_empty() && !def.tags.iter().any(|t| self.allow.contains(t)) {
            return Err(None);
        }
        Ok(())
    }
}

/// The size and rules of a container grid: a root container such as a stash,
/// or the grid inside a container item such as a backpack.
///
/// ```
/// use gridstash::{ContainerSpec, Rules};
/// let rig = ContainerSpec::new(4, 3).with_rules(Rules::new().max_weight(8_000));
/// assert_eq!((rig.width, rig.height), (4, 3));
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ContainerSpec {
    /// Grid width in cells.
    pub width: u16,
    /// Grid height in cells.
    pub height: u16,
    /// Acceptance rules.
    #[cfg_attr(feature = "serde", serde(default))]
    pub rules: Rules,
}

impl ContainerSpec {
    /// A `width x height` grid with no rules.
    ///
    /// # Panics
    ///
    /// Panics if `width` or `height` is zero.
    pub fn new(width: u16, height: u16) -> Self {
        assert!(
            width > 0 && height > 0,
            "ContainerSpec::new: width and height must be non-zero"
        );
        Self {
            width,
            height,
            rules: Rules::default(),
        }
    }

    /// Replaces the rules.
    pub fn with_rules(mut self, rules: Rules) -> Self {
        self.rules = rules;
        self
    }

    /// Number of cells.
    pub fn cell_count(&self) -> usize {
        self.width as usize * self.height as usize
    }
}

/// Describes one kind of item: its id, footprint, stacking, weight, tags and
/// (for bags, rigs, cases...) the grid it carries.
///
/// Weight is an integer in whatever unit you choose (grams work well); it is
/// per unit, so a stack of 30 rounds weighs `30 * weight`. Integers keep
/// weight totals exact and order-independent.
///
/// ```
/// use gridstash::{ContainerSpec, ItemDef, Rules, Shape};
///
/// let ammo = ItemDef::new("ammo_545", 1, 1).max_stack(60).weight(10).tag("ammo");
/// let rifle = ItemDef::new("ak", 5, 2).weight(3_500).tag("weapon");
/// let pistol = ItemDef::with_shape("pistol", Shape::parse("###\n#..").unwrap());
/// let backpack = ItemDef::new("backpack", 3, 3)
///     .tag("backpack")
///     .container(ContainerSpec::new(5, 6).with_rules(Rules::new().deny("backpack")));
/// assert!(backpack.container_spec().is_some());
/// # let _ = (ammo, rifle, pistol);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ItemDef {
    id: DefId,
    shape: Shape,
    #[cfg_attr(feature = "serde", serde(default = "one"))]
    max_stack: u32,
    #[cfg_attr(feature = "serde", serde(default))]
    weight: u32,
    #[cfg_attr(feature = "serde", serde(default))]
    tags: Vec<String>,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    container: Option<ContainerSpec>,
}

#[cfg(feature = "serde")]
fn one() -> u32 {
    1
}

impl ItemDef {
    /// A rectangular `width x height` item that does not stack, weighs 0 and
    /// has no tags.
    ///
    /// # Panics
    ///
    /// Panics if `width` or `height` is zero.
    pub fn new(id: impl Into<DefId>, width: u16, height: u16) -> Self {
        Self::with_shape(id, Shape::rect(width, height))
    }

    /// An item with an arbitrary (possibly irregular) shape.
    pub fn with_shape(id: impl Into<DefId>, shape: Shape) -> Self {
        Self {
            id: id.into(),
            shape,
            max_stack: 1,
            weight: 0,
            tags: Vec::new(),
            container: None,
        }
    }

    /// Sets the maximum stack size (1 = not stackable).
    pub fn max_stack(mut self, max: u32) -> Self {
        self.max_stack = max;
        self
    }

    /// Sets the weight of one unit.
    pub fn weight(mut self, weight: u32) -> Self {
        self.weight = weight;
        self
    }

    /// Adds a tag.
    pub fn tag(mut self, tag: impl Into<String>) -> Self {
        self.tags.push(tag.into());
        self
    }

    /// Makes this item a container carrying a grid of the given spec.
    /// Container items cannot stack.
    pub fn container(mut self, spec: ContainerSpec) -> Self {
        self.container = Some(spec);
        self
    }

    /// The definition id.
    pub fn id(&self) -> &DefId {
        &self.id
    }

    /// The unrotated footprint.
    pub fn shape(&self) -> &Shape {
        &self.shape
    }

    /// Maximum units per stack.
    pub fn stack_limit(&self) -> u32 {
        self.max_stack
    }

    /// `true` if more than one unit fits in a stack.
    pub fn is_stackable(&self) -> bool {
        self.max_stack > 1
    }

    /// Weight of one unit.
    pub fn unit_weight(&self) -> u32 {
        self.weight
    }

    /// All tags.
    pub fn tags(&self) -> &[String] {
        &self.tags
    }

    /// Whether the definition carries `tag`.
    pub fn has_tag(&self, tag: &str) -> bool {
        self.tags.iter().any(|t| t == tag)
    }

    /// The grid this item carries, if it is a container.
    pub fn container_spec(&self) -> Option<&ContainerSpec> {
        self.container.as_ref()
    }
}

/// Why a definition was rejected by [`ItemRegistry::register`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RegistryError {
    /// A definition with this id already exists.
    Duplicate(DefId),
    /// `max_stack` is zero.
    ZeroMaxStack(DefId),
    /// A container item has `max_stack > 1`.
    StackableContainer(DefId),
    /// The item's container grid has a zero dimension.
    InvalidContainer(DefId),
    /// The shape is malformed (only possible for deserialized definitions).
    InvalidShape(DefId, ShapeError),
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RegistryError::Duplicate(id) => write!(f, "item definition {id} is already registered"),
            RegistryError::ZeroMaxStack(id) => write!(f, "item definition {id} has max_stack 0"),
            RegistryError::StackableContainer(id) => {
                write!(f, "container item {id} must have max_stack 1")
            }
            RegistryError::InvalidContainer(id) => {
                write!(f, "container grid of {id} has a zero dimension")
            }
            RegistryError::InvalidShape(id, e) => write!(f, "shape of {id} is invalid: {e}"),
        }
    }
}

impl std::error::Error for RegistryError {}

/// The set of known item definitions, shared (via `Arc`) by inventories.
///
/// Definitions can be added but never changed or removed, so items already in
/// an inventory always keep a valid footprint.
///
/// ```
/// use gridstash::{ItemDef, ItemRegistry};
///
/// let mut reg = ItemRegistry::new();
/// reg.register(ItemDef::new("medkit", 2, 2).weight(400)).unwrap();
/// assert!(reg.register(ItemDef::new("medkit", 1, 1)).is_err());
/// assert_eq!(reg.get("medkit").unwrap().unit_weight(), 400);
/// ```
#[derive(Clone, Debug, Default)]
pub struct ItemRegistry {
    defs: HashMap<DefId, ItemDef>,
}

impl ItemRegistry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds a registry from definitions, failing on the first invalid one.
    pub fn from_defs(defs: impl IntoIterator<Item = ItemDef>) -> Result<Self, RegistryError> {
        let mut reg = Self::new();
        for d in defs {
            reg.register(d)?;
        }
        Ok(reg)
    }

    /// Validates and adds a definition.
    pub fn register(&mut self, def: ItemDef) -> Result<(), RegistryError> {
        if self.defs.contains_key(&def.id) {
            return Err(RegistryError::Duplicate(def.id));
        }
        if let Err(e) = def.shape.validate() {
            return Err(RegistryError::InvalidShape(def.id, e));
        }
        if def.max_stack == 0 {
            return Err(RegistryError::ZeroMaxStack(def.id));
        }
        if let Some(spec) = &def.container {
            if def.max_stack > 1 {
                return Err(RegistryError::StackableContainer(def.id));
            }
            if spec.width == 0 || spec.height == 0 {
                return Err(RegistryError::InvalidContainer(def.id));
            }
        }
        self.defs.insert(def.id.clone(), def);
        Ok(())
    }

    /// Looks up a definition by id.
    pub fn get(&self, id: &str) -> Option<&ItemDef> {
        self.defs.get(id)
    }

    /// Whether a definition exists.
    pub fn contains(&self, id: &str) -> bool {
        self.defs.contains_key(id)
    }

    /// Iterates over all definitions in unspecified order.
    pub fn iter(&self) -> impl Iterator<Item = &ItemDef> {
        self.defs.values()
    }

    /// Number of definitions.
    pub fn len(&self) -> usize {
        self.defs.len()
    }

    /// `true` if there are no definitions.
    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }
}
