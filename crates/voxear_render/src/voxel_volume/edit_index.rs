//! An endless Voxel Volume's edits by where they reach, for the CPU's
//! questions about its voxels ([`super::solid`]): a ray asks, at each step,
//! how far the nearest filled edit is, and each voxel it looks at which
//! edits reach it. With tens of thousands of Voxel Prints set down over a
//! level, going through every edit for each made a pointer's ray over the
//! ground take tens of milliseconds.
//!
//! Each edit's reach is kept, and the edit is noted in every cell of
//! [`CELL`] metres across that its reach covers; an edit wider than
//! [`WIDE`] cells each way is kept apart, and looked at always. An index is
//! kept for each list of edits as long as the list is, and grows with it
//! where edits are only added after the last, as a brush adds them.

use std::sync::{Arc, LazyLock, Mutex, Weak};

use voxear_core::math::Vec3;
use voxear_terrain::coord_hash::CoordMap;

use super::edits::Buffer;
use super::{VoxelEdit, VoxelEdits, VoxelShape};

/// How wide a cell is, in metres.
const CELL: f32 = 8.0;
/// How many cells each way an edit may cover before it is kept apart.
const WIDE: i32 = 16;
/// How many edits added after an index's cells were made are looked
/// through one by one before the cells are made again with them.
const MOST_ADDED: usize = 1024;

/// The edits of a list by where they reach: the cells, shared by the
/// indexes of a list copied and added to, and the edits added since.
#[derive(Clone)]
pub(super) struct EditIndex {
    cells: Arc<Cells>,
    /// The reaches of the edits after those the cells hold, and whether each
    /// fills.
    added: Vec<(Vec3, Vec3, bool)>,
    /// The last edit's reach as it was indexed, which tells a list changed
    /// in place from one only added to.
    last: Option<(Vec3, Vec3)>,
}

/// Edits by the cells their reaches cover.
struct Cells {
    /// Each edit's reach, least and most corners, in metres from the
    /// volume's corner, and whether it fills.
    reaches: Vec<(Vec3, Vec3, bool)>,
    /// The edits each cell holds, by their place in the list, in order.
    cells: CoordMap<[i32; 2], Vec<u32>>,
    /// The edits too wide for the cells, in order.
    wide: Vec<u32>,
}

/// The indexes kept, each with the buffer of the list it is of and how many
/// of its edits it holds.
static KEPT: LazyLock<Mutex<Vec<(Weak<Buffer>, Arc<EditIndex>)>>> = LazyLock::new(|| Mutex::new(Vec::new()));

/// How many indexes are kept for the copies of one list, the longest.
const MOST_KEPT_A_LIST: usize = 4;

/// The index of `edits`: the one kept for a copy of that list as long,
/// else one grown from the longest kept for a shorter copy of it, or from
/// the index of a list it was copied from and added to; else made anew.
pub(super) fn index_of(edits: &VoxelEdits) -> Arc<EditIndex> {
    let mut kept = KEPT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    kept.retain(|(list, _)| list.strong_count() > 0);
    // Copies of one list share their edits as far as the shorter reaches: what a shorter copy's index holds is so.
    let of_list = kept.iter().filter(|(list, _)| edits.reads(list)).map(|(_, index)| index);
    if let Some(index) = of_list.clone().find(|index| index.len() == edits.len()) {
        return index.clone();
    }
    let from = match of_list.filter(|index| index.len() < edits.len()).max_by_key(|index| index.len()) {
        Some(from) => Some(from.clone()),
        // A list copied to add to it: the index of the list it was copied from, grown.
        None => kept
            .iter()
            .map(|(_, index)| index)
            .filter(|index| index.starts(edits))
            .max_by_key(|index| index.len())
            .cloned(),
    };
    let index = Arc::new(match from {
        Some(from) => from.grown(&edits[from.len()..]),
        None => EditIndex::of(edits),
    });
    kept.push((edits.buffer(), index.clone()));
    // The shortest of a list's indexes go first.
    let buffer = edits.buffer();
    let mut of_list: Vec<usize> =
        kept.iter().enumerate().filter(|(_, (list, _))| list.ptr_eq(&buffer)).map(|(at, _)| at).collect();
    if of_list.len() > MOST_KEPT_A_LIST {
        of_list.sort_by_key(|&at| kept[at].1.len());
        let gone: Vec<usize> = of_list[..of_list.len() - MOST_KEPT_A_LIST].to_vec();
        let mut at = 0;
        kept.retain(|_| {
            at += 1;
            !gone.contains(&(at - 1))
        });
    }
    index
}

impl EditIndex {
    fn of(edits: &[VoxelEdit]) -> Self {
        let mut cells =
            Cells { reaches: Vec::with_capacity(edits.len()), cells: CoordMap::default(), wide: Vec::new() };
        cells.add(edits.iter().map(|edit| {
            let (low, high) = edit.reach();
            (low, high, edit.fills())
        }));
        Self { cells: Arc::new(cells), added: Vec::new(), last: edits.last().map(VoxelEdit::reach) }
    }

    /// How many edits it holds.
    fn len(&self) -> usize {
        self.cells.reaches.len() + self.added.len()
    }

