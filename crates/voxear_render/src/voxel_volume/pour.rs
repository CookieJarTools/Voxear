//! Water placed in an endless Voxel Volume: kept as voxels set one at a
//! time ([`VoxelChanges`]), a kind of water each, so it is saved, sent over
//! the network and drawn as the other voxels set are.
//!
//! Water only fills what is open: it never takes the place of ground, a
//! paving or a print. Where it is poured it falls to what holds it and
//! fills the hollow there, a layer at a time from the bottom, up to the
//! level it was poured at, or to the rim where the hollow would spill over
//! it first. A hollow that reaches further than [`REACH`] metres, or holds
//! more than [`MOST_POURED`] voxels, at a level spills there: water poured
//! on open ground runs away and nothing is left.
//!
//! A hollow dug beside water, the rivers' and lakes' or water placed
//! before, fills from it up to that water's level. Water an edit carves or
//! fills over is taken away; what is left of it stays where it stands.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use voxear_core::math::{IVec3, Vec3};

use super::{
    MOST_VOXELS_A_METRE, VoxelChanges, VoxelEdit, VoxelKind, VoxelSolids, VoxelVolume, VoxelWaterPoint,
    changes::WATER_SHADES, rivers,
};

/// How far across from where it was poured a hollow may reach, in metres,
/// before the water is taken to spill out of it.
pub const REACH: f32 = 16.0;
/// The most voxels of water one pour fills.
pub const MOST_POURED: usize = 1 << 20;
/// How many metres of water each shade is deeper than the one before
/// (`WATER_SHADE_DEPTH` in `shaders/voxel_world.slang`).
const SHADE_DEPTH: f32 = 0.3;
/// The most voxels of an edit looked through for what it opened beside
/// water.
const MOST_LOOKED_THROUGH: i64 = 1 << 24;
/// How many voxels a side the solid voxels are found in at a time.
const CHUNK: i32 = 16;

/// What water placed did: how many voxels it filled, and the level its
/// top stands at, in metres from the volume's corner.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VoxelPoured {
    pub voxels: usize,
    pub level: Option<f32>,
}

impl VoxelPoured {
    fn and(self, other: Self) -> Self {
        let level = match (self.level, other.level) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        Self { voxels: self.voxels + other.voxels, level }
    }
}

const SIDES: [IVec3; 6] = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z, IVec3::Y, IVec3::NEG_Y];

/// What is open to water in a volume, found as it is asked for: its solid
/// voxels a chunk at a time, its rivers' water a column at a time, and the
/// voxels of water placed.
struct Open {
    solids: VoxelSolids,
    chunks: HashMap<[i32; 3], Box<[bool]>>,
    rivers: Option<Arc<rivers::RiverLayer>>,
    floor: f32,
    tops: HashMap<[i32; 2], Option<i32>>,
    tall: i32,
}

impl Open {
    fn of(volume: &VoxelVolume) -> Option<Self> {
        let solids = VoxelSolids::of(volume)?;
        let per = volume.voxels_per_metre.clamp(1, MOST_VOXELS_A_METRE);
        let rivers = volume.generator.as_ref().and_then(|generator| rivers::layer_of(generator, volume.voxel_metres()));
        let floor = volume.generator.as_ref().map_or(0.0, |generator| generator.floor);
        let tall = (volume.size.y * per as f32).floor() as i32;
        Some(Self { solids, chunks: HashMap::new(), rivers, floor, tops: HashMap::new(), tall })
    }

    fn changes(&self) -> &VoxelChanges {
        &self.solids.volume().changes
    }

    fn voxel(&self) -> f32 {
        self.solids.voxel()
    }

    fn solid(&mut self, c: IVec3) -> bool {
        if c.y < 1 || c.y >= self.tall {
            return true;
        }
        let chunk = c.to_array().map(|a| a.div_euclid(CHUNK));
        let solids = &self.solids;
        let solid = self.chunks.entry(chunk).or_insert_with(|| {
            let mut solid = vec![false; (CHUNK * CHUNK * CHUNK) as usize];
            solids.fill(chunk.map(|a| a * CHUNK), [CHUNK; 3], &mut solid);
            solid.into_boxed_slice()
        });
        let l = c.to_array().map(|a| a.rem_euclid(CHUNK));
        solid[(l[0] + CHUNK * (l[1] + CHUNK * l[2])) as usize]
    }

