//! The floating origin: where the world's middle is, measured from the
//! level's own.
//!
//! An f32 position is exact to a step that grows with its distance from
//! the middle: a twentieth of a millimetre a kilometre out, a millimetre at
//! 10 km, 6 cm at 1000 km. So in a world without end the engine now and
//! then moves everything back towards the middle by whole metres, keeping
//! the camera near it ([`move_objs`] for the Objs; the engine moves physics,
//! sound and drawing with them). [`WorldOrigin`] keeps where the middle has
//! got to, so a position from the level's real middle is always its local
//! one plus the origin, in f64.
//!
//! Each dimension has a middle of its own ([`DimensionOrigins`]): a move
//! moves only the Objs of the dimension the viewer is in
//! ([`move_dimension`]), so a dimension's positions are its own coordinates
//! until a viewer in it goes far enough to move its middle. [`WorldOrigin`]
//! is the middle of the dimension the game is seen from.

use std::collections::HashMap;

use voxear_core::math::{DVec3, I64Vec3, IVec3, Vec3};
use voxear_ecs::{Entity, World};

use crate::{CurrentDimension, DimensionId, Parent, Transform, WorldTransform, dimension_of};

/// Where the world's middle is from the level's real middle, in whole
/// metres: a position in the world plus this is the same position from the
/// level's middle. Zero until the world first moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorldOrigin(pub I64Vec3);

impl WorldOrigin {
    /// The world's origin, zero in a world that has never moved.
    pub fn of(world: &World) -> Self {
        world.resource::<WorldOrigin>().copied().unwrap_or_default()
    }

    /// A position in the world, measured from the level's real middle.
    pub fn to_level(self, at: Vec3) -> DVec3 {
        at.as_dvec3() + self.0.as_dvec3()
    }

    /// A position from the level's real middle, in the world as it is now.
    pub fn from_level(self, at: DVec3) -> Vec3 {
        (at - self.0.as_dvec3()).as_vec3()
    }

    /// Whether the world has moved from the level's middle at all.
    pub fn is_moved(self) -> bool {
        self.0 != I64Vec3::ZERO
    }

    /// Where `dimension`'s middle is from its own: zero until a viewer in it
    /// moved it. For the dimension the game is seen from, [`WorldOrigin::of`].
    pub fn in_dimension(world: &World, dimension: DimensionId) -> Self {
        if dimension == CurrentDimension::of(world) {
            return Self::of(world);
        }
        let kept = world.resource::<DimensionOrigins>().and_then(|origins| origins.0.get(&dimension).copied());
        kept.map(Self).unwrap_or_default()
    }
}

/// Where each dimension's middle is from its own, as [`WorldOrigin`] is for
/// the one the game is seen from: those never moved are left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DimensionOrigins(pub HashMap<DimensionId, I64Vec3>);

/// Makes `dimension` the one the game is seen from, and [`WorldOrigin`] its
/// middle, keeping the middle of the one it was seen from: nothing moves.
pub fn see_from(world: &mut World, dimension: DimensionId) {
    let (was, left) = (CurrentDimension::of(world), WorldOrigin::of(world));
    let mut origins = world.remove_resource::<DimensionOrigins>().unwrap_or_default();
    origins.0.insert(was, left.0);
    let origin = WorldOrigin(origins.0.get(&dimension).copied().unwrap_or_default());
    world.insert_resource(origins);
    world.insert_resource(CurrentDimension(dimension));
    world.insert_resource(origin);
}

/// Forgets where `dimension`'s middle was, as it is let go: made again, its
/// Objs are where its file puts them.
pub fn forget_dimension(world: &mut World, dimension: DimensionId) {
    if let Some(origins) = world.resource_mut::<DimensionOrigins>() {
        origins.0.remove(&dimension);
    }
}

/// Each root Obj's place from the level's middle as it was put at the last
/// move, and where that put it. One still there when the world moves again
/// is put from its place, exactly, not from its f32 position, which loses
/// its smallest steps each time it is moved far from the middle.
#[derive(Default)]
struct Places(HashMap<Entity, (DVec3, Vec3)>);

/// Moves every Obj by `by` whole metres, so the world's middle moves the
/// other way, and gives the new [`WorldOrigin`], kept in `world` too. Only
/// root Objs' transforms change, children being relative to them; each
/// `WorldTransform` moves with them, for what reads them before they are
/// worked out again.
pub fn move_objs(world: &mut World, by: IVec3) -> WorldOrigin {
    move_objs_of(world, by, None)
}

