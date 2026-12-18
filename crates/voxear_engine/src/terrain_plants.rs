//! Plants a heightmap Terrain grows by rule: a Foliage on a Terrain's Obj
//! or under it, with a `grow` section (see `scene_file::GrowData`), has its
//! plants scattered over the terrain's ground where its surfaces, heights, slopes and climate
//! suit them, a tile at a time round where the terrain is seen from (see
//! `voxear_terrain::scatter`). The rule is the one a Foliage under a Block
//! World grows by (`grown_plants`); on a terrain, it names the surfaces its
//! plants stand on in place of blocks.
//!
//! Each tile's plants are kept on an Obj of their own under the Terrain,
//! out of sight: with no name, in no scene, never saved
//! ([`TerrainPlantTile`]). It draws with the Foliage's mesh, material and
//! distances and collides with its trunks, as the Foliage's own plants do.
//! Only tiles within the Foliage's draw distance have plants, a few tiles a
//! tick, nearest first. A tile's plants are scattered again only when its
//! ground does, its heights or its surfaces' shares, or the rule changes: a
//! terrain without end moving its window keeps the tiles still in it. A
//! plant a script takes away stays gone, its tile coming and going, while
//! the tile's ground is as it was.

use std::{collections::HashMap, sync::Arc};

use voxear_ecs::{Component, Entity, World};
use voxear_scene::{
    Destroying, EditorOnly, Parent, Plant, PlantSet, Plants, Switch, Switched, Transform, WorldTransform,
};
use voxear_terrain::{Terrain, scatter};

use crate::{Content, grown_plants::Look, scene_file::FoliageSource, terrain::TerrainAsset};

/// How many tiles' plants one Foliage scatters in a tick, at most.
pub const TILES_A_TICK: usize = 4;

/// One tile's plants of a Foliage that grows on a heightmap Terrain: the
/// Foliage's Obj and which tile, counted from the terrain's Obj. The Obj it
/// is on is the engine's own, under the Terrain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerrainPlantTile {
    pub source: Entity,
    pub tile: [i32; 2],
}

impl Component for TerrainPlantTile {}

/// What a tile's plants were scattered from: its heights' and shares'
/// tiles, by where they are kept, which a change to its ground replaces.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Made {
    heights: usize,
    weights: usize,
}

/// A tile's plants as they are kept: what they were scattered from, and
/// the Obj that draws them, none where none grow.
struct Kept {
    made: Made,
    child: Option<Entity>,
}

/// One Foliage's scattered plants: what its rule was, how they look, and
/// each tile's.
struct Scattering {
    terrain: Entity,
    rule: String,
    look: Look,
    tiles: HashMap<[i32; 2], Kept>,
    /// The plants scripts took away of tiles let go, by tile, with what its
    /// plants were scattered from: put back on them while that is so.
    cut: HashMap<[i32; 2], (Made, Arc<PlantSet>)>,
    settled: bool,
}

/// Every growing Foliage's scattered plants, by its Obj.
#[derive(Default)]
struct Scatterings(HashMap<Entity, Scattering>);

/// A Foliage that grows on a terrain, as a tick finds it.
struct Grower {
    entity: Entity,
    data: crate::scene_file::GrowData,
    look: Look,
    draw_distance: f32,
    terrain: Entity,
}

/// The heightmap Terrain an Obj is under, or is itself.
pub fn terrain_over(world: &World, entity: Entity) -> Option<Entity> {
    let mut at = Some(entity);
    for _ in 0..64 {
        let entity = at?;
        if world.has::<Terrain>(entity) && world.has::<TerrainAsset>(entity) {
            return Some(entity);
        }
        at = world.get::<Parent>(entity).map(|parent| parent.0);
    }
    None
}

fn growers(world: &World) -> Vec<Grower> {
    let switched = Switched::of(world);
    let budget = voxear_terrain::WorldBudget::of(world);
    world
        .query_ref::<(Entity, &FoliageSource, &Plants)>()
        .without::<Destroying>()
        .into_iter()
        .filter(|(entity, ..)| switched.is_on(world, *entity, Switch::Foliage))
        .filter_map(|(entity, source, plants)| {
            let data = source.0.grow.clone()?;
            let terrain = terrain_over(world, entity)?;
            let foliage = world.get::<voxear_render::Foliage>(entity).cloned();
            let draw_distance = foliage.as_ref().map_or(source.0.draw_distance, |foliage| foliage.draw_distance);
            let look = Look {
                foliage,
                trunk: plants.trunk,
                cut: plants.cut.clone(),
                layer: world.get::<voxear_scene::Layer>(entity).copied(),
            };
            Some(Grower { entity, data, look, draw_distance: budget.plants(draw_distance), terrain })
        })
        .collect()
}

