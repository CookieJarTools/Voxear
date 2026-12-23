//! Which cubes of a model made from another only touch: teeth closed on each
//! other, a lip on the lip under it, an eye in its socket. They stand side
//! by side in the pose the model is made in, but no skin joins them there,
//! and its clips part them. Drawn as one skin they would be pulled into
//! strings between the two; kept apart, each has sides of its own.

use std::collections::{BTreeMap, HashMap, HashSet};

use voxear_core::math::Vec3;

use super::{
    from_model::{Grid, Passes, Skinned, shares_at},
    stretch::{Bend, SIDES, beside},
};
use crate::voxel_volume::voxelize;

/// How much of what moves two cubes must differ for them to be parted: skin
/// that moves nearly alike hides no gap worth a side of its own.
const PARTS: f32 = 0.25;

/// How far round two cubes the skin may go from one to the other and join
/// them, for each cube they are apart, and at least.
const REACH: f32 = 1.5;
const LEAST_REACH: f32 = 3.0;

/// How much of what moves one is not what moves the other, 0 to 1.
fn differ(a: &[(u16, f32)], b: &[(u16, f32)]) -> f32 {
    let of = |all: &[(u16, f32)]| all.iter().map(|share| share.1).sum::<f32>().max(1e-9);
    let (whole_a, whole_b) = (of(a), of(b));
    let both = |&(bone, share): &(u16, f32)| {
        b.iter().find(|other| other.0 == bone).map_or(0.0, |other| (share / whole_a).min(other.1 / whole_b))
    };
    1.0 - a.iter().map(both).sum::<f32>()
}

/// The triangles of a skin by the points they share. Points at one place
/// that one set of bones moves are one, as either side of a picture's seam;
/// lips closed on each other have points at one place that move apart.
struct Joined<'a> {
    skin: &'a Skinned<'a>,
    origin: Vec3,
    points: Vec<u32>,
    triangles_at: Vec<Vec<u32>>,
}

impl<'a> Joined<'a> {
    fn of(skin: &'a Skinned, origin: Vec3) -> Self {
        let mut known: HashMap<Vec<u32>, u32> = HashMap::new();
        let points: Vec<u32> = (0..skin.points.len())
            .map(|point| {
                let place = skin.points[point].to_array().map(|along| (along * 256.0).round() as i32 as u32);
                let bones = skin.bones[point].iter().filter(|(_, weight)| *weight > 0.0);
                let mut moved: Vec<u32> =
                    bones.map(|(bone, weight)| u32::from(*bone) << 8 | (weight * 100.0).round() as u32).collect();
                moved.sort_unstable();
                let next = known.len() as u32;
                *known.entry(place.into_iter().chain(moved).collect()).or_insert(next)
            })
            .collect();
        let mut triangles_at = vec![Vec::new(); known.len()];
        for (index, triangle) in skin.triangles.iter().enumerate() {
            for point in triangle {
                triangles_at[points[*point as usize] as usize].push(index as u32);
            }
        }
        Self { skin, origin, points, triangles_at }
    }

    /// The triangles the skin goes to from `from` without going further
    /// than `reach` from `middle`, until `done` with one.
    fn reached(&self, from: &[u32], middle: Vec3, reach: f32, done: impl Fn(u32) -> bool) -> (HashSet<u32>, bool) {
        let mut seen: HashSet<u32> = from.iter().copied().collect();
        let mut front: Vec<u32> = from.to_vec();
        while let Some(at) = front.pop() {
            if done(at) {
                return (seen, true);
            }
            for point in self.skin.triangles[at as usize] {
                for &next in &self.triangles_at[self.points[point as usize] as usize] {
                    if !seen.contains(&next) && self.within(next, middle, reach) {
                        seen.insert(next);
                        front.push(next);
                    }
                }
            }
        }
        (seen, false)
    }

    fn within(&self, triangle: u32, middle: Vec3, reach: f32) -> bool {
        let [a, b, c] = self.skin.triangles[triangle as usize].map(|i| self.skin.points[i as usize] + self.origin);
        let (u, v, w) = voxelize::nearest_on(middle, a, b, c);
        (a * u + b * v + c * w).distance_squared(middle) <= reach * reach
    }
}

/// The skin a cube is of: its triangles there, and what moves them.
struct Of {
    triangles: Vec<u32>,
    shares: Vec<(u16, f32)>,
}

fn middle_of(cell: [i32; 3]) -> Vec3 {
    Vec3::from(cell.map(|at| at as f32 + 0.5))
}

