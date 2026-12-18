//! What particles that meet the ground land on, in view or not
//! (`ParticleCollision::Ground`): heightmap Terrains, read where the step
//! is from the heights the GPU already has; the blocks of a world of blocks
//! round the camera, a bit each, kept here and sent up as they change; and
//! the nearest Box, Sphere and Capsule colliders, which the engine lists as
//! a resource of the world ([`ParticleColliders`]), as the renderer knows
//! nothing of physics. A mesh's collider is not among them: the scene's
//! rays (`ParticleCollision::Rays`) meet meshes.

use std::sync::Arc;

use voxear_core::math::{IVec3, Quat, Vec3};
use voxear_ecs::World;
use voxear_scene::{Destroying, Transform, WorldTransform};
use voxear_terrain::blocks::{
    BlockFaces, BlockWorld, PART_DRAWN, PART_SOLID,
    chunk::{CHUNK, Chunk},
};

use crate::gpu::GpuParticleCollider;

/// The most colliders particles meet in a frame (`MAX_PARTICLE_COLLIDERS`
/// in the shaders).
pub const MAX_COLLIDERS: usize = 64;
/// How many blocks a side the blocks kept round the camera are
/// (`PARTICLE_BLOCKS` in the shaders), and how far the camera goes from
/// their middle before they are kept round it again, in blocks.
pub const BLOCKS: i32 = 64;
const BLOCKS_STEP: i32 = 8;
/// How many words the blocks kept take, a bit a block.
pub(crate) const BLOCK_WORDS: usize = (BLOCKS * BLOCKS * BLOCKS) as usize / 32;

/// What shape a collider particles meet is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticleColliderShape {
    /// `half` is half its size along each of its axes.
    Box,
    /// `half.x` is its radius.
    Sphere,
    /// Upright along its own y: `half.x` its radius, `half.y` half the
    /// length of its straight middle.
    Capsule,
}

/// A collider particles that meet the ground bounce off: its shape, its
/// middle and its turn in the world, and how big it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleCollider {
    pub shape: ParticleColliderShape,
    pub centre: Vec3,
    pub turn: Quat,
    pub half: Vec3,
}

impl ParticleCollider {
    /// How far its outside reaches from its middle, at most.
    pub fn reach(&self) -> f32 {
        match self.shape {
            ParticleColliderShape::Box => self.half.length(),
            ParticleColliderShape::Sphere => self.half.x,
            ParticleColliderShape::Capsule => self.half.x + self.half.y,
        }
    }

    pub(crate) fn gpu(&self) -> GpuParticleCollider {
        GpuParticleCollider {
            centre: self.centre.to_array(),
            kind: self.shape as u32,
            turn: self.turn.normalize().to_array(),
            half: self.half.max(Vec3::ZERO).to_array(),
            _pad: 0.0,
        }
    }
}

/// The colliders particles that meet the ground bounce off this frame, the
/// nearest the systems that do first, at most [`MAX_COLLIDERS`] of them: a
/// resource of the world, kept by the engine.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParticleColliders(pub Vec<ParticleCollider>);

/// Whether a block stops particles: ground, but for a block of parts that
/// does not collide.
fn stops(faces: &[BlockFaces], block: u16) -> bool {
    if !voxear_terrain::blocks::is_ground(faces, block) {
        return false;
    }
    let part = voxear_terrain::blocks::part_of(faces, block);
    part & PART_DRAWN == 0 || part & PART_SOLID != 0
}

/// The blocks of a world of blocks round the camera, a bit each, as the
/// step reads them: which world they are of, where they start, and the
/// chunks they were read from, to tell when they change.
#[derive(Default)]
pub(crate) struct KeptBlocks {
    /// The first block kept, from its world's corner, and that corner in
    /// the world with how large a block is.
    pub corner: IVec3,
    pub place: [f32; 4],
    pub bits: Vec<u32>,
    chunks: Vec<Option<Arc<Chunk>>>,
    /// Bumped each time the bits change, for each frame slot's copy.
    pub version: u64,
    pub kept: bool,
}