/// The surfaces of a terrain `data` names, by their number on it: those
/// whose material is one it names, by GUID or path alike.
fn surfaces_named(content: &Content, asset: &TerrainAsset, data: &crate::scene_file::GrowData) -> Vec<u32> {
    let guid = |reference: &str| content.parse(reference).ok().and_then(|parsed| parsed.guid());
    let named: Vec<_> = data.surfaces.iter().filter_map(|reference| guid(reference)).collect();
    let surfaces = asset.file.surfaces.iter().enumerate();
    surfaces
        .filter(|(_, surface)| surface.material.as_deref().and_then(guid).is_some_and(|g| named.contains(&g)))
        .map(|(at, _)| at as u32)
        .collect()
}

/// What tile `tile` of `terrain`, counted from its Obj, is made from.
fn made_of(terrain: &Terrain, tile: [i32; 2]) -> Option<Made> {
    let first = terrain.origin.unwrap_or([0, 0]);
    let (x, z) = (tile[0] - first[0], tile[1] - first[1]);
    let heights = &terrain.heights;
    if x < 0 || z < 0 || x >= heights.tiles_x() as i32 || z >= heights.tiles_z() as i32 {
        return None;
    }
    let heights_tile = Arc::as_ptr(heights.tile(x as u32, z as u32)) as usize;
    let weights = terrain.weights.as_ref().filter(|weights| weights.fits(heights));
    let weights_tile = weights.map_or(0, |weights| Arc::as_ptr(weights.tile(x as u32, z as u32)) as usize);
    Some(Made { heights: heights_tile, weights: weights_tile })
}

/// Scatters every growing Foliage's plants over the terrain it is under,
/// round where it is seen from, and takes away those of tiles past it.
pub fn update(world: &mut World, content: &mut Content) {
    let growers = growers(world);
    let mut scatterings = world.remove_resource::<Scatterings>().unwrap_or_default();
    // Those no longer growing, or moved to another terrain: their tiles gone.
    let gone: Vec<Entity> = scatterings
        .0
        .iter()
        .filter(|(source, scattering)| {
            !growers.iter().any(|grower| grower.entity == **source && grower.terrain == scattering.terrain)
        })
        .map(|(source, _)| *source)
        .collect();
    for source in gone {
        if let Some(scattering) = scatterings.0.remove(&source) {
            despawn(world, scattering.tiles.values());
        }
    }
    let from = crate::terrain::viewer(world);
    for grower in growers {
        let Some(asset) = world.get::<TerrainAsset>(grower.terrain).cloned() else { continue };
        let Some(terrain) = world.get::<Terrain>(grower.terrain).cloned() else { continue };
        let corner = voxear_terrain::corner(
            world.get::<Transform>(grower.terrain).copied().as_ref().unwrap_or(&Transform::IDENTITY),
            world.get::<WorldTransform>(grower.terrain),
        );
        let placed = world.get::<WorldTransform>(grower.terrain).map(|placed| placed.0);
        let surfaces = surfaces_named(content, &asset, &grower.data);
        let rule_text = format!("{:?} {surfaces:?}", grower.data);
        let scattering = scatterings.0.entry(grower.entity).or_insert_with(|| Scattering {
            terrain: grower.terrain,
            rule: rule_text.clone(),
            look: grower.look.clone(),
            tiles: HashMap::new(),
            cut: HashMap::new(),
            settled: false,
        });
        // A changed rule scatters every tile again; a changed look dresses those there.
        if scattering.rule != rule_text {
            despawn(world, scattering.tiles.values());
            scattering.tiles.clear();
            scattering.cut.clear();
            scattering.rule = rule_text;
        }
        if scattering.look != grower.look {
            scattering.look = grower.look.clone();
            for child in scattering.tiles.values().filter_map(|kept| kept.child) {
                crate::grown_plants::dress(world, child, &scattering.look);
            }
        }
        let Some(from) = from else { continue };
        let local = [from.x - corner.x, from.z - corner.z];
        let wanted = scatter::tiles_near(&terrain, local, grower.draw_distance);
        // Tiles past its reach, or no longer the terrain's: gone.
        let past: Vec<[i32; 2]> = scattering.tiles.keys().filter(|tile| !wanted.contains(tile)).copied().collect();
        for tile in past {
            if let Some(kept) = scattering.tiles.remove(&tile) {
                keep_cut(world, &mut scattering.cut, tile, &kept);
                despawn(world, [&kept]);
            }
        }
        let mut rule = grower.data.rule(|_| None);
        rule.on.clear();
        let (generator, position) = content.terrain_climate(&asset.file);
        let sea = generator.as_ref().map_or(0.0, |generator| generator.sea_level());
        let ground = scatter::Ground {
            surfaces: &surfaces,
            above_sea: corner.y - sea,
            climate: voxear_terrain::surfaces::ClimateSource { world: generator.as_deref(), position },
        };
        let mut made = 0;
        scattering.settled = true;
        for tile in wanted {
            let Some(made_of) = made_of(&terrain, tile) else { continue };
            if scattering.tiles.get(&tile).is_some_and(|kept| kept.made == made_of) {
                continue;
            }
            if made == TILES_A_TICK {
                scattering.settled = false;
                break;
            }
            made += 1;
            if let Some(kept) = scattering.tiles.remove(&tile) {
                despawn(world, [&kept]);
            }
            // Those taken away stay so while the tile's ground is as it was.
            let cut = scattering.cut.remove(&tile).filter(|(made, _)| *made == made_of).map(|(_, cut)| cut);
            let grown = scatter::tile(&rule, &terrain, &ground, tile);
            let child = (!grown.is_empty()).then(|| {
                let plants: Vec<Plant> =
                    grown.iter().map(|plant| Plant::new(plant.at, plant.yaw, plant.scale)).collect();
                let marker = TerrainPlantTile { source: grower.entity, tile };
                let placed = WorldTransform(placed.unwrap_or(voxear_core::math::Mat4::from_translation(corner)));
                let parent = Parent(grower.terrain);
                let plants = Plants { removed: cut.unwrap_or_default(), ..Plants::new(plants) };
                let child = world.spawn((Transform::IDENTITY, placed, parent, EditorOnly, marker, plants));
                crate::grown_plants::dress(world, child, &scattering.look);
                child
            });
            scattering.tiles.insert(tile, Kept { made: made_of, child });
        }
    }
    // An Obj of a tile nothing keeps any more, as after a terrain was copied: gone.
    let kept: Vec<Entity> =
        scatterings.0.values().flat_map(|scattering| scattering.tiles.values().filter_map(|kept| kept.child)).collect();
    let strays: Vec<Entity> = world
        .query_ref::<(Entity, &TerrainPlantTile)>()
        .into_iter()
        .map(|(entity, _)| entity)
        .filter(|entity| !kept.contains(entity))
        .collect();
    for stray in strays {
        world.despawn(stray);
    }
    world.insert_resource(scatterings);
}

