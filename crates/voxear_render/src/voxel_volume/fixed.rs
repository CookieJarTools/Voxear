//! A Voxel Volume of a set size changed as an endless one is: its edits and
//! the voxels dug and placed in it laid over its ground and stamps, in
//! order, on the CPU as it is made; and which of its voxels are solid, for
//! characters and bodies to collide with and rays to meet.

use std::collections::HashMap;

use voxear_core::math::{IVec3, Vec3};

use super::{
    MOST_VOXELS_A_METRE, VoxelHeld, VoxelMaterial, VoxelVolume,
    bricks::Builder,
    collapse::{fill_base, fill_place, fill_shades},
    edit::Fixed,
    endless::tinted_colours,
    kind_byte, place_of,
    ray::VoxelRayHit,
};

/// The palette places of a ground's blades, tips and flowers
/// ([`super::VoxelGround::build`]): drawn, but nothing collides with them.
const GRASS_PLACES: std::ops::RangeInclusive<u8> = 3..=13;

/// How many voxels of a changed brick there are each way.
const CHANGED_BRICK: i32 = 8;

/// Lays `volume`'s edits, then the voxels dug and placed in it, over what
/// `into` holds of its ground and stamps: `size` voxels a side, `per_metre`
/// to a metre. Water is left out: a volume of a set size holds none.
pub(super) fn edit_into(
    volume: &VoxelVolume,
    into: &mut Builder,
    palette: &mut Vec<[u8; 4]>,
    places: &mut HashMap<[u8; 4], u8>,
    size: [u32; 3],
    per_metre: f32,
) {
    let voxel = 1.0 / per_metre;
    let most = IVec3::from(size.map(|a| a as i32)) - 1;
    let ground_top = |x: i32, z: i32| match &volume.ground {
        Some(ground) => (ground.height_at((x as f32 + 0.5) * voxel, (z as f32 + 0.5) * voxel) / voxel).floor() as i32,
        None => -1,
    };
    fill_ground_under(volume, into, most, per_metre, &ground_top);
    let base = fill_base();
    let mut shades: HashMap<(VoxelMaterial, Option<[u8; 3]>), Vec<[u8; 4]>> = HashMap::new();
    let mut fill = |palette: &mut Vec<[u8; 4]>, places: &mut HashMap<[u8; 4], u8>, material, tint, c: IVec3| {
        let shades = shades.entry((material, tint)).or_insert_with(|| fill_shades(&base, material, tint));
        let colour = shades[fill_place(volume, material, c, voxel, shades.len())];
        place_of(palette, places, colour)
    };
    for edit in volume.edits.iter() {
        let fixed = Fixed::of(edit, voxel);
        let (low, high) = edit.reach();
        let low = (low * per_metre).floor().as_ivec3().max(IVec3::ZERO);
        let high = (high * per_metre).ceil().as_ivec3().min(most);
        if low.cmpgt(high).any() {
            continue;
        }
        // A print's colours, tinted as the edit says.
        let printed: Vec<[u8; 4]> = edit.print().map_or_else(Vec::new, |printed| {
            let own: Vec<[u8; 4]> = (0..printed.print.palette.len()).map(|i| printed.print.volume_colour(i)).collect();
            match edit.tint {
                Some(tint) => tinted_colours(&own, tint),
                None => own,
            }
        });
        for x in low.x..=high.x {
            for z in low.z..=high.z {
                let ground = ground_top(x, z);
                for y in low.y..=high.y {
                    let c = IVec3::new(x, y, z);
                    let place = match fixed.held(edit, c, ground) {
                        VoxelHeld::Not => continue,
                        VoxelHeld::Fill(material) if material.is_water() => continue,
                        VoxelHeld::Air => 0,
                        VoxelHeld::Fill(material) => fill(palette, places, material, edit.tint, c),
                        VoxelHeld::Colour(at) => {
                            let Some(&colour) = printed.get(usize::from(at) - 1) else { continue };
                            place_of(palette, places, colour)
                        }
                    };
                    into.set(c.to_array(), place);
                }
            }
        }
    }
    // The voxels dug and placed, over everything.
    let kinds = volume.changes.kinds();
    for (brick, _) in volume.changes.bricks() {
        let corner = IVec3::from(*brick) * CHANGED_BRICK;
        for i in 0..CHANGED_BRICK.pow(3) {
            let c = corner + IVec3::new(i % CHANGED_BRICK, i / CHANGED_BRICK % CHANGED_BRICK, i / CHANGED_BRICK.pow(2));
            if c.cmplt(IVec3::ZERO).any() || c.cmpgt(most).any() {
                continue;
            }
            let place = match volume.changes.get(c) {
                None => continue,
                Some(VoxelHeld::Fill(material)) if material.is_water() => continue,
                Some(VoxelHeld::Fill(_)) => {
                    let Some(kind) = kinds.get(usize::from(volume.changes.code(c)).wrapping_sub(1)) else { continue };
                    match kind.tint {
                        // A piece stamped back is placed in its own colours.
                        Some([r, g, b]) if kind.material == VoxelMaterial::Dirt => {
                            place_of(palette, places, [r, g, b, kind_byte(255, 0)])
                        }
                        tint => fill(palette, places, kind.material, tint, c),
                    }
                }
                Some(_) => 0,
            };
            into.set(c.to_array(), place);
        }
    }
}

