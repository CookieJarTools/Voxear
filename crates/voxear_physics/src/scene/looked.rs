//! Which colliders a step looks at again. A level holds thousands of still
//! colliders, furniture and loot, and reading each one's place, layer and
//! shape every step cost more than the step itself. The world marks each
//! chunk of Objs with the change tick it was last written at, so a step
//! looks again only at the colliders whose own components were written
//! since the last step, those under an Obj that moved, was switched or was
//! given another parent, those with a Rigidbody, and those still waiting for
//! a body. The first step looks at all of them.

use voxear_ecs::{EntityMap, EntitySet};
use voxear_scene::{OffComponents, Switch, is_on};

use super::*;

/// What the last step's look at the colliders found.
#[derive(Default)]
pub(super) struct Looked {
    /// The world's change tick the last step looked at the colliders by; 0 before the first step.
    pub(super) tick: u32,
    /// How many colliders there were.
    colliders: usize,
    /// The Objs above each collider, nearest first.
    above: EntityMap<Vec<Entity>>,
    /// The colliders under each Obj above one.
    under: EntityMap<EntitySet>,
    /// Colliders looked at every step: those with a Rigidbody, which physics or a script moves, and those
    /// without a body yet, such as a mesh collider waiting for its mesh.
    always: EntitySet,
}

/// The Objs above `entity`, nearest first.
fn above_of(world: &World, entity: Entity) -> Vec<Entity> {
    let mut above = Vec::new();
    let mut at = world.get::<Parent>(entity).map(|parent| parent.0);
    while let Some(obj) = at
        && above.len() < 256
    {
        above.push(obj);
        at = world.get::<Parent>(obj).map(|parent| parent.0);
    }
    above
}

/// Whether a collider's Obj keeps a body: not being destroyed, and the collider and its Obj switched on.
fn live(world: &World, entity: Entity) -> bool {
    world.has::<Collider>(entity) && !world.has::<Destroying>(entity) && is_on(world, entity, Switch::Collider)
}

/// Every Obj in a chunk where `T` was written after `since`.
fn written<T: Component>(world: &World, since: u32, into: &mut EntitySet) {
    into.extend(world.query_ref::<Entity>().with::<T>().changed::<T>(since));
}

impl Looked {
    /// Notes the Objs above `collider`, as they are now.
    fn place(&mut self, world: &World, collider: Entity) {
        self.forget(collider);
        let above = above_of(world, collider);
        for obj in &above {
            self.under.entry(*obj).or_default().insert(collider);
        }
        if !above.is_empty() {
            self.above.insert(collider, above);
        }
    }

    fn forget(&mut self, collider: Entity) {
        for obj in self.above.remove(&collider).unwrap_or_default() {
            if let Some(under) = self.under.get_mut(&obj) {
                under.remove(&collider);
                if under.is_empty() {
                    self.under.remove(&obj);
                }
            }
        }
    }
}

