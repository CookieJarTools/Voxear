//! Terrain: the ground of a level as heights on a grid.
//!
//! A **Terrain** component on an Obj is a stretch of ground from the Obj's
//! position along +x and +z, as wide and long as its heights say. Its
//! heights are kept in tiles (see [`heights`]); the renderer draws them in
//! levels of detail ([`lod`]), physics stands things on them, and rays find
//! them ([`ray`]). Only the Obj's position places a terrain: it is not
//! turned or scaled, as ground is level with the world.
//!
//! This crate holds what a terrain is, with no GPU: the renderer, physics
//! and the engine each keep what they need of it, and see what changed by
//! the tiles' pointers.

pub mod blocks;
pub mod brush;
pub mod budget;
pub mod composite;
pub mod coord_hash;
pub mod dig;
pub mod endless;
pub mod erosion;
pub mod file;
pub mod generate;
pub mod grass;
pub mod heights;
pub mod import;
pub mod layers;
pub mod lod;
pub mod noise;
pub mod raster;
pub mod rivers;
pub mod ray;
pub mod runtime;
pub mod scatter;
pub mod surfaces;
pub mod workers;

use std::sync::Arc;

pub use budget::{MachineBudget, WorldBudget, WorldQuality};
pub use heights::{HeightTile, Heightmap, TILE_QUADS, TILE_SAMPLES};
pub use ray::GroundHit;
use voxear_core::math::Vec3;
use voxear_ecs::{Component, Entity, World};
use voxear_scene::{Destroying, Transform, WorldTransform};

/// A stretch of ground: its heights, its surfaces' shares, and how it is
/// drawn.
#[derive(Clone, Debug)]
pub struct Terrain {
    pub heights: Arc<Heightmap>,
    /// Each sample's surfaces and their shares (see `surfaces`); none for
    /// ground drawn with one material.
    pub weights: Option<Arc<surfaces::Weights>>,
    /// How thickly each kind of grass grows at each sample (see `grass`);
    /// none for a terrain without grass.
    pub grass: Option<Arc<grass::GrassMap>>,
    /// Its dug ground, voxels where it was dug (see `dig`); none where it
    /// has not been.
    pub dug: Option<Arc<dig::Excavation>>,
    /// Out to how far from the camera the ground is drawn at its finest, in
    /// metres; each coarser level is drawn out twice as far again.
    pub detail_distance: f32,
    /// Whether it casts shadows from the sun.
    pub cast_shadows: bool,
    /// For a terrain without end, the tile its heights start at, counted
    /// from its Obj along x and z either way (see `endless`); `None` for a
    /// terrain of a set size, whose heights start at its Obj.
    pub origin: Option<[i32; 2]>,
    /// The pictures and meshes' tops its stamp edits lay (see
    /// `runtime::Edit::Stamp`); none until one names any.
    pub stamps: Option<Arc<runtime::Stamps>>,
}

impl Component for Terrain {}

impl PartialEq for Terrain {
    fn eq(&self, other: &Self) -> bool {
        (Arc::ptr_eq(&self.heights, &other.heights) || self.heights == other.heights)
            && match (&self.weights, &other.weights) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
                (a, b) => a.is_none() && b.is_none(),
            }
            && match (&self.grass, &other.grass) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
                (a, b) => a.is_none() && b.is_none(),
            }
            && match (&self.dug, &other.dug) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
                (a, b) => a.is_none() && b.is_none(),
            }
            && self.detail_distance == other.detail_distance
            && self.cast_shadows == other.cast_shadows
            && self.origin == other.origin
    }
}

impl Terrain {
    pub const DEFAULT_DETAIL_DISTANCE: f32 = 80.0;

    pub fn new(heights: Heightmap) -> Self {
        Self {
            heights: Arc::new(heights),
            weights: None,
            grass: None,
            dug: None,
            detail_distance: Self::DEFAULT_DETAIL_DISTANCE,
            cast_shadows: true,
            origin: None,
            stamps: None,
        }
    }

    /// How far its heights' corner is from its Obj: none for a terrain of a
    /// set size; for one without end, its window's first tile's corner.
    pub fn offset(&self) -> Vec3 {
        let width = TILE_QUADS as f32 * self.heights.spacing();
        self.origin.map_or(Vec3::ZERO, |[x, z]| Vec3::new(x as f32 * width, 0.0, z as f32 * width))
    }
}

/// Where an Obj's terrain starts: its corner, at the Obj's position in the
/// world. A terrain without end's heights start where its window does,
/// `Terrain::offset` from there.
pub fn corner(transform: &Transform, placed: Option<&WorldTransform>) -> Vec3 {
    placed.map_or(transform.position, |world| world.0.w_axis.truncate())
}

/// The ground under a point: how high it is, which way it faces, the
/// terrain it is on, and which of its surfaces is most of it there (0 for
/// a terrain of one material).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ground {
    pub height: f32,
    pub normal: Vec3,
    pub terrain: Entity,
    pub surface: usize,
}

