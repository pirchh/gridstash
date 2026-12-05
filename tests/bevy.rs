#![cfg(feature = "bevy")]

mod common;

use bevy::ecs::message::Messages;
use bevy::prelude::*;
use gridstash::bevy_plugin::{GridInventory, GridstashPlugin, InventoryChanged};
use gridstash::*;

#[derive(Resource, Default)]
struct Seen(Vec<InventoryChanged>);

fn collect(mut reader: MessageReader<InventoryChanged>, mut seen: ResMut<Seen>) {
    seen.0.extend(reader.read().cloned());
}

#[test]
fn plugin_forwards_events_as_messages() {
    let mut inv: Inventory = Inventory::new(common::registry());
    let stash = inv.create_container(ContainerSpec::new(4, 4));
    inv.clear_events();

    let mut app = App::new();
    app.add_plugins(GridstashPlugin::<()>::default())
        .init_resource::<Seen>()
        .add_systems(Last, collect);
    let player = app.world_mut().spawn(GridInventory(inv)).id();

    let id = app
        .world_mut()
        .get_mut::<GridInventory>(player)
        .unwrap()
        .insert(stash, ItemStack::new("ammo", 10), (1, 1), Rotation::R0)
        .unwrap();
    app.update();

    let seen = &app.world().resource::<Seen>().0;
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].entity, player);
    assert!(matches!(seen[0].event, gridstash::Event::Added { item, count: 10, .. } if item == id));
    // The component's buffer was drained.
    assert!(
        app.world()
            .get::<GridInventory>(player)
            .unwrap()
            .events()
            .is_empty()
    );

    // Nothing new: no messages.
    app.update();
    assert_eq!(app.world().resource::<Seen>().0.len(), 1);
    assert!(
        app.world()
            .resource::<Messages<InventoryChanged>>()
            .iter_current_update_messages()
            .next()
            .is_none()
    );
}