/// The skin through each cube. Where two pass through one that move apart,
/// as teeth that meet, the cube is of the one more of it is.
fn skins_of<F: Fn([i32; 3]) -> bool>(grid: &Grid<F>, joined: &Joined, passes: &Passes) -> HashMap<u32, Of> {
    let skin = joined.skin;
    let of = |cell: u32| {
        let all = &passes[&cell];
        let shares = shares_at(skin, all);
        let one = |pass| shares_at(skin, std::slice::from_ref(pass));
        if all.iter().all(|pass| differ(&one(pass), &shares) < PARTS) {
            return Of { triangles: all.iter().map(|pass| pass.triangle).collect(), shares };
        }
        let mut left: Vec<u32> = all.iter().map(|pass| pass.triangle).collect();
        let mut best = (0.0, Of { triangles: Vec::new(), shares });
        while let Some(&first) = left.first() {
            let (seen, _) = joined.reached(&[first], middle_of(grid.cell(cell)), LEAST_REACH, |_| false);
            left.retain(|triangle| !seen.contains(triangle));
            let these: Vec<_> = all.iter().filter(|pass| seen.contains(&pass.triangle)).copied().collect();
            let much: f32 = these.iter().flat_map(|pass| pass.shares).sum();
            if much > best.0 {
                let triangles = these.iter().map(|pass| pass.triangle).collect();
                best = (much, Of { triangles, shares: shares_at(skin, &these) });
            }
        }
        best.1
    };
    passes.keys().map(|&cell| (cell, of(cell))).collect()
}

/// What moves each cube that has a side showing, and the sides on which it
/// only touches the cube beside it. A cube the skin does not pass through
/// goes with the skin nearest it.
pub(super) fn bends_of<F: Fn([i32; 3]) -> bool>(
    grid: &Grid<F>,
    skin: &Skinned,
    passes: &Passes,
    origin: Vec3,
) -> (HashMap<u32, Bend>, HashMap<u32, u32>) {
    let joined = Joined::of(skin, origin);
    let skins = skins_of(grid, &joined, passes);
    // Inwards from the skin, each cube with the cube of the skin it was reached from.
    let mut from: BTreeMap<u32, u32> = skins.keys().map(|&cell| (cell, cell)).collect();
    let mut front: Vec<u32> = from.keys().copied().collect();
    while !front.is_empty() {
        let mut next = Vec::new();
        for index in front {
            let source = from[&index];
            for beside in grid.beside(grid.cell(index)) {
                from.entry(grid.index(beside)).or_insert_with(|| {
                    next.push(grid.index(beside));
                    source
                });
            }
        }
        next.sort_unstable();
        front = next;
    }

    // Each pair of cubes side by side whose skins move apart and do not meet near them.
    let mut known: HashMap<(u32, u32), bool> = HashMap::new();
    let mut touch = |a: u32, b: u32| {
        *known.entry((a.min(b), a.max(b))).or_insert_with(|| {
            let (one, other) = (&skins[&a], &skins[&b]);
            if differ(&one.shares, &other.shares) < PARTS {
                return false;
            }
            let (at, to) = (middle_of(grid.cell(a)), middle_of(grid.cell(b)));
            let reach = (at.distance(to) * REACH).max(LEAST_REACH);
            !joined.reached(&one.triangles, (at + to) * 0.5, reach, |triangle| other.triangles.contains(&triangle)).1
        })
    };
    let mut apart: BTreeMap<(u32, usize), ()> = BTreeMap::new();
    for (&cell, &source) in &from {
        for (side, by) in SIDES.into_iter().enumerate().filter(|(side, _)| side % 2 == 1) {
            let to = beside(grid.cell(cell), by);
            if grid.holds(to) && from.get(&grid.index(to)).is_some_and(|&other| other != source && touch(source, other))
            {
                apart.insert((cell, side), ());
            }
        }
    }
    let open = open_from_outside(grid, apart.into_keys().collect());

    let mut sides: HashMap<u32, u8> = HashMap::new();
    for (cell, side) in open {
        *sides.entry(cell).or_default() |= 1 << side;
        *sides.entry(grid.index(beside(grid.cell(cell), SIDES[side]))).or_default() |= 1 << (side - 1);
    }
    let mut sources = HashMap::new();
    let bends = from.into_iter().filter_map(|(cell, source)| {
        let apart = sides.get(&cell).copied().unwrap_or(0);
        if apart == 0 && grid.beside(grid.cell(cell)).count() == 6 {
            return None;
        }
        sources.insert(cell, source);
        Some((cell, Bend { apart, ..Bend::new(&skins[&source].shares)? }))
    });
    let bends = bends.collect();
    (bends, sources)
}