/// Fills a volume's own ground solid, down to its bottom, in the columns its
/// edits and the voxels dug and placed in it reach, and one column round
/// them: it is made as a skin a few voxels deep elsewhere, so a pit dug
/// through that skin, and its walls, would open on nothing.
fn fill_ground_under(
    volume: &VoxelVolume,
    into: &mut Builder,
    most: IVec3,
    per_metre: f32,
    ground_top: &dyn Fn(i32, i32) -> i32,
) {
    if volume.ground.is_none() {
        return;
    }
    let (wide, deep) = (most.x + 1, most.z + 1);
    let mut reached = vec![false; (wide * deep) as usize];
    let mut reach = |low: IVec3, high: IVec3| {
        let (low, high) = ((low - 1).max(IVec3::ZERO), (high + 1).min(most));
        for z in low.z..=high.z {
            for x in low.x..=high.x {
                reached[(x + wide * z) as usize] = true;
            }
        }
    };
    for edit in volume.edits.iter() {
        let (low, high) = edit.reach();
        reach((low * per_metre).floor().as_ivec3(), (high * per_metre).ceil().as_ivec3());
    }
    for (brick, _) in volume.changes.bricks() {
        let corner = IVec3::from(*brick) * CHANGED_BRICK;
        reach(corner, corner + CHANGED_BRICK - 1);
    }
    for z in 0..deep {
        for x in 0..wide {
            if !reached[(x + wide * z) as usize] {
                continue;
            }
            for y in 0..ground_top(x, z).min(most.y + 1) {
                if into.get([x, y, z]) == 0 {
                    // The ground's dirt, as under its top.
                    into.set([x, y, z], 2);
                }
            }
        }
    }
}

/// Which voxels of a Voxel Volume of a set size are solid, as it is made:
/// its ground, stamps, edits and the voxels dug and placed in it, not its
/// grass or flowers. Characters and bodies collide with them and rays meet
/// them.
#[derive(Clone)]
pub struct VoxelFixedSolids {
    volume: VoxelVolume,
    size: IVec3,
    voxel: f32,
    /// A bit a voxel, along X first, then Y, then Z.
    bits: Vec<u64>,
}

impl std::fmt::Debug for VoxelFixedSolids {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VoxelFixedSolids").field("size", &self.size).field("voxel", &self.voxel).finish_non_exhaustive()
    }
}

impl VoxelFixedSolids {
    /// Those of `volume`: none for an endless one.
    pub fn of(volume: &VoxelVolume) -> Option<Self> {
        if volume.endless {
            return None;
        }
        let size = volume.voxel_size();
        let (built, _) = volume.built();
        let size = IVec3::from(size.map(|a| a as i32));
        let count = (size.x * size.y * size.z) as usize;
        let mut bits = vec![0u64; count.div_ceil(64)];
        built.each(|[x, y, z], place| {
            let inside = x >= 0 && y >= 0 && z >= 0 && x < size.x && y < size.y && z < size.z;
            if inside && place != 0 && !GRASS_PLACES.contains(&place) {
                let at = (x + size.x * (y + size.y * z)) as usize;
                bits[at >> 6] |= 1 << (at & 63);
            }
        });
        let voxel = 1.0 / volume.voxels_per_metre.clamp(1, MOST_VOXELS_A_METRE) as f32;
        Some(Self { volume: volume.clone(), size, voxel, bits })
    }

    /// The volume they are of.
    pub fn volume(&self) -> &VoxelVolume {
        &self.volume
    }

    /// How large a voxel is, in metres.
    pub fn voxel(&self) -> f32 {
        self.voxel
    }