impl PhysicsScene {
    /// Brings each collider's body to its Obj, looking only at the colliders that may have changed since the
    /// last step (all of them where `all`), and takes away the bodies of colliders gone or switched off.
    pub(super) fn sync_colliders(&mut self, world: &World, dt: f32, all: bool) {
        let mut looked = std::mem::take(&mut self.looked);
        let colliders = world.query_ref::<&Collider>().count();
        let since = looked.tick;
        let all = all || since == 0;
        let some_gone = all || colliders != looked.colliders || {
            let mut written_colliders = EntitySet::default();
            written::<Collider>(world, since, &mut written_colliders);
            !written_colliders.is_empty()
        };
        looked.colliders = colliders;

        // Bodies whose collider is gone, or switched off, or whose Obj is.
        if some_gone {
            let gone: Vec<Entity> = (self.bodies.keys().copied()).filter(|entity| !live(world, *entity)).collect();
            for entity in gone {
                self.remove(entity);
                self.forget(entity);
                looked.forget(entity);
                looked.always.remove(&entity);
            }
            looked.always.retain(|entity| world.has::<Collider>(*entity));
            let dead: Vec<Entity> =
                looked.above.keys().copied().filter(|entity| !world.has::<Collider>(*entity)).collect();
            for entity in dead {
                looked.forget(entity);
            }
        }

        let mut look: EntitySet = EntitySet::default();
        if all {
            looked.above.clear();
            looked.under.clear();
            look.extend(world.query_ref::<Entity>().with::<Collider>());
            for collider in &look {
                looked.place(world, *collider);
            }
        } else {
            // Objs given another parent: they and every collider under them may hang from other Objs now.
            let mut reparented = EntitySet::default();
            written::<Parent>(world, since, &mut reparented);
            let mut placed: Vec<Entity> = Vec::new();
            for obj in &reparented {
                if world.has::<Collider>(*obj) {
                    placed.push(*obj);
                }
                placed.extend(looked.under.get(obj).into_iter().flatten().copied());
            }
            for collider in placed {
                looked.place(world, collider);
                look.insert(collider);
            }

            // Objs moved, switched or put in another dimension, and every collider under them.
            let mut moved = reparented;
            written::<Transform>(world, since, &mut moved);
            written::<voxear_scene::InDimension>(world, since, &mut moved);
            for obj in &moved {
                if world.has::<Collider>(*obj) {
                    look.insert(*obj);
                }
                look.extend(looked.under.get(obj).into_iter().flatten().copied());
            }

            // Colliders whose own collider, body, layer, shape or switches were written.
            let mut own = EntitySet::default();
            written::<Collider>(world, since, &mut own);
            written::<Rigidbody>(world, since, &mut own);
            written::<Layer>(world, since, &mut own);
            written::<ColliderMesh>(world, since, &mut own);
            written::<ColliderBoxes>(world, since, &mut own);
            written::<OffComponents>(world, since, &mut own);
            for obj in own {
                if world.has::<Collider>(obj) {
                    look.insert(obj);
                    // A collider just made has not been placed yet.
                    if !looked.above.contains_key(&obj) {
                        looked.place(world, obj);
                    }
                }
            }
            look.extend(looked.always.iter().copied());
        }

        // In the order of the Objs, so bodies are made in the same order on every machine.
        let mut look: Vec<Entity> = look.into_iter().collect();
        look.sort_unstable_by_key(|entity| entity.to_bits());
        for entity in look {
            let Some(collider) = world.get::<Collider>(entity).copied() else {
                looked.always.remove(&entity);
                continue;
            };
            if !live(world, entity) {
                if self.bodies.contains_key(&entity) {
                    self.remove(entity);
                    self.forget(entity);
                }
                looked.always.remove(&entity);
                continue;
            }
            self.sync_body(world, entity, collider, dt);
            let moving = world.has::<Rigidbody>(entity);
            match moving || !self.bodies.contains_key(&entity) {
                true => looked.always.insert(entity),
                false => looked.always.remove(&entity),
            };
        }
        self.looked = looked;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    fn world() -> World {
        let mut world = World::new();
        voxear_scene::register_obj_components(&mut world);
        world
    }

    fn place(physics: &PhysicsScene, entity: Entity) -> Option<Vec3> {
        physics.body(entity).map(|body| physics.world().transform(body).0)
    }

    #[test]
    fn still_colliders_are_kept_and_a_collider_under_a_moved_grandparent_follows_it() {
        let mut world = world();
        let town = world.spawn((Transform::from_position(Vec3::new(10.0, 0.0, 0.0)),));
        let house = world.spawn((Transform::from_position(Vec3::new(0.0, 0.0, 5.0)), Parent(town)));
        let wall =
            world.spawn((Transform::from_position(Vec3::new(0.0, 1.0, 0.0)), Parent(house), Collider::default()));
        let chairs: Vec<Entity> = (0..50)
            .map(|x| world.spawn((Transform::from_position(Vec3::new(x as f32, 0.0, 0.0)), Collider::default())))
            .collect();
        let mut physics = PhysicsScene::new();
        for _ in 0..3 {
            physics.step(&mut world, DT);
        }
        assert!(physics.looked.always.is_empty(), "still colliders are not looked at every step");
        assert_eq!(place(&physics, wall), Some(Vec3::new(10.0, 1.0, 5.0)));
        let body = physics.body(wall);

        world.get_mut::<Transform>(town).unwrap().position = Vec3::new(30.0, 0.0, 0.0);
        physics.step(&mut world, DT);
        assert_eq!(place(&physics, wall), Some(Vec3::new(30.0, 1.0, 5.0)), "carried with the Obj two above it");
        assert_eq!(physics.body(wall), body, "moved, not made again");
        assert_eq!(place(&physics, chairs[7]), Some(Vec3::new(7.0, 0.0, 0.0)));
    }

    #[test]
    fn a_collider_given_another_parent_follows_its_new_one() {
        let mut world = world();
        let cart = world.spawn((Transform::from_position(Vec3::new(5.0, 0.0, 0.0)),));
        let crate_ = world.spawn((Transform::from_position(Vec3::new(0.0, 0.0, 0.0)), Collider::default()));
        let mut physics = PhysicsScene::new();
        physics.step(&mut world, DT);
        world.insert(crate_, Parent(cart));
        physics.step(&mut world, DT);
        assert_eq!(place(&physics, crate_), Some(Vec3::new(5.0, 0.0, 0.0)), "put on the cart");
        world.get_mut::<Transform>(cart).unwrap().position = Vec3::new(9.0, 0.0, 0.0);
        physics.step(&mut world, DT);
        assert_eq!(place(&physics, crate_), Some(Vec3::new(9.0, 0.0, 0.0)), "moving with the cart");
    }

    #[test]
    fn a_collider_whose_obj_above_is_switched_off_loses_its_body_until_it_is_back() {
        let mut world = world();
        let room = world.spawn((Transform::IDENTITY,));
        let table = world.spawn((Transform::from_position(Vec3::Y), Parent(room), Collider::default()));
        let mut physics = PhysicsScene::new();
        physics.step(&mut world, DT);
        assert!(physics.body(table).is_some());
        voxear_scene::set_active(&mut world, room, false);
        physics.step(&mut world, DT);
        assert!(physics.body(table).is_none(), "off with the room");
        voxear_scene::set_active(&mut world, room, true);
        physics.step(&mut world, DT);
        assert_eq!(place(&physics, table), Some(Vec3::Y), "back with it");
    }

    #[test]
    fn colliders_added_and_taken_away_between_steps_gain_and_lose_bodies() {
        let mut world = world();
        let first = world.spawn((Transform::IDENTITY, Collider::default()));
        let last = world.spawn((Transform::from_position(Vec3::X), Collider::default()));
        let mut physics = PhysicsScene::new();
        physics.step(&mut world, DT);
        // The last of its chunk goes: nothing else moves in the chunk to mark it.
        world.despawn(last);
        physics.step(&mut world, DT);
        assert!(physics.body(last).is_none() && physics.body(first).is_some());
        let later = world.spawn((Transform::from_position(Vec3::Z),));
        physics.step(&mut world, DT);
        world.insert(later, Collider::default());
        physics.step(&mut world, DT);
        assert_eq!(place(&physics, later), Some(Vec3::Z));
        world.insert(later, Destroying);
        physics.step(&mut world, DT);
        assert!(physics.body(later).is_none(), "being destroyed");
    }
}
