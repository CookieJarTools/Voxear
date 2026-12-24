//! Which cubes of a model made from another only touch: teeth closed on each
//! other, a lip on the lip under it, an eye in its socket. They stand side
//! by side in the pose the model is made in, but no skin joins them there,
//! and its clips part them. Drawn as one skin they would be pulled into
//! strings between the two; kept apart, each has sides of its own.

use std::collections::{BTreeMap, HashMap, HashSet};

use voxear_core::math::Vec3;

use super::{
    follow::Motion,
    from_model::{Grid, Passes, Skinned},
    skins::{Joined, REACH, middle_of, skins_of},
    stretch::{Bend, SIDES, beside},
};

/// How many cubes apart two cubes must come, for each they are apart, to be
/// parted: less hides no gap worth a side of its own.
pub(super) const PARTS: f32 = 2.0;

/// The most cubes apart two cubes count as, for that.
const FURTHEST: f32 = 2.0;

/// What moves each cube that has a side showing, and the sides on which it
/// only touches the cube beside it. A cube the skin does not pass through
/// goes with the skin nearest it.
pub(super) fn bends_of<F: Fn([i32; 3]) -> bool>(
    grid: &Grid<F>,
    skin: &Skinned,
    passes: &Passes,
    origin: Vec3,
    motion: Motion,
) -> (HashMap<u32, Bend>, HashMap<u32, u32>) {
    let joined = Joined::of(skin, origin);
    let skins = skins_of(grid, &joined, passes, motion);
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

    // How far each pair of cubes comes apart, where their skins do not meet near them; none where they do.
    let mut known: HashMap<(u32, u32), f32> = HashMap::new();
    let mut gap = |a: u32, b: u32| {
        if a == b {
            return 0.0;
        }
        *known.entry((a.min(b), a.max(b))).or_insert_with(|| {
            let (one, other) = (&skins[&a], &skins[&b]);
            let (at, to) = (middle_of(grid.cell(a)), middle_of(grid.cell(b)));
            let (middle, away) = ((at + to) * 0.5, at.distance(to).min(FURTHEST));
            let gap = motion.apart(&one.shares, &other.shares, middle - origin);
            let meets = |triangle| other.triangles.contains(&triangle);
            let parts = gap >= PARTS * away && !joined.reached(&one.triangles, middle, REACH * away, meets).1;
            if parts { gap } else { 0.0 }
        })
    };
    let source = |cell| if grid.holds(cell) { from.get(&grid.index(cell)).copied() } else { None };
    let sides = Parting { grid, source, sides: HashMap::new(), seen: HashSet::new(), front: Vec::new() }.run(&mut gap);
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

/// The sides on which cubes part, found at the corners of the cubes that can
/// be seen, first those the outside is at. Of the cubes round a corner those
/// joined side to side share it, so where two of them only touch, those that
/// go with the one are parted from those that go with the other. Where that
/// opens a side, its other corners can be seen too: a gap runs in for as far
/// as what is on either side of it comes apart, and one shut inside the
/// model is left.
struct Parting<'a, F: Fn([i32; 3]) -> bool, S> {
    grid: &'a Grid<F>,
    /// The cube of the skin each cube goes with.
    source: S,
    /// The sides each cube has parted, a bit for each of [`SIDES`].
    sides: HashMap<u32, u8>,
    seen: HashSet<[i32; 3]>,
    front: Vec<[i32; 3]>,
}

/// The cubes round a corner by their places round it, a bit for each axis
/// they are on its lower side of: what each goes with, and the first of
/// those it is joined to.
struct Round {
    cubes: [Option<u32>; 8],
    with: [usize; 8],
}

