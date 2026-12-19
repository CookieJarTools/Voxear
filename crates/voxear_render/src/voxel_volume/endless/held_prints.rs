//! The prints a ring of an endless volume holds the voxels of, as the GPU
//! reads them.
//!
//! As a ring's window moves on it holds other prints than before, and in a
//! city of prints their words are hundreds of megabytes. Those the window
//! will reach next are found, made and written to memory the GPU copies
//! from on a thread of their own while the window is still well inside the
//! area it holds, and copied in with a frame's commands: the frame never
//! waits for them to be made or sent. A print halved for a coarser ring is halved once
//! for the ring, not each time it is held again.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, Weak};
use std::thread::JoinHandle;

use anyhow::{Context, Result};
use voxear_rhi::{Buffer, Gpu, MemoryLocation, vk};

use super::{PRINT_WORDS, PRINTS_AT};
use crate::voxel_volume::print::VoxelPrint;
use crate::voxel_volume::shared::key_of;
use crate::voxel_volume::{VoxelEdit, VoxelEdits};

/// Each print as a ring of coarser voxels holds it, by its number, with the
/// print it was halved from: made once, and again only for a print of the
/// same number that is another print.
#[derive(Clone, Default)]
pub(crate) struct Halved(Arc<Mutex<HashMap<u64, (Weak<VoxelPrint>, Arc<VoxelPrint>)>>>);

impl Halved {
    /// `print` halved `halvings` times.
    fn of(&self, print: &Arc<VoxelPrint>, halvings: u32) -> Arc<VoxelPrint> {
        if print.halvings(halvings) == 0 {
            return print.clone();
        }
        let kept = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(&print.id).cloned();
        if let Some((from, halved)) = kept
            && from.upgrade().is_some_and(|from| Arc::ptr_eq(&from, print))
        {
            return halved;
        }
        let halved = print.coarser(halvings);
        let mut kept = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        kept.insert(print.id, (Arc::downgrade(print), halved.clone()));
        halved
    }
}

/// `prints` as a ring holds them: those `held` halved `halvings` times, on
/// as many threads as there are, the rest not held. `halved` keeps the
/// halves of those held alone.
pub(crate) fn ring_prints(
    prints: &[Arc<VoxelPrint>],
    held: &HashSet<u64>,
    halvings: u32,
    halved: &Halved,
) -> Vec<Option<Arc<VoxelPrint>>> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let made: Vec<Vec<(usize, Arc<VoxelPrint>)>> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut made = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(print) = prints.get(i) else { break };
                        if held.contains(&print.id) {
                            made.push((i, halved.of(print, halvings)));
                        }
                    }
                    made
                })
            })
            .collect();
        workers.into_iter().map(|worker| worker.join().unwrap_or_default()).collect()
    });
    // Those no longer held are let go: the next area's are mostly these.
    halved.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).retain(|id, _| held.contains(id));
    let mut out = vec![None; prints.len()];
    for (i, print) in made.into_iter().flatten() {
        out[i] = Some(print);
    }
    out
}

/// Prints as the GPU reads them (`PRINTS_AT` in `shaders/voxel_world.slang`):
/// how many, then a record for each of how many bricks it is across, where
/// its grid, bricks and materials start, how many voxels it is across,
/// where its origin is, and where its footprint starts; then each one's
/// grid, bricks and materials, these four to a word, as places in its own
/// palette (which each edit's colour table makes places in the volume's),
/// and its footprint. A print it does not hold has a record of noughts
/// alone. Made in one piece, as large as it will be.
pub(crate) fn prints_words(prints: &[Option<Arc<VoxelPrint>>]) -> Vec<u32> {
    let footprints: Vec<Vec<u32>> =
        prints.iter().map(|print| print.as_ref().map(|print| print.footprint()).unwrap_or_default()).collect();
    let voxels: usize = prints
        .iter()
        .zip(&footprints)
        .filter_map(|(print, footprint)| {
            let print = print.as_ref()?;
            Some(print.grid.len() + print.bricks.len() + print.materials.len().div_ceil(4) + footprint.len())
        })
        .sum();
    let mut words = Vec::with_capacity(PRINTS_AT + prints.len() * PRINT_WORDS + voxels);
    words.resize(PRINTS_AT + prints.len() * PRINT_WORDS, 0u32);
    words[0] = prints.len() as u32;
    for (i, (print, footprint)) in prints.iter().zip(&footprints).enumerate() {
        // One whose voxels are not held is nothing a voxel across, which no edit reaching a column made has.
        let Some(print) = print else { continue };
        let across = print.bricks_across();
        let grid = words.len() as u32;
        words.extend_from_slice(&print.grid);
        let bricks = words.len() as u32;
        words.extend_from_slice(&print.bricks);
        let materials = words.len() as u32;
        let (fours, rest) = print.materials.as_chunks::<4>();
        words.extend(fours.iter().map(|four| u32::from_le_bytes(*four)));
        if !rest.is_empty() {
            let mut word = [0u8; 4];
            word[..rest.len()].copy_from_slice(rest);
            words.push(u32::from_le_bytes(word));
        }
        let at_footprint = words.len() as u32;
        words.extend_from_slice(footprint);
        let at = PRINTS_AT + i * PRINT_WORDS;
        let o = print.origin;
        words[at..at + PRINT_WORDS].copy_from_slice(&[
            across[0],
            across[1],
            across[2],
            grid,
            bricks,
            materials,
            print.size[0],
            print.size[1],
            print.size[2],
            o.x.to_bits(),
            o.y.to_bits(),
            o.z.to_bits(),
            at_footprint,
        ]);
    }
    debug_assert_eq!(crate::voxel_volume::print::BRICK_WORDS, 17);
    words
}

