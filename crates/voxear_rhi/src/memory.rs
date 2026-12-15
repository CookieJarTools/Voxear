//! The GPU's memory as Voxear takes it: every allocation goes through
//! [`Gpu::allocate`], which counts what is held, refuses past a cap where
//! one is set, and, where the renderer allows it, puts what does not fit in
//! the GPU's own memory in the computer's instead ([`Gpu::set_memory_spill`]).
//! What a failed path dropped without destroying is let go once the GPU is
//! idle ([`Gpu::free_dropped`]). A program with a window says so
//! ([`Gpu::claim_window`]), so another Voxear window on the same GPU leaves
//! it room.

use std::{
    collections::HashSet,
    fs::File,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::Result;
use ash::vk;
use gpu_allocator::{
    AllocationError, MemoryLocation,
    vulkan::{Allocation, AllocationCreateDesc, AllocationScheme, Allocator},
};

use crate::device::Gpu;

/// The environment variable that caps the GPU memory Voxear may take, as
/// `3G`, `2500M` or a number of bytes: past it, an allocation fails as if
/// the GPU had run out, to test what a smaller card does.
pub const MEMORY_CAP_VARIABLE: &str = "VOXEAR_GPU_MEMORY";

/// How often the other Voxear windows on the GPU are counted again.
const RECOUNT: Duration = Duration::from_secs(2);

/// The GPU's memory against what Voxear may take of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemoryBudget {
    /// Bytes Voxear holds in allocations in the GPU's own memory.
    pub held: u64,
    /// Bytes of the GPU's own memory this program uses, as the driver
    /// counts it, or `held` where it does not say or a cap is set.
    pub used: u64,
    /// Bytes of the GPU's own memory this program may use, other programs'
    /// share taken off: the driver's budget, the cap where one is set, or
    /// the whole of the GPU's largest heap where the driver does not say.
    /// With other Voxear windows open on the same GPU, half of what is
    /// left is left to them.
    pub budget: u64,
    /// Bytes of the GPU's largest heap of its own memory.
    pub total: u64,
    /// Whether `budget` is a cap set on Voxear ([`MEMORY_CAP_VARIABLE`]).
    pub capped: bool,
    /// Bytes Voxear holds in the computer's memory, which the GPU reads
    /// more slowly: uploads and readbacks on their way, and what was
    /// spilled.
    pub system: u64,
    /// Of `system`, the bytes that were meant for the GPU's own memory and
    /// went to the computer's as the GPU's was full.
    pub spilled: u64,
    /// Other Voxear windows open on the same GPU, counted where this
    /// program has a window.
    pub others: u32,
}

impl MemoryBudget {
    /// How many bytes more may be taken.
    pub fn left(&self) -> u64 {
        self.budget.saturating_sub(self.used)
    }
}

/// Reads a size such as `3G`, `2500M`, `512K` or `1073741824`.
pub fn parse_size(text: &str) -> Option<u64> {
    let text = text.trim();
    let (number, unit) = match text.char_indices().find(|(_, c)| c.is_ascii_alphabetic()) {
        Some((at, _)) => (&text[..at], text[at..].trim_end_matches(['B', 'b'])),
        None => (text, ""),
    };
    let scale: u64 = match unit.to_ascii_uppercase().as_str() {
        "" => 1,
        "K" => 1 << 10,
        "M" => 1 << 20,
        "G" => 1 << 30,
        _ => return None,
    };
    let number: f64 = number.trim().parse().ok()?;
    (number > 0.0).then(|| (number * scale as f64) as u64)
}

/// The cap set by [`MEMORY_CAP_VARIABLE`], where it is set and reads.
pub(crate) fn cap_from_environment() -> u64 {
    let Ok(text) = std::env::var(MEMORY_CAP_VARIABLE) else { return 0 };
    match parse_size(&text) {
        Some(cap) => {
            tracing::info!("GPU memory capped at {} MB ({MEMORY_CAP_VARIABLE})", cap >> 20);
            cap
        }
        None => {
            tracing::warn!("{MEMORY_CAP_VARIABLE}={text} is not a size, as 3G or 2500M: not capped");
            0
        }
    }
}