/// Moves the Objs of `dimension` alone by `by` whole metres, so its middle
/// moves the other way, and gives its new origin, kept in
/// [`DimensionOrigins`], and as the [`WorldOrigin`] too where the game is
/// seen from it. Every other dimension stays as it is.
pub fn move_dimension(world: &mut World, by: IVec3, dimension: DimensionId) -> WorldOrigin {
    move_objs_of(world, by, Some(dimension))
}

fn move_objs_of(world: &mut World, by: IVec3, only: Option<DimensionId>) -> WorldOrigin {
    let seen = CurrentDimension::of(world);
    let was = match only {
        Some(dimension) => WorldOrigin::in_dimension(world, dimension),
        None => WorldOrigin::of(world),
    };
    let now = WorldOrigin(was.0 - by.as_i64vec3());
    let mut places = world.remove_resource::<Places>().unwrap_or_default();
    places.0.retain(|entity, _| world.is_alive(*entity));
    let within = |world: &World, entity: Entity| only.is_none_or(|dimension| dimension_of(world, entity) == dimension);
    let roots: Vec<Entity> = world
        .query_ref::<(Entity, &Transform, Option<&Parent>)>()
        .into_iter()
        .filter(|(_, _, parent)| parent.is_none_or(|parent| !world.has::<Transform>(parent.0)))
        .map(|(entity, ..)| entity)
        .filter(|&entity| within(world, entity))
        .collect();
    for entity in roots {
        let Some(transform) = world.get_mut::<Transform>(entity) else { continue };
        let level = match places.0.get(&entity) {
            Some(&(level, put)) if put == transform.position => level,
            _ => was.to_level(transform.position),
        };
        transform.position = now.from_level(level);
        places.0.insert(entity, (level, transform.position));
    }
    let moved = by.as_vec3();
    let placed: Vec<Entity> = world
        .query_ref::<(Entity, &WorldTransform)>()
        .into_iter()
        .map(|(entity, _)| entity)
        .filter(|&entity| within(world, entity))
        .collect();
    for entity in placed {
        if let Some(placed) = world.get_mut::<WorldTransform>(entity) {
            placed.0.w_axis += moved.extend(0.0);
        }
    }
    world.insert_resource(places);
    match only {
        Some(dimension) => {
            let mut origins = world.remove_resource::<DimensionOrigins>().unwrap_or_default();
            origins.0.insert(dimension, now.0);
            world.insert_resource(origins);
            if dimension == seen {
                world.insert_resource(now);
            }
        }
        // Every dimension moved alike: each one's middle with it.
        None => {
            let mut origins = world.remove_resource::<DimensionOrigins>().unwrap_or_default();
            for origin in origins.0.values_mut() {
                *origin -= by.as_i64vec3();
            }
            origins.0.insert(seen, now.0);
            world.insert_resource(origins);
            world.insert_resource(now);
        }
    }
    now
}

/// Puts a root Obj at `level`, a position from the level's real middle,
/// wherever the world's middle has got to, as a scene loaded after the world
/// moved places its Objs. Its place is kept exactly for later moves.
pub fn place_at_level(world: &mut World, entity: Entity, level: DVec3) {
    place_in_dimension(world, entity, level, CurrentDimension::of(world));
}

/// Puts a root Obj of `dimension` at `place`, a position from that
/// dimension's own middle, wherever its middle has got to.
pub fn place_in_dimension(world: &mut World, entity: Entity, level: DVec3, dimension: DimensionId) {
    let at = WorldOrigin::in_dimension(world, dimension).from_level(level);
    let Some(transform) = world.get_mut::<Transform>(entity) else { return };
    transform.position = at;
    match world.resource_mut::<Places>() {
        Some(places) => {
            places.0.insert(entity, (level, at));
        }
        None => world.insert_resource(Places(HashMap::from([(entity, (level, at))]))),
    }
}

#[cfg(test)]
mod tests {
    use voxear_core::math::{Quat, Vec3};

    use super::*;

    #[test]
    fn roots_move_and_children_follow() {
        let mut world = World::new();
        let root = world.spawn(Transform::new(Vec3::new(2100.0, 5.0, 0.0), Quat::IDENTITY, Vec3::ONE));
        let child = world.spawn((Transform::from_position(Vec3::X), Parent(root)));
        crate::propagate_transforms(&mut world);

        let origin = move_objs(&mut world, IVec3::new(-2048, 0, 0));
        assert_eq!(origin, WorldOrigin(I64Vec3::new(2048, 0, 0)));
        assert_eq!(world.get::<Transform>(root).unwrap().position, Vec3::new(52.0, 5.0, 0.0));
        assert_eq!(world.get::<Transform>(child).unwrap().position, Vec3::X);
        // Moved with the root, before the transforms are worked out again.
        assert_eq!(world.get::<WorldTransform>(child).unwrap().0.w_axis.truncate(), Vec3::new(53.0, 5.0, 0.0));
        assert_eq!(origin.to_level(Vec3::new(52.0, 5.0, 0.0)), DVec3::new(2100.0, 5.0, 0.0));
    }