/// Where the edits a ring holds the prints of reach, in metres along X and
/// Z: from the least corner to the most.
pub(crate) type Bounds = ([f32; 2], [f32; 2]);

/// The prints whose edits among `edits` reach `bounds`.
pub(crate) fn prints_within((least, most): Bounds, edits: &[VoxelEdit]) -> HashSet<u64> {
    edits
        .iter()
        .filter_map(|edit| Some((edit, edit.print()?)))
        .filter(|(edit, _)| {
            let (low, high) = edit.reach();
            high.x >= least[0] && low.x <= most[0] && high.z >= least[1] && low.z <= most[1]
        })
        .map(|(_, printed)| printed.print.id)
        .collect()
}

/// `held` left with only the prints among `prints`.
pub(crate) fn known(prints: &[Arc<VoxelPrint>], held: &mut HashSet<u64>) {
    let ids: HashSet<u64> = prints.iter().map(|print| print.id).collect();
    held.retain(|id| ids.contains(id));
}

/// The key of the words of `prints` halved `halvings` times where the
/// voxels of those `held` are held: known by how many times it halves
/// them, each print's number, where its voxels are, which no other print
/// takes while the words keep them, and whether they are held.
pub(crate) fn prints_key(halvings: u32, prints: &[Arc<VoxelPrint>], held: &HashSet<u64>) -> (u64, u64) {
    let named: Vec<u32> = std::iter::once(halvings)
        .chain(prints.iter().flat_map(|print| {
            let at = Arc::as_ptr(print) as u64;
            let holds = u32::from(held.contains(&print.id));
            [print.id as u32, (print.id >> 32) as u32, at as u32, (at >> 32) as u32, holds]
        }))
        .collect();
    key_of(&named)
}

/// What a ring's prints are made ahead from.
pub(crate) struct Job {
    /// Where the edits whose prints it will hold reach.
    pub bounds: Bounds,
    pub edits: VoxelEdits,
    pub prints: Vec<Arc<VoxelPrint>>,
    pub halvings: u32,
    pub halved: Halved,
    /// The key of the words it has now, which need not be made again.
    pub key_now: Option<(u64, u64)>,
}

/// A ring's prints made ahead: those `held`, the key of their words, and
/// the words written to a buffer the GPU copies them from, so many bytes;
/// none where they are the words it has.
pub(crate) struct Made {
    pub held: HashSet<u64>,
    pub key: (u64, u64),
    pub staged: Option<(Buffer, u64)>,
}

/// The prints a ring will hold once its window has moved on, being made
/// for `area` from edits marked `edits` and the first `prints` of its
/// prints.
pub(crate) struct Ahead {
    pub area: [i32; 4],
    pub edits: u64,
    pub prints: usize,
    job: JoinHandle<Result<Made>>,
}

impl Ahead {
    /// Starts making them on a thread of its own.
    pub fn start(gpu: Arc<Gpu>, area: [i32; 4], job: Job) -> Result<Self> {
        let (edits, prints) = (job.edits.mark(), job.prints.len());
        let job = std::thread::Builder::new()
            .name("voxel prints".into())
            .spawn(move || made(&gpu, job))
            .context("starting a thread to make a ring's prints")?;
        Ok(Self { area, edits, prints, job })
    }