/// What a device holds of the GPU's memory and the computer's.
pub(crate) struct MemoryState {
    /// The cap on the GPU's own memory Voxear may take, 0 for none.
    pub(crate) cap: AtomicU64,
    /// Bytes held in the GPU's own memory, and in the computer's.
    held: AtomicU64,
    system: AtomicU64,
    /// Bytes spilled, and where each spilled allocation is (its memory and
    /// offset), so letting it go counts it off.
    spilled: AtomicU64,
    spilled_at: Mutex<HashSet<(u64, u64)>>,
    /// Whether what does not fit in the GPU's own memory goes to the
    /// computer's, and whether that has been said.
    spill: AtomicBool,
    warned: AtomicBool,
    /// The memory types outside the GPU's own memory, as a mask.
    host_types: u32,
    /// The GPU's own id, the same in every program, which windows are
    /// counted by.
    uuid: [u8; 16],
    /// Whether this program has a window on the GPU, and the other Voxear
    /// windows on it as last counted.
    windowed: AtomicBool,
    others: Mutex<Option<(Instant, u32)>>,
}

impl MemoryState {
    pub(crate) fn new(instance: &ash::Instance, physical: vk::PhysicalDevice) -> Self {
        let memory = unsafe { instance.get_physical_device_memory_properties(physical) };
        let heaps = memory.memory_heaps_as_slice();
        let host_types = memory.memory_types_as_slice().iter().enumerate().fold(0, |mask, (i, kind)| {
            let heap = heaps[kind.heap_index as usize];
            let host = !kind.property_flags.contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
                && !heap.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL);
            if host { mask | 1 << i } else { mask }
        });
        let mut id = vk::PhysicalDeviceIDProperties::default();
        let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut id);
        unsafe { instance.get_physical_device_properties2(physical, &mut properties) };
        Self {
            cap: AtomicU64::new(cap_from_environment()),
            held: AtomicU64::new(0),
            system: AtomicU64::new(0),
            spilled: AtomicU64::new(0),
            spilled_at: Mutex::new(HashSet::new()),
            spill: AtomicBool::new(false),
            warned: AtomicBool::new(false),
            host_types,
            uuid: id.device_uuid,
            windowed: AtomicBool::new(false),
            others: Mutex::new(None),
        }
    }

    /// The other Voxear windows on this GPU, counted again every [`RECOUNT`].
    fn others(&self) -> u32 {
        if !self.windowed.load(Ordering::Relaxed) {
            return 0;
        }
        let mut others = self.others.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match *others {
            Some((at, count)) if at.elapsed() < RECOUNT => count,
            _ => {
                let count = windows_open(&windows_folder(), &self.uuid, std::process::id());
                *others = Some((Instant::now(), count));
                count
            }
        }
    }
}

/// The budget left this program, using `used` of `allowed`, with `others`
/// Voxear windows open on the same GPU: all of it alone, else what it uses
/// and half of the rest, so a window opened beside another, or one going
/// into play beside an editor, has room to grow.
pub(crate) fn shared_budget(used: u64, allowed: u64, others: u32) -> u64 {
    match others {
        0 => allowed,
        _ => used + allowed.saturating_sub(used) / 2,
    }
}

fn key(allocation: &Allocation) -> (u64, u64) {
    use ash::vk::Handle;
    (unsafe { allocation.memory() }.as_raw(), allocation.offset())
}

/// Takes `bytes` off `counter`, never below nothing.
fn count_off(counter: &AtomicU64, bytes: u64) {
    let _ = counter.try_update(Ordering::Relaxed, Ordering::Relaxed, |held| Some(held.saturating_sub(bytes)));
}

/// The folder where each program with a Voxear window keeps a file locked
/// for as long as it runs, named by its GPU and its process.
fn windows_folder() -> PathBuf {
    std::env::temp_dir().join("voxear-windows")
}

fn hex(uuid: &[u8; 16]) -> String {
    uuid.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// How many programs other than `me` hold a window's file locked in
/// `folder` for the GPU `uuid`. Files no program holds are left over from
/// one that ended without letting go, and are taken away.
pub(crate) fn windows_open(folder: &Path, uuid: &[u8; 16], me: u32) -> u32 {
    let Ok(entries) = std::fs::read_dir(folder) else { return 0 };
    let prefix = format!("{}-", hex(uuid));
    let mine = format!("{prefix}{me}.lock");
    let mut count = 0;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with(&prefix) || !name.ends_with(".lock") || name == mine {
            continue;
        }
        let Ok(file) = File::options().read(true).write(true).open(entry.path()) else { continue };
        match file.try_lock() {
            Err(std::fs::TryLockError::WouldBlock) => count += 1,
            Ok(()) => {
                let _ = file.unlock();
                let _ = std::fs::remove_file(entry.path());
            }
            Err(_) => {}
        }
    }
    count
}