/// Of the sides between cubes that only touch, those that run in from the
/// outside of the model: one shut inside it, as where the insides of two
/// thighs meet, could never be seen open.
fn open_from_outside<F: Fn([i32; 3]) -> bool>(grid: &Grid<F>, sides: Vec<(u32, usize)>) -> Vec<(u32, usize)> {
    let corners = |&(cell, side): &(u32, usize)| {
        let (cell, axis) = (grid.cell(cell), side / 2);
        let far = beside(cell, SIDES[side]);
        [[0, 0], [1, 0], [0, 1], [1, 1]].map(|[u, v]| {
            let mut corner = far;
            corner[(axis + 1) % 3] += u;
            corner[(axis + 2) % 3] += v;
            corner
        })
    };
    let outside = |corner: [i32; 3]| {
        (0..8).any(|round| !grid.holds(std::array::from_fn(|axis| corner[axis] - (round >> axis & 1))))
    };
    let mut at: HashMap<[i32; 3], Vec<usize>> = HashMap::new();
    for (index, side) in sides.iter().enumerate() {
        corners(side).into_iter().for_each(|corner| at.entry(corner).or_default().push(index));
    }
    let mut open = vec![false; sides.len()];
    let mut front: Vec<usize> = (0..sides.len()).filter(|&i| corners(&sides[i]).into_iter().any(outside)).collect();
    while let Some(index) = front.pop() {
        if !std::mem::replace(&mut open[index], true) {
            front.extend(corners(&sides[index]).iter().flat_map(|corner| &at[corner]).filter(|&&next| !open[next]));
        }
    }
    sides.into_iter().zip(open).filter_map(|(side, open)| open.then_some(side)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{box_model::from_model::passes_of, voxel_volume::voxelize::PointBones};

    /// The skin of a bar along X from `from` to `to`, two cubes square: rings
    /// of four corners and its ends, its points moved by the bones of `of`.
    fn bar(
        (points, triangles, bones): &mut (Vec<Vec3>, Vec<[u32; 3]>, Vec<PointBones>),
        rings: &[f32],
        of: impl Fn(f32) -> [f32; 2],
    ) {
        let first = points.len() as u32;
        for &x in rings {
            for (y, z) in [(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)] {
                points.push(Vec3::new(x, y, z));
                let [left, right] = of(x);
                bones.push([(0, left), (1, right), (0, 0.0), (0, 0.0)]);
            }
        }
        for ring in 0..rings.len() as u32 - 1 {
            for a in 0..4 {
                let (b, at) = ((a + 1) % 4, first + ring * 4);
                triangles.extend([[at + a, at + b, at + 4 + b], [at + a, at + 4 + b, at + 4 + a]]);
            }
        }
        for end in [first, points.len() as u32 - 4] {
            triangles.extend([[end, end + 1, end + 2], [end, end + 2, end + 3]]);
        }
    }

    /// The bends of a bar eight cubes long and two square of this skin.
    fn bends((points, triangles, bones): &(Vec<Vec3>, Vec<[u32; 3]>, Vec<PointBones>)) -> HashMap<u32, Bend> {
        let size = [8, 2, 2];
        let within = move |cell: [i32; 3]| (0..3).all(|axis| (0..size[axis] as i32).contains(&cell[axis]));
        let grid = Grid { size, solid: within };
        let skin = Skinned { points, triangles, bones };
        bends_of(&grid, &skin, &passes_of(&grid, &skin, Vec3::ZERO), Vec3::ZERO).0
    }

    #[test]
    fn bars_that_meet_end_to_end_part_there_and_one_bar_does_not() {
        // Two bars of a bone each, closed on each other near half way, as a tooth on the tooth under it.
        let mut two = Default::default();
        bar(&mut two, &[0.0, 1.0, 2.0, 3.0, 3.9], |_| [1.0, 0.0]);
        bar(&mut two, &[3.9, 5.0, 6.0, 7.0, 8.0], |_| [0.0, 1.0]);
        let parted = bends(&two);
        let at = |x: u32, y: u32, z: u32| parted[&(x + 8 * (y + 2 * z))].apart;
        for (y, z) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            assert_eq!([at(3, y, z), at(4, y, z)], [1 << 1, 1 << 0], "parted between them, each on its own side");
            assert_eq!([at(0, y, z), at(2, y, z), at(5, y, z), at(7, y, z)], [0; 4], "and nowhere else");
        }
        // One bar the two bones share, the one skin all along it.
        let mut one = Default::default();
        bar(
            &mut one,
            &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0],
            |x| if x < 4.0 { [1.0, 0.0] } else { [0.0, 1.0] },
        );
        assert!(bends(&one).values().all(|bend| bend.apart == 0));
    }

    #[test]
    fn skins_that_move_alike_are_not_parted() {
        let mut two = Default::default();
        bar(&mut two, &[0.0, 1.0, 2.0, 3.0, 4.0], |_| [0.6, 0.4]);
        bar(&mut two, &[4.0, 5.0, 6.0, 7.0, 8.0], |_| [0.5, 0.5]);
        assert!(bends(&two).values().all(|bend| bend.apart == 0));
    }
}
