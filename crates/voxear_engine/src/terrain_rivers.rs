//! Water in the rivers, ponds and lakes a heightmap Terrain's generator
//! lays: where its topmost Generate layer's world generator runs rivers
//! down its ground (a Rivers node), the terrain's ground has their valleys
//! cut into it, and this fills them. Each river runs as a Stream along its
//! course, each spring's pool, pond and lake stands as a Pool, all worked
//! out from the generator's own points (`WorldGen::river_courses`), so on
//! a terrain without end its rivers run on without end, the same wherever
//! its window is.
//!
//! They are kept on Objs of their own under the Terrain, out of sight: with
//! no name, in no scene, never saved ([`TerrainRiverWater`]). The water
//! over the part of the terrain that is made is worked out again only when
//! that part moves, or the generator or the file changes. The terrain's
//! River Water setting (`TerrainFile::river_water`) turns it off.

use std::{collections::HashMap, sync::Arc};

use voxear_core::math::{Mat4, Vec3};
use voxear_ecs::{Component, Entity, World};
use voxear_render::{Pool, Stream};
use voxear_scene::{EditorOnly, Parent, Path, PathPoint, Transform, WorldTransform};
use voxear_terrain::{Terrain, generate::RiverCourses};

use crate::{Content, terrain::TerrainAsset};

/// One of the Streams or Pools filling a terrain's generated rivers and
/// lakes: the Terrain's Obj. The Obj it is on is the engine's own, under
/// the Terrain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerrainRiverWater {
    pub terrain: Entity,
}

impl Component for TerrainRiverWater {}

/// What a terrain's water was worked out for: its generator, where the
/// terrain's corner is in it, the part of it made, in metres from its Obj,
/// and where its Obj is.
#[derive(Clone, PartialEq)]
struct Made {
    generator: usize,
    position: [f32; 2],
    area: [[f32; 2]; 2],
    corner: [f32; 3],
}

/// Each terrain's water: what it was worked out for, and its Objs.
#[derive(Default)]
struct Waters(HashMap<Entity, (Made, Vec<Entity>)>);

/// Keeps every heightmap Terrain's generated rivers and lakes filled, as
/// the part of it that is made moves.
pub fn update(world: &mut World, content: &mut Content) {
    let mut waters = world.remove_resource::<Waters>().unwrap_or_default();
    let terrains: Vec<(Entity, TerrainAsset)> = world
        .query_ref::<(Entity, &TerrainAsset)>()
        .without::<voxear_scene::Destroying>()
        .into_iter()
        .map(|(entity, asset)| (entity, asset.clone()))
        .collect();
    let mut wanted: HashMap<Entity, Made> = HashMap::new();
    let mut generators = HashMap::new();
    for (entity, asset) in terrains {
        if !asset.file.river_water || world.get::<voxear_terrain::FarGround>(entity).is_some() {
            continue;
        }
        let (Some(generator), position) = content.terrain_climate(&asset.file) else { continue };
        if !generator.has_rivers() {
            continue;
        }
        let Some(terrain) = world.get::<Terrain>(entity) else { continue };
        let corner = voxear_terrain::corner(
            world.get::<Transform>(entity).copied().as_ref().unwrap_or(&Transform::IDENTITY),
            world.get::<WorldTransform>(entity),
        );
        let made = Made {
            generator: Arc::as_ptr(&generator) as usize,
            position,
            area: area_of(terrain),
            corner: corner.to_array(),
        };
        generators.insert(entity, generator);
        wanted.insert(entity, made);
    }
    // Those no longer wanting water, or wanting it over another part: their Objs gone.
    let stale: Vec<Entity> = waters
        .0
        .iter()
        .filter(|(entity, (made, _))| wanted.get(entity) != Some(made))
        .map(|(entity, _)| *entity)
        .collect();
    for entity in stale {
        if let Some((_, objs)) = waters.0.remove(&entity) {
            for obj in objs {
                world.despawn(obj);
            }
        }
    }
    for (entity, made) in wanted {
        if waters.0.contains_key(&entity) {
            continue;
        }
        let generator = &generators[&entity];
        let [low, high] = made.area;
        let at = |v: [f32; 2]| [v[0] + made.position[0], v[1] + made.position[1]];
        let courses = generator.river_courses(at(low), at(high));
        let corner = Vec3::from_array(made.corner) - Vec3::new(made.position[0], 0.0, made.position[1]);
        let objs = spawn(world, entity, corner, &courses);
        waters.0.insert(entity, (made, objs));
    }
    // An Obj of water nothing keeps any more, as after a terrain was copied: gone.
    let kept: Vec<Entity> = waters.0.values().flat_map(|(_, objs)| objs.iter().copied()).collect();
    let strays: Vec<Entity> = world
        .query_ref::<(Entity, &TerrainRiverWater)>()
        .into_iter()
        .map(|(entity, _)| entity)
        .filter(|entity| !kept.contains(entity))
        .collect();
    for stray in strays {
        world.despawn(stray);
    }
    world.insert_resource(waters);
}