impl<F: Fn([i32; 3]) -> bool, S: Fn([i32; 3]) -> Option<u32>> Parting<'_, F, S> {
    fn run(mut self, gap: &mut impl FnMut(u32, u32) -> f32) -> HashMap<u32, u8> {
        for index in 0..self.grid.size.iter().product::<u32>() {
            let cell = self.grid.cell(index);
            if self.grid.holds(cell) && self.grid.beside(cell).count() < 6 {
                (0..8).for_each(|at| self.see(std::array::from_fn(|axis| cell[axis] + (at >> axis & 1))));
            }
        }
        while let Some(corner) = self.front.pop() {
            while self.part(corner, gap) {}
        }
        self.sides
    }

    fn see(&mut self, corner: [i32; 3]) {
        if self.seen.insert(corner) {
            self.front.push(corner);
        }
    }

    fn sides_at(&self, corner: [i32; 3], at: usize) -> u8 {
        let cell = cell_round(corner, at);
        if self.grid.holds(cell) { self.sides.get(&self.grid.index(cell)).copied().unwrap_or(0) } else { 0 }
    }

    fn round(&self, corner: [i32; 3]) -> Round {
        let cubes: [Option<u32>; 8] = std::array::from_fn(|at| (self.source)(cell_round(corner, at)));
        let mut with = [usize::MAX; 8];
        for first in 0..8 {
            if cubes[first].is_none() || with[first] != usize::MAX {
                continue;
            }
            with[first] = first;
            let mut joined = vec![first];
            while let Some(at) = joined.pop() {
                for (next, side) in beside_round(at) {
                    let open = self.sides_at(corner, at) >> side & 1 != 0;
                    if cubes[next].is_some() && with[next] == usize::MAX && !open {
                        with[next] = first;
                        joined.push(next);
                    }
                }
            }
        }
        Round { cubes, with }
    }

    /// Parts the two cubes round `corner` that share it and come furthest
    /// apart, each with those that go with it: whether there were any.
    fn part(&mut self, corner: [i32; 3], gap: &mut impl FnMut(u32, u32) -> f32) -> bool {
        let Round { cubes, with } = self.round(corner);
        let mut worst = (0.0, 0, 0);
        let mut across = false;
        for (a, b) in (0..8).flat_map(|a| (a + 1..8).map(move |b| (a, b))) {
            let (Some(one), Some(other)) = (cubes[a], cubes[b]) else { continue };
            let gap = gap(one, other);
            across |= with[a] != with[b] && gap > 0.0;
            if with[a] == with[b] && gap > worst.0 {
                worst = (gap, a, b);
            }
        }
        let (furthest, one, other) = worst;
        if furthest == 0.0 {
            if across {
                self.mark_bare(corner, &cubes);
            }
            return false;
        }
        let sided = |at: usize| match cubes[at] {
            Some(cube) if with[at] == with[one] => Some((cube, at)),
            _ => None,
        };
        let (Some((first, _)), Some((second, _))) = (sided(one), sided(other)) else { return false };
        let goes_with_one: [bool; 8] = std::array::from_fn(|at| {
            sided(at).is_some_and(|(cube, at)| at == one || at != other && gap(cube, first) <= gap(cube, second))
        });
        for at in (0..8).filter(|&at| goes_with_one[at]) {
            for (next, side) in beside_round(at) {
                if sided(next).is_some() && !goes_with_one[next] {
                    self.open(cell_round(corner, at), side);
                }
            }
        }
        true
    }

    /// Opens a side of a cube, and that of the cube beside it, whose corners
    /// can then be seen.
    fn open(&mut self, cell: [i32; 3], side: usize) {
        let other = beside(cell, SIDES[side]);
        *self.sides.entry(self.grid.index(cell)).or_default() |= 1 << side;
        *self.sides.entry(self.grid.index(other)).or_default() |= 1 << (side ^ 1);
        let axis = side / 2;
        for (u, v) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let mut corner: [i32; 3] = std::array::from_fn(|axis| cell[axis].max(other[axis]));
            corner[(axis + 1) % 3] += u;
            corner[(axis + 2) % 3] += v;
            self.see(corner);
        }
    }

    /// Marks a side nothing is on, of a cube round a corner where cubes come
    /// apart that meet at it alone: all round a corner are taken as joined
    /// where none of them has a side marked.
    fn mark_bare(&mut self, corner: [i32; 3], cubes: &[Option<u32>; 8]) {
        let there = || (0..8).filter(|&at| cubes[at].is_some());
        if there().any(|at| self.sides_at(corner, at) != 0) {
            return;
        }
        let bare = |at: usize| {
            let cell = cell_round(corner, at);
            (0..6).find(|&side| !self.grid.holds(beside(cell, SIDES[side]))).map(|side| (cell, side))
        };
        if let Some((cell, side)) = there().find_map(bare) {
            *self.sides.entry(self.grid.index(cell)).or_default() |= 1 << side;
        }
    }
}