    #[test]
    fn a_dimension_moved_moves_only_its_own_objs_and_keeps_its_own_middle() {
        let mut world = World::new();
        let here = world.spawn(Transform::from_position(Vec3::new(2100.0, 0.0, 0.0)));
        let there = world.spawn(Transform::from_position(Vec3::new(5.0, 1.0, 5.0)));
        crate::set_dimension(&mut world, there, DimensionId(3));
        // Seen from the level, its middle moves; the other dimension's Obj stays at its own coordinates.
        move_dimension(&mut world, IVec3::new(-2048, 0, 0), DimensionId::LEVEL);
        assert_eq!(world.get::<Transform>(here).unwrap().position, Vec3::new(52.0, 0.0, 0.0));
        assert_eq!(world.get::<Transform>(there).unwrap().position, Vec3::new(5.0, 1.0, 5.0));
        assert_eq!(WorldOrigin::of(&world), WorldOrigin(I64Vec3::new(2048, 0, 0)));
        assert_eq!(WorldOrigin::in_dimension(&world, DimensionId(3)), WorldOrigin::default());
        // Seen from the other dimension, its own middle is the world's, and a move there leaves the level alone.
        see_from(&mut world, DimensionId(3));
        assert_eq!(WorldOrigin::of(&world), WorldOrigin::default());
        move_dimension(&mut world, IVec3::new(0, 0, 1024), DimensionId(3));
        assert_eq!(world.get::<Transform>(there).unwrap().position, Vec3::new(5.0, 1.0, 1029.0));
        assert_eq!(world.get::<Transform>(here).unwrap().position, Vec3::new(52.0, 0.0, 0.0));
        assert_eq!(WorldOrigin::of(&world), WorldOrigin(I64Vec3::new(0, 0, -1024)));
        assert_eq!(WorldOrigin::in_dimension(&world, DimensionId::LEVEL), WorldOrigin(I64Vec3::new(2048, 0, 0)));
        // Seen from the level again, its middle is the world's; and the other dimension, let go, forgets its own.
        see_from(&mut world, DimensionId::LEVEL);
        assert_eq!(WorldOrigin::of(&world), WorldOrigin(I64Vec3::new(2048, 0, 0)));
        assert_eq!(WorldOrigin::in_dimension(&world, DimensionId(3)), WorldOrigin(I64Vec3::new(0, 0, -1024)));
        forget_dimension(&mut world, DimensionId(3));
        assert_eq!(WorldOrigin::in_dimension(&world, DimensionId(3)), WorldOrigin::default());
    }

    #[test]
    fn an_obj_left_far_behind_comes_back_exactly() {
        let mut world = World::new();
        let start = Vec3::new(0.3, 1.7, -0.9);
        let prop = world.spawn(Transform::from_position(start));
        // Out 100 km a step at a time, where its f32 position loses its smallest steps, and back.
        for _ in 0..100 {
            move_objs(&mut world, IVec3::new(-1024, 0, 1024));
        }
        assert!(world.get::<Transform>(prop).unwrap().position.x < -100_000.0);
        for _ in 0..100 {
            move_objs(&mut world, IVec3::new(1024, 0, -1024));
        }
        assert_eq!(world.get::<Transform>(prop).unwrap().position, start);
        assert_eq!(WorldOrigin::of(&world), WorldOrigin::default());
    }

    #[test]
    fn an_obj_moved_between_moves_keeps_where_it_was_moved_to() {
        let mut world = World::new();
        let walker = world.spawn(Transform::IDENTITY);
        move_objs(&mut world, IVec3::new(-1024, 0, 0));
        world.get_mut::<Transform>(walker).unwrap().position.x = 10.0;
        move_objs(&mut world, IVec3::new(1024, 0, 0));
        assert_eq!(world.get::<Transform>(walker).unwrap().position.x, 1034.0);
    }

    #[test]
    fn an_obj_placed_after_a_move_is_placed_from_the_level_middle() {
        let mut world = World::new();
        move_objs(&mut world, IVec3::new(-100 * 1024, 0, 0));
        let late = world.spawn(Transform::IDENTITY);
        place_at_level(&mut world, late, DVec3::new(102_400.25, 0.0, 0.0));
        assert_eq!(world.get::<Transform>(late).unwrap().position.x, 0.25);
        move_objs(&mut world, IVec3::new(100 * 1024, 0, 0));
        assert_eq!(world.get::<Transform>(late).unwrap().position.x, 102_400.25);
    }
}