/// The part of `terrain` that is made, in metres from its Obj along x and z:
/// all of it for a terrain of a set size, its window for one without end.
fn area_of(terrain: &Terrain) -> [[f32; 2]; 2] {
    let heights = &terrain.heights;
    let width = voxear_terrain::TILE_QUADS as f32 * heights.spacing();
    let first = terrain.origin.unwrap_or([0, 0]);
    let low = [first[0] as f32 * width, first[1] as f32 * width];
    let size = heights.size();
    [low, [low[0] + size[0], low[1] + size[1]]]
}

/// Spawns a Stream along each of `courses`' rivers and a Pool over each of
/// its still waters, under `terrain`, the generator's world's origin at
/// `origin`: the Objs.
fn spawn(world: &mut World, terrain: Entity, origin: Vec3, courses: &RiverCourses) -> Vec<Entity> {
    let mut objs = Vec::new();
    // Each placed under the terrain: its own place measured from the terrain's.
    let parent = world
        .get::<WorldTransform>(terrain)
        .map(|placed| placed.0)
        .or_else(|| world.get::<Transform>(terrain).map(Transform::matrix));
    let to_parent = parent.unwrap_or(Mat4::IDENTITY).inverse();
    let mut add = |world: &mut World, at: Vec3, extra: &mut dyn FnMut(&mut World, Entity)| {
        let marker = TerrainRiverWater { terrain };
        let placed = WorldTransform(Mat4::from_translation(at));
        let (scale, rotation, local) = (to_parent * Mat4::from_translation(at)).to_scale_rotation_translation();
        let transform = Transform::new(local, rotation, scale);
        let obj = world.spawn((transform, placed, Parent(terrain), EditorOnly, marker));
        extra(world, obj);
        objs.push(obj);
    };
    for river in &courses.rivers {
        let Some(start) = river.points.first() else { continue };
        let start = origin + Vec3::from_array(start.at);
        let points: Vec<PathPoint> = river
            .points
            .iter()
            .map(|point| PathPoint {
                position: (origin + Vec3::from_array(point.at) - start).to_array(),
                width: point.width,
            })
            .collect();
        let depth = river.points.iter().map(|point| point.depth).fold(0.2, f32::max);
        let path = Path { points, closed: false };
        add(world, start, &mut |world, obj| {
            world.insert(obj, (Stream { depth, ..Stream::default() }, path.clone()));
        });
    }
    for still in courses.pools.iter().chain(&courses.lakes) {
        let at = origin + Vec3::from_array(still.at);
        let pool = Pool { size: [still.reach * 2.0, still.reach * 2.0], depth: still.depth, ..Pool::default() };
        add(world, at, &mut |world, obj| {
            world.insert(obj, pool);
        });
    }
    objs
}

/// The Objs holding terrain `terrain`'s rivers' and lakes' water.
pub fn water_of(world: &World, terrain: Entity) -> Vec<Entity> {
    let mut objs: Vec<Entity> = world
        .query_ref::<(Entity, &TerrainRiverWater)>()
        .into_iter()
        .filter(|(_, water)| water.terrain == terrain)
        .map(|(entity, _)| entity)
        .collect();
    objs.sort_unstable();
    objs
}
