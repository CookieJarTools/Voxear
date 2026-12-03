//! Baking an endless Voxel Volume: every column of its rings from one on,
//! over an area of it, made and kept on disk (see [`super::kept`]), so a
//! level loads its far view, and a jump or a flight finds it, as it was
//! kept rather than made. A finite world such as one built by hand is
//! baked whole; its edits' area is taken where none is given.
//!
//! A ring is baked by a ring of its own that is never drawn, walked over
//! the area a square of columns at a time, making in each round the columns
//! not kept yet as made from what they are now. A frame gives it so much
//! time. Stopped and started again, it goes on where it was, as the columns
//! kept are passed over; after edits, only the columns they reach are made
//! again. The coarsest ring is baked first.

use anyhow::{Context, Result};
use voxear_core::math::Vec3;
use voxear_ecs::Entity;
use voxear_rhi::{Bindless, Frames, Gpu, Retired};

use super::{VoxelVolume, endless, fit, kept, rings_of};
use crate::pipelines::Pipelines;

/// How many columns a side the square a bake makes at a time is, and the
/// ring it makes them with reaches round it.
const TILE: i32 = 16;
/// How far round its edits a bake reaches where it is given no area, in
/// metres.
const AROUND_EDITS: f32 = 256.0;
/// The widest area a bake takes from its edits, in metres a side.
const WIDEST: f32 = 32_768.0;

/// How far a bake of an endless Voxel Volume has got.
#[derive(Clone, Debug, PartialEq)]
pub struct VoxelBakeProgress {
    /// The Voxel Volume's Obj.
    pub obj: Entity,
    /// The first ring baked, the ring being baked and how many rings it has.
    pub first: usize,
    pub ring: usize,
    pub rings: usize,
    /// The area, in metres from the volume's corner: least X and Z, then
    /// most.
    pub area: [f32; 4],
    /// How many columns of every ring baked are kept, of how many.
    pub done: u64,
    pub total: u64,
    /// Whether it has finished, was stopped, or failed and why.
    pub finished: bool,
    pub stopped: bool,
    pub error: Option<String>,
}

/// A bake under way.
pub(crate) struct Bake {
    pub progress: VoxelBakeProgress,
    /// The ring baking its columns now, never drawn, and the squares of
    /// columns its ring is walked over, least and past the most, with the
    /// next to make.
    maker: Option<endless::Endless>,
    tiles: Vec<[i32; 4]>,
    tile: usize,
    /// How many of this ring's columns were kept before this square, and
    /// how many columns each ring has over the area.
    ring_done: u64,
    ring_columns: Vec<u64>,
    pub stop: bool,
}

impl Bake {
    /// A bake of `volume`, `obj`'s, from ring `first` out, over `area`, in
    /// metres from its corner, or else its edits' area.
    pub fn new(obj: Entity, volume: &VoxelVolume, first: usize, area: Option<[f32; 4]>) -> Result<Self> {
        anyhow::ensure!(volume.endless, "only an endless Voxel Volume is baked");
        let rings = rings_of(volume).len();
        anyhow::ensure!(first < rings, "it has {rings} rings, numbered from 0");
        let area = match area {
            Some(area) => area,
            None => edits_area(volume).context("it has no edits to bake round: give an area")?,
        };
        let made = rings_of(volume);
        let ring_columns: Vec<u64> =
            (0..rings).map(|ring| if ring < first { 0 } else { columns_of(&made[ring], area).len() as u64 }).collect();
        let total = ring_columns.iter().sum();
        let progress = VoxelBakeProgress {
            obj,
            first,
            ring: rings - 1,
            rings,
            area,
            done: 0,
            total,
            finished: false,
            stopped: false,
            error: None,
        };
        Ok(Self { progress, maker: None, tiles: Vec::new(), tile: 0, ring_done: 0, ring_columns, stop: false })
    }