    /// The reach of edit `e`, and whether it fills.
    fn reach(&self, e: usize) -> (Vec3, Vec3, bool) {
        let held = self.cells.reaches.len();
        if e < held { self.cells.reaches[e] } else { self.added[e - held] }
    }

    /// It with `edits` added after those it has: the cells shared, and made
    /// again once many are added.
    fn grown(&self, edits: &[VoxelEdit]) -> Self {
        let mut grown = self.clone();
        grown.added.extend(edits.iter().map(|edit| {
            let (low, high) = edit.reach();
            (low, high, edit.fills())
        }));
        grown.last = edits.last().map(VoxelEdit::reach).or(self.last);
        if grown.added.len() > MOST_ADDED {
            let mut cells = Cells {
                reaches: Vec::with_capacity(grown.len()),
                cells: self.cells.cells.clone(),
                wide: self.cells.wide.clone(),
            };
            cells.reaches.extend_from_slice(&self.cells.reaches);
            cells.add(grown.added.drain(..));
            grown.cells = Arc::new(cells);
        }
        grown
    }

    /// Whether it is of a list that `edits` begins with, as far as its first,
    /// middle and last edits' reaches tell.
    fn starts(&self, edits: &[VoxelEdit]) -> bool {
        let n = self.len();
        n > 0
            && n <= edits.len()
            && self.last == Some(edits[n - 1].reach())
            && [0, n / 2].into_iter().all(|e| {
                let (low, high, _) = self.reach(e);
                edits[e].reach() == (low, high)
            })
    }

    /// The edits whose reach meets the box from `low` to `high`, in metres
    /// from the volume's corner, by their place in the list, in order.
    pub fn near(&self, low: Vec3, high: Vec3) -> Vec<usize> {
        let meets = |(least, most, _): (Vec3, Vec3, bool)| least.cmple(high).all() && most.cmpge(low).all();
        let held = self.cells.reaches.len();
        let (from, to) = (cell_of(low), cell_of(high));
        let mut found: Vec<usize>;
        // A box over many cells goes through every edit, which is no more work then.
        if (to[0] - from[0] + 1) * (to[1] - from[1] + 1) > WIDE * WIDE {
            found = (0..held).filter(|&e| meets(self.cells.reaches[e])).collect();
        } else {
            let mut near: Vec<u32> =
                self.cells.wide.iter().copied().filter(|&e| meets(self.cells.reaches[e as usize])).collect();
            for z in from[1]..=to[1] {
                for x in from[0]..=to[0] {
                    if let Some(edits) = self.cells.cells.get(&[x, z]) {
                        near.extend(edits.iter().copied().filter(|&e| meets(self.cells.reaches[e as usize])));
                    }
                }
            }
            near.sort_unstable();
            near.dedup();
            found = near.into_iter().map(|e| e as usize).collect();
        }
        found.extend((0..self.added.len()).filter(|&a| meets(self.added[a])).map(|a| held + a));
        found
    }

    /// How far point `p` (in metres from the volume's corner) is from what
    /// any edit of `edits` may fill, in metres: looked for within `look`
    /// metres each way, and `look` where none is that near.
    pub fn fill_distance(&self, edits: &[VoxelEdit], p: Vec3, look: f32) -> f32 {
        let distance = |e: usize| {
            let (low, high, fills) = self.reach(e);
            if !fills {
                return f32::MAX;
            }
            match edits[e].shape {
                VoxelShape::Ball { at, radius } => p.distance(at) - radius,
                _ => (low - p).max(p - high).max(Vec3::ZERO).length(),
            }
        };
        let held = self.cells.reaches.len();
        let mut near = self.cells.wide.iter().map(|&e| distance(e as usize)).fold(look, f32::min);
        near = (held..self.len()).map(distance).fold(near, f32::min);
        let (from, to) = (cell_of(p - look), cell_of(p + look));
        for z in from[1]..=to[1] {
            for x in from[0]..=to[0] {
                if let Some(cell) = self.cells.cells.get(&[x, z]) {
                    near = cell.iter().map(|&e| distance(e as usize)).fold(near, f32::min);
                }
            }
        }
        near
    }
}

impl Cells {
    /// Notes edits by their reaches, added after those it has.
    fn add(&mut self, reaches: impl Iterator<Item = (Vec3, Vec3, bool)>) {
        for (low, high, fills) in reaches {
            let e = self.reaches.len() as u32;
            self.reaches.push((low, high, fills));
            let (from, to) = (cell_of(low), cell_of(high));
            if to[0] - from[0] >= WIDE || to[1] - from[1] >= WIDE {
                self.wide.push(e);
                continue;
            }
            for z in from[1]..=to[1] {
                for x in from[0]..=to[0] {
                    self.cells.entry([x, z]).or_default().push(e);
                }
            }
        }
    }
}

/// The cell a point is in, along X and Z.
fn cell_of(p: Vec3) -> [i32; 2] {
    [(p.x / CELL).floor() as i32, (p.z / CELL).floor() as i32]
}

#[cfg(test)]
mod tests {
    use voxear_core::math::Quat;