    /// Whether they are made.
    pub fn done(&self) -> bool {
        self.job.is_finished()
    }

    /// Them, waited for.
    pub fn made(self) -> Result<Made> {
        self.job.join().map_err(|_| anyhow::anyhow!("making a ring's prints failed"))?
    }

    /// The buffer they were written to, to be let go: waited for.
    pub fn into_buffers(self) -> Vec<Buffer> {
        self.made().ok().and_then(|made| made.staged).map(|(buffer, _)| buffer).into_iter().collect()
    }
}

fn made(gpu: &Gpu, job: Job) -> Result<Made> {
    let mut held = prints_within(job.bounds, &job.edits);
    known(&job.prints, &mut held);
    let key = prints_key(job.halvings, &job.prints, &held);
    if job.key_now == Some(key) {
        return Ok(Made { held, key, staged: None });
    }
    let words = prints_words(&ring_prints(&job.prints, &held, job.halvings, &job.halved));
    let bytes = words.len() as u64 * 4;
    let usage = vk::BufferUsageFlags::TRANSFER_SRC;
    let staged = gpu.create_buffer("voxel world prints staged", bytes, usage, MemoryLocation::CpuToGpu)?;
    staged.write(0, &words);
    Ok(Made { held, key, staged: Some((staged, bytes)) })
}

/// A buffer of the GPU's own as large as `staged` holds, `bytes`, which
/// this frame's commands copy it into (while a batch is open, see
/// [`Gpu::batch`]); `staged` goes with the commands, let go once they are
/// done.
pub(crate) fn copied_in(gpu: &Gpu, staged: Buffer, bytes: u64) -> Result<Buffer> {
    let usage = vk::BufferUsageFlags::STORAGE_BUFFER
        | vk::BufferUsageFlags::TRANSFER_DST
        | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
    let buffer = gpu.create_buffer("voxel world prints", bytes, usage, MemoryLocation::GpuOnly)?;
    let (from, to) = (staged.handle, buffer.handle);
    let region = vk::BufferCopy { src_offset: 0, dst_offset: 0, size: bytes };
    gpu.record(vec![staged], move |gpu, cmd| unsafe { gpu.device.cmd_copy_buffer(cmd, from, to, &[region]) })?;
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_volume::print::VoxelPrintSettings;
    use voxear_core::math::Vec3;

    fn cube() -> VoxelPrint {
        let palette = vec![[200, 40, 40, 255]];
        VoxelPrint::from_voxels([16; 3], 16, Vec3::ZERO, palette, VoxelPrintSettings::default(), |_| 1)
    }

    #[test]
    fn a_print_is_halved_once_for_a_ring_and_again_only_when_it_is_another_print() {
        let print = Arc::new(cube());
        let halved = Halved::default();
        let first = halved.of(&print, 1);
        assert!(Arc::ptr_eq(&first, &halved.of(&print, 1)), "the same print is halved once");
        let mut other = cube();
        other.id = print.id;
        let other = Arc::new(other);
        assert!(!Arc::ptr_eq(&first, &halved.of(&other, 1)), "another print of the same number is halved again");
        assert!(Arc::ptr_eq(&print, &halved.of(&print, 0)), "a ring that does not halve holds the print itself");
    }

    #[test]
    fn words_hold_a_record_for_each_print_and_voxels_for_those_held() {
        let print = Arc::new(cube());
        let words = prints_words(&[Some(print.clone()), None]);
        assert_eq!(words[0], 2);
        let record = &words[PRINTS_AT..PRINTS_AT + PRINT_WORDS];
        assert_eq!(record[3] as usize, PRINTS_AT + 2 * PRINT_WORDS, "its grid follows the records");
        assert_eq!(&record[6..9], &print.size);
        assert!(words[PRINTS_AT + PRINT_WORDS..PRINTS_AT + 2 * PRINT_WORDS].iter().all(|&w| w == 0));
        let materials = print.materials.len().div_ceil(4);
        let footprint = print.footprint().len();
        let len = PRINTS_AT + 2 * PRINT_WORDS + print.grid.len() + print.bricks.len() + materials + footprint;
        assert_eq!(words.len(), len);
    }
}