impl KeptBlocks {
    /// Keeps the blocks round `camera` of the first world of cubes in
    /// `world`, read again where the camera has gone far enough from their
    /// middle or a chunk they were read from has changed. Whether they
    /// changed.
    pub fn update(&mut self, world: &World, camera: Option<Vec3>) -> bool {
        let Some(camera) = camera else { return false };
        let worlds = world.query_ref::<(&BlockWorld, &Transform, Option<&WorldTransform>)>();
        let Some((blocks, corner)) =
            worlds.without::<Destroying>().into_iter().find(|(blocks, ..)| !blocks.smooth).map(
                |(blocks, local, placed)| (blocks, placed.map_or(local.position, |placed| placed.0.w_axis.truncate())),
            )
        else {
            let had = std::mem::take(&mut self.kept);
            self.chunks.clear();
            return had;
        };
        let size = blocks.block_size.max(1e-3);
        // Round the camera, in steps, so it is not read again for every block the camera moves.
        let at = ((camera - corner) / size).floor().as_ivec3();
        let middle = (at / BLOCKS_STEP) * BLOCKS_STEP;
        let first = middle - IVec3::splat(BLOCKS / 2);
        let side = CHUNK as i32;
        let low = first.map(|v| v.div_euclid(side));
        let high = (first + IVec3::splat(BLOCKS - 1)).map(|v| v.div_euclid(side));
        let mut chunks = Vec::new();
        for cy in low.y..=high.y {
            for cz in low.z..=high.z {
                for cx in low.x..=high.x {
                    chunks.push(blocks.blocks.chunk([cx, cy, cz]).cloned());
                }
            }
        }
        let place = [corner.x, corner.y, corner.z, size];
        let same_chunks = chunks.len() == self.chunks.len()
            && chunks.iter().zip(&self.chunks).all(|(a, b)| match (a, b) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            });
        if self.kept && first == self.corner && place == self.place && same_chunks {
            return false;
        }
        self.bits = read_blocks(&blocks.faces, first, |key| {
            let at = IVec3::from(key) - low;
            let across = high - low + 1;
            chunks[((at.y * across.z + at.z) * across.x + at.x) as usize].as_deref()
        });
        (self.corner, self.place, self.chunks, self.kept) = (first, place, chunks, true);
        self.version += 1;
        true
    }
}

/// The blocks from `first`, [`BLOCKS`] a side, a bit each that stops
/// particles, x first, then z, then up, read from the chunks `chunk` finds.
fn read_blocks<'a>(faces: &[BlockFaces], first: IVec3, chunk: impl Fn([i32; 3]) -> Option<&'a Chunk>) -> Vec<u32> {
    let mut bits = vec![0u32; BLOCK_WORDS];
    let side = CHUNK as i32;
    for y in 0..BLOCKS {
        for z in 0..BLOCKS {
            let mut last: Option<([i32; 3], Option<&Chunk>)> = None;
            for x in 0..BLOCKS {
                let at = first + IVec3::new(x, y, z);
                let key = at.to_array().map(|v| v.div_euclid(side));
                let found = match last {
                    Some((known, found)) if known == key => found,
                    _ => chunk(key),
                };
                last = Some((key, found));
                let Some(found) = found else { continue };
                let [bx, by, bz] = at.to_array().map(|v| v.rem_euclid(side) as u32);
                if stops(faces, found.get(bx, by, bz)) {
                    let index = ((y * BLOCKS + z) * BLOCKS + x) as usize;
                    bits[index / 32] |= 1 << (index % 32);
                }
            }
        }
    }
    bits
}

/// Whether the block at `at`, from the first kept, stops particles, as the
/// step reads `bits`.
#[cfg(test)]
fn solid(bits: &[u32], at: IVec3) -> bool {
    if at.min_element() < 0 || at.max_element() >= BLOCKS {
        return false;
    }
    let index = ((at.y * BLOCKS + at.z) * BLOCKS + at.x) as usize;
    bits[index / 32] & (1 << (index % 32)) != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use voxear_terrain::blocks::BlockMap;

    #[test]
    fn the_blocks_round_the_camera_are_kept_a_bit_each_and_read_again_as_they_change() {
        let faces = vec![BlockFaces::new(0, 0, 0); 3];
        let mut map = BlockMap::default();
        // A floor of stone two blocks under the world's corner, and a post on it.
        for x in -40..40 {
            for z in -40..40 {
                map.set([x, -2, z], 1);
            }
        }
        map.set([3, -1, 3], 1);
        let mut world = World::new();
        let blocks = BlockWorld::new(map, &faces, 1.0);
        let obj = world.spawn((blocks, Transform::from_position(Vec3::new(100.0, 10.0, 0.0))));
        let mut kept = KeptBlocks::default();
        assert!(kept.update(&world, Some(Vec3::new(100.5, 11.0, 0.5))));
        assert_eq!(kept.place, [100.0, 10.0, 0.0, 1.0]);
        let corner = kept.corner;
        let from = |at: [i32; 3]| IVec3::from(at) - corner;
        assert!(solid(&kept.bits, from([0, -2, 0])) && solid(&kept.bits, from([3, -1, 3])));
        assert!(!solid(&kept.bits, from([0, -1, 0])) && !solid(&kept.bits, from([3, 0, 3])));
        assert!(!kept.update(&world, Some(Vec3::new(101.5, 11.0, 0.5))), "nothing changed a block on");
        // A block dug out is read again.
        let mut blocks = world.get::<BlockWorld>(obj).unwrap().clone();
        Arc::make_mut(&mut blocks.blocks).set([3, -1, 3], 0);
        world.insert(obj, blocks);
        assert!(kept.update(&world, Some(Vec3::new(101.5, 11.0, 0.5))));
        assert!(!solid(&kept.bits, from([3, -1, 3])));
        // Far off, kept round where the camera is now.
        assert!(kept.update(&world, Some(Vec3::new(160.0, 11.0, 0.5))));
        assert_eq!(kept.corner.x, 56 - BLOCKS / 2);
    }
}
