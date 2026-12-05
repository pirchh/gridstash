//! Optional Bevy integration (requires the `bevy` feature).
//!
//! * [`GridInventory<T>`]: a component wrapping an [`Inventory<T>`].
//! * [`InventoryChanged`]: a Bevy message carrying one [`enum@Event`] and the
//!   entity whose inventory produced it.
//! * [`GridstashPlugin<T>`]: registers the message and, in `PostUpdate`,
//!   drains every `GridInventory<T>`'s events into `InventoryChanged`
//!   messages, so UI systems can react with a `MessageReader`.
//!
//! The plugin is deliberately thin: game rules, input handling and UI stay in
//! your code. Add one plugin per data type `T` you use.
//!
//! ```
//! use bevy::prelude::*;
//! use gridstash::bevy_plugin::{GridInventory, GridstashPlugin, InventoryChanged};
//! use gridstash::*;
//!
//! fn log_changes(mut changes: MessageReader<InventoryChanged>) {
//!     for change in changes.read() {
//!         println!("{:?}: {:?}", change.entity, change.event);
//!     }
//! }
//!
//! let registry = ItemRegistry::from_defs([ItemDef::new("apple", 1, 1).max_stack(10)]).unwrap();
//! let mut inv: Inventory = Inventory::new(registry);
//! let pockets = inv.create_container(ContainerSpec::new(4, 1));
//!
//! let mut app = App::new();
//! app.add_plugins(GridstashPlugin::<()>::default())
//!     .add_systems(Update, log_changes);
//! let player = app.world_mut().spawn(GridInventory(inv)).id();
//!
//! // Mutate through the component; events reach readers after PostUpdate.
//! app.world_mut()
//!     .get_mut::<GridInventory>(player)
//!     .unwrap()
//!     .add(pockets, ItemStack::new("apple", 3), AutoPlace::FIRST_FIT)
//!     .unwrap();
//! app.update();
//! ```

use core::marker::PhantomData;
use core::ops::{Deref, DerefMut};

use bevy::prelude::*;

use crate::event::Event;
use crate::inventory::Inventory;

/// Component holding an inventory. Derefs to [`Inventory<T>`].
#[derive(Component, Debug, Clone)]
pub struct GridInventory<T: Send + Sync + 'static = ()>(pub Inventory<T>);

impl<T: Send + Sync + 'static> Deref for GridInventory<T> {
    type Target = Inventory<T>;
    fn deref(&self) -> &Inventory<T> {
        &self.0
    }
}

impl<T: Send + Sync + 'static> DerefMut for GridInventory<T> {
    fn deref_mut(&mut self) -> &mut Inventory<T> {
        &mut self.0
    }
}

/// One inventory change, tagged with the entity owning the inventory.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct InventoryChanged {
    /// Entity with the [`GridInventory`] component.
    pub entity: Entity,
    /// What changed.
    pub event: Event,
}

/// Registers [`InventoryChanged`] and forwards the events of every
/// [`GridInventory<T>`] each frame (in `PostUpdate`).
pub struct GridstashPlugin<T>(PhantomData<fn() -> T>);

impl<T> Default for GridstashPlugin<T> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<T: Send + Sync + 'static> Plugin for GridstashPlugin<T> {
    fn build(&self, app: &mut App) {
        app.add_message::<InventoryChanged>()
            .add_systems(PostUpdate, forward_inventory_events::<T>);
    }
}

/// The system added by [`GridstashPlugin`]: drains inventory events into
/// [`InventoryChanged`] messages without triggering change detection.
pub fn forward_inventory_events<T: Send + Sync + 'static>(
    mut inventories: Query<(Entity, &mut GridInventory<T>)>,
    mut out: MessageWriter<InventoryChanged>,
) {
    for (entity, mut inv) in &mut inventories {
        if inv.events().is_empty() {
            continue;
        }
        for event in inv.bypass_change_detection().drain_events() {
            out.write(InventoryChanged { entity, event });
        }
    }
}
