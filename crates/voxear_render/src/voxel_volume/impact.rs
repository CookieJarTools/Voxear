//! What a body that hits what was built in an endless Voxel Volume hard
//! does to it: the voxels it touched ([`impact_patch`]) are crushed a
//! layer at a time as deep as the hit has the energy for ([`crush`]),
//! never through; what the hit still has once only a thin skin is left
//! pushes on the joins round where it hit, through the strain solve
//! ([`super::VoxelStrike`]), and breaks them where they give.

use std::collections::{HashMap, HashSet};

use voxear_core::math::{IVec3, Quat, Vec3};

use super::{
    MOST_VOXELS_A_METRE, VoxelChanges, VoxelVolume,
    collapse::{BUILT, Grid, VoxelStuff},
    trees,
};

/// How what was built in an endless volume takes hits from bodies.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VoxelImpacts {
    /// Whether bodies that hit what was built hard crush and break it.
    pub on: bool,
    /// How much of its moving, in joules, a body must lose hitting what was
    /// built for any of it to be crushed: a car at about 6 metres a second.
    pub crush_from: f32,
    /// How much harder what was built is to crush and break by a hit than
    /// as it comes: 2 takes twice the energy.
    pub strength: f32,
}

impl Default for VoxelImpacts {
    fn default() -> Self {
        Self { on: true, crush_from: 20_000.0, strength: 1.0 }
    }
}

/// The shape of a body that hit, in metres from the volume's corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VoxelImpactShape {
    /// A box: its middle, half its size along its own axes, and how it is
    /// turned.
    Box {
        middle: Vec3,
        half: Vec3,
        turn: Quat,
    },
    Ball {
        middle: Vec3,
        radius: f32,
    },
    /// A capsule between two points.
    Capsule {
        a: Vec3,
        b: Vec3,
        radius: f32,
    },
}

impl VoxelImpactShape {
    /// How far `p` is outside it, in metres: less than none inside.
    pub fn distance(&self, p: Vec3) -> f32 {
        match *self {
            Self::Box { middle, half, turn } => {
                let local = (turn.inverse() * (p - middle)).abs() - half;
                local.max(Vec3::ZERO).length() + local.max_element().min(0.0)
            }
            Self::Ball { middle, radius } => p.distance(middle) - radius,
            Self::Capsule { a, b, radius } => {
                let ab = b - a;
                let t = ((p - a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
                p.distance(a + ab * t) - radius
            }
        }
    }

    /// Its middle.
    pub fn middle(&self) -> Vec3 {
        match *self {
            Self::Box { middle, .. } | Self::Ball { middle, .. } => middle,
            Self::Capsule { a, b, .. } => (a + b) * 0.5,
        }
    }

    /// The least and most corners of a box round it.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        match *self {
            Self::Box { middle, half, turn } => {
                let mut reach = Vec3::ZERO;
                for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                    reach += (turn * (axis * half)).abs();
                }
                (middle - reach, middle + reach)
            }
            Self::Ball { middle, radius } => (middle - radius, middle + radius),
            Self::Capsule { a, b, radius } => (a.min(b) - radius, a.max(b) + radius),
        }
    }
}

/// The most voxels the box round a body is looked over for what it
/// touched: a body larger than that is not looked over.
const MOST_LOOKED_AT: f32 = 4.0e6;