    /// The voxel the rivers' water over column (`x`, `z`) tops out in.
    fn river_top(&mut self, x: i32, z: i32) -> Option<i32> {
        let (rivers, floor) = (self.rivers.as_ref()?, self.floor);
        *self.tops.entry([x, z]).or_insert_with(|| rivers.water_top(x, z, floor))
    }

    /// Whether `c` is water already: placed, or the rivers'.
    fn wet(&mut self, c: IVec3) -> bool {
        self.changes().is_water(c) || (self.river_top(c.x, c.z).is_some_and(|top| c.y <= top) && !self.solid(c))
    }

    /// Whether water may fill `c`: neither solid nor water.
    fn open(&mut self, c: IVec3) -> bool {
        !self.solid(c) && !self.wet(c)
    }

    /// How high the water `c` is in stands: its top voxel.
    fn top_of(&mut self, c: IVec3) -> i32 {
        if !self.changes().is_water(c) {
            return self.river_top(c.x, c.z).unwrap_or(c.y);
        }
        let mut top = c;
        while self.changes().is_water(top + IVec3::Y) {
            top.y += 1;
        }
        top.y
    }

    /// The water a hollow holds, poured in at each of `seeds` and filled to
    /// `level` at most: each falls to what holds it, and the hollow fills
    /// from there a layer at a time until the next layer would spill.
    fn settle(&mut self, seeds: &[IVec3], level: i32) -> Vec<IVec3> {
        let reach = (REACH / self.voxel()).ceil() as i32;
        let mut starts: Vec<IVec3> = Vec::new();
        let mut dropped = HashSet::new();
        for &seed in seeds {
            if !self.open(seed) {
                continue;
            }
            let mut c = seed;
            while c.y > 1 && self.open(c - IVec3::Y) {
                c.y -= 1;
            }
            if c.y <= level && dropped.insert(c) {
                starts.push(c);
            }
        }
        starts.sort_by_key(|c| (c.y, c.x, c.z));
        let mut filled: HashSet<IVec3> = HashSet::new();
        // Voxels of a layer found to spill: another start there spills too.
        let mut spills: HashSet<IVec3> = HashSet::new();
        for start in starts {
            if filled.contains(&start) || spills.contains(&start) {
                continue;
            }
            let (mut basin, spilled) = self.basin(start, level, reach, MOST_POURED - filled.len());
            spills.extend(spilled);
            filled.extend(basin.drain(..));
        }
        let mut cells: Vec<IVec3> = filled.into_iter().collect();
        cells.sort_by_key(|c| (c.x, c.z, c.y));
        cells
    }

    /// The hollow `start` lies at the bottom of, filled a layer at a time up
    /// to `level`: what it holds, and the voxels of the first layer that
    /// spills, reaching further than `reach` voxels across or holding more
    /// than `most`.
    fn basin(&mut self, start: IVec3, level: i32, reach: i32, most: usize) -> (Vec<IVec3>, Vec<IVec3>) {
        let mut seen: HashSet<IVec3> = HashSet::new();
        let mut order: Vec<IVec3> = Vec::new();
        let mut waiting: BTreeMap<i32, Vec<IVec3>> = BTreeMap::new();
        waiting.entry(start.y).or_default().push(start);
        let mut layer = start.y;
        while layer <= level {
            let mut stack: Vec<IVec3> = Vec::new();
            while let Some(entry) = waiting.first_entry().filter(|entry| *entry.key() <= layer) {
                stack.extend(entry.remove());
            }
            let before = order.len();
            let mut spilled = false;
            while let Some(c) = stack.pop() {
                if seen.contains(&c) || !self.open(c) {
                    continue;
                }
                if (c.x - start.x).abs() > reach || (c.z - start.z).abs() > reach || order.len() >= most {
                    spilled = true;
                    break;
                }
                seen.insert(c);
                order.push(c);
                for side in SIDES {
                    let n = c + side;
                    if seen.contains(&n) || !self.open(n) {
                        continue;
                    }
                    match n.y <= layer {
                        true => stack.push(n),
                        false => waiting.entry(n.y).or_default().push(n),
                    }
                }
            }
            if spilled {
                let spill: Vec<IVec3> = order.drain(before..).filter(|c| c.y == layer).collect();
                return (order, spill);
            }
            layer += 1;
        }
        (order, Vec::new())
    }
}