/// A terrain without end's far ring, its terrain's own ground coarser out
/// past its window (see `endless::far_file`): drawn where `near`'s ground
/// is not made, and nothing else. Nothing stands on it, it is not in
/// `terrains`, and it is the engine's own, made again from its terrain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FarGround {
    pub near: Entity,
}

impl Component for FarGround {}

/// Every terrain in `world`, with its heights' corner: its Obj's, or for
/// a terrain without end its window's. Far rings (`FarGround`) are left out:
/// they are only drawn (`terrains_drawn`).
pub fn terrains(world: &World) -> Vec<(Entity, &Terrain, Vec3)> {
    world
        .query_ref::<(Entity, &Terrain, &Transform, Option<&WorldTransform>)>()
        .without::<Destroying>()
        .without::<FarGround>()
        .into_iter()
        .map(|(entity, terrain, transform, placed)| (entity, terrain, corner(transform, placed) + terrain.offset()))
        .collect()
}

/// Every terrain in `world` that is drawn, far rings among them, with its
/// heights' corner.
pub fn terrains_drawn(world: &World) -> Vec<(Entity, &Terrain, Vec3)> {
    world
        .query_ref::<(Entity, &Terrain, &Transform, Option<&WorldTransform>)>()
        .without::<Destroying>()
        .into_iter()
        .map(|(entity, terrain, transform, placed)| (entity, terrain, corner(transform, placed) + terrain.offset()))
        .collect()
}

/// The ground at `(x, z)` in the world, on the first terrain that reaches
/// there and has no hole there.
pub fn ground_at(world: &World, x: f32, z: f32) -> Option<Ground> {
    terrains(world).into_iter().find_map(|(entity, terrain, corner)| {
        let (lx, lz) = (x - corner.x, z - corner.z);
        if !terrain.heights.contains(lx, lz) {
            return None;
        }
        let spacing = terrain.heights.spacing();
        let surface = terrain.weights.as_ref().map_or(0, |weights| weights.surface_at(spacing, lx, lz));
        // Where it is dug, the top of the dug ground; elsewhere in a hole, none.
        let (height, normal) = if terrain.heights.cut_at(lx, lz) {
            terrain.dug.as_ref()?.surface_at(&terrain.heights, lx, lz)?
        } else {
            (terrain.heights.height_at(lx, lz), terrain.heights.normal_at(lx, lz))
        };
        Some(Ground { height: corner.y + height, normal, terrain: entity, surface })
    })
}

/// The first place a ray from `origin` along `direction`, in a terrain's
/// own space, meets its ground within `max_distance`: its heights, through
/// their holes, or its dug ground, whichever is nearer.
pub fn raycast_terrain(terrain: &Terrain, origin: Vec3, direction: Vec3, max_distance: f32) -> Option<GroundHit> {
    let heights = ray::raycast(&terrain.heights, origin, direction, max_distance);
    let dug = terrain.dug.as_ref().and_then(|dug| dug.raycast(&terrain.heights, origin, direction, max_distance));
    match (heights, dug) {
        (Some(a), Some(b)) => Some(if a.distance <= b.distance { a } else { b }),
        (a, b) => a.or(b),
    }
}

/// The nearest place a ray in the world meets any terrain within
/// `max_distance`, in the world, and the terrain.
pub fn raycast(world: &World, origin: Vec3, direction: Vec3, max_distance: f32) -> Option<(Entity, GroundHit)> {
    terrains(world)
        .into_iter()
        .filter_map(|(entity, terrain, corner)| {
            let hit = raycast_terrain(terrain, origin - corner, direction, max_distance)?;
            Some((entity, GroundHit { point: hit.point + corner, ..hit }))
        })
        .min_by(|a, b| a.1.distance.total_cmp(&b.1.distance))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ground_is_found_under_a_point_and_along_a_ray_where_the_obj_put_it() {
        let mut world = World::new();
        let heights = Heightmap::from_fn(1, 1, 1.0, |x, _| x * 0.1);
        let at = Vec3::new(100.0, 5.0, -50.0);
        let entity = world.spawn((Terrain::new(heights), Transform::new(at, Default::default(), Vec3::ONE)));
        let ground = ground_at(&world, 110.0, -40.0).expect("ground");
        assert_eq!(ground.terrain, entity);
        assert!((ground.height - 6.0).abs() < 1e-4);
        assert!(ground_at(&world, 90.0, 0.0).is_none());
        let (hit_entity, hit) = raycast(&world, Vec3::new(110.0, 50.0, -40.0), Vec3::NEG_Y, 100.0).expect("a hit");
        assert_eq!(hit_entity, entity);
        assert!((hit.point.y - 6.0).abs() < 1e-3 && (hit.point.x - 110.0).abs() < 1e-3);
    }
}
