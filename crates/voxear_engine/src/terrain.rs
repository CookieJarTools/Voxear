//! Terrains in a game (the Terrain module).
//!
//! Each Terrain loaded from a `.terrain` asset carries a [`TerrainAsset`]:
//! which asset it is, and its file as the game has it now. The editor
//! changes a terrain's heights and file in the world; [`keep`] keeps them in
//! the game's content as the asset's, as Unity keeps a terrain's data in
//! memory, so a level copied into play, or loaded again, has the ground as
//! it was left, and undoing an edit puts the asset back too. Saving the
//! level writes each changed asset's `.terrain` and `.heights` ([`save`]).
//!
//! A terrain without end is made round the camera as it goes ([`stream`]),
//! a tile at a time on the terrain's background threads, and keeps no
//! heights. One with a Far distance has a far ring too: an Obj of the
//! engine's own under it holding the same ground four times coarser out to
//! that distance (`voxear_terrain::FarGround`), streamed alongside.

use std::{collections::HashMap, path::Path};

use anyhow::{Context, Result};
use voxear_assets::AssetGuid;
use voxear_core::math::Vec3;
use voxear_ecs::{Component, Entity, World};
use voxear_scene::{Destroying, Transform, WorldTransform};
use voxear_terrain::{
    FarGround, Terrain,
    endless::{Making, Streamer, far_file},
    file::TerrainFile,
};

use crate::Content;

/// A Terrain's `.terrain` asset: its file and what its brushes painted, as
/// the game has them now. The rasters are shared, so an undo step keeps only
/// the tiles a stroke changed.
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainAsset {
    pub guid: AssetGuid,
    pub file: TerrainFile,
    pub rasters: std::sync::Arc<voxear_terrain::raster::Rasters>,
}

impl Component for TerrainAsset {}

/// Keeps every terrain's heights and file in `content` as its asset's, as
/// the world has them now, marking those that changed to be written.
pub fn keep(world: &World, content: &mut Content) {
    let terrains = world.query_ref::<(&Terrain, &TerrainAsset)>().without::<Destroying>();
    for (terrain, asset) in terrains {
        content.keep_terrain(asset.guid, &asset.file, terrain, &asset.rasters);
    }
}

/// Writes each terrain asset changed since it was last written into the
/// project's folder: its `.terrain`, its `.heights` (with its holes and its
/// surfaces' shares), and its `.layers` when its brushes painted anything;
/// gives the paths written.
pub fn save(content: &mut Content, project: &Path) -> Result<Vec<String>> {
    let mut written = Vec::new();
    for (path, loaded) in content.take_unsaved_terrains() {
        let file = project.join(&path);
        std::fs::write(&file, loaded.file.to_text()).with_context(|| format!("saving {path}"))?;
        let heights = voxear_terrain::file::heights_file(&path);
        // One without end keeps no heights: its ground is made as it is seen.
        if loaded.file.endless.is_some() {
            if project.join(&heights).is_file() {
                std::fs::remove_file(project.join(&heights)).with_context(|| format!("removing {heights}"))?;
            }
            written.push(path);
            continue;
        }
        // The shares are kept too, so a game need not work them out as it loads.
        let surfaces = voxear_terrain::surfaces::hash_surfaces(&loaded.file.surfaces);
        let weights = loaded.weights.as_deref().map(|weights| (weights, surfaces));
        let grown = voxear_terrain::grass::hash_grass(&loaded.file.grass, surfaces);
        let grass = loaded.grass.as_deref().map(|grass| (grass, grown));
        // Without the holes digging cut, which its layers cut again as it loads.
        let painted = |tx, tz| voxear_terrain::composite::hole_bits(&loaded.file, &loaded.rasters, tx, tz);
        let undug = loaded.dug.as_deref().map(|dug| voxear_terrain::dig::undug(&loaded.heights, dug, painted));
        let ground = undug.as_ref().unwrap_or(&loaded.heights);
        let made_from = content.terrain_shape(&loaded.file);
        let bytes = voxear_terrain::file::write_ground(ground, made_from, weights, grass);
        std::fs::write(project.join(&heights), bytes).with_context(|| format!("saving {heights}"))?;
        let layers = project.join(voxear_terrain::raster::layers_file(&path));
        if loaded.rasters.tiles().next().is_some() {
            std::fs::write(&layers, voxear_terrain::raster::write_rasters(&loaded.rasters))
                .with_context(|| format!("saving {}", layers.display()))?;
        } else if layers.is_file() {
            std::fs::remove_file(&layers).with_context(|| format!("removing {}", layers.display()))?;
        }
        written.push(path);
    }
    Ok(written)
}

/// Where terrains without end are made round, in the world, when not the
/// game's camera: where the editor's Scene view looks from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainViewer(pub Vec3);

/// Each terrain without end's streamer, by its Obj, its far ring's among
/// them; and each far ring, by its terrain's Obj.
#[derive(Default)]
struct Streams(HashMap<Entity, Streamer>, HashMap<Entity, Entity>);

/// Where ground made round the camera is made round: the
/// [`TerrainViewer`] where there is one, or else the game's camera.
pub(crate) fn viewer(world: &World) -> Option<Vec3> {
    world.resource::<TerrainViewer>().map(|viewer| viewer.0).or_else(|| camera_position(world))
}

/// Where the game looks from: the game's camera the player sees, not the
/// editor's (`voxear_render::seen_camera`).
fn camera_position(world: &World) -> Option<Vec3> {
    let entity = voxear_render::seen_camera(world)?;
    let local = world.get::<Transform>(entity)?;
    let position = world.get::<WorldTransform>(entity).map_or(local.position, |placed| placed.0.w_axis.truncate());
    // A camera whose view a Portal carries looks from the other side of it.
    Some(voxear_render::ViewCarry::of(world, entity, position, local.rotation).0)
}

