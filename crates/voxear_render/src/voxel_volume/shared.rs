//! Buffers that every ring of an endless volume reads alike, kept once: the
//! Voxel Prints' voxels, a generator's biomes and its programs are the same
//! words in each ring, and the prints alone are hundreds of megabytes in a
//! world with thousands of them.
//!
//! A buffer is found again by its GPU and a key worked out from what it
//! holds, while any ring still holds it; the last ring to let it go gives it
//! back to be destroyed once no frame reads it.

use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, Weak};

use anyhow::Result;
use voxear_rhi::{Buffer, Gpu, vk::Handle};

struct Held {
    device: u64,
    key: (u64, u64),
    buffer: Buffer,
}

/// A buffer held by one or more rings.
pub(crate) struct Shared(Arc<Held>);

static KEPT: Mutex<Vec<Weak<Held>>> = Mutex::new(Vec::new());

impl std::ops::Deref for Shared {
    type Target = Buffer;

    fn deref(&self) -> &Buffer {
        &self.0.buffer
    }
}

impl Shared {
    /// Lets it go: the buffer, to be destroyed, where no other ring holds it.
    pub fn release(self) -> Option<Buffer> {
        Arc::into_inner(self.0).map(|held| held.buffer)
    }
}

/// The key of what `words` hold, and how many there are.
pub(crate) fn key_of(words: &[u32]) -> (u64, u64) {
    let mut hasher = std::hash::DefaultHasher::new();
    words.hash(&mut hasher);
    (hasher.finish(), words.len() as u64)
}

/// The buffer on `gpu` kept for `key`, or one `make` makes, kept from now on
/// for as long as anything holds it.
pub(crate) fn shared(gpu: &Gpu, key: (u64, u64), make: impl FnOnce() -> Result<Buffer>) -> Result<Shared> {
    let device = gpu.device.handle().as_raw();
    let mut kept = KEPT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    kept.retain(|held| held.strong_count() > 0);
    if let Some(held) = kept.iter().filter_map(Weak::upgrade).find(|held| held.device == device && held.key == key) {
        return Ok(Shared(held));
    }
    let held = Arc::new(Held { device, key, buffer: make()? });
    kept.push(Arc::downgrade(&held));
    Ok(Shared(held))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_words_give_the_same_key_and_others_another() {
        assert_eq!(key_of(&[1, 2, 3]), key_of(&[1, 2, 3]));
        assert_ne!(key_of(&[1, 2, 3]), key_of(&[1, 2, 4]));
        assert_ne!(key_of(&[1, 2, 3]), key_of(&[1, 2, 3, 0]));
    }
}
