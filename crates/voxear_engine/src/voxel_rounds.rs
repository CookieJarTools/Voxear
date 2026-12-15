//! A Voxel Volume's changes since its scene made it, captured as a few
//! bytes and put back: `Voxels.CaptureEdits`, `Voxels.ApplyEdits` and
//! `Voxels.ResetEdits` in scripts. A round of a game is reset or replayed,
//! a course built in it saved, a step undone.
//!
//! A volume's bytes are the edits added since its scene (each in a few
//! numbers, a print by its GUID, as the network sends them), then its
//! voxels set one at a time, its grass cut and trees felled and the strain
//! its joins bear, as a delta against its scene's
//! ([`voxear_render::VoxelDelta`], packed with zstd where it is long).

use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use voxear_ecs::{Entity, World};
use voxear_net::{BitReader, BitWriter};
use voxear_render::{VoxelChanges, VoxelDelta, VoxelVolume};

use crate::content::Content;
use crate::voxel_sync::{VoxelVolumeLoaded, read_edit, write_edit};
use crate::voxel_volumes::{VoxelEditData, VoxelVolumeSource};

/// Edits that wait for the frame's end to be put back, as they print a
/// Voxel Print, which needs the project's files: each volume's, in order.
#[derive(Default)]
struct WaitingEdits(Vec<(Entity, Vec<VoxelEditData>, VoxelDelta)>);

/// The most edits a capture holds for one volume.
const MOST_EDITS: usize = 1 << 20;

/// The endless volumes: `only`, where it is one, or every one.
pub fn volumes(world: &World, only: Option<Entity>) -> Vec<Entity> {
    world
        .query_ref::<(Entity, &VoxelVolume)>()
        .without::<voxear_scene::Destroying>()
        .into_iter()
        .filter(|(entity, volume)| volume.endless && only.is_none_or(|only| only == *entity))
        .map(|(entity, _)| entity)
        .collect()
}

/// What `entity`'s volume was as its scene made it: how many edits its scene
/// wrote and made, and its changes. Nothing for one made while the game ran.
fn loaded(world: &World, entity: Entity) -> VoxelVolumeLoaded {
    world.get::<VoxelVolumeLoaded>(entity).cloned().unwrap_or(VoxelVolumeLoaded {
        edits: 0,
        made: 0,
        changes: Arc::new(VoxelChanges::default()),
    })
}

/// `entity`'s changes since its scene made it, as bytes: none for an Obj
/// that is no endless volume.
pub fn capture(world: &World, entity: Entity) -> Option<Vec<u8>> {
    let volume = world.get::<VoxelVolume>(entity).filter(|volume| volume.endless)?;
    let loaded = loaded(world, entity);
    let edits = world.get::<VoxelVolumeSource>(entity).map(|source| source.0.edits.as_slice()).unwrap_or_default();
    let added = edits.get(loaded.edits..).unwrap_or_default();
    let mut w = BitWriter::new();
    w.write_varint(added.len() as u64);
    added.iter().for_each(|data| write_edit(&mut w, data));
    let mut bytes = w.finish();
    let delta = volume.changes.delta_from(&loaded.changes).to_bytes();
    let mut out = Vec::with_capacity(bytes.len() + delta.len() + 8);
    put_length(&mut out, bytes.len());
    out.append(&mut bytes);
    out.extend_from_slice(&delta);
    Some(out)
}

/// Puts `entity`'s volume back as its scene made it: its edits since, the
/// voxels set, the grass cut and the trees felled, and the pieces of it still
/// falling. Whether it is an endless volume.
pub fn reset(world: &mut World, entity: Entity) -> bool {
    if !world.get::<VoxelVolume>(entity).is_some_and(|volume| volume.endless) {
        return false;
    }
    let loaded = loaded(world, entity);
    if let Some(volume) = world.get_mut::<VoxelVolume>(entity) {
        volume.edits.truncate(loaded.made);
        volume.changes = loaded.changes.clone();
    }
    if let Some(source) = world.get_mut::<VoxelVolumeSource>(entity) {
        source.0.edits.truncate(loaded.edits);
    }
    let pieces: Vec<Entity> = world
        .query_ref::<(Entity, &crate::voxel_felling::VoxelPieceBody)>()
        .into_iter()
        .filter(|(_, piece)| piece.volume == entity)
        .map(|(piece, _)| piece)
        .collect();
    for piece in pieces {
        crate::voxel_felling::remove_piece(world, piece);
    }
    true
}