/// Where this program says it has a window on a GPU: a file locked for as
/// long as any of its windows on that GPU are open, and how many are.
static CLAIMS: Mutex<Vec<([u8; 16], usize, Option<(File, PathBuf)>)>> = Mutex::new(Vec::new());

/// This program's window on a GPU, counted by other Voxear programs on the
/// same GPU while it is held (see [`Gpu::claim_window`]).
pub struct WindowClaim {
    uuid: [u8; 16],
}

impl Drop for WindowClaim {
    fn drop(&mut self) {
        let mut claims = CLAIMS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(at) = claims.iter().position(|(uuid, ..)| *uuid == self.uuid) else { return };
        claims[at].1 -= 1;
        if claims[at].1 == 0
            && let (_, _, Some((file, path))) = claims.remove(at)
        {
            let _ = file.unlock();
            drop(file);
            let _ = std::fs::remove_file(path);
        }
    }
}

/// A buffer or image dropped with its memory still held, as when a failed
/// path drops what it made before it failed: kept until the GPU that made
/// it is idle and lets it go.
pub(crate) enum Dropped {
    Buffer { gpu: u64, handle: vk::Buffer, memory: Vec<Allocation> },
    Image { gpu: u64, handle: vk::Image, views: Vec<vk::ImageView>, memory: Option<Allocation> },
}

impl Dropped {
    fn gpu(&self) -> u64 {
        match self {
            Self::Buffer { gpu, .. } | Self::Image { gpu, .. } => *gpu,
        }
    }
}

static DROPPED: Mutex<Vec<Dropped>> = Mutex::new(Vec::new());
static NEXT_GPU: AtomicU64 = AtomicU64::new(1);

/// A number no other GPU device made by this program has, which what it
/// makes carries so what is dropped goes back to it.
pub(crate) fn next_gpu() -> u64 {
    NEXT_GPU.fetch_add(1, Ordering::Relaxed)
}

pub(crate) fn dropped(resource: Dropped) {
    DROPPED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(resource);
}

impl Gpu {
    /// Takes memory from the allocator, counting it. Past the cap where one
    /// is set, or with the GPU's own memory full, it fails as out of
    /// memory, or, where spilling is allowed ([`Gpu::set_memory_spill`]),
    /// takes the computer's memory instead.
    pub(crate) fn allocate(&self, allocator: &mut Allocator, desc: &AllocationCreateDesc<'_>) -> Result<Allocation> {
        let state = &self.memory;
        let cap = state.cap.load(Ordering::Relaxed);
        let held = state.held.load(Ordering::Relaxed);
        let on_gpu = matches!(desc.location, MemoryLocation::GpuOnly | MemoryLocation::CpuToGpu);
        let refused = on_gpu && cap > 0 && held + desc.requirements.size > cap;
        let first = match refused {
            true => Err(AllocationError::OutOfMemory),
            false => allocator.allocate(desc),
        };
        let allocation = match first {
            Ok(allocation) => allocation,
            Err(AllocationError::OutOfMemory) if on_gpu && state.spill.load(Ordering::Relaxed) => {
                self.spill(allocator, desc)?
            }
            Err(error) => return Err(error.into()),
        };
        match allocation.memory_properties().contains(vk::MemoryPropertyFlags::DEVICE_LOCAL) {
            true => state.held.fetch_add(allocation.size(), Ordering::Relaxed),
            false => state.system.fetch_add(allocation.size(), Ordering::Relaxed),
        };
        Ok(allocation)
    }