/// The plants scripts took away of tile `tile`'s Obj, kept with what they
/// were scattered from, as the tile is let go.
fn keep_cut(world: &World, cut: &mut HashMap<[i32; 2], (Made, Arc<PlantSet>)>, tile: [i32; 2], kept: &Kept) {
    let removed = kept.child.and_then(|child| world.get::<Plants>(child)).map(|plants| plants.removed.clone());
    if let Some(removed) = removed.filter(|removed| !removed.is_empty()) {
        cut.insert(tile, (kept.made, removed));
    }
}

fn despawn<'a>(world: &mut World, kept: impl IntoIterator<Item = &'a Kept>) {
    for child in kept.into_iter().filter_map(|kept| kept.child) {
        world.despawn(child);
    }
}

/// Whether every Foliage growing on a terrain has the plants of every tile
/// it wants.
pub fn settled(world: &World) -> bool {
    world.resource::<Scatterings>().is_none_or(|scatterings| scatterings.0.values().all(|s| s.settled))
}

/// The tiles Foliage `source` has scattered plants on, each with the Obj
/// that holds them, in order.
pub fn tiles_of(world: &World, source: Entity) -> Vec<([i32; 2], Entity)> {
    let mut tiles: Vec<([i32; 2], Entity)> = world
        .query_ref::<(Entity, &TerrainPlantTile)>()
        .into_iter()
        .filter(|(_, tile)| tile.source == source)
        .map(|(entity, tile)| (tile.tile, entity))
        .collect();
    tiles.sort_unstable();
    tiles
}

/// Every plant Foliage `source` has scattered over its terrain that still
/// stands, in metres from the terrain's Obj, by tile and then number.
pub fn standing(world: &World, source: Entity) -> Vec<Plant> {
    let tiles = tiles_of(world, source);
    let plants = tiles.into_iter().filter_map(|(_, entity)| world.get::<Plants>(entity));
    plants.flat_map(|plants| plants.standing().map(|(_, plant)| *plant).collect::<Vec<_>>()).collect()
}
