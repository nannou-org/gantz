use bevy_ecs::entity::Entity;

mod plugin_order;

pub(crate) fn entities(n: usize) -> Vec<Entity> {
    let mut world = bevy_ecs::world::World::new();
    (0..n).map(|_| world.spawn_empty().id()).collect()
}
