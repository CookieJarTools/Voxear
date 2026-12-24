//! The eyes of a model made into cubes. They are often painted into its
//! skin, a cube or two wide, where averaging a cube's colours washes them
//! out; so they are found, or said by hand, and their cubes coloured from a
//! closer look at them (see `voxelize::Closer`).
//!
//! An eye is told from the rest of a head by its colours: a small patch,
//! the same on both sides, dark in its middle, unlike what is round it,
//! where what is round it is even. Teeth are bright, ears large, and spots
//! and stripes have others beside them. Nothing is found unless one place
//! stands well clear of the next, as a nostril kept as an eye looks worse
//! than an eye washed out.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use voxear_core::math::Vec3;

use crate::voxel_volume::voxelize::{Closer, Paint, PointBones, Surface};

/// An eye of a model, where it is with the model at rest and how wide it
/// is, both in metres.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelEye {
    pub at: [f32; 3],
    pub size: f32,
}

/// How many places the head's longest way is looked at in.
const PLACES: f32 = 220.0;

/// The radii eyes are looked for at, as parts of the head's length.
const LEAST_RADIUS: f32 = 0.010;
const GROWS: f32 = 1.35;
const RADII: i32 = 7;

/// How much more like an eye the best place must be than any other apart
/// from it.
const SURE: f32 = 1.0;

/// How much of the most its colours differ from those round it an eye still
/// does at its edge.
const EDGE: f32 = 0.22;

/// A place on the head's skin: its colour as it looks, where it is, and
/// which way it faces.
struct Place {
    colour: Vec3,
    at: Vec3,
    faces: Vec3,
}

/// Places by where they are, to look round one of them.
struct Near<'a> {
    places: &'a [Place],
    by: HashMap<[i32; 3], Vec<u32>>,
    cell: f32,
}

impl<'a> Near<'a> {
    fn of(places: &'a [Place], cell: f32) -> Self {
        let mut by: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
        for (index, place) in places.iter().enumerate() {
            by.entry(cell_of(place.at, cell)).or_default().push(index as u32);
        }
        Self { places, by, cell }
    }

