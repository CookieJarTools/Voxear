//! An endless Voxel Volume's edits, as a list that copies share.
//!
//! The renderer keeps the list it last made columns with while the game adds
//! to the volume's own. Edits are only ever added at the end, so a copy is a
//! length into a buffer the copies share: adding to the copy that reaches
//! the buffer's end writes the edit in place, and only a copy that is behind
//! the end makes a buffer of its own. Two copies of one buffer are the same
//! as far as the shorter reaches without looking at an edit.

use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::ops::Deref;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Weak};

use super::VoxelEdit;

/// How many edits a new buffer has room for at least.
const LEAST_ROOM: usize = 16;

/// The last mark given a list as it changed.
static LAST_MARK: AtomicU64 = AtomicU64::new(0);

fn next_mark() -> u64 {
    LAST_MARK.fetch_add(1, Ordering::Relaxed) + 1
}

/// A list of edits whose copies share what they hold. Reads as a slice.
#[derive(Clone)]
pub struct VoxelEdits {
    buffer: Arc<Buffer>,
    len: usize,
    /// A number of its own each time it changes, kept by its copies.
    mark: u64,
}

/// The edits copies of a list share: room for a number of them, of which
/// those before `taken` are written.
pub(super) struct Buffer {
    slots: Box<[UnsafeCell<MaybeUninit<VoxelEdit>>]>,
    /// How many slots are written. Grows only, but for a buffer no copy
    /// shares.
    taken: AtomicUsize,
}

// A slot is written once, by the one copy that took it, before any other
// copy can reach it: a copy reads only the slots before its own length.
unsafe impl Send for Buffer {}
unsafe impl Sync for Buffer {}

impl Buffer {
    fn with_room(room: usize) -> Self {
        let slots = (0..room.max(LEAST_ROOM)).map(|_| UnsafeCell::new(MaybeUninit::uninit())).collect();
        Self { slots, taken: AtomicUsize::new(0) }
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        let taken = *self.taken.get_mut();
        for slot in &mut self.slots[..taken] {
            // SAFETY: the slots before `taken` are written, and dropped only here.
            unsafe { slot.get_mut().assume_init_drop() };
        }
    }
}

impl VoxelEdits {
    /// An empty list.
    pub fn new() -> Self {
        Self { buffer: Arc::new(Buffer::with_room(0)), len: 0, mark: 0 }
    }

    /// Adds `edit` at the end.
    pub fn push(&mut self, edit: VoxelEdit) {
        let room = self.buffer.slots.len();
        let at_end = self.len < room
            && self.buffer.taken.compare_exchange(self.len, self.len + 1, Ordering::AcqRel, Ordering::Acquire).is_ok();
        if !at_end {
            self.move_to_own_buffer(self.len + 1);
            *Arc::get_mut(&mut self.buffer).expect("a buffer of its own").taken.get_mut() = self.len + 1;
        }
        // SAFETY: the slot at `len` was taken by this copy alone, and no copy reads it before it is written.
        unsafe { (*self.buffer.slots[self.len].get()).write(edit) };
        self.len += 1;
        self.mark = next_mark();
    }

    /// Keeps the first `len` edits.
    pub fn truncate(&mut self, len: usize) {
        if len >= self.len {
            return;
        }
        // A buffer no copy shares lets go of what is past `len`; a shared one keeps it for the copies that read it.
        if let Some(buffer) = Arc::get_mut(&mut self.buffer) {
            let taken = buffer.taken.get_mut();
            for slot in &mut buffer.slots[len..*taken] {
                // SAFETY: written slots, which no copy reads any longer.
                unsafe { slot.get_mut().assume_init_drop() };
            }
            *taken = len;
        }
        self.len = len;
        self.mark = next_mark();
    }

    /// Makes this copy's buffer its own, with room for `least` edits, its
    /// edits copied into it.
    fn move_to_own_buffer(&mut self, least: usize) {
        let buffer = Buffer::with_room(least.max(self.len * 2));
        for (slot, edit) in buffer.slots.iter().zip(self.iter()) {
            // SAFETY: a new buffer, not yet shared.
            unsafe { (*slot.get()).write(edit.clone()) };
        }
        buffer.taken.store(self.len, Ordering::Release);
        self.buffer = Arc::new(buffer);
    }

    /// A number that is the same for copies of the list as it was, and
    /// another once either is changed.
    pub fn mark(&self) -> u64 {
        self.mark
    }

    /// Whether `other` is the same list: both copies of one, as long.
    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.buffer, &other.buffer) && self.len == other.len
    }

    /// How many edits at the start it and `other` have alike: the shorter
    /// one's length for copies of one list, without looking at an edit.
    pub fn alike(&self, other: &Self) -> usize {
        match Arc::ptr_eq(&self.buffer, &other.buffer) {
            true => self.len.min(other.len),
            false => self.iter().zip(other.iter()).take_while(|(a, b)| a == b).count(),
        }
    }

    /// The buffer it reads, to know a list by.
    pub(super) fn buffer(&self) -> Weak<Buffer> {
        Arc::downgrade(&self.buffer)
    }

    /// Whether it reads `buffer`.
    pub(super) fn reads(&self, buffer: &Weak<Buffer>) -> bool {
        std::ptr::eq(Arc::as_ptr(&self.buffer), buffer.as_ptr())
    }
}