fn cell_round(corner: [i32; 3], at: usize) -> [i32; 3] {
    std::array::from_fn(|axis| corner[axis] - (at >> axis & 1) as i32)
}

/// The places round a corner beside one, and which side of it each is on.
fn beside_round(at: usize) -> [(usize, usize); 3] {
    std::array::from_fn(|axis| (at ^ 1 << axis, axis * 2 + (at >> axis & 1)))
}

#[cfg(test)]
mod tests {
    use voxear_core::math::Mat4;

    use super::*;
    use crate::{box_model::from_model::passes_of, voxel_volume::voxelize::PointBones};

    type Skin = (Vec<Vec3>, Vec<[u32; 3]>, Vec<PointBones>);

    /// Adds a bar along X, two cubes square: rings of four corners and its
    /// ends, its points moved by the bones of `of`.
    fn bar(skin: &mut Skin, rings: &[f32], of: impl Fn(f32) -> [f32; 2]) {
        bar_at(skin, rings, [0.0, 2.0], of);
    }

    /// The same, as far up and across as `sides` says.
    fn bar_at((points, triangles, bones): &mut Skin, rings: &[f32], sides: [f32; 2], of: impl Fn(f32) -> [f32; 2]) {
        let [low, high] = sides;
        let first = points.len() as u32;
        for &x in rings {
            for (y, z) in [(low, low), (high, low), (high, high), (low, high)] {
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
    fn bends(skin: &Skin) -> HashMap<u32, Bend> {
        bends_in(skin, [8, 2, 2], |_| true, &[])
    }

    /// Those of the cubes of `size` that are `solid`, their bones at each
    /// moment as `moves` has them.
    fn bends_in(
        skin: &Skin,
        size: [u32; 3],
        solid: impl Fn([i32; 3]) -> bool,
        moves: &[Vec<Mat4>],
    ) -> HashMap<u32, Bend> {
        bends_with(skin, size, solid, Motion { moves, per: 1.0, parents: &[] })
    }

    fn bends_with(
        (points, triangles, bones): &Skin,
        size: [u32; 3],
        solid: impl Fn([i32; 3]) -> bool,
        motion: Motion,
    ) -> HashMap<u32, Bend> {
        let within = |cell: [i32; 3]| (0..3).all(|axis| (0..size[axis] as i32).contains(&cell[axis])) && solid(cell);
        let grid = Grid { size, solid: within };
        let skin = Skinned { points, triangles, bones };
        bends_of(&grid, &skin, &passes_of(&grid, &skin, Vec3::ZERO), Vec3::ZERO, motion).0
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

    #[test]
    fn a_gap_runs_in_between_two_thick_bars() {
        let mut two = Default::default();
        bar_at(&mut two, &[0.0, 1.0, 2.0, 2.9], [0.0, 5.0], |_| [1.0, 0.0]);
        bar_at(&mut two, &[3.1, 4.0, 5.0, 6.0], [0.0, 5.0], |_| [0.0, 1.0]);
        let parted = bends_in(&two, [6, 5, 5], |_| true, &[]);
        for (y, z) in (0..5).flat_map(|y| (0..5).map(move |z| (y, z))) {
            let at = |x: u32| parted.get(&(x + 6 * (y + 5 * z))).map_or(0, |bend| bend.apart);
            assert_eq!([at(2), at(3)], [1 << 1, 1 << 0], "all the way through, at {y}, {z}");
        }
    }

    #[test]
    fn cubes_two_skins_pass_through_go_together_with_one_of_them() {
        // Both end within the cubes from 4 to 5, one of them reaching a little further on one side.
        let mut two = Default::default();
        bar(&mut two, &[0.0, 1.0, 2.0, 3.0, 4.5], |_| [1.0, 0.0]);
        bar(&mut two, &[4.5, 6.0, 7.0, 8.0], |_| [0.0, 1.0]);
        for point in two.0.iter_mut().filter(|point| point.x == 4.5) {
            point.x += if point.y > 1.0 { 0.2 } else { -0.2 };
        }
        let parted = bends(&two);
        let at = |x: u32, y: u32, z: u32| parted[&(x + 8 * (y + 2 * z))].apart;
        let shared = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(y, z)| at(4, y, z));
        assert!(shared == [1 << 0; 4] || shared == [1 << 1; 4], "none with the other: {shared:?}");
    }

    #[test]
    fn cubes_that_meet_at_an_edge_alone_are_marked_where_they_come_apart() {
        // A bar and another past its end, up and across from it.
        let mut two = Default::default();
        bar_at(&mut two, &[0.0, 1.0, 2.0], [0.0, 2.0], |_| [1.0, 0.0]);
        bar_at(&mut two, &[2.0, 3.0, 4.0], [2.0, 4.0], |_| [0.0, 1.0]);
        let solid = |[x, y, z]: [i32; 3]| if x < 2 { y < 2 && z < 2 } else { y > 1 && z > 1 };
        let at = |parted: &HashMap<u32, Bend>, x: u32, y: u32, z: u32| parted[&(x + 4 * (y + 4 * z))].apart;
        let parted = bends_in(&two, [4, 4, 4], solid, &[]);
        assert!(at(&parted, 1, 1, 1) != 0 || at(&parted, 2, 2, 2) != 0);
        // Not where the same bone moves both.
        two.2.fill([(0, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)]);
        assert!(bends_in(&two, [4, 4, 4], solid, &[]).values().all(|bend| bend.apart == 0));
    }

    #[test]
    fn cubes_go_where_a_large_triangle_that_turns_goes() {
        // Its far end a quarter turn round its near one: its middle goes straight between them, as triangles do.
        let mut one = Default::default();
        bar(&mut one, &[0.0, 8.0], |x| if x < 4.0 { [1.0, 0.0] } else { [0.0, 1.0] });
        let turned = vec![Mat4::IDENTITY, Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2)];
        let moves = [turned];
        let motion = Motion { moves: &moves, per: 1.0, parents: &[] };
        let followed = bends_in(&one, [8, 2, 2], |_| true, &moves);
        for x in 1..7u32 {
            let shares: Vec<(u16, f32)> =
                followed[&x].shares().map(|(bone, share)| (bone as u16, share)).filter(|share| share.1 > 0.0).collect();
            let goes = motion.goes(&moves[0], &shares, Vec3::new(x as f32 + 0.5, 0.5, 0.5));
            let along = (x as f32 + 0.5) / 8.0;
            let skin = Vec3::new(-0.5 * along, 8.0 * along + 0.5 * (1.0 - along), 0.5);
            assert!(goes.distance(skin) < 0.9, "at {x}: {goes} for {skin}");
        }
    }

    #[test]
    fn cubes_between_two_bones_that_fold_apart_go_with_the_bone_they_hang_from() {
        // A bar held at each end, both ends turned up where they are: its middle stays, as the third bone does.
        let mut one = Default::default();
        bar(&mut one, &[0.0, 8.0], |x| if x < 4.0 { [1.0, 0.0] } else { [0.0, 1.0] });
        let turn = std::f32::consts::FRAC_PI_3;
        let end = Mat4::from_translation(Vec3::X * 8.0);
        let moves =
            [vec![Mat4::from_rotation_z(turn), end * Mat4::from_rotation_z(-turn) * end.inverse(), Mat4::IDENTITY]];
        let off = |parents: &[Option<usize>]| {
            let motion = Motion { moves: &moves, per: 1.0, parents };
            let bend = bends_with(&one, [8, 2, 2], |_| true, motion)[&4];
            let shares: Vec<(u16, f32)> = bend.shares().map(|(bone, share)| (bone as u16, share)).collect();
            let at = Vec3::new(4.5, 0.5, 0.5);
            motion.goes(&moves[0], &shares, at).distance(at)
        };
        assert!(off(&[]) > 2.0, "{}: neither end goes the way the middle does", off(&[]));
        assert!(off(&[Some(2), Some(2), None]) < 1.0, "{}", off(&[Some(2), Some(2), None]));
    }
}