/// Sets each of `cells` to water, shaded by how deep it lies under the top
/// of the water in its column, with the water there before.
fn lay(volume: &mut VoxelVolume, open: &mut Open, cells: &[IVec3]) -> VoxelPoured {
    if cells.is_empty() {
        return VoxelPoured::default();
    }
    let voxel = open.voxel();
    let mut columns: BTreeMap<[i32; 2], (i32, i32)> = BTreeMap::new();
    for c in cells {
        let column = columns.entry([c.x, c.z]).or_insert((c.y, c.y));
        *column = (column.0.min(c.y), column.1.max(c.y));
    }
    // Each column's water reaches down through what was there before, to its bed.
    for (&[x, z], (low, _)) in columns.iter_mut() {
        while open.wet(IVec3::new(x, *low - 1, z)) {
            *low -= 1;
        }
    }
    let changes = Arc::make_mut(&mut volume.changes);
    let mut level = i32::MIN;
    for c in cells {
        let (low, high) = columns[&[c.x, c.z]];
        let deep = (high - low + 1) as f32 * voxel;
        let shade = (deep / SHADE_DEPTH).floor().clamp(0.0, f32::from(WATER_SHADES - 1)) as u8;
        changes.set(*c, Some(VoxelKind::water(shade)));
        level = level.max(high);
    }
    VoxelPoured { voxels: cells.len(), level: Some((level + 1) as f32 * voxel) }
}

/// Pours water into endless volume `volume` at each of `cells` (in voxels
/// from its corner): it falls to what holds it and fills the hollow there
/// as high as `level` (a voxel from the volume's floor), or to the hollow's
/// rim, as high as it holds, for none. Gives what it filled.
pub fn pour(volume: &mut VoxelVolume, cells: &[IVec3], level: Option<i32>) -> VoxelPoured {
    if cells.is_empty() {
        return VoxelPoured::default();
    }
    let Some(mut open) = Open::of(volume) else { return VoxelPoured::default() };
    let level = level.unwrap_or(open.tall);
    let filled = open.settle(cells, level);
    lay(volume, &mut open, &filled)
}

/// The voxels from `low` to `high` an edit reaches, as `edit` holds each,
/// with each column's ground.
fn reach_of(edit: &VoxelEdit, voxel: f32) -> (IVec3, IVec3) {
    let (least, most) = edit.reach();
    ((least / voxel).floor().as_ivec3() - 1, (most / voxel).ceil().as_ivec3() + 1)
}

/// Fills edit `edit`, a shape filled with water, into endless volume
/// `volume`: the water poured in at the lowest voxel the shape holds that
/// is open in each column, to the level of its top. Gives what it filled.
pub fn fill(volume: &mut VoxelVolume, edit: &VoxelEdit) -> VoxelPoured {
    let Some(mut open) = Open::of(volume) else { return VoxelPoured::default() };
    let voxel = open.voxel();
    let (low, high) = reach_of(edit, voxel);
    let size = high - low + 1;
    let heights = open.solids.heights([low.x, low.z], [size.x, size.z]);
    let mut seeds = Vec::new();
    let mut level = i32::MIN;
    for z in 0..size.z {
        for x in 0..size.x {
            let ground = heights[(x + size.x * z) as usize];
            let mut lowest = None;
            for y in (low.y.max(1)..=high.y).rev() {
                let c = IVec3::new(low.x + x, y, low.z + z);
                if !edit.held(c, voxel, ground).water() {
                    continue;
                }
                level = level.max(y);
                if open.open(c) {
                    lowest = Some(c);
                }
            }
            seeds.extend(lowest);
        }
    }
    let filled = open.settle(&seeds, level);
    lay(volume, &mut open, &filled)
}