    /// Bakes for about `budget` seconds, `volume` being its volume as it is
    /// now with its corner at `corner`. Its buffers let go are retired to
    /// `frames`.
    pub fn step(
        &mut self,
        gpu: &Gpu,
        frames: &mut Frames,
        (pipelines, bindless): (&Pipelines, &Bindless),
        (volume, corner): (&VoxelVolume, Vec3),
        budget: f32,
    ) -> Result<()> {
        let started = std::time::Instant::now();
        let fine = volume.voxels_per_metre;
        while started.elapsed().as_secs_f32() < budget && !self.progress.finished {
            if self.stop {
                self.finish(frames, true);
                return Ok(());
            }
            let rings = rings_of(volume);
            let ring = self.progress.ring;
            // A ring of its own reaching just round the square it makes at a time: as far as a tile and a margin.
            let metres = 64.0 * rings[ring].voxel_metres();
            let small = VoxelVolume { reach: (TILE / 2 + 2) as f32 * metres, ..rings[ring].clone() };
            if self.maker.is_none() {
                self.maker = Some(endless::Endless::new(gpu, &small, fine)?);
                self.tiles = tiles_of(&columns_of(&small, self.progress.area));
                self.tile = 0;
                self.ring_done = 0;
            }
            let maker = self.maker.as_mut().expect("made above");
            fit(gpu, frames, maker, &small, (fine, None))?;
            let Some(&[x0, z0, x1, z1]) = self.tiles.get(self.tile) else {
                self.next_ring(frames, &small);
                continue;
            };
            let middle = Vec3::new((x0 + x1) as f32 * 0.5, 0.0, (z0 + z1) as f32 * 0.5) * metres;
            let camera = corner + middle;
            maker.move_to(corner, camera);
            let columns: Vec<[i32; 2]> = (z0..z1).flat_map(|z| (x0..x1).map(move |x| [x, z])).collect();
            let (made, left) = maker.bake_round(camera, &columns);
            if made > 0 {
                maker.ready_keeping(gpu, endless::LOADING_RECORD, true)?;
                if let Some(make) = maker.write(endless::LOADING_RECORD) {
                    let rings = [(maker.recording(endless::LOADING_RECORD), make)];
                    gpu.immediate(|cmd| endless::record_rings(gpu, cmd, (pipelines, bindless), &rings))?;
                }
                maker.take_kept(endless::LOADING_RECORD);
            }
            let tile_columns = columns.len() as u64;
            let kept_here = tile_columns - left as u64 - made as u64;
            self.progress.done = self.done_before() + self.ring_done + kept_here + made as u64;
            if left == 0 {
                self.ring_done += tile_columns;
                self.tile += 1;
            } else if made == 0 {
                // Waiting for the rivers' points or what the generator finds round them: the next frame.
                break;
            }
        }
        Ok(())
    }

    /// How many columns the rings baked before this one hold.
    fn done_before(&self) -> u64 {
        let p = &self.progress;
        (p.ring + 1..p.rings).map(|ring| self.columns_in(ring)).sum()
    }

    fn columns_in(&self, ring: usize) -> u64 {
        self.ring_columns.get(ring).copied().unwrap_or(0)
    }

    /// Notes this ring as baked whole and goes on to the next one in.
    fn next_ring(&mut self, frames: &mut Frames, small: &VoxelVolume) {
        if let Some(maker) = self.maker.take() {
            if let Some((folder, level)) = maker.kept_in() {
                let columns = columns_of(small, self.progress.area);
                if let (Some(first), Some(last)) = (columns.first(), columns.last()) {
                    let edits = maker.edits_hash();
                    kept::mark_baked(&folder, level, (*first, [last[0] + 1, last[1] + 1]), edits);
                }
            }
            retire(frames, maker);
        }
        match self.progress.ring > self.progress.first {
            true => self.progress.ring -= 1,
            false => self.finish(frames, false),
        }
    }

    /// Ends it, stopped or done, once what it kept is on disk.
    fn finish(&mut self, frames: &mut Frames, stopped: bool) {
        if let Some(maker) = self.maker.take() {
            retire(frames, maker);
        }
        kept::wait_for_columns();
        self.progress.finished = true;
        self.progress.stopped = stopped;
    }

    /// Ends it, failed with `error`.
    pub fn fail(&mut self, frames: &mut Frames, error: &anyhow::Error) {
        self.progress.error = Some(format!("{error:#}"));
        self.finish(frames, true);
    }
}

