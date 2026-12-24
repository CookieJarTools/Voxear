//! The skin each cube of a model made from another is of: the triangles
//! that pass through it there, and what moves them. Where two skins that
//! move apart share a cube, as lips closed on each other, it is of one.

use std::collections::{HashMap, HashSet};

use voxear_core::math::Vec3;

use super::{
    follow::{self, Fit, Followed, Motion, each},
    from_model::{Grid, Pass, Passes, Skinned, shares_at},
};

/// How far round two cubes the skin may cross from one to the other and join
/// them, for each cube they are apart: a fold that goes further opens.
pub(super) const REACH: f32 = 1.75;

/// How many cubes apart what moves two cubes may take them for them to move
/// alike.
const ALIKE: f32 = 1.0;

/// How many times cubes two skins pass through are gone over to have them go
/// with the cubes round them.
const SETTLES: usize = 6;

/// The triangles of a skin by the edges they share. Points at one place that
/// one set of bones moves are one, as either side of a picture's seam; lips
/// closed on each other have points at one place that move apart.
pub(super) struct Joined<'a> {
    skin: &'a Skinned<'a>,
    origin: Vec3,
    points: Vec<u32>,
    triangles_at: HashMap<(u32, u32), Vec<u32>>,
}

impl<'a> Joined<'a> {
    pub fn of(skin: &'a Skinned, origin: Vec3) -> Self {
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
        let mut triangles_at: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
        for index in 0..skin.triangles.len() as u32 {
            for (edge, _) in edges(skin, &points, index) {
                triangles_at.entry(edge).or_default().push(index);
            }
        }
        Self { skin, origin, points, triangles_at }
    }

    /// The triangles the skin goes to from `from` over edges no further than
    /// `reach` from `middle`, until `done` with one.
    pub fn reached(&self, from: &[u32], middle: Vec3, reach: f32, done: impl Fn(u32) -> bool) -> (HashSet<u32>, bool) {
        let mut seen: HashSet<u32> = from.iter().copied().collect();
        let mut front: Vec<u32> = from.to_vec();
        while let Some(at) = front.pop() {
            if done(at) {
                return (seen, true);
            }
            for (edge, [a, b]) in edges(self.skin, &self.points, at) {
                if nearest_between(middle - self.origin, a, b).distance_squared(middle - self.origin) > reach * reach {
                    continue;
                }
                front.extend(self.triangles_at[&edge].iter().filter(|next| seen.insert(**next)));
            }
        }
        (seen, false)
    }
}

/// The edges of a triangle by the points at their ends, and where those are.
fn edges(skin: &Skinned, points: &[u32], triangle: u32) -> [((u32, u32), [Vec3; 2]); 3] {
    let corners = skin.triangles[triangle as usize];
    [[0, 1], [1, 2], [2, 0]].map(|ends| {
        let [a, b] = ends.map(|end| corners[end] as usize);
        ((points[a].min(points[b]), points[a].max(points[b])), [skin.points[a], skin.points[b]])
    })
}

fn nearest_between(p: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let along = b - a;
    a + along * ((p - a).dot(along) / along.length_squared().max(1e-12)).clamp(0.0, 1.0)
}

/// The skin a cube is of: its triangles there, and what moves them.
#[derive(Clone)]
pub(super) struct Of {
    pub triangles: Vec<u32>,
    pub shares: Vec<(u16, f32)>,
}

pub(super) fn middle_of(cell: [i32; 3]) -> Vec3 {
    Vec3::from(cell.map(|at| at as f32 + 0.5))
}

/// The skin through each cube the skin passes through, its shares fitted to
/// follow it through the model's clips.
pub(super) fn skins_of<F: Fn([i32; 3]) -> bool>(
    grid: &Grid<F>,
    joined: &Joined,
    passes: &Passes,
    motion: Motion,
) -> HashMap<u32, Of> {
    let mut cells: Vec<(u32, Vec3)> = passes.keys().map(|&cell| (cell, middle_of(grid.cell(cell)))).collect();
    cells.sort_unstable_by_key(|cell| cell.0);
    let through = each(cells.len(), |at| skins_through(joined, &passes[&cells[at].0], cells[at].1, motion));
    let mut skins: HashMap<u32, Of> = HashMap::with_capacity(cells.len());
    let mut shared: Vec<(u32, Vec<(f32, Of)>)> = Vec::new();
    for ((cell, _), through) in cells.into_iter().zip(through) {
        skins.insert(cell, through[0].1.clone());
        if through.len() > 1 {
            shared.push((cell, through));
        }
    }
    side_with_those_round(grid, joined, &shared, motion, &mut skins);
    if !motion.moves.is_empty() {
        follow_the_skin(grid, joined.skin, passes, motion, &mut skins);
    }
    skins
}