    /// Those within `reach` of `at`, and how far each is.
    fn round(&self, at: Vec3, reach: f32) -> impl Iterator<Item = (&'a Place, f32)> + '_ {
        let (low, high) = (cell_of(at - reach, self.cell), cell_of(at + reach, self.cell));
        let cells = (low[0]..=high[0])
            .flat_map(move |x| (low[1]..=high[1]).flat_map(move |y| (low[2]..=high[2]).map(move |z| [x, y, z])));
        cells
            .filter_map(|cell| self.by.get(&cell))
            .flatten()
            .map(move |&index| {
                let place = &self.places[index as usize];
                (place, place.at.distance(at))
            })
            .filter(move |(_, far)| *far < reach)
    }
}

fn cell_of(at: Vec3, cell: f32) -> [i32; 3] {
    (at / cell).floor().as_ivec3().to_array()
}

fn brightness(colour: Vec3) -> f32 {
    colour.dot(Vec3::new(0.3, 0.59, 0.11))
}

/// The two eyes of `surface`, its triangles whose points `on_head` says are
/// its head's, or none where nothing on it is surely an eye.
pub(super) fn found(
    surface: &Surface,
    paints: &[Paint],
    bones: &[PointBones],
    on_head: impl Fn(u16) -> bool,
) -> Vec<ModelEye> {
    let of_head = |point: u32| {
        let most = bones[point as usize].iter().max_by(|a, b| a.1.total_cmp(&b.1));
        most.is_some_and(|(bone, _)| on_head(*bone))
    };
    let head: Vec<usize> = (0..surface.triangles.len())
        .filter(|&triangle| surface.triangles[triangle].iter().all(|&point| of_head(point)))
        .collect();
    let corners = || head.iter().flat_map(|&at| surface.triangles[at]).map(|point| surface.points[point as usize]);
    let low = corners().fold(Vec3::MAX, Vec3::min);
    let high = corners().fold(Vec3::MIN, Vec3::max);
    let length = (high - low).length();
    if head.is_empty() || length <= 1e-6 {
        return Vec::new();
    }
    let places = places_on(surface, paints, &head, length / PLACES);
    let Some((axis, middle)) = mirror(&places, low, high, length) else { return Vec::new() };
    let across = |at: Vec3| {
        let mut at = at;
        at[axis] = 2.0 * middle - at[axis];
        at
    };
    let Some((at, radius)) = most_like_an_eye(&places, length, (axis, middle), across) else { return Vec::new() };
    let near = Near::of(&places, radius);
    let (one, wide) = settled(&near, at, radius, length);
    let (other, other_wide) = settled(&near, across(one), radius, length);
    let size = wide.min(other_wide) * 2.0;
    [one, other].map(|at| ModelEye { at: at.to_array(), size }).to_vec()
}

/// Places evenly over the triangles `of` a surface, one for each `apart`.
fn places_on(surface: &Surface, paints: &[Paint], of: &[usize], apart: f32) -> Vec<Place> {
    let mut sums: HashMap<[i32; 3], (Vec3, Vec3, Vec3, f32)> = HashMap::new();
    for &triangle in of {
        let points = surface.triangles[triangle].map(|point| surface.points[point as usize]);
        let uvs = surface.triangles[triangle].map(|point| surface.uvs[point as usize]);
        let [a, b, c] = points;
        let faces = (b - a).cross(c - a).normalize_or_zero();
        let longest = a.distance(b).max(b.distance(c)).max(c.distance(a));
        let steps = (longest / apart * 1.5).ceil().clamp(1.0, 4096.0) as u32;
        let paint = paints.get(usize::from(surface.paints[triangle]));
        for i in 0..=steps {
            for j in 0..=steps - i {
                let (u, v) = (i as f32 / steps as f32, j as f32 / steps as f32);
                let w = 1.0 - u - v;
                let Some(colour) =
                    paint.map_or(Some(Vec3::ONE), |paint| paint.at(uvs[0] * u + uvs[1] * v + uvs[2] * w))
                else {
                    continue;
                };
                let at = a * u + b * v + c * w;
                let sum = sums.entry(cell_of(at, apart)).or_default();
                *sum = (sum.0 + colour.max(Vec3::ZERO).powf(1.0 / 2.2), sum.1 + at, sum.2 + faces, sum.3 + 1.0);
            }
        }
    }
    let mut cells: Vec<_> = sums.into_iter().collect();
    cells.sort_unstable_by_key(|(cell, _)| *cell);
    let place =
        |(colour, at, faces, many): (Vec3, Vec3, Vec3, f32)| Place { colour: colour / many, at: at / many, faces };
    cells.into_iter().map(|(_, sums)| place(sums)).collect()
}

/// The axis a head is the same on both sides along, and its middle there.
fn mirror(places: &[Place], low: Vec3, high: Vec3, length: f32) -> Option<(usize, f32)> {
    let cell = length / 24.0;
    let same = |axis: usize| {
        let middle = (low[axis] + high[axis]) * 0.5;
        let filled: std::collections::HashSet<[i32; 3]> = places.iter().map(|place| cell_of(place.at, cell)).collect();
        let there = |place: &&Place| {
            let mut at = place.at;
            at[axis] = 2.0 * middle - at[axis];
            filled.contains(&cell_of(at, cell))
        };
        (places.iter().filter(there).count() as f32 / places.len() as f32, axis, middle)
    };
    let best = (0..3).map(same).max_by(|a, b| a.0.total_cmp(&b.0))?;
    (best.0 > 0.6).then_some((best.1, best.2))
}

/// The place on one side most like an eye, and the radius it is most like
/// one at, where it stands clear of every other.
fn most_like_an_eye(
    places: &[Place],
    length: f32,
    (axis, middle): (usize, f32),
    across: impl Fn(Vec3) -> Vec3 + Sync,
) -> Option<(Vec3, f32)> {
    let mean = places.iter().map(|place| place.colour).sum::<Vec3>() / places.len() as f32;
    let along = |by: usize, much: f32| {
        let mut along = Vec3::ZERO;
        along[(axis + by) % 3] = much;
        along
    };
    let at_radius = |step: i32| -> Vec<(f32, Vec3, f32)> {
        let radius = length * LEAST_RADIUS * GROWS.powi(step);
        let coarse = gathered(places, (radius * 0.45).max(length / PLACES));
        let near = Near::of(&coarse, radius);
        let side = |place: &&Place| place.at[axis] - middle > length * 0.03;
        let like = |place: &Place| {
            let here = Look::at(&near, place.at, radius)?;
            let (one, two) = (along(1, radius * 0.4), along(2, radius * 0.4));
            let there = across(place.at);
            let other = [Vec3::ZERO, one, -one, two, -two]
                .iter()
                .filter_map(|by| Look::at(&near, there + *by, radius))
                .map(|look| look.stands_out())
                .fold(0.0, f32::max);
            let stands_out = here.stands_out().min(other);
            if stands_out < 0.5 {
                return None;
            }
            // How far to the side it is, of how far the head goes there.
            let widest = near
                .places
                .iter()
                .filter(|other| {
                    let mut apart = other.at - place.at;
                    apart[axis] = 0.0;
                    apart.length_squared() < (length * 0.05).powi(2)
                })
                .fold(1e-6, |widest: f32, other| widest.max(other.at[axis] - middle));
            let aside = (place.at[axis] - middle) / widest;
            Some((here.like_an_eye(stands_out, aside, mean), place.at, radius))
        };
        coarse.iter().filter(side).filter_map(like).collect()
    };
    let mut all: Vec<(f32, Vec3, f32)> = std::thread::scope(|scope| {
        let at_radius = &at_radius;
        let radii: Vec<_> = (0..RADII).map(|step| scope.spawn(move || at_radius(step))).collect();
        radii.into_iter().flat_map(|radius| radius.join().expect("looking for eyes")).collect()
    });
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    let best = *all.first()?;
    let next = all.iter().find(|(_, at, radius)| at.distance(best.1) > 3.0 * radius.max(best.2));
    next.is_none_or(|next| best.0 - next.0 > SURE).then_some((best.1, best.2))
}

/// Places gathered into one for each `cell`.
fn gathered(places: &[Place], cell: f32) -> Vec<Place> {
    let mut sums: HashMap<[i32; 3], (Vec3, Vec3, Vec3, f32)> = HashMap::new();
    for place in places {
        let sum = sums.entry(cell_of(place.at, cell)).or_default();
        *sum = (sum.0 + place.colour, sum.1 + place.at, sum.2 + place.faces, sum.3 + 1.0);
    }
    let mut sums: Vec<_> = sums.into_iter().collect();
    sums.sort_unstable_by_key(|(cell, _)| *cell);
    let one = |(_, (colour, at, faces, many))| Place { colour: colour / many, at: at / many, faces };
    sums.into_iter().map(one).collect()
}

/// What is within a radius of a place, and in the ring round that.
struct Look {
    inside: Vec3,
    /// Within half of the radius.
    middle: Vec3,
    ring: Vec3,
    /// How much colours differ among themselves inside, and in the ring.
    uneven_inside: f32,
    uneven_ring: f32,
}

impl Look {
    fn at(near: &Near, at: Vec3, radius: f32) -> Option<Self> {
        let mut sums = [(Vec3::ZERO, 0.0f32, 0.0f32); 3];
        let mut add = |sum: usize, colour: Vec3| {
            sums[sum] = (sums[sum].0 + colour, sums[sum].1 + colour.length_squared(), sums[sum].2 + 1.0);
        };
        for (place, far) in near.round(at, radius * 2.2) {
            match far / radius {
                far if far < 0.5 => {
                    add(0, place.colour);
                    add(1, place.colour);
                }
                far if far < 1.0 => add(1, place.colour),
                far if far > 1.3 => add(2, place.colour),
                _ => {}
            }
        }
        let [middle, inside, ring] = sums;
        if inside.2 < 3.0 || ring.2 < 8.0 {
            return None;
        }
        let mean = |sum: (Vec3, f32, f32)| sum.0 / sum.2.max(1.0);
        let uneven = |sum: (Vec3, f32, f32)| (sum.1 / sum.2 - mean(sum).length_squared()).max(0.0).sqrt();
        Some(Self {
            inside: mean(inside),
            middle: mean(middle),
            ring: mean(ring),
            uneven_inside: uneven(inside),
            uneven_ring: uneven(ring),
        })
    }