/// Puts `entity`'s volume back as its scene made it, then makes the changes
/// `bytes` ([`capture`]) say. Edits that print wait for the frame's end,
/// when the project's files are read ([`apply_waiting`]). Whether it is an
/// endless volume, or an error for bytes that are not its changes.
pub fn apply(world: &mut World, entity: Entity, bytes: &[u8]) -> Result<bool> {
    let mut at = 0;
    let length = take_length(bytes, &mut at)?;
    let edit_bytes = bytes.get(at..at + length).context("the edits end early")?;
    let mut r = BitReader::new(edit_bytes);
    let count = r.read_varint().context("the edits end early")? as usize;
    ensure!(count <= MOST_EDITS, "{count} edits, more than a volume keeps");
    let edits: Vec<VoxelEditData> =
        (0..count).map(|_| read_edit(&mut r)).collect::<Option<_>>().context("an edit that cannot be read")?;
    let delta = VoxelDelta::from_bytes(&bytes[at + length..])?;
    if !reset(world, entity) {
        return Ok(false);
    }
    if edits.iter().any(|data| data.print.is_some()) {
        let mut waiting = world.remove_resource::<WaitingEdits>().unwrap_or_default();
        waiting.0.push((entity, edits, delta));
        world.insert_resource(waiting);
        return Ok(true);
    }
    for data in edits {
        put_edit(world, entity, data.shaped(), data);
    }
    set_changes(world, entity, &delta);
    Ok(true)
}

/// Makes the edits [`apply`] left waiting for the project's files, in order.
pub fn apply_waiting(content: &mut Content, world: &mut World) {
    let Some(WaitingEdits(waiting)) = world.remove_resource::<WaitingEdits>() else { return };
    for (entity, edits, delta) in waiting {
        for data in edits {
            match data.made(content) {
                Some(edit) => put_edit(world, entity, edit, data),
                None => tracing::error!(target: "script", "Voxels.ApplyEdits: a print that is not in the project"),
            }
        }
        set_changes(world, entity, &delta);
    }
}

/// Keeps `edit` in `entity`'s volume, and `data` in what its scene writes.
fn put_edit(world: &mut World, entity: Entity, edit: voxear_render::VoxelEdit, data: VoxelEditData) {
    crate::voxel_volumes::keep_edit(world, entity, edit, data);
}

/// Makes `delta` over `entity`'s volume's changes as its scene made them.
fn set_changes(world: &mut World, entity: Entity, delta: &VoxelDelta) {
    if let Some(volume) = world.get_mut::<VoxelVolume>(entity) {
        Arc::make_mut(&mut volume.changes).apply_delta(delta);
    }
}

// What `values` reads, as `VoxelVolume` in Voxear.Core numbers them.
const HAS: i32 = 0;
const SIZE: i32 = 3;
const ENDLESS: i32 = 4;
const VOXEL: i32 = 5;

/// Reads value `what` of `entity`'s Voxel Volume (`VoxelVolume` in
/// Voxear.Core): `None` when it has none, or is gone. Its settings are the
/// scene's and the Inspector's; scripts change its voxels through `Voxels`.
pub(crate) fn values(world: &mut World, entity: Entity, what: i32, written: Option<[f32; 4]>) -> Option<[f32; 4]> {
    if !world.is_alive(entity) || written.is_some() {
        return None;
    }
    let number = |n: f32| [n, 0.0, 0.0, 0.0];
    let volume = world.get::<VoxelVolume>(entity);
    match what {
        HAS => Some(number(f32::from(u8::from(volume.is_some())))),
        SIZE => volume.map(|volume| volume.size.extend(0.0).to_array()),
        ENDLESS => volume.map(|volume| number(f32::from(u8::from(volume.endless)))),
        VOXEL => volume.map(|volume| number(volume.voxel_metres())),
        _ => None,
    }
}

/// What answers `Voxels.CaptureEdits`, `Voxels.ApplyEdits` and
/// `Voxels.ResetEdits` for one volume (see [`voxear_scripting::VoxelEditsState`]).
pub(crate) fn script_state(world: &mut World, act: i32, entity: Entity, bytes: &[u8]) -> Result<Option<Vec<u8>>> {
    Ok(match act {
        0 => capture(world, entity),
        1 => apply(world, entity, bytes)?.then(Vec::new),
        _ => reset(world, entity).then(Vec::new),
    })
}

/// Captured bytes as text, for `vox editor call`.
pub fn as_text(bytes: &[u8]) -> String {
    base64::encode(bytes)
}

/// Captured bytes from their text ([`as_text`]).
pub fn from_text(text: &str) -> Result<Vec<u8>> {
    Ok(base64::decode(text.trim())?)
}

fn put_length(out: &mut Vec<u8>, mut length: usize) {
    loop {
        let byte = (length & 0x7F) as u8;
        length >>= 7;
        if length == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn take_length(bytes: &[u8], at: &mut usize) -> Result<usize> {
    let mut length = 0usize;
    for shift in (0..64).step_by(7) {
        let byte = *bytes.get(*at).context("the edits end early")?;
        *at += 1;
        length |= usize::from(byte & 0x7F) << shift;
        if byte & 0x80 == 0 {
            return Ok(length);
        }
    }
    anyhow::bail!("a length too large")
}