impl Default for VoxelEdits {
    fn default() -> Self {
        Self::new()
    }
}

impl Deref for VoxelEdits {
    type Target = [VoxelEdit];

    fn deref(&self) -> &[VoxelEdit] {
        // SAFETY: the first `len` slots are written and never written again while a copy reads them;
        // `UnsafeCell<MaybeUninit<T>>` is laid out as `T`.
        unsafe { std::slice::from_raw_parts(self.buffer.slots.as_ptr().cast::<VoxelEdit>(), self.len) }
    }
}

impl PartialEq for VoxelEdits {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len && (Arc::ptr_eq(&self.buffer, &other.buffer) || **self == **other)
    }
}

impl std::fmt::Debug for VoxelEdits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl From<Vec<VoxelEdit>> for VoxelEdits {
    fn from(edits: Vec<VoxelEdit>) -> Self {
        let mut list = Self { buffer: Arc::new(Buffer::with_room(edits.len())), len: 0, mark: 0 };
        list.extend(edits);
        list
    }
}

impl FromIterator<VoxelEdit> for VoxelEdits {
    fn from_iter<I: IntoIterator<Item = VoxelEdit>>(edits: I) -> Self {
        let mut list = Self::new();
        list.extend(edits);
        list
    }
}

impl Extend<VoxelEdit> for VoxelEdits {
    fn extend<I: IntoIterator<Item = VoxelEdit>>(&mut self, edits: I) {
        edits.into_iter().for_each(|edit| self.push(edit));
    }
}

impl<'a> IntoIterator for &'a VoxelEdits {
    type Item = &'a VoxelEdit;
    type IntoIter = std::slice::Iter<'a, VoxelEdit>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

#[cfg(test)]
mod tests {
    use voxear_core::math::Vec3;

    use super::*;

    fn ball(x: f32) -> VoxelEdit {
        VoxelEdit::ball(Vec3::new(x, 0.0, 0.0), 1.0, None)
    }

    #[test]
    fn adding_to_a_copy_at_the_end_shares_the_buffer_and_leaves_the_other_copy_as_it_was() {
        let mut list: VoxelEdits = (0..100).map(|x| ball(x as f32)).collect();
        let held = list.clone();
        list.push(ball(100.0));
        assert!(Arc::ptr_eq(&list.buffer, &held.buffer), "written in place");
        assert_eq!((held.len(), list.len()), (100, 101));
        assert_eq!(list.alike(&held), 100);
        assert!(!list.same(&held) && list[..100] == held[..]);
        assert_eq!(list[100], ball(100.0));
    }

    #[test]
    fn a_copy_behind_the_end_adds_to_a_buffer_of_its_own() {
        let mut list: VoxelEdits = (0..10).map(|x| ball(x as f32)).collect();
        let mut behind = list.clone();
        list.push(ball(10.0));
        behind.push(ball(-1.0));
        assert!(!Arc::ptr_eq(&list.buffer, &behind.buffer));
        assert_eq!((list[10].clone(), behind[10].clone()), (ball(10.0), ball(-1.0)));
        assert_eq!(list.alike(&behind), 10);
    }

    #[test]
    fn taking_edits_back_keeps_them_for_a_copy_that_reads_them() {
        let mut list: VoxelEdits = (0..40).map(|x| ball(x as f32)).collect();
        let held = list.clone();
        list.truncate(30);
        list.push(ball(-5.0));
        assert_eq!(held.len(), 40);
        assert_eq!(held[35], ball(35.0));
        assert_eq!((list.len(), list[30].clone()), (31, ball(-5.0)));
        // Not shared: taken back in place, and added to again in the same buffer.
        let mut own: VoxelEdits = (0..40).map(|x| ball(x as f32)).collect();
        let buffer = Arc::as_ptr(&own.buffer);
        own.truncate(5);
        own.push(ball(-1.0));
        assert_eq!((own.len(), std::ptr::eq(Arc::as_ptr(&own.buffer), buffer)), (6, true));
    }

    #[test]
    fn copies_added_to_on_threads_each_keep_their_own_edits() {
        let list: VoxelEdits = (0..50).map(|x| ball(x as f32)).collect();
        let lists: Vec<VoxelEdits> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|t| {
                    let mut copy = list.clone();
                    scope.spawn(move || {
                        for k in 0..200 {
                            copy.push(ball(1000.0 * t as f32 + k as f32));
                        }
                        copy
                    })
                })
                .collect();
            handles.into_iter().map(|handle| handle.join().unwrap()).collect()
        });
        for (t, copy) in lists.iter().enumerate() {
            assert_eq!(copy.len(), 250);
            assert!(copy[..50] == list[..]);
            assert!((0..200).all(|k| copy[50 + k] == ball(1000.0 * t as f32 + k as f32)));
        }
    }
}