    /// How much it differs from its ring, of how much the ring does within
    /// itself.
    fn stands_out(&self) -> f32 {
        self.inside.distance(self.ring) / (self.uneven_ring + 0.06)
    }

    /// How like an eye it is where it stands out by `stands_out`, is
    /// `aside` of the way to the head's side, and the head's own colour is
    /// `mean`: what each counts was fitted to the heads of three dozen
    /// animals, each told right with the others alone for most of them.
    fn like_an_eye(&self, stands_out: f32, aside: f32, mean: Vec3) -> f32 {
        let (middle, ring) = (brightness(self.middle), brightness(self.ring));
        2.6 * stands_out.ln() + 3.4 * aside + 3.3 * (ring - middle)
            - 15.0 * middle
            - 4.8 * self.ring.distance(mean)
            - 27.0 * self.uneven_ring
            + 23.0 * self.uneven_inside
    }
}

/// An eye found about `at`: its middle, and how far from there its colours
/// go on being other than those of the head round it.
fn settled(near: &Near, at: Vec3, radius: f32, length: f32) -> (Vec3, f32) {
    let step = (radius * 0.25).max(length / PLACES);
    let reach = (length * 0.05).max(radius * 3.0);
    let rings = (reach / step).ceil() as usize;
    let mut sums = vec![(Vec3::ZERO, 0.0f32); rings];
    for (place, far) in near.round(at, reach) {
        let sum = &mut sums[((far / step) as usize).min(rings - 1)];
        *sum = (sum.0 + place.colour, sum.1 + 1.0);
    }
    let round = sums[rings * 3 / 4..].iter().fold((Vec3::ZERO, 0.0), |all, sum| (all.0 + sum.0, all.1 + sum.1));
    let round = round.0 / round.1.max(1.0);
    let unlike: Vec<f32> =
        sums.iter().map(|sum| if sum.1 > 0.0 { (sum.0 / sum.1).distance(round) } else { 0.0 }).collect();
    let most = unlike.iter().copied().fold(1e-6, f32::max);
    let edge = unlike.iter().rposition(|unlike| *unlike > most * EDGE).map_or(0, |ring| ring + 1);
    let wide = (edge as f32 * step).clamp(radius * 0.8, length * 0.06);
    // Its middle is its pupil's: that of the darkest patch near there.
    let dark = |place: &Place| {
        let (sum, many) = near
            .round(place.at, wide * 0.3)
            .fold((0.0, 0.0), |(sum, many), (place, _)| (sum + brightness(place.colour), many + 1.0));
        sum / many + 0.1 * place.at.distance(at) / wide
    };
    let pupil = near.round(at, wide * 0.6).map(|(place, _)| (dark(place), place.at)).min_by(|a, b| a.0.total_cmp(&b.0));
    (pupil.map_or(at, |(_, pupil)| pupil), wide)
}

/// The eyes as cubes are coloured by them, in cubes, `per` of them a metre:
/// each faces the way the skin round it does, out from the model.
pub(super) fn closer(eyes: &[ModelEye], surface: &Surface, per: f32) -> Vec<Closer> {
    let middle = surface.points.iter().sum::<Vec3>() / surface.points.len().max(1) as f32;
    let one = |eye: &ModelEye| {
        let at = Vec3::from(eye.at) * per;
        let radius = eye.size * 0.5 * per;
        let mut out = Vec3::ZERO;
        for triangle in &surface.triangles {
            let [a, b, c] = triangle.map(|point| surface.points[point as usize]);
            let (u, v, w) = crate::voxel_volume::voxelize::nearest_on(at, a, b, c);
            if (a * u + b * v + c * w).distance(at) < radius.max(1.0) {
                out += (b - a).cross(c - a);
            }
        }
        let out = out.normalize_or(at - middle).normalize_or(Vec3::X);
        Closer { at, out: if out.dot(at - middle) < 0.0 { -out } else { out }, radius }
    };
    eyes.iter().map(one).collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use voxear_core::math::Mat4;

    use super::*;
    use crate::voxel_volume::voxelize::Picture;

    /// A head, longer in front, lower on top and the same on both sides of
    /// X, with a dark patch about each of `dark`, ways out from its middle.
    fn head(dark: &[Vec3]) -> (Surface, Vec<Paint>, Vec<PointBones>) {
        const ROUND: u32 = 48;
        const DOWN: u32 = 24;
        let way = |u: f32, v: f32| {
            let (round, down) = (u * std::f32::consts::TAU, v * std::f32::consts::PI);
            Vec3::new(down.sin() * round.cos(), down.cos(), down.sin() * round.sin())
        };
        let mut corners = Vec::new();
        let mut uvs = Vec::new();
        let mut triangles = Vec::new();
        for (down, round) in (0..=DOWN).flat_map(|down| (0..=ROUND).map(move |round| (down, round))) {
            let uv = [round as f32 / ROUND as f32, down as f32 / DOWN as f32];
            let out = way(uv[0], uv[1]);
            let long = Vec3::new(0.1, if out.y > 0.0 { 0.08 } else { 0.12 }, if out.z > 0.0 { 0.2 } else { 0.1 });
            corners.push((out * long).to_array());
            uvs.push(uv);
            if down < DOWN && round < ROUND {
                let at = down * (ROUND + 1) + round;
                triangles.extend([at, at + 1, at + ROUND + 1, at + 1, at + ROUND + 2, at + ROUND + 1]);
            }
        }
        let (wide, high) = (512, 256);
        let pixel = |at: u32| {
            let out = way(((at % wide) as f32 + 0.5) / wide as f32, ((at / wide) as f32 + 0.5) / high as f32);
            let is_dark = dark.iter().any(|dark| out.dot(dark.normalize()) > 0.08f32.cos());
            if is_dark { [15, 10, 8, 255] } else { [170, 130, 90, 255] }
        };
        let pixels: Vec<u8> = (0..wide * high).flat_map(pixel).collect();
        let picture = Some(Arc::new(Picture::new(wide, high, &pixels)));
        let mut surface = Surface::default();
        surface.add(Mat4::IDENTITY, &corners, &uvs, &triangles, 0);
        let bones = vec![[(1, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)]; corners.len()];
        (surface, vec![Paint { colour: [1.0; 4], picture, cutoff: None }], bones)
    }

    #[test]
    fn a_dark_patch_the_same_on_both_sides_of_a_head_is_its_eyes() {
        let eye = Vec3::new(0.85, 0.35, 0.4);
        let across = Vec3::new(-eye.x, eye.y, eye.z);
        let (surface, paints, bones) = head(&[eye, across]);
        let eyes = found(&surface, &paints, &bones, |bone| bone == 1);
        let [one, other] = &eyes[..] else { panic!("{eyes:?}") };
        for (found, eye) in [(one, if one.at[0] > 0.0 { eye } else { across })] {
            let there = eye.normalize() * Vec3::new(0.1, 0.08, 0.2);
            assert!(Vec3::from(found.at).distance(there) < 0.005, "{found:?} for {there}");
            assert!((0.01..0.04).contains(&found.size), "{found:?}");
        }
        assert!((one.at[0] + other.at[0]).abs() < 0.005, "one on each side: {eyes:?}");
        assert!(found(&surface, &paints, &bones, |_| false).is_empty(), "no head");
    }

    #[test]
    fn no_eyes_are_found_where_two_places_are_as_like_them_or_on_one_side_alone() {
        let (eye, spot) = (Vec3::new(0.85, 0.5, 0.4), Vec3::new(0.85, 0.02, 0.4));
        let across = |at: Vec3| Vec3::new(-at.x, at.y, at.z);
        for dark in [vec![eye, across(eye), spot, across(spot)], vec![eye], Vec::new()] {
            let (surface, paints, bones) = head(&dark);
            let eyes = found(&surface, &paints, &bones, |_| true);
            assert!(eyes.is_empty(), "{} patches: {eyes:?}", dark.len());
        }
    }
}