fn retire(frames: &mut Frames, maker: endless::Endless) {
    for buffer in maker.into_buffers() {
        frames.retire(Retired::Buffer(buffer));
    }
}

/// The area `volume`'s edits reach along X and Z, and [`AROUND_EDITS`]
/// round it, in metres from its corner: none without edits.
fn edits_area(volume: &VoxelVolume) -> Option<[f32; 4]> {
    let mut area: Option<[f32; 4]> = None;
    for edit in volume.edits.iter() {
        let (low, high) = edit.reach();
        let reach = [low.x, low.z, high.x, high.z];
        area = Some(match area {
            Some([x0, z0, x1, z1]) => [x0.min(reach[0]), z0.min(reach[1]), x1.max(reach[2]), z1.max(reach[3])],
            None => reach,
        });
    }
    let [x0, z0, x1, z1] = area?;
    let middle = [(x0 + x1) * 0.5, (z0 + z1) * 0.5];
    let half = |low: f32, high: f32| ((high - low) * 0.5 + AROUND_EDITS).min(WIDEST * 0.5);
    let (hx, hz) = (half(x0, x1), half(z0, z1));
    Some([middle[0] - hx, middle[1] - hz, middle[0] + hx, middle[1] + hz])
}

/// The columns of ring `ring` that `area` reaches, in metres from its
/// corner, row by row.
fn columns_of(ring: &VoxelVolume, [x0, z0, x1, z1]: [f32; 4]) -> Vec<[i32; 2]> {
    let metres = 64.0 * ring.voxel_metres();
    let (cx0, cz0) = ((x0 / metres).floor() as i32, (z0 / metres).floor() as i32);
    let (cx1, cz1) = ((x1 / metres).ceil() as i32, (z1 / metres).ceil() as i32);
    (cz0..cz1).flat_map(|z| (cx0..cx1).map(move |x| [x, z])).collect()
}

/// The squares of [`TILE`] columns a side that cover `columns`, a box of
/// them row by row, least and past the most, in the order they are made.
fn tiles_of(columns: &[[i32; 2]]) -> Vec<[i32; 4]> {
    let (Some(first), Some(last)) = (columns.first(), columns.last()) else { return Vec::new() };
    let (x0, z0, x1, z1) = (first[0], first[1], last[0] + 1, last[1] + 1);
    let mut tiles = Vec::new();
    let mut z = z0;
    while z < z1 {
        let mut x = x0;
        while x < x1 {
            tiles.push([x, z, (x + TILE).min(x1), (z + TILE).min(z1)]);
            x += TILE;
        }
        z += TILE;
    }
    tiles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_squares_a_bake_makes_cover_its_columns_once_each() {
        let columns: Vec<[i32; 2]> = (-3..37).flat_map(|z| (5..40).map(move |x| [x, z])).collect();
        let tiles = tiles_of(&columns);
        let mut covered = Vec::new();
        for [x0, z0, x1, z1] in &tiles {
            assert!(x1 - x0 <= TILE && z1 - z0 <= TILE);
            covered.extend((*z0..*z1).flat_map(|z| (*x0..*x1).map(move |x| [x, z])));
        }
        covered.sort();
        let mut all = columns.clone();
        all.sort();
        assert_eq!(covered, all);
    }

    #[test]
    fn a_bakes_area_is_its_edits_and_a_margin_round_them() {
        let mut volume = VoxelVolume { endless: true, ..VoxelVolume::default() };
        assert_eq!(edits_area(&volume), None);
        volume.edits = std::sync::Arc::new(vec![
            super::super::VoxelEdit::ball(Vec3::new(100.0, 0.0, 200.0), 4.0, None),
            super::super::VoxelEdit::ball(Vec3::new(1000.0, 0.0, -50.0), 4.0, None),
        ]);
        let [x0, z0, x1, z1] = edits_area(&volume).unwrap();
        assert!((x0 - (96.0 - AROUND_EDITS)).abs() < 0.01 && (x1 - (1004.0 + AROUND_EDITS)).abs() < 0.01);
        assert!((z0 - (-54.0 - AROUND_EDITS)).abs() < 0.01 && (z1 - (204.0 + AROUND_EDITS)).abs() < 0.01);
    }
}