    use super::*;
    use crate::VoxelMaterial;

    fn scattered(count: usize) -> Vec<VoxelEdit> {
        (0..count)
            .map(|i| {
                let at = Vec3::new((i * 37 % 1000) as f32, 20.0, (i * 91 % 1000) as f32);
                match i % 3 {
                    0 => VoxelEdit::ball(at, 1.5, None),
                    1 => VoxelEdit::ball(at, 2.0, Some(VoxelMaterial::Rock)),
                    _ => VoxelEdit::boxed(
                        at,
                        Vec3::new(3.0, 2.0, 1.0),
                        Quat::from_rotation_y(0.7),
                        Some(VoxelMaterial::Bricks),
                    ),
                }
            })
            .chain([VoxelEdit::boxed(Vec3::new(500.0, 0.0, 500.0), Vec3::new(900.0, 1.0, 900.0), Quat::IDENTITY, None)])
            .collect()
    }

    #[test]
    fn the_edits_near_a_box_and_the_nearest_fill_are_those_going_through_every_edit_finds() {
        let edits = scattered(3000);
        let index = EditIndex::of(&edits);
        for (i, low) in
            [[3.0, 18.0, 5.0], [500.0, 0.0, 500.0], [999.0, 21.0, 2.0], [120.5, 19.0, 640.25]].into_iter().enumerate()
        {
            let low = Vec3::from(low);
            let high = low + Vec3::splat(1.0 + i as f32 * 3.0);
            let every: Vec<usize> = (0..edits.len())
                .filter(|&e| {
                    let (least, most) = edits[e].reach();
                    least.cmple(high).all() && most.cmpge(low).all()
                })
                .collect();
            assert_eq!(index.near(low, high), every, "the edits near {low}");
            let nearest = edits
                .iter()
                .filter(|edit| edit.fills())
                .map(|edit| match edit.shape {
                    VoxelShape::Ball { at, radius } => low.distance(at) - radius,
                    _ => {
                        let (least, most) = edit.reach();
                        (least - low).max(low - most).max(Vec3::ZERO).length()
                    }
                })
                .fold(f32::MAX, f32::min);
            assert_eq!(index.fill_distance(&edits, low, 16.0), nearest.min(16.0), "the nearest fill to {low}");
        }
    }

    #[test]
    fn an_index_grows_with_edits_added_and_is_made_again_for_a_list_changed() {
        let mut edits = VoxelEdits::from(scattered(200));
        let first = index_of(&edits);
        assert!(Arc::ptr_eq(&first, &index_of(&edits)), "kept while the list is the same");
        drop(first);
        let added = edits.len();
        edits.push(VoxelEdit::ball(Vec3::new(7.0, 20.0, 7.0), 1.0, Some(VoxelMaterial::Rock)));
        let grown = index_of(&edits);
        assert_eq!(grown.near(Vec3::new(6.5, 19.5, 6.5), Vec3::new(7.5, 20.5, 7.5)).last(), Some(&added));
        drop(grown);
        // Taken back and one other added: as many as before, the last another.
        edits.truncate(added);
        edits.push(VoxelEdit::ball(Vec3::new(900.0, 20.0, 900.0), 1.0, None));
        let again = index_of(&edits);
        assert!(again.near(Vec3::new(6.5, 19.5, 6.5), Vec3::new(7.5, 20.5, 7.5)).iter().all(|&e| e < added));
        assert_eq!(again.near(Vec3::new(899.5, 19.5, 899.5), Vec3::new(900.5, 20.5, 900.5)).last(), Some(&added));
        // Copied to add to it, as while the renderer holds the list: grown from the index of the list copied.
        let copied: VoxelEdits =
            edits.iter().cloned().chain([VoxelEdit::ball(Vec3::new(400.0, 20.0, 3.0), 1.0, None)]).collect();
        let grown = index_of(&copied);
        assert_eq!(grown.near(Vec3::new(399.5, 19.5, 2.5), Vec3::new(400.5, 20.5, 3.5)).last(), Some(&(added + 1)));
        assert_eq!(grown.near(Vec3::new(899.5, 19.5, 899.5), Vec3::new(900.5, 20.5, 900.5)).last(), Some(&added));
    }

    #[test]
    fn an_index_grown_an_edit_at_a_time_past_its_cells_finds_what_going_through_every_edit_finds() {
        let all = scattered(3000);
        let mut index = EditIndex::of(&all[..1000]);
        for k in 1000..all.len() {
            index = index.grown(&all[k..k + 1]);
        }
        assert!(index.added.len() <= MOST_ADDED, "its cells made again as it grew");
        for low in [[3.0, 18.0, 5.0], [500.0, 0.0, 500.0], [120.5, 19.0, 640.25], [740.0, 19.0, 370.0]] {
            let low = Vec3::from(low);
            let high = low + Vec3::splat(6.0);
            let every: Vec<usize> = (0..all.len())
                .filter(|&e| {
                    let (least, most) = all[e].reach();
                    least.cmple(high).all() && most.cmpge(low).all()
                })
                .collect();
            assert_eq!(index.near(low, high), every, "the edits near {low}");
        }
    }
}