/// The built voxels of `volume` in the way of `shape` moving `way`, as
/// far as `reach` metres ahead of it, where it touched them: within
/// `margin` metres of it, and in its way, not beside it. None where it
/// touched none. In voxels from the volume's corner.
pub fn impact_patch(volume: &VoxelVolume, shape: &VoxelImpactShape, way: Vec3, margin: f32, reach: f32) -> Vec<IVec3> {
    if !volume.endless {
        return Vec::new();
    }
    let block = volume.voxels_per_metre.clamp(1, MOST_VOXELS_A_METRE);
    let woods = trees::woods(&volume.trees, block);
    let mut grid = Grid::new(volume, woods.as_deref());
    let voxel = grid.voxel;
    let reach = reach.max(margin);
    let (low, high) = shape.bounds();
    let (low, high) = (low.min(low + way * reach) - margin, high.max(high + way * reach) + margin);
    let (least, most) = ((low / voxel).floor().as_ivec3(), (high / voxel).floor().as_ivec3());
    let span = (most - least + 1).max(IVec3::ZERO).as_vec3();
    if span.x * span.y * span.z > MOST_LOOKED_AT {
        return Vec::new();
    }
    let middle = shape.middle();
    let mut patch = Vec::new();
    let mut touched = false;
    for z in least.z..=most.z {
        for y in least.y.max(1)..=most.y {
            for x in least.x..=most.x {
                let c = IVec3::new(x, y, z);
                let at = (c.as_vec3() + 0.5) * voxel;
                // In its way, any of it: back along the way it went, inside it.
                let near = shape.distance(at);
                let behind = shape.distance(at - way * (reach + voxel));
                if (at - middle).dot(way) <= 0.0 || near > reach || behind > voxel * 0.5 {
                    continue;
                }
                if grid.class(c) == BUILT {
                    patch.push(c);
                    touched |= near <= margin;
                }
            }
        }
    }
    if !touched {
        patch.clear();
    }
    patch
}

/// How many joules crushing a cubic metre of a stuff takes.
fn crushing(stuff: VoxelStuff) -> f32 {
    match stuff {
        VoxelStuff::Earth => 1.5e5,
        VoxelStuff::Stone => 7.0e5,
        VoxelStuff::Brick => 4.5e5,
        VoxelStuff::Wood => 3.5e5,
        VoxelStuff::Glass => 1.0e5,
    }
}

/// How thin a crush leaves what it crushes at least, in metres: never
/// thinner than two voxels.
const SKIN: f32 = 0.1;
/// How deep one hit crushes at most, in voxels, and how far through what
/// was built a column is looked along.
const DEEPEST: i32 = 32;
/// How far ahead of where it touched what was built a body's hit reaches,
/// in metres: into a dent it made before, as a car's front crumples.
pub const IMPACT_REACH: f32 = 0.5;

/// What a crush did: the changes after it, the voxels it dug out, how many
/// joules it took, and whether half its columns came down to their skin
/// with energy left over; then how many of its columns it punched through
/// their skin, of how many; what it crushed is mostly made of, and the
/// area of what was hit, in square metres.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VoxelCrush {
    pub changes: VoxelChanges,
    pub crushed: Vec<IVec3>,
    pub spent: f32,
    pub through: bool,
    pub punched: usize,
    pub columns: usize,
    pub stuff: VoxelStuff,
    pub area: f32,
    /// What faces the body after it, where what is left takes the push:
    /// the voxel of each column of the patch it didn't punch through, and
    /// those standing round the hole it punched.
    pub faces: Vec<IVec3>,
}

