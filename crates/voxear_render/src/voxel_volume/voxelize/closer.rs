//! A closer look at small places of a surface whose detail matters, as eyes,
//! where a voxel's colour is one of theirs rather than several averaged.

use std::collections::{BTreeMap, HashSet};

use voxear_core::math::Vec3;

use super::{Paint, Skin, Surface};

/// A small place on a surface whose detail matters, in the surface's own
/// units. Where it is only a voxel or two wide it is shown larger, about its
/// middle.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Closer {
    pub at: Vec3,
    /// The way it faces, out from the surface, one long.
    pub out: Vec3,
    pub radius: f32,
}

/// How many voxels wide a place is shown at least, unless that is more than
/// [`MOST_LARGER`] times its own size.
const LEAST_WIDE: f32 = 4.0;
const MOST_LARGER: f32 = 2.0;

/// How much of a voxel's width its colour is averaged over, and in how many
/// places each way from its middle; and of the middle one's width, which is
/// all pupil where an eye's pupil is narrower than a voxel.
const LOOKED_AT: f32 = 0.6;
const MIDDLE_LOOKED_AT: f32 = 0.2;
const LOOKS: i32 = 2;

/// Colours the voxels of `skin` that show each of `places` as it is seen
/// from outside, `points` the surface's in voxels: those it has coloured.
pub(super) fn look_closer(
    surface: &Surface,
    points: &[Vec3],
    paints: &[Paint],
    places: &[Closer],
    (size, skin): ([u32; 3], &mut Skin),
) -> HashSet<u32> {
    let mut coloured = HashSet::new();
    for place in places {
        let larger = (LEAST_WIDE / (2.0 * place.radius.max(1e-3))).clamp(1.0, MOST_LARGER);
        let reach = place.radius * larger;
        let seen = Seen::of(surface, points, paints, place);
        let middle_of = |cell: u32| {
            let (x, y, z) = (cell % size[0], cell / size[0] % size[1], cell / (size[0] * size[1]));
            Vec3::new(x as f32, y as f32, z as f32) + 0.5
        };
        let near = |cell: &u32| middle_of(*cell).distance(place.at) < reach + 2.0;
        let mut cells: Vec<u32> = skin.keys().copied().filter(near).collect();
        cells.sort_unstable();
        // It is shown about the middle of a voxel, so an eye's middle is one voxel and not a share of four.
        let Some(middle) = met_first(place, size, skin).map(middle_of) else {
            continue;
        };
        for cell in cells {
            let aside = (middle_of(cell) - middle).reject_from_normalized(place.out);
            if aside.length() > reach + 0.25 {
                continue;
            }
            let wide = if middle_of(cell) == middle { MIDDLE_LOOKED_AT } else { LOOKED_AT };
            if let Some(colour) = seen.about(place.at + aside / larger, wide / larger) {
                skin.insert(cell, [colour.x, colour.y, colour.z, 1.0, 1.0]);
                coloured.insert(cell);
            }
        }
    }
    coloured
}

/// The voxel of `skin` in the middle of `place` as it is seen from outside:
/// on a slope another stands in front of the one nearest its middle. It is
/// the one that most of a few lines, close together, meet first on their way
/// in.
fn met_first(place: &Closer, size: [u32; 3], skin: &Skin) -> Option<u32> {
    let (one, two) = place.out.any_orthonormal_pair();
    let cell_at = |at: Vec3| {
        let [x, y, z] = at.floor().as_ivec3().to_array().map(|along| u32::try_from(along).ok());
        let (x, y, z) = (x?, y?, z?);
        (x < size[0] && y < size[1] && z < size[2]).then(|| x + (y + z * size[1]) * size[0])
    };
    let mut met = BTreeMap::<u32, u32>::new();
    for aside in 0..9 {
        let aside = one * ((aside % 3 - 1) as f32 * 0.3) + two * ((aside / 3 - 1) as f32 * 0.3);
        let mut way_in = (0..=40).map(|step| place.at + aside + place.out * (2.0 - step as f32 * 0.1));
        if let Some(cell) = way_in.find_map(|at| cell_at(at).filter(|cell| skin.contains_key(cell))) {
            *met.entry(cell).or_default() += 1;
        }
    }
    met.into_iter().max_by_key(|(cell, times)| (*times, std::cmp::Reverse(*cell))).map(|(cell, _)| cell)
}