/// The skins through a cube whose middle is at `middle`, how much of it each
/// is, most first: those that pass through it and do not meet near it, where
/// they move apart.
fn skins_through(joined: &Joined, passes: &[Pass], middle: Vec3, motion: Motion) -> Vec<(f32, Of)> {
    let skin = joined.skin;
    let shares = shares_at(skin, passes);
    let at = middle - joined.origin;
    let alike = |pass| motion.apart(&shares_at(skin, std::slice::from_ref(pass)), &shares, at) < ALIKE;
    let mut left: Vec<u32> = passes.iter().map(|pass| pass.triangle).collect();
    if passes.iter().all(alike) {
        return vec![(1.0, Of { triangles: left, shares })];
    }
    let mut skins = Vec::new();
    while let Some(&first) = left.first() {
        let (seen, _) = joined.reached(&[first], middle, REACH, |_| false);
        left.retain(|triangle| !seen.contains(triangle));
        let these: Vec<Pass> = passes.iter().filter(|pass| seen.contains(&pass.triangle)).copied().collect();
        let much = these.iter().flat_map(|pass| pass.shares).sum::<f32>();
        let triangles = these.iter().map(|pass| pass.triangle).collect();
        skins.push((much, Of { triangles, shares: shares_at(skin, &these) }));
    }
    let whole = skins.iter().map(|skin| skin.0).sum::<f32>().max(1e-9);
    skins.iter_mut().for_each(|skin| skin.0 /= whole);
    skins.sort_by(|a, b| b.0.total_cmp(&a.0));
    skins
}

/// Has each of the cubes `shared` by several skins go with the one most of
/// the cubes round it move with: lips closed on each other would take turns
/// along their seam otherwise, and hold on to each other all along it.
fn side_with_those_round<F: Fn([i32; 3]) -> bool>(
    grid: &Grid<F>,
    joined: &Joined,
    shared: &[(u32, Vec<(f32, Of)>)],
    motion: Motion,
    skins: &mut HashMap<u32, Of>,
) {
    let mut now = vec![0; shared.len()];
    for _ in 0..SETTLES {
        let mut settled = true;
        for ((cell, through), now) in shared.iter().zip(&mut now) {
            let middle = middle_of(grid.cell(*cell)) - joined.origin;
            let round: Vec<&Of> = round(grid, *cell).filter_map(|cell| skins.get(&cell)).collect();
            let suits = |(much, of): &(f32, Of)| {
                let with = round.iter().filter(|other| motion.apart(&of.shares, &other.shares, middle) < ALIKE);
                much + with.count() as f32
            };
            let best = (0..through.len()).rev().max_by(|&a, &b| suits(&through[a]).total_cmp(&suits(&through[b])));
            let best = best.unwrap_or(0);
            if best != *now {
                *now = best;
                skins.insert(*cell, through[best].1.clone());
                settled = false;
            }
        }
        if settled {
            break;
        }
    }
}

/// Fits what moves each cube so it goes where its skin does.
fn follow_the_skin<F: Fn([i32; 3]) -> bool>(
    grid: &Grid<F>,
    skin: &Skinned,
    passes: &Passes,
    motion: Motion,
    skins: &mut HashMap<u32, Of>,
) {
    let followed = Followed::of(skin, motion);
    let mut cells: Vec<u32> = skins.keys().copied().collect();
    cells.sort_unstable();
    let fits: Vec<Fit> = each(cells.len(), |at| {
        let of = &skins[&cells[at]];
        let through = passes[&cells[at]].iter().filter(|pass| of.triangles.contains(&pass.triangle));
        followed.fit(skin, &through.copied().collect::<Vec<Pass>>(), motion, &of.shares)
    });
    let place: HashMap<u32, usize> = cells.iter().enumerate().map(|(at, cell)| (*cell, at)).collect();
    let round: Vec<Vec<usize>> =
        cells.iter().map(|&cell| round(grid, cell).filter_map(|cell| place.get(&cell).copied()).collect()).collect();
    for (cell, shares) in cells.iter().zip(follow::settled(&fits, &round)) {
        if let Some(of) = skins.get_mut(cell) {
            of.shares = shares;
        }
    }
}

/// The cubes round one, those that meet it at an edge or a corner too.
fn round<F: Fn([i32; 3]) -> bool>(grid: &Grid<F>, cell: u32) -> impl Iterator<Item = u32> + '_ {
    let at = grid.cell(cell);
    (0..27)
        .filter(|round| *round != 13)
        .map(move |round| [at[0] + round % 3 - 1, at[1] + round / 3 % 3 - 1, at[2] + round / 9 - 1])
        .filter(|round| grid.holds(*round))
        .map(|round| grid.index(round))
}