/// Crushes what was built in `patch` (as [`impact_patch`] finds it) hit
/// going `way`, with `energy` joules, `strength` times as hard to crush as
/// it comes: a layer at a time from the face hit, each column of the patch
/// along the way it was hit as deep as it is thick less its skin, the
/// middle of the patch first where a layer can't be finished.
pub fn crush(volume: &VoxelVolume, patch: &[IVec3], way: Vec3, energy: f32, strength: f32) -> VoxelCrush {
    let mut done = VoxelCrush { changes: (*volume.changes).clone(), ..VoxelCrush::default() };
    if patch.is_empty() || way == Vec3::ZERO {
        return done;
    }
    let block = volume.voxels_per_metre.clamp(1, MOST_VOXELS_A_METRE);
    let woods = trees::woods(&volume.trees, block);
    let mut grid = Grid::new(volume, woods.as_deref());
    let voxel = grid.voxel;
    // Along the axis the way goes most.
    let axis = (0..3).max_by(|&a, &b| way[a].abs().total_cmp(&way[b].abs())).unwrap_or(0);
    let step = IVec3::from_array(std::array::from_fn(|a| if a == axis { way[axis].signum() as i32 } else { 0 }));
    // Each column across the axis, from the voxel of it nearest the body.
    let mut columns: HashMap<[i32; 2], IVec3> = HashMap::new();
    let across = |c: IVec3| -> [i32; 2] {
        let [u, v] = [(axis + 1) % 3, (axis + 2) % 3];
        [c[u], c[v]]
    };
    for c in patch {
        let first = columns.entry(across(*c)).or_insert(*c);
        if (c[axis] - first[axis]) * step[axis] < 0 {
            *first = *c;
        }
    }
    done.area = columns.len() as f32 * voxel * voxel;
    let skin = ((SKIN / voxel).ceil() as i32).max(2);
    let mut votes: HashMap<VoxelStuff, usize> = HashMap::new();
    // How far ahead of the nearest each column's face is, and how deep it may be crushed: as thick as it is along the
    // way less its skin.
    let front = columns.values().map(|c| c[axis] * step[axis]).min().unwrap_or(0);
    let mut room: Vec<(IVec3, i32, i32, f32)> = Vec::new();
    let middle = patch.iter().fold(Vec3::ZERO, |sum, c| sum + c.as_vec3()) / patch.len() as f32;
    for first in columns.values() {
        let mut thick = 0;
        while thick < DEEPEST + skin && grid.class(*first + step * thick) == BUILT {
            thick += 1;
        }
        let look = grid.look_of(*first);
        let stuff = grid.looks.get(usize::from(look)).map_or(volume.built, |l| l.stuff);
        *votes.entry(stuff).or_default() += 1;
        let off = (first.as_vec3() - middle) * (Vec3::ONE - step.abs().as_vec3());
        let ahead = first[axis] * step[axis] - front;
        room.push((*first, ahead, (thick - skin).clamp(0, DEEPEST), off.length()));
    }
    done.stuff = votes.into_iter().max_by_key(|(_, n)| *n).map_or(volume.built, |(s, _)| s);
    let cost = crushing(done.stuff) * strength.max(0.01) * voxel.powi(3);
    // The middle first, so that a layer not finished is a dent deepest in the middle.
    room.sort_by(|a, b| a.3.total_cmp(&b.3));
    let mut left = energy.max(0.0);
    let mut out_of_energy = false;
    let mut crushed = vec![0; room.len()];
    // What hit goes on a voxel at a time, crushing each column whose face it has reached: what stood out of a dent
    // first, then the whole of where it hit.
    // Once half of it is crushed to its skin, what hit is through the face where it bears hardest: what it has left
    // pushes on what stands there, ragged edges and all.
    let furthest = room.iter().map(|(_, ahead, deep, _)| ahead + deep).max().unwrap_or(0);
    let mut at_skin = false;
    for plane in 0..furthest {
        for (k, &(first, ahead, deep, _)) in room.iter().enumerate() {
            if ahead + crushed[k] != plane || crushed[k] >= deep {
                continue;
            }
            if left < cost {
                out_of_energy = true;
                break;
            }
            left -= cost;
            let c = first + step * crushed[k];
            done.changes.set(c, None);
            done.crushed.push(c);
            crushed[k] += 1;
        }
        if out_of_energy {
            break;
        }
        if room.iter().zip(&crushed).filter(|((_, _, deep, _), crushed)| **crushed >= *deep).count() * 2 >= room.len() {
            at_skin = true;
            break;
        }
    }
    done.through = (at_skin || !out_of_energy) && left > 0.0;
    done.columns = room.len();
    // Through: what it has left pushes the skin of the columns crushed down to it out as a plug, if it pays for breaking
    // it round its edge; a skin is a few voxels, too thin for its bricks' joins to tell apart from what stands round it.
    let mut punched = vec![false; room.len()];
    if done.through {
        let down: HashSet<[i32; 2]> = room
            .iter()
            .zip(&crushed)
            .filter(|((_, _, deep, _), c)| **c >= *deep)
            .map(|((first, ..), _)| across(*first))
            .collect();
        let edge = down
            .iter()
            .flat_map(|&[a, b]| [[a - 1, b], [a + 1, b], [a, b - 1], [a, b + 1]])
            .filter(|side| !down.contains(side))
            .count();
        let price =
            super::strain::fracture(done.stuff) as f32 * strength.max(0.01) * edge as f32 * voxel * skin as f32 * voxel;
        if !down.is_empty() && left >= price {
            left -= price;
            for (k, &(first, _, deep, _)) in room.iter().enumerate() {
                if crushed[k] < deep {
                    continue;
                }
                for d in crushed[k]..deep + skin {
                    let c = first + step * d;
                    if grid.class(c) != BUILT {
                        break;
                    }
                    done.changes.set(c, None);
                    done.crushed.push(c);
                }
                punched[k] = true;
                done.punched += 1;
            }
        }
    }
    // What faces it now: each column's face where it wasn't punched, and what stands beside the hole.
    let gone: HashSet<IVec3> = done.crushed.iter().copied().collect();
    let [u, v] = [(axis + 1) % 3, (axis + 2) % 3];
    let mut faces: HashSet<IVec3> = HashSet::new();
    for (k, &(first, _, deep, _)) in room.iter().enumerate() {
        if !punched[k] {
            faces.insert(first + step * crushed[k].min(deep));
            continue;
        }
        for d in crushed[k]..deep + skin {
            for side in [-1, 1] {
                for along in [u, v] {
                    let mut c = first + step * d;
                    c[along] += side;
                    if grid.class(c) == BUILT && !gone.contains(&c) {
                        faces.insert(c);
                    }
                }
            }
        }
    }
    done.faces = faces.into_iter().collect();
    done.faces.sort_by_key(|c| (c.x, c.y, c.z));
    done.spent = energy.max(0.0) - left;
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_volume::{VoxelEdit, VoxelMaterial, collapse::tests::flat};

    /// A wall of stone 4 m long, 2 m high and half a metre thick on the flat ground, along X at Z 4.
    fn walled() -> VoxelVolume {
        let mut volume = flat();
        volume.edits.push(VoxelEdit::boxed(
            Vec3::new(4.0, 1.0, 4.25),
            Vec3::new(4.0, 2.0, 0.5),
            Quat::IDENTITY,
            Some(VoxelMaterial::Ashlar),
        ));
        volume
    }

    #[test]
    fn a_box_touches_the_face_it_hits_and_a_crush_dents_it_never_through() {
        let volume = walled();
        let shape = VoxelImpactShape::Box {
            middle: Vec3::new(4.0, 1.5, 3.5),
            half: Vec3::new(0.5, 0.25, 0.5),
            turn: Quat::IDENTITY,
        };
        let patch = impact_patch(&volume, &shape, Vec3::Z, 0.06, IMPACT_REACH);
        // A metre by half a metre of the wall, give or take the voxels the box's edges graze, all the way through.
        assert!(patch.len() >= 16 * 8 * 8 && patch.len() <= 18 * 12 * 8, "{}", patch.len());
        assert!(
            patch.iter().all(|c| c.x >= 55 && c.x < 73 && c.y >= 18 && c.y < 30 && c.z >= 64 && c.z < 72),
            "where it hit"
        );

        let dent = crush(&volume, &patch, Vec3::Z, 20_000.0, 1.0);
        assert!(!dent.through && !dent.crushed.is_empty());
        let deepest = dent.crushed.iter().map(|c| c.z).max().unwrap();
        assert!(deepest < 72 - 2, "a skin is left: {deepest}");

        let hard = crush(&volume, &patch, Vec3::Z, 1.0e7, 1.0);
        assert!(hard.through, "with energy left over once at its skin");
        let deepest = hard.crushed.iter().map(|c| c.z).max().unwrap();
        assert_eq!(deepest, 64 + 8 - 1, "crushed to its skin, then punched through it");
        assert_eq!(hard.punched, hard.columns, "every column punched through");
        assert!(!hard.faces.is_empty() && hard.faces.iter().all(|c| !hard.crushed.contains(c)), "what stands round it");
        let stronger = crush(&volume, &patch, Vec3::Z, 20_000.0, 2.0);
        assert!(stronger.crushed.len() * 2 <= dent.crushed.len() + 1);
    }
}