/// Keeps endless volume `volume`'s water as it should be after `edit` was
/// made in it: the water within what the edit carves, fills or prints taken
/// away, and a hollow it dug beside water filled from it to that water's
/// level. Gives what was filled.
pub fn after_edit(volume: &mut VoxelVolume, edit: &VoxelEdit) -> VoxelPoured {
    let voxel = 1.0 / volume.voxels_per_metre.clamp(1, MOST_VOXELS_A_METRE) as f32;
    let (low, high) = reach_of(edit, voxel);
    let size = high - low + 1;
    // With no water anywhere in the volume there is nothing to take away or fill from: a carve somewhere dry costs
    // nothing, and the ground's heights are not worked out.
    let has_rivers = volume.generator.as_ref().is_some_and(|generator| generator.world.has_rivers());
    if !has_rivers && !volume.changes.any_water() {
        return VoxelPoured::default();
    }
    let Some(solids) = VoxelSolids::of(volume) else { return VoxelPoured::default() };
    // Water the edit reaches is taken away; the ground's height is worked out only for a column holding water.
    let water = volume.changes.water_in(low, high);
    let mut grounds: HashMap<[i32; 2], i32> = HashMap::new();
    let mut taken = HashSet::new();
    for c in water {
        let ground = *grounds.entry([c.x, c.z]).or_insert_with(|| solids.heights([c.x, c.z], [1, 1])[0]);
        if edit.held(c, voxel, ground) != super::VoxelHeld::Not {
            taken.insert(c);
        }
    }
    if !taken.is_empty() {
        let changes = Arc::make_mut(&mut volume.changes);
        taken.iter().for_each(|&c| changes.unset(c));
    }
    // Only what an edit opens fills; one too large to look through voxel by voxel, a whole street, is left dry.
    let digs = edit.fill.is_none() || edit.clear > 0.0 || edit.print().is_some();
    let cells = i64::from(size.x) * i64::from(size.y) * i64::from(size.z);
    if !digs || cells > MOST_LOOKED_THROUGH {
        return VoxelPoured::default();
    }
    let placed = volume.changes.any_water();
    if !has_rivers && !placed {
        return VoxelPoured::default();
    }
    let Some(mut open) = Open::of(volume) else { return VoxelPoured::default() };
    // Water beside what it opened is within its box or a voxel round it: with none there, as for nearly every dab of
    // a brush, nothing fills, and its voxels are not looked through one by one.
    let (round_low, round_high) = (low - 1, high + 1);
    let placed_round = placed && !volume.changes.water_in(round_low, round_high).is_empty();
    let river_round = has_rivers
        && (round_low.z..=round_high.z)
            .any(|z| (round_low.x..=round_high.x).any(|x| open.river_top(x, z).is_some_and(|top| top >= round_low.y)));
    if !placed_round && !river_round {
        return VoxelPoured::default();
    }
    let heights = solids.heights([low.x, low.z], [size.x, size.z]);
    let held = |c: IVec3| edit.held(c, voxel, heights[((c.x - low.x) + size.x * (c.z - low.z)) as usize]);
    // What the edit opened beside water still standing, by the level of that water.
    let mut seeds: BTreeMap<i32, Vec<IVec3>> = BTreeMap::new();
    for z in low.z..=high.z {
        for x in low.x..=high.x {
            for y in low.y.max(1)..=high.y {
                let c = IVec3::new(x, y, z);
                if taken.contains(&c) || held(c) != super::VoxelHeld::Air || !open.open(c) {
                    continue;
                }
                let mut source = None;
                for side in SIDES {
                    let n = c + side;
                    if side != IVec3::Y && open.wet(n) {
                        let top = open.top_of(n);
                        source = Some(source.map_or(top, |s: i32| s.max(top)));
                    }
                }
                if let Some(level) = source.filter(|&level| level >= c.y) {
                    seeds.entry(level).or_default().push(c);
                }
            }
        }
    }
    let mut poured = VoxelPoured::default();
    for (level, cells) in seeds.into_iter().rev() {
        let filled = open.settle(&cells, level);
        poured = poured.and(lay(volume, &mut open, &filled));
        open = match Open::of(volume) {
            Some(open) => open,
            None => break,
        };
    }
    poured
}

/// Keeps endless volume `volume`'s water as it should be after the voxels
/// at `cells` were dug out one at a time: a hollow dug beside water fills
/// from it.
pub fn after_dig(volume: &mut VoxelVolume, cells: &[IVec3]) -> VoxelPoured {
    let has_rivers = volume.generator.as_ref().is_some_and(|generator| generator.world.has_rivers());
    if cells.is_empty() || (!has_rivers && !volume.changes.any_water()) {
        return VoxelPoured::default();
    }
    let Some(mut open) = Open::of(volume) else { return VoxelPoured::default() };
    let mut seeds: BTreeMap<i32, Vec<IVec3>> = BTreeMap::new();
    for &c in cells {
        if !open.open(c) {
            continue;
        }
        let mut source = None;
        for side in SIDES {
            if side != IVec3::Y && open.wet(c + side) {
                let top = open.top_of(c + side);
                source = Some(source.map_or(top, |s: i32| s.max(top)));
            }
        }
        if let Some(level) = source.filter(|&level| level >= c.y) {
            seeds.entry(level).or_default().push(c);
        }
    }
    let mut poured = VoxelPoured::default();
    for (level, cells) in seeds.into_iter().rev() {
        let filled = open.settle(&cells, level);
        poured = poured.and(lay(volume, &mut open, &filled));
        open = match Open::of(volume) {
            Some(open) => open,
            None => break,
        };
    }
    poured
}