/// A place's own triangles, to be seen from outside.
struct Seen<'a> {
    surface: &'a Surface,
    points: &'a [Vec3],
    paints: &'a [Paint],
    triangles: Vec<usize>,
    out: Vec3,
    /// Two ways across what is seen, each one long.
    across: [Vec3; 2],
}

impl<'a> Seen<'a> {
    fn of(surface: &'a Surface, points: &'a [Vec3], paints: &'a [Paint], place: &Closer) -> Self {
        let reach = place.radius * 1.5 + 1.0;
        let near = |triangle: &usize| {
            let [a, b, c] = surface.triangles[*triangle].map(|point| points[point as usize]);
            let (u, v, w) = super::nearest_on(place.at, a, b, c);
            (a * u + b * v + c * w).distance(place.at) < reach
        };
        let triangles = (0..surface.triangles.len()).filter(near).collect();
        let (one, two) = place.out.any_orthonormal_pair();
        Self { surface, points, paints, triangles, out: place.out, across: [one, two] }
    }

    /// Its colour round `at`, averaged `wide` across.
    fn about(&self, at: Vec3, wide: f32) -> Option<Vec3> {
        let (mut sum, mut seen) = (Vec3::ZERO, 0.0);
        for one in -LOOKS..=LOOKS {
            for two in -LOOKS..=LOOKS {
                let by = self.across[0] * one as f32 + self.across[1] * two as f32;
                if let Some(colour) = self.at(at + by * wide / (2 * LOOKS + 1) as f32) {
                    sum += colour;
                    seen += 1.0;
                }
            }
        }
        (seen > 0.0).then(|| sum / seen)
    }

    /// The colour of what is outermost over `at`.
    fn at(&self, at: Vec3) -> Option<Vec3> {
        let mut nearest: Option<(f32, Vec3)> = None;
        for &triangle in &self.triangles {
            let corners = self.surface.triangles[triangle];
            let [a, b, c] = corners.map(|point| self.points[point as usize] - at);
            // Each corner's share of the point over `at`, from the areas of the triangle seen along the way out.
            let area = |from: Vec3, to: Vec3| from.cross(to).dot(self.out);
            let shares = Vec3::new(area(b, c), area(c, a), area(a, b));
            let all = shares.element_sum();
            let shares = shares / all;
            if all.abs() < 1e-9 || shares.min_element() < 0.0 {
                continue;
            }
            let high = (a * shares.x + b * shares.y + c * shares.z).dot(self.out);
            if nearest.is_some_and(|(nearest, _)| nearest >= high) {
                continue;
            }
            let [one, two, three] = corners.map(|point| self.surface.uvs[point as usize]);
            let uv = one * shares.x + two * shares.y + three * shares.z;
            let paint = self.paints.get(usize::from(self.surface.paints[triangle]));
            if let Some(colour) = paint.and_then(|paint| paint.at(uv)) {
                nearest = Some((high, colour));
            }
        }
        nearest.map(|(_, colour)| colour)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_on_a_slope_is_shown_on_the_voxel_in_front() {
        // Every voxel a slope from corner to corner passes through, which is two deep.
        let (size, slope) = ([9, 9, 9], 9.4);
        let mut skin = Skin::new();
        for cell in 0..729u32 {
            let along = (cell % 9 + cell / 81) as f32;
            if along < slope && slope < along + 2.0 {
                skin.insert(cell, [0.0; 5]);
            }
        }
        let at = |x: u32, y: u32, z: u32| x + (y + z * 9) * 9;
        let out = Vec3::new(1.0, 0.0, 1.0).normalize();
        // Its middle is in the voxel at 4, 4, 4, and the one at 4, 4, 5 stands in front.
        let place = Closer { at: Vec3::new(4.6, 4.5, 4.8), out, radius: 1.0 };
        assert!(skin.contains_key(&at(4, 4, 4)));
        assert_eq!(met_first(&place, size, &skin), Some(at(4, 4, 5)));
        // Off the grid there is none.
        let away = Closer { at: Vec3::new(-30.0, 4.5, 4.8), ..place };
        assert_eq!(met_first(&away, size, &skin), None);
    }
}