    /// Takes the computer's memory for what was asked of the GPU's own,
    /// which was full: slower for the GPU to reach, but drawn all the same.
    fn spill(&self, allocator: &mut Allocator, desc: &AllocationCreateDesc<'_>) -> Result<Allocation> {
        let state = &self.memory;
        let types = desc.requirements.memory_type_bits & state.host_types;
        if types == 0 {
            return Err(AllocationError::OutOfMemory.into());
        }
        let requirements = vk::MemoryRequirements { memory_type_bits: types, ..desc.requirements };
        let spilled = AllocationCreateDesc {
            name: desc.name,
            requirements,
            // What the CPU writes stays where it can write it.
            location: match desc.location {
                MemoryLocation::CpuToGpu => MemoryLocation::CpuToGpu,
                _ => MemoryLocation::Unknown,
            },
            linear: desc.linear,
            allocation_scheme: AllocationScheme::GpuAllocatorManaged,
        };
        let allocation = allocator.allocate(&spilled).map_err(|error| match error {
            AllocationError::NoCompatibleMemoryTypeFound => AllocationError::OutOfMemory,
            error => error,
        })?;
        state.spilled.fetch_add(allocation.size(), Ordering::Relaxed);
        state.spilled_at.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(key(&allocation));
        let megabytes = allocation.size() >> 20;
        match state.warned.swap(true, Ordering::Relaxed) {
            false => tracing::warn!(
                "the GPU's memory is full: {} ({megabytes} MB) and what does not fit after it go in the computer's memory, which is slower to draw from",
                desc.name
            ),
            true => tracing::debug!("{} ({megabytes} MB) in the computer's memory", desc.name),
        }
        Ok(allocation)
    }

    /// Gives memory back to the allocator.
    pub(crate) fn release(&self, allocator: &mut Allocator, allocation: Allocation) {
        let state = &self.memory;
        let size = allocation.size();
        match allocation.memory_properties().contains(vk::MemoryPropertyFlags::DEVICE_LOCAL) {
            true => count_off(&state.held, size),
            false => count_off(&state.system, size),
        }
        if state.spilled.load(Ordering::Relaxed) > 0
            && state.spilled_at.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(&key(&allocation))
        {
            count_off(&state.spilled, size);
        }
        let _ = allocator.free(allocation);
    }

    /// Caps the memory Voxear may take of the GPU, as
    /// [`MEMORY_CAP_VARIABLE`] does; none to take what the driver allows.
    pub fn set_memory_cap(&self, cap: Option<u64>) {
        self.memory.cap.store(cap.unwrap_or(0), Ordering::Relaxed);
    }

    /// Lets what does not fit in the GPU's own memory, past the cap or with
    /// the GPU full, go in the computer's memory in place of failing: the
    /// renderer allows it outside its frames, where nothing can be cut to
    /// make room, and in them once all it can cut is cut.
    pub fn set_memory_spill(&self, spill: bool) {
        self.memory.spill.store(spill, Ordering::Relaxed);
    }

    /// Whether what does not fit goes in the computer's memory.
    pub fn memory_spill(&self) -> bool {
        self.memory.spill.load(Ordering::Relaxed)
    }

    /// Says this program has a window on this GPU, for as long as what this
    /// gives is held: a Voxear window that opens on the same GPU meanwhile
    /// leaves this one room, and this one leaves those room
    /// ([`MemoryBudget::others`]).
    pub fn claim_window(&self) -> WindowClaim {
        let uuid = self.memory.uuid;
        self.memory.windowed.store(true, Ordering::Relaxed);
        let mut claims = CLAIMS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match claims.iter_mut().find(|(claimed, ..)| *claimed == uuid) {
            Some((_, count, _)) => *count += 1,
            None => {
                let folder = windows_folder();
                let path = folder.join(format!("{}-{}.lock", hex(&uuid), std::process::id()));
                let file = std::fs::create_dir_all(&folder)
                    .and_then(|()| File::create(&path))
                    .and_then(|file| file.lock().map(|()| file));
                if let Err(error) = &file {
                    tracing::debug!("could not say a window is open on the GPU, in {}: {error}", path.display());
                }
                claims.push((uuid, 1, file.ok().map(|file| (file, path))));
            }
        }
        WindowClaim { uuid }
    }