    /// How many voxels the volume measures each way.
    pub fn size(&self) -> [i32; 3] {
        self.size.to_array()
    }

    /// Whether voxel `c` (in voxels from the volume's corner) is solid:
    /// none outside the volume is.
    pub fn solid(&self, c: IVec3) -> bool {
        if c.cmplt(IVec3::ZERO).any() || c.cmpge(self.size).any() {
            return false;
        }
        let at = (c.x + self.size.x * (c.y + self.size.y * c.z)) as usize;
        self.bits[at >> 6] >> (at & 63) & 1 == 1
    }

    /// How many voxels are solid.
    pub fn count(&self) -> u64 {
        self.bits.iter().map(|word| u64::from(word.count_ones())).sum()
    }

    /// Whether each voxel of the box from `low`, `size` voxels a side, is
    /// solid: written to `solid`, along X first, then Y, then Z.
    pub fn fill(&self, low: [i32; 3], size: [i32; 3], solid: &mut [bool]) {
        let (low, size) = (IVec3::from(low), IVec3::from(size).max(IVec3::ZERO));
        let mut at = 0;
        for z in 0..size.z {
            for y in 0..size.y {
                for x in 0..size.x {
                    solid[at] = self.solid(low + IVec3::new(x, y, z));
                    at += 1;
                }
            }
        }
    }

    /// The box of voxels, least and most corners, where these differ from
    /// `older`'s: none at all where they are the same; none where the
    /// volume's size or voxels changed, as any may differ then.
    pub fn changed_from(&self, older: &Self) -> Option<Vec<([i32; 3], [i32; 3])>> {
        if self.size != older.size || self.voxel != older.voxel {
            return None;
        }
        let (mut least, mut most) = (self.size, IVec3::splat(-1));
        for (word, (new, old)) in self.bits.iter().zip(&older.bits).enumerate() {
            let mut differ = new ^ old;
            while differ != 0 {
                let at = (word * 64 + differ.trailing_zeros() as usize) as i32;
                differ &= differ - 1;
                let c = IVec3::new(at % self.size.x, at / self.size.x % self.size.y, at / (self.size.x * self.size.y));
                (least, most) = (least.min(c), most.max(c));
            }
        }
        Some(if most.x < 0 { Vec::new() } else { vec![(least.to_array(), most.to_array())] })
    }