/// Brings each terrain without end's ground round where it is seen from:
/// the [`TerrainViewer`] where there is one, or else the game's camera. The
/// tiles nearest are made at once, the rest on the terrain's background
/// threads, taken in as they are done. Without a camera, left as it is.
pub fn stream(world: &mut World, content: &mut Content) {
    let endless: Vec<(Entity, TerrainAsset, Vec3)> = world
        .query_ref::<(Entity, &Terrain, &TerrainAsset, &Transform, Option<&WorldTransform>)>()
        .without::<Destroying>()
        .into_iter()
        .filter(|(_, _, asset, ..)| asset.file.endless.is_some())
        .map(|(entity, _, asset, local, placed)| (entity, asset.clone(), voxear_terrain::corner(local, placed)))
        .collect();
    if endless.is_empty() {
        if let Some(streams) = world.remove_resource::<Streams>() {
            despawn_rings(world, streams.1.values().copied());
        }
        return;
    }
    let viewer = world.resource::<TerrainViewer>().map(|viewer| viewer.0).or_else(|| camera_position(world));
    let Some(viewer) = viewer else { return };
    let mut streams = world.remove_resource::<Streams>().unwrap_or_default();
    // Rings of terrains gone, or whose far distance no longer passes their own.
    let unwanted: Vec<(Entity, Entity)> = streams
        .1
        .iter()
        .filter(|(near, _)| !endless.iter().any(|(e, asset, _)| e == *near && far_file(&asset.file).is_some()))
        .map(|(near, ring)| (*near, *ring))
        .collect();
    for (near, ring) in unwanted {
        streams.1.remove(&near);
        despawn_rings(world, [ring]);
    }
    let rings: Vec<Entity> = streams.1.values().copied().collect();
    streams.0.retain(|entity, _| endless.iter().any(|(e, ..)| e == entity) || rings.contains(entity));
    let seen = crate::dimensions::seen_from(world);
    for (entity, asset, corner) in endless {
        // A terrain of a dimension not seen is left as it is.
        if voxear_scene::dimension_of(world, entity) != seen {
            continue;
        }
        let making = Making {
            pictures: content.terrain_pictures(&asset.file),
            worlds: content.terrain_worlds(&asset.file),
            climate: content.terrain_climate(&asset.file),
            rasters: asset.rasters,
            file: asset.file,
        };
        let local = [viewer.x - corner.x, viewer.z - corner.z];
        let far = far_file(&making.file);
        // Its own ground is the same however far its ring reaches: a change to that alone remakes none of it.
        let mut making = making;
        if let Some(endless) = &mut making.file.endless {
            endless.far = 0.0;
        }
        if let Some(far) = far {
            let ring = *streams.1.entry(entity).or_insert_with(|| spawn_ring(world, entity, &far));
            ring_follows(world, entity, ring);
            let making = Making { file: far, ..making.clone() };
            if let Some(terrain) = world.get_mut::<Terrain>(ring) {
                streams.0.entry(ring).or_default().update(terrain, making, local);
            }
        }
        let Some(terrain) = world.get_mut::<Terrain>(entity) else { continue };
        streams.0.entry(entity).or_default().update(terrain, making, local);
    }
    world.insert_resource(streams);
}

/// A far ring for terrain `near`, its ground `far` holes till made.
fn spawn_ring(world: &mut World, near: Entity, far: &TerrainFile) -> Entity {
    let (heights, origin) = voxear_terrain::endless::unmade_window(far).expect("a far ring is without end");
    let terrain = Terrain { origin: Some(origin), cast_shadows: false, ..Terrain::new(heights) };
    let placed =
        world.get::<WorldTransform>(near).copied().unwrap_or(WorldTransform(voxear_core::math::Mat4::IDENTITY));
    let parent = voxear_scene::Parent(near);
    world.spawn((Transform::IDENTITY, placed, parent, voxear_scene::EditorOnly, FarGround { near }, terrain))
}

/// Ring `ring` drawn as its terrain is: with its look, where it stands.
fn ring_follows(world: &mut World, near: Entity, ring: Entity) {
    let look = world.get::<voxear_render::TerrainLook>(near).cloned();
    let placed = world.get::<WorldTransform>(near).copied();
    if let Some(placed) = placed
        && let Some(own) = world.get_mut::<WorldTransform>(ring)
    {
        *own = placed;
    }
    match look {
        Some(look) if world.get::<voxear_render::TerrainLook>(ring) != Some(&look) => {
            world.insert(ring, (look,));
        }
        None => {
            world.remove::<voxear_render::TerrainLook>(ring);
        }
        _ => {}
    }
}

fn despawn_rings(world: &mut World, rings: impl IntoIterator<Item = Entity>) {
    for ring in rings {
        world.despawn(ring);
    }
}

/// Terrain `near`'s far ring, where it has one.
pub fn far_ring(world: &World, near: Entity) -> Option<Entity> {
    world.resource::<Streams>()?.1.get(&near).copied()
}

/// Whether every terrain without end has made all the ground round where
/// it is seen from, as its layers are now: for a test, or a game waiting
/// on its world before it starts.
pub fn streamed(world: &World) -> bool {
    let seen = crate::dimensions::seen_from(world);
    world.resource::<Streams>().is_none_or(|streams| {
        streams
            .0
            .iter()
            .filter(|(entity, _)| voxear_scene::dimension_of(world, **entity) == seen)
            .all(|(_, s)| s.settled())
    })
}