    /// The GPU's memory against what Voxear may take of it.
    pub fn memory_budget(&self) -> MemoryBudget {
        let state = &self.memory;
        let held = state.held.load(Ordering::Relaxed);
        let cap = state.cap.load(Ordering::Relaxed);
        let system = state.system.load(Ordering::Relaxed);
        let spilled = state.spilled.load(Ordering::Relaxed);
        let mut budget = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
        let mut properties = vk::PhysicalDeviceMemoryProperties2::default();
        if self.info.memory_budget {
            properties = properties.push_next(&mut budget);
        }
        unsafe { self.instance.get_physical_device_memory_properties2(self.physical, &mut properties) };
        let heaps = properties.memory_properties.memory_heaps_as_slice();
        let largest = (0..heaps.len())
            .filter(|&i| heaps[i].flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL))
            .max_by_key(|&i| heaps[i].size);
        let total = largest.map_or(0, |i| heaps[i].size);
        let (used, allowed) = match (largest, self.info.memory_budget) {
            (Some(i), true) => (budget.heap_usage[i], budget.heap_budget[i]),
            _ => (held, total),
        };
        // Another Voxear window on the GPU may grow, as an editor does going into play: each leaves the others half
        // of what is left.
        let others = state.others();
        let allowed = shared_budget(used, allowed, others);
        let budget = MemoryBudget { held, used, budget: allowed, total, capped: false, system, spilled, others };
        match cap {
            0 => budget,
            // Capped, what Voxear holds is all it is reckoned to use, and the budget no more than the driver allows.
            _ => MemoryBudget {
                used: held,
                budget: cap.min(allowed.saturating_sub(used) + held),
                capped: true,
                ..budget
            },
        }
    }

    /// The bytes held in allocations whose names start with `prefix`.
    pub fn memory_of(&self, prefix: &str) -> u64 {
        let allocator = self.allocator.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let report = allocator.generate_report();
        report.allocations.iter().filter(|allocation| allocation.name.starts_with(prefix)).map(|a| a.size).sum()
    }

    /// Lets go of what was dropped without being destroyed: only once the
    /// GPU is done with everything, as after [`Gpu::wait_idle`].
    pub fn free_dropped(&self) {
        let mine: Vec<Dropped> = {
            let mut all = DROPPED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let (mine, others) = all.drain(..).partition(|dropped| dropped.gpu() == self.serial);
            *all = others;
            mine
        };
        if mine.is_empty() {
            return;
        }
        let mut allocator = self.allocator.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        for dropped in mine {
            match dropped {
                Dropped::Buffer { handle, memory, .. } => {
                    unsafe { self.device.destroy_buffer(handle, None) };
                    memory.into_iter().for_each(|allocation| self.release(&mut allocator, allocation));
                }
                Dropped::Image { handle, views, memory, .. } => {
                    unsafe {
                        views.into_iter().for_each(|view| self.device.destroy_image_view(view, None));
                        self.device.destroy_image(handle, None);
                    }
                    memory.into_iter().for_each(|allocation| self.release(&mut allocator, allocation));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_with_their_units() {
        assert_eq!(parse_size("3G"), Some(3 << 30));
        assert_eq!(parse_size("2500M"), Some(2500 << 20));
        assert_eq!(parse_size("1.5GB"), Some(3 << 29));
        assert_eq!(parse_size("4096"), Some(4096));
        assert_eq!(parse_size("lots"), None);
        assert_eq!(parse_size("0"), None);
    }

    #[test]
    fn another_window_on_the_gpu_is_left_half_of_what_is_free() {
        const MB: u64 = 1 << 20;
        assert_eq!(shared_budget(1000 * MB, 5000 * MB, 0), 5000 * MB);
        assert_eq!(shared_budget(1000 * MB, 5000 * MB, 1), 3000 * MB);
        assert_eq!(shared_budget(6000 * MB, 5000 * MB, 2), 6000 * MB, "over the budget, nothing more is given");
    }

    #[test]
    fn windows_are_counted_by_their_locked_files_and_files_left_over_are_taken_away() {
        let folder = std::env::temp_dir().join(format!("voxear-windows-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (gpu, other_gpu) = ([7u8; 16], [9u8; 16]);
        let file = |uuid: &[u8; 16], pid: u32| folder.join(format!("{}-{pid}.lock", hex(uuid)));
        // Another program's window, held; one on another GPU; and one whose program ended without letting go.
        let held = File::create(file(&gpu, 101)).unwrap();
        held.lock().unwrap();
        let elsewhere = File::create(file(&other_gpu, 102)).unwrap();
        elsewhere.lock().unwrap();
        File::create(file(&gpu, 103)).unwrap();
        // This program's own is never counted.
        let mine = File::create(file(&gpu, 1)).unwrap();
        mine.lock().unwrap();
        assert_eq!(windows_open(&folder, &gpu, 1), 1);
        assert!(!file(&gpu, 103).exists(), "the file left over is taken away");
        drop(held);
        assert_eq!(windows_open(&folder, &gpu, 1), 0, "closed, it is no longer counted");
        assert_eq!(windows_open(&folder, &other_gpu, 1), 1);
        drop((elsewhere, mine));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