    /// Where a ray from `origin` along `direction`, in the world, first
    /// meets a solid voxel within `reach` metres, the volume's corner at
    /// `corner`, unturned.
    pub fn raycast(&self, corner: Vec3, origin: Vec3, direction: Vec3, reach: f32) -> Option<VoxelRayHit> {
        let way = direction.try_normalize()?;
        let start = (origin - corner) / self.voxel;
        // Into the volume's box first, as far as it is.
        let (low, high) = (Vec3::ZERO, self.size.as_vec3());
        let inverse = way.recip();
        let (a, b) = ((low - start) * inverse, (high - start) * inverse);
        let (enter, leave) = (a.min(b).max_element().max(0.0), a.max(b).min_element());
        let reach_voxels = reach / self.voxel;
        if enter > leave || enter > reach_voxels {
            return None;
        }
        let at = start + way * enter;
        let mut c = at.floor().as_ivec3().clamp(IVec3::ZERO, self.size - 1);
        let step = IVec3::new(way.x.signum() as i32, way.y.signum() as i32, way.z.signum() as i32);
        let next = |axis: usize| {
            let edge = c[axis] as f32 + if way[axis] > 0.0 { 1.0 } else { 0.0 };
            if way[axis] == 0.0 { f32::INFINITY } else { (edge - start[axis]) / way[axis] }
        };
        let mut crossing = Vec3::new(next(0), next(1), next(2));
        let each = inverse.abs();
        // The face it came in through: where it starts inside, against the way it goes.
        let mut normal = match a.min(b) {
            m if enter > 0.0 && m.x >= m.y && m.x >= m.z => Vec3::new(-step.x as f32, 0.0, 0.0),
            m if enter > 0.0 && m.y >= m.z => Vec3::new(0.0, -step.y as f32, 0.0),
            _ if enter > 0.0 => Vec3::new(0.0, 0.0, -step.z as f32),
            _ => -way,
        };
        let mut travelled = enter;
        while travelled <= leave.min(reach_voxels) {
            if self.solid(c) {
                let distance = travelled * self.voxel;
                return Some(VoxelRayHit { point: origin + way * distance, normal, distance, cover: false });
            }
            let axis = if crossing.x <= crossing.y && crossing.x <= crossing.z {
                0
            } else if crossing.y <= crossing.z {
                1
            } else {
                2
            };
            travelled = crossing[axis];
            crossing[axis] += each[axis];
            c[axis] += step[axis];
            normal = Vec3::ZERO;
            normal[axis] = -step[axis] as f32;
            if c[axis] < 0 || c[axis] >= self.size[axis] {
                return None;
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{VoxelEdit, VoxelGround, VoxelKind};
    use voxear_core::math::Quat;

    fn plain() -> VoxelVolume {
        VoxelVolume { size: Vec3::new(4.0, 4.0, 4.0), voxels_per_metre: 8, ground: None, ..VoxelVolume::default() }
    }

    #[test]
    fn a_volume_of_a_set_size_is_built_carved_dug_and_placed_in_and_solid_where_it_is() {
        let mut volume = plain();
        // A rock box, a hole carved in it, then two voxels dug out of its top and one of bricks placed in the air.
        volume.edits.push(VoxelEdit::boxed(
            Vec3::new(2.0, 0.0, 2.0),
            Vec3::splat(2.0),
            Quat::IDENTITY,
            Some(VoxelMaterial::Rock),
        ));
        volume.edits.push(VoxelEdit::ball(Vec3::new(2.0, 1.0, 2.0), 0.5, None));
        let changes = std::sync::Arc::make_mut(&mut volume.changes);
        changes.set(IVec3::new(8, 15, 8), None);
        changes.set(IVec3::new(8, 15, 15), None);
        let bricks = VoxelKind { material: VoxelMaterial::Bricks, tint: None, anchored: false };
        changes.set(IVec3::new(4, 28, 4), Some(bricks));
        let solids = VoxelFixedSolids::of(&volume).unwrap();
        assert!(solids.solid(IVec3::new(9, 2, 9)), "the box");
        assert!(!solids.solid(IVec3::new(16, 8, 16)), "the ball carved out of it");
        assert!(!solids.solid(IVec3::new(8, 15, 15)), "a voxel dug out of its top");
        assert!(solids.solid(IVec3::new(4, 28, 4)), "a voxel placed in the air");
        assert!(!solids.solid(IVec3::new(4, 27, 4)) && !solids.solid(IVec3::new(0, 0, 0)), "air round them");
        // 16³ of the box, less the ball's voxels and one dug, and one placed.
        let ball = (0..16 * 16 * 16)
            .map(|i| IVec3::new(i % 16 + 8, i / 16 % 16, i / 256 + 8))
            .filter(|c| (c.as_vec3() + 0.5 - Vec3::new(16.0, 8.0, 16.0)).length() <= 4.0)
            .count() as u64;
        assert_eq!(solids.count(), 16 * 16 * 16 - ball - 2 + 1, "two dug, one placed");
        // Drawn as it is solid: the brick placed is in the palette as the GPU draws it.
        let (packed, palette) = volume.build();
        assert!(packed.brick_count() > 0);
        assert!(palette.len() > super::super::GROUND_COLORS.len(), "the rock's and bricks' shades");
    }

    #[test]
    fn its_grass_is_drawn_but_not_solid_and_a_ray_meets_its_ground_and_what_was_built() {
        let ground = VoxelGround { height: 1.0, hills: 0.0, grass: 1.0, flowers: 0.0, ..VoxelGround::default() };
        let mut volume = VoxelVolume { ground: Some(ground), ..plain() };
        let solids = VoxelFixedSolids::of(&volume).unwrap();
        // Its top voxel at 1 m is 8 voxels up; the grass over it collides with nothing.
        assert!(solids.solid(IVec3::new(5, 8, 5)) && !solids.solid(IVec3::new(5, 9, 5)));
        let corner = Vec3::new(10.0, 0.0, 0.0);
        let hit = solids.raycast(corner, Vec3::new(12.0, 3.0, 2.0), Vec3::NEG_Y, 10.0).unwrap();
        assert!((hit.point.y - 9.0 / 8.0).abs() < 1e-4, "on its ground's top, not the grass: {hit:?}");
        assert_eq!(hit.normal, Vec3::Y);
        assert!(solids.raycast(corner, Vec3::new(12.0, 3.0, 2.0), Vec3::Y, 10.0).is_none());
        assert!(solids.raycast(corner, Vec3::new(5.0, 0.5, 2.0), Vec3::NEG_X, 4.0).is_none(), "going away from it");
        // A wall built on it is met from the side, from outside the volume.
        volume.edits.push(VoxelEdit::boxed(
            Vec3::new(3.0, 1.0, 2.0),
            Vec3::new(0.5, 2.0, 4.0),
            Quat::IDENTITY,
            Some(VoxelMaterial::Ashlar),
        ));
        let walled = VoxelFixedSolids::of(&volume).unwrap();
        let hit = walled.raycast(corner, Vec3::new(20.0, 2.0, 2.0), Vec3::NEG_X, 20.0).unwrap();
        assert!((hit.point.x - 13.25).abs() < 1e-4 && hit.normal == Vec3::X, "{hit:?}");
        assert_eq!(walled.changed_from(&solids).unwrap(), vec![([21, 0, 0], [27, 23, 31])]);
        assert_eq!(walled.changed_from(&walled).unwrap(), Vec::new());
    }

    #[test]
    fn a_pit_dug_through_its_own_grounds_skin_has_ground_under_it_and_round_it() {
        let ground = VoxelGround { height: 3.0, hills: 0.0, grass: 0.0, flowers: 0.0, ..VoxelGround::default() };
        let mut volume = VoxelVolume { ground: Some(ground), ..plain() };
        // The ground's top voxel is 24 up; it is made a skin of two voxels where nothing changed it.
        let skin = VoxelFixedSolids::of(&volume).unwrap();
        assert!(skin.solid(IVec3::new(16, 24, 16)) && !skin.solid(IVec3::new(16, 10, 16)), "a skin away from changes");
        // A pit a metre square and a metre deep dug out of its middle.
        volume.edits.push(VoxelEdit::boxed(Vec3::new(2.0, 2.0, 2.0), Vec3::new(1.0, 1.0, 1.0), Quat::IDENTITY, None));
        let dug = VoxelFixedSolids::of(&volume).unwrap();
        assert!(!dug.solid(IVec3::new(16, 20, 16)), "the pit");
        assert!(dug.solid(IVec3::new(16, 15, 16)) && dug.solid(IVec3::new(16, 0, 16)), "ground under its floor");
        assert!(dug.solid(IVec3::new(11, 18, 16)), "ground behind its wall");
        assert!(!dug.solid(IVec3::new(2, 10, 2)), "a skin still where nothing changed");
    }

    #[test]
    fn a_print_lands_in_a_volume_of_a_set_size_in_its_own_colours() {
        // A crate a metre a side at 8 voxels a metre, its origin at the middle of its foot, printed at the volume's
        // middle, turned a quarter.
        let settings = crate::VoxelPrintSettings::default();
        let print = crate::VoxelPrint::from_voxels(
            [8; 3],
            8,
            Vec3::new(4.0, 0.0, 4.0),
            vec![[200, 40, 30, 255]],
            settings,
            |_| 1,
        );
        let mut volume = plain();
        let quarter = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        volume.edits.push(VoxelEdit::printed(std::sync::Arc::new(print), Vec3::new(2.0, 1.0, 2.0), quarter));
        let solids = VoxelFixedSolids::of(&volume).unwrap();
        assert_eq!(solids.count(), 8 * 8 * 8);
        assert!(solids.solid(IVec3::new(12, 8, 12)) && solids.solid(IVec3::new(19, 15, 19)));
        assert!(!solids.solid(IVec3::new(11, 8, 12)) && !solids.solid(IVec3::new(12, 16, 12)));
        let (_, palette) = volume.build();
        assert!(palette.iter().any(|c| c[..3] == [200, 40, 30]), "the print's red");
    }

    /// What making a large volume of a set size again costs, after a change:
    /// run by hand, `--ignored --nocapture`.
    #[test]
    #[ignore]
    fn measure_a_large_volume_made_again() {
        let mut volume =
            VoxelVolume { size: Vec3::new(16.0, 8.0, 16.0), voxels_per_metre: 16, ..VoxelVolume::default() };
        volume.edits.push(VoxelEdit::boxed(
            Vec3::new(8.0, 2.0, 8.0),
            Vec3::new(8.0, 3.0, 1.0),
            Quat::IDENTITY,
            Some(VoxelMaterial::Bricks),
        ));
        volume.edits.push(VoxelEdit::ball(Vec3::new(8.0, 3.0, 8.0), 1.0, None));
        let start = std::time::Instant::now();
        let solids = VoxelFixedSolids::of(&volume).unwrap();
        let solid = start.elapsed();
        let start = std::time::Instant::now();
        let _ = volume.build();
        println!("solid voxels {} in {solid:?}; drawn in {:?}", solids.count(), start.elapsed());
    }
}
