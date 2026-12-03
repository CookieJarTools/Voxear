//! The GPU's memory as Voxear takes it: every allocation goes through
//! [`Gpu::allocate`], which counts what is held and refuses past a cap where
//! one is set, and what a failed path dropped without destroying is let go
//! once the GPU is idle ([`Gpu::free_dropped`]).

use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};

use anyhow::Result;
use ash::vk;
use gpu_allocator::{
    AllocationError,
    vulkan::{Allocation, AllocationCreateDesc, Allocator},
};

use crate::device::Gpu;

/// The environment variable that caps the GPU memory Voxear may take, as
/// `3G`, `2500M` or a number of bytes: past it, an allocation fails as if
/// the GPU had run out, to test what a smaller card does.
pub const MEMORY_CAP_VARIABLE: &str = "VOXEAR_GPU_MEMORY";

/// The GPU's memory against what Voxear may take of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemoryBudget {
    /// Bytes Voxear holds in allocations, on the GPU and beside it.
    pub held: u64,
    /// Bytes of the GPU's own memory this program uses, as the driver
    /// counts it, or `held` where it does not say or a cap is set.
    pub used: u64,
    /// Bytes of the GPU's own memory this program may use, other programs'
    /// share taken off: the driver's budget, the cap where one is set, or
    /// the whole of the GPU's largest heap where the driver does not say.
    pub budget: u64,
    /// Bytes of the GPU's largest heap of its own memory.
    pub total: u64,
    /// Whether `budget` is a cap set on Voxear ([`MEMORY_CAP_VARIABLE`]).
    pub capped: bool,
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
    /// Takes memory from the allocator, counting it, and refusing as out of
    /// memory past the cap where one is set.
    pub(crate) fn allocate(&self, allocator: &mut Allocator, desc: &AllocationCreateDesc<'_>) -> Result<Allocation> {
        let cap = self.memory_cap.load(Ordering::Relaxed);
        let held = self.memory_held.load(Ordering::Relaxed);
        if cap > 0 && held + desc.requirements.size > cap {
            return Err(AllocationError::OutOfMemory.into());
        }
        let allocation = allocator.allocate(desc)?;
        self.memory_held.fetch_add(allocation.size(), Ordering::Relaxed);
        Ok(allocation)
    }

    /// Gives memory back to the allocator.
    pub(crate) fn release(&self, allocator: &mut Allocator, allocation: Allocation) {
        self.memory_held.fetch_sub(allocation.size().min(self.memory_held.load(Ordering::Relaxed)), Ordering::Relaxed);
        let _ = allocator.free(allocation);
    }

    /// Caps the memory Voxear may take of the GPU, as
    /// [`MEMORY_CAP_VARIABLE`] does; none to take what the driver allows.
    pub fn set_memory_cap(&self, cap: Option<u64>) {
        self.memory_cap.store(cap.unwrap_or(0), Ordering::Relaxed);
    }

    /// The GPU's memory against what Voxear may take of it.
    pub fn memory_budget(&self) -> MemoryBudget {
        let held = self.memory_held.load(Ordering::Relaxed);
        let cap = self.memory_cap.load(Ordering::Relaxed);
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
        match cap {
            0 => MemoryBudget { held, used, budget: allowed, total, capped: false },
            // Capped, what Voxear holds is all it is reckoned to use, and the budget no more than the driver allows.
            _ => MemoryBudget {
                held,
                used: held,
                budget: cap.min(allowed.saturating_sub(used) + held),
                total,
                capped: true,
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
}