/// The water placed in endless volume `volume`, its corner at `corner`, at
/// `at` in the world: its surface over the place, as far as two metres
/// under it or a metre over it, and no current, as placed water lies still.
pub fn placed_water_at(volume: &VoxelVolume, corner: Vec3, at: Vec3) -> Option<VoxelWaterPoint> {
    let changes = &volume.changes;
    if !volume.endless || !changes.any_water() {
        return None;
    }
    let per = volume.voxels_per_metre.clamp(1, MOST_VOXELS_A_METRE) as f32;
    let cell = ((at - corner) * per).floor().as_ivec3();
    let found = (0..=per as i32 * 2)
        .map(|down| cell - IVec3::Y * down)
        .chain((1..=per as i32).map(|up| cell + IVec3::Y * up))
        .find(|&c| changes.is_water(c))?;
    let mut top = found;
    while changes.is_water(top + IVec3::Y) {
        top.y += 1;
    }
    Some(VoxelWaterPoint { height: corner.y + (top.y + 1) as f32 / per, current: Vec3::ZERO })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{VoxelGround, VoxelMaterial};

    fn flat() -> VoxelVolume {
        let mut volume = VoxelVolume {
            endless: true,
            voxels_per_metre: 16,
            ground: Some(VoxelGround { height: 2.0, hills: 0.0, grass: 0.0, flowers: 0.0, ..VoxelGround::default() }),
            ..VoxelVolume::default()
        };
        volume.size.y = 16.0;
        volume.trees.clear();
        volume
    }

    fn dig(volume: &mut VoxelVolume, edit: VoxelEdit) {
        Arc::make_mut(&mut volume.edits).push(edit.clone());
        after_edit(volume, &edit);
    }

    fn water(volume: &VoxelVolume) -> Vec<IVec3> {
        volume.changes.water_in(IVec3::splat(-10_000), IVec3::splat(10_000))
    }

    #[test]
    fn water_poured_into_a_pit_fills_it_to_its_rim_and_takes_nothing_solid() {
        let mut volume = flat();
        let top = VoxelSolids::of(&volume).unwrap().heights([0, 0], [1, 1])[0];
        // A pit a metre across and half a metre deep, its floor at the ground less 8.
        let at = Vec3::new(4.0, (top + 1) as f32 / 16.0, 4.0);
        dig(&mut volume, VoxelEdit::boxed(at - Vec3::Y * 0.5, Vec3::new(1.0, 0.5, 1.0), Default::default(), None));
        // Poured from a metre over it.
        let poured = pour(&mut volume, &[IVec3::new(64, top + 16, 64)], None);
        assert_eq!(poured.voxels, 16 * 16 * 8, "{poured:?}");
        assert_eq!(poured.level, Some(at.y));
        let solids = VoxelSolids::of(&volume).unwrap();
        let mut solid = vec![false; 32 * 32 * 32];
        solids.fill([48, top - 15, 48], [32; 3], &mut solid);
        assert!(water(&volume).iter().all(|c| {
            let l = *c - IVec3::new(48, top - 15, 48);
            !solid[(l.x + 32 * (l.y + 32 * l.z)) as usize]
        }));
        // Water stands in it as the ground's top, and things float on it.
        let point = placed_water_at(&volume, Vec3::ZERO, at - Vec3::Y * 0.2).unwrap();
        assert_eq!(point.height, at.y);
    }

    #[test]
    fn a_camera_in_water_of_voxels_is_under_a_body_of_water_level_with_its_top() {
        let mut volume = flat();
        let top = VoxelSolids::of(&volume).unwrap().heights([0, 0], [1, 1])[0];
        let at = Vec3::new(4.0, (top + 1) as f32 / 16.0, 4.0);
        dig(&mut volume, VoxelEdit::boxed(at - Vec3::Y * 0.5, Vec3::new(1.0, 0.5, 1.0), Default::default(), None));
        pour(&mut volume, &[IVec3::new(64, top + 16, 64)], None);
        let mut world = voxear_ecs::World::new();
        world.spawn((volume, voxear_scene::Transform::default()));
        let camera = at - Vec3::Y * 0.3;
        let body = crate::water_bodies::voxel_water(&world, camera, [0.0; 4]).expect("in the water");
        assert_eq!(body.kind, crate::water_bodies::WATER_BLOCKS);
        assert_eq!(body.to_world[3][1], at.y);
        assert!(body.size[1] > 0.3, "{:?}", body.size);
        // Well over it, there is none.
        assert!(crate::water_bodies::voxel_water(&world, at + Vec3::Y * 3.0, [0.0; 4]).is_none());
    }

    #[test]
    fn water_poured_to_a_level_fills_a_pit_no_higher() {
        let mut volume = flat();
        let top = VoxelSolids::of(&volume).unwrap().heights([0, 0], [1, 1])[0];
        let ground = (top + 1) as f32 / 16.0;
        dig(
            &mut volume,
            VoxelEdit::boxed(Vec3::new(4.0, ground - 0.5, 4.0), Vec3::new(1.0, 0.5, 1.0), Default::default(), None),
        );
        let poured = pour(&mut volume, &[IVec3::new(64, top + 8, 64)], Some(top - 4));
        assert_eq!(poured.voxels, 16 * 16 * 4);
        // A shape of water poured into the half-full pit raises it to the shape's top.
        let ball = VoxelEdit::ball(Vec3::new(4.0, ground - 0.1, 4.0), 0.05, Some(VoxelMaterial::Water));
        assert_eq!(fill(&mut volume, &ball).voxels, 16 * 16 * 3);
    }

    #[test]
    fn water_poured_on_open_ground_runs_away() {
        let mut volume = flat();
        let top = VoxelSolids::of(&volume).unwrap().heights([0, 0], [1, 1])[0];
        assert_eq!(pour(&mut volume, &[IVec3::new(64, top + 4, 64)], None).voxels, 0);
        assert!(water(&volume).is_empty());
    }

    #[test]
    fn a_pit_dug_beside_a_pond_fills_to_its_level_and_digging_takes_water_away() {
        let mut volume = flat();
        let top = VoxelSolids::of(&volume).unwrap().heights([0, 0], [1, 1])[0];
        let ground = (top + 1) as f32 / 16.0;
        dig(
            &mut volume,
            VoxelEdit::boxed(Vec3::new(4.0, ground - 0.5, 4.0), Vec3::new(1.0, 0.5, 1.0), Default::default(), None),
        );
        pour(&mut volume, &[IVec3::new(64, top, 64)], None);
        let before = water(&volume).len();
        // A trench from the pond's side, a quarter of a metre deep: it fills to the pond's level.
        dig(
            &mut volume,
            VoxelEdit::boxed(Vec3::new(5.0, ground - 0.25, 4.0), Vec3::new(1.0, 0.25, 0.5), Default::default(), None),
        );
        let after = water(&volume).len();
        assert_eq!(after - before, 16 * 8 * 4, "{before} {after}");
        // A ball scooped out of the pond's water alone takes it away.
        let ball = VoxelEdit::ball(Vec3::new(4.0, ground, 4.0), 0.2, None);
        dig(&mut volume, ball.clone());
        let scooped = water(&volume).len();
        assert!(scooped < after);
        assert!(water(&volume).iter().all(|c| ball.held(*c, 1.0 / 16.0, top) == crate::VoxelHeld::Not));
        // Ground filled over water takes its place.
        let filled = VoxelEdit::ball(Vec3::new(4.5, ground - 0.25, 4.5), 0.2, Some(VoxelMaterial::Dirt));
        dig(&mut volume, filled);
        assert!(water(&volume).len() < scooped);
    }

    #[test]
    fn a_box_of_water_over_a_pit_fills_it_and_none_is_left_in_the_air() {
        let mut volume = flat();
        let top = VoxelSolids::of(&volume).unwrap().heights([0, 0], [1, 1])[0];
        let ground = (top + 1) as f32 / 16.0;
        dig(
            &mut volume,
            VoxelEdit::boxed(Vec3::new(4.0, ground - 0.5, 4.0), Vec3::new(1.0, 0.5, 1.0), Default::default(), None),
        );
        let poured = fill(
            &mut volume,
            &VoxelEdit::boxed(
                Vec3::new(4.0, ground - 0.5, 4.0),
                Vec3::splat(2.0),
                Default::default(),
                Some(VoxelMaterial::Water),
            ),
        );
        assert_eq!(poured.voxels, 16 * 16 * 8);
        assert!(water(&volume).iter().all(|c| c.y <= top));
    }
}
