//! Cubes that stretch: sculpted boxes whose cubes keep up to four bones that
//! move them and how much each does ([`Bend`]), as a mesh's vertices do. All
//! such boxes of a model are drawn as one skin, whichever bone each is on:
//! cubes side by side share their corners, and a corner moves by what moves
//! the cubes round it, so where a joint bends or a wing opens the cubes
//! between stretch and no gap opens.
//!
//! In the file a stretching box has `bends` beside its `voxels`: for each
//! cube on the outside of the model its bones, by their places in the file,
//! and how much each moves it, packed as text. A cube with none, as one
//! added by hand, moves whole with its box's bone.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{Context, Result, ensure};
use voxear_core::math::{Mat4, Vec3};

use super::{
    BoxModel, Face, ModelBox, Voxels,
    shapes::{self, MoveLists, ShapeMove},
    voxels::cell_index,
};
use crate::{
    BlendShape,
    mesh::{MeshData, NO_WIND_MASKS, Vertex},
    skeleton::SkinVertex,
};

/// The bones that move a cube, by their places among the model's, and how
/// much each does, out of what the four add up to; and the sides on which it
/// only touches the cube beside it, a bit for each of [`SIDES`], where the
/// two part as they move (see `apart`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bend {
    pub bones: [u8; 4],
    pub parts: [u8; 4],
    pub apart: u8,
}

impl Bend {
    /// Moved by one bone alone.
    pub fn whole(bone: usize) -> Self {
        Self { bones: [bone as u8, 0, 0, 0], parts: [u8::MAX, 0, 0, 0], apart: 0 }
    }

    /// The heaviest four of `shares`, each a bone and how much it moves it.
    pub fn new(shares: &[(u16, f32)]) -> Option<Self> {
        let mut shares: Vec<(u16, f32)> = shares.iter().copied().filter(|share| share.1 > 0.0).collect();
        shares.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        // Less the fifth: a bone fades out before another takes its place, so cubes side by side whose fourth and fifth
        // change places are moved alike.
        let fifth = shares.get(4).map_or(0.0, |share| share.1);
        shares.truncate(4);
        if shares.first().is_some_and(|most| most.1 > fifth) {
            shares.iter_mut().for_each(|share| share.1 -= fifth);
        }
        let all: f32 = shares.iter().map(|share| share.1).sum();
        if all <= 0.0 {
            return None;
        }
        let mut made = Self::default();
        for (slot, (bone, share)) in shares.into_iter().enumerate() {
            made.bones[slot] = u8::try_from(bone).ok()?;
            made.parts[slot] = (share / all * f32::from(u8::MAX)).round() as u8;
        }
        Some(made)
    }

    /// With each bone where `now` says it went; one gone leaves the others
    /// its share. `None` where all are gone.
    pub(super) fn moved(self, now: impl Fn(usize) -> Option<usize>) -> Option<Self> {
        let shares = self.shares().filter_map(|(bone, part)| Some((now(bone)? as u16, part)));
        Some(Self { apart: self.apart, ..Self::new(&shares.collect::<Vec<_>>())? })
    }

    pub(super) fn shares(self) -> impl Iterator<Item = (usize, f32)> {
        (0..4)
            .filter(move |&slot| self.parts[slot] > 0)
            .map(move |slot| (usize::from(self.bones[slot]), f32::from(self.parts[slot])))
    }
}

/// The bends of a box's cubes by their places, run along X, then Y, then Z.
pub(super) type Bends = BTreeMap<u32, Bend>;

/// The bytes the file keeps for each cube: how far on from the last it is,
/// its bones and their parts, and the sides it only touches on.
const BYTES: usize = 13;

/// Bends as the file keeps them: every cube's first byte, then every
/// second, and so on, which packs far smaller than cube by cube.
pub(super) fn to_text(bends: &Bends) -> String {
    let mut bytes = vec![0u8; bends.len() * BYTES];
    let mut last = 0;
    for (row, (&at, bend)) in bends.iter().enumerate() {
        let on = (at - last).to_le_bytes();
        last = at;
        for (column, byte) in on.into_iter().chain(bend.bones).chain(bend.parts).chain([bend.apart]).enumerate() {
            bytes[column * bends.len() + row] = byte;
        }
    }
    base64::encode(lz4_flex::compress_prepend_size(&bytes))
}

pub(super) fn from_text(text: &str) -> Result<Bends> {
    let packed = base64::decode(text.trim()).context("the cubes' bends are not base64")?;
    let bytes = lz4_flex::decompress_size_prepended(&packed).context("the cubes' bends could not be unpacked")?;
    ensure!(bytes.len() % BYTES == 0, "the cubes' bends are cut short");
    let count = bytes.len() / BYTES;
    let mut at = 0u32;
    let read = (0..count).map(|row| {
        let four = |from: usize| std::array::from_fn(|column| bytes[(from + column) * count + row]);
        at = at.wrapping_add(u32::from_le_bytes(four(0)));
        (at, Bend { bones: four(4), parts: four(8), apart: bytes[12 * count + row] })
    });
    Ok(read.collect())
}

/// Whether a box is drawn as part of its model's one stretching skin: a box
/// that is turned, or on a turned bone, is off the others' grid.
pub(super) fn stretches(at_rest: &Mat4, model_box: &ModelBox) -> bool {
    let straight = Vec3::AXES.iter().all(|axis| at_rest.transform_vector3(*axis).abs_diff_eq(*axis, 1e-3));
    straight
        && model_box.rotation == Vec3::ZERO
        && model_box.voxels.as_ref().is_some_and(|cubes| cubes.bends().is_some())
}

/// The ways to the cubes beside one, each beside the way back.
pub(super) const SIDES: [[i32; 3]; 6] = [[-1, 0, 0], [1, 0, 0], [0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1]];

pub(super) fn beside(cell: [i32; 3], by: [i32; 3]) -> [i32; 3] {
    std::array::from_fn(|axis| cell[axis] + by[axis])
}

/// A model's stretching boxes on one grid.
struct Whole<'a> {
    /// Where the grid's least corner is in the model's space, in pixels.
    origin: Vec3,
    cubes: Voxels,
    /// What moves each cube that has a side showing.
    bends: HashMap<[i32; 3], Bend>,
    /// How the model's shapes move those they do.
    moves: HashMap<[i32; 3], &'a [(u32, ShapeMove)]>,
    /// The corners cubes that only touch meet at.
    parted: HashSet<[i32; 3]>,
    /// How far its corners stand out, in pixels, as its boxes are inflated.
    out: f32,
}

impl<'a> Whole<'a> {
    fn of(model: &'a BoxModel, rest: &[Mat4]) -> Option<Self> {
        let corner =
            |bone: usize, model_box: &ModelBox| rest[bone].w_axis.truncate() * model.pixels_per_block + model_box.from;
        let boxes: Vec<(usize, &'a ModelBox)> = (0..model.bones.len())
            .flat_map(|bone| model.bones[bone].boxes.iter().map(move |model_box| (bone, model_box)))
            .filter(|(bone, model_box)| stretches(&rest[*bone], model_box))
            .collect();
        let &(first_bone, first) = boxes.first()?;
        let from = corner(first_bone, first);
        let places: Vec<[i32; 3]> = boxes
            .iter()
            .map(|(bone, model_box)| (corner(*bone, model_box) - from).round().as_ivec3().to_array())
            .collect();
        let mut low = [i32::MAX; 3];
        let mut high = [i32::MIN; 3];
        for (place, (_, model_box)) in places.iter().zip(&boxes) {
            for axis in 0..3 {
                low[axis] = low[axis].min(place[axis]);
                high[axis] = high[axis].max(place[axis] + model_box.size[axis] as i32);
            }
        }
        let size: [u32; 3] = std::array::from_fn(|axis| (high[axis] - low[axis]) as u32);
        let mut cubes = Voxels::filled(size, 0);
        let each = |with: &mut dyn FnMut([i32; 3], usize, &'a Voxels, [u32; 3], u8)| {
            for (place, &(bone, model_box)) in places.iter().zip(&boxes) {
                let Some(own) = &model_box.voxels else { continue };
                own.each(|cell, color| {
                    let at = std::array::from_fn(|axis| cell[axis] as i32 + place[axis] - low[axis]);
                    with(at, bone, own, cell, color);
                });
            }
        };
        each(&mut |at, _, _, _, color| cubes.set(size, at, color));
        let (mut bends, mut moves) = (HashMap::new(), HashMap::new());
        each(&mut |at, bone, own, cell, _| {
            let bend = own.bend(cell).filter(|bend| bend.shares().all(|(bone, _)| bone < rest.len()));
            let parts = bend.is_some_and(|bend| bend.apart != 0);
            if parts || SIDES.iter().any(|&by| cubes.get(size, beside(at, by)) == 0) {
                bends.insert(at, bend.unwrap_or(Bend::whole(bone)));
                let moved = own.moves().map_or(&[][..], |moves| moves.of(cell_index(own.size(), cell) as u32));
                if !moved.is_empty() {
                    moves.insert(at, moved);
                }
            }
        });
        let mut parted = HashSet::new();
        for (&at, _) in bends.iter().filter(|(_, bend)| bend.apart != 0) {
            parted.extend((0..8).map(|round| std::array::from_fn(|axis| at[axis] + (round >> axis & 1))));
        }
        let origin = from + Vec3::from(low.map(|at| at as f32));
        Some(Self { origin, cubes, bends, moves, parted, out: first.inflate })
    }

    /// Whether the side of the cube at `cell` that is `side` of [`SIDES`]
    /// shows: no cube is there, or one it only touches.
    fn shows(&self, cell: [i32; 3], side: usize) -> bool {
        self.cubes.get(self.cubes.size(), beside(cell, SIDES[side])) == 0 || self.parts(cell, side)
    }

    /// Whether the cube at `cell` only touches the one on that side of it.
    fn parts(&self, cell: [i32; 3], side: usize) -> bool {
        let says = |cell, side: usize| self.bends.get(&cell).is_some_and(|bend| bend.apart >> side & 1 != 0);
        says(cell, side) || says(beside(cell, SIDES[side]), side ^ 1)
    }

    /// Of the eight cubes round the corner at `at`, a bit each, those there
    /// that are joined to the one at `cell`, side to side: all of them, but
    /// where some only touch.
    fn round(&self, at: [i32; 3], cell: [i32; 3]) -> u8 {
        let cell_of = |round: usize| -> [i32; 3] { std::array::from_fn(|axis| at[axis] - (round >> axis & 1) as i32) };
        let there = |round: usize| self.cubes.get(self.cubes.size(), cell_of(round)) != 0;
        if !self.parted.contains(&at) {
            return (0..8).filter(|&round| there(round)).fold(0, |all, round| all | 1 << round);
        }
        let first = (0..8).find(|&round| cell_of(round) == cell).unwrap_or(0);
        let (mut all, mut front) = (1u8 << first, vec![first]);
        while let Some(round) = front.pop() {
            for axis in 0..3 {
                // The one across this axis is before it, or after where the bit takes it back.
                let (next, side) = (round ^ 1 << axis, axis * 2 + (round >> axis & 1));
                if all >> next & 1 == 0 && there(next) && !self.parts(cell_of(round), side) {
                    all |= 1 << next;
                    front.push(next);
                }
            }
        }
        all
    }

    /// What moves the corner at `at` that the cubes `of` round it share: as
    /// much of each bone as those of them that show have between them.
    /// Beside it, which way the corner stands out: away from the cubes round
    /// it along each axis they are all on one side of.
    fn corner(&self, at: [i32; 3], of: u8) -> Corner {
        let mut out = [0i32; 3];
        let mut sides = [[false; 2]; 3];
        let mut shares: Vec<(usize, f32)> = Vec::with_capacity(8);
        for round in 0..8 {
            let cell = std::array::from_fn(|axis| at[axis] - (round >> axis & 1));
            if of >> round & 1 == 0 {
                continue;
            }
            for (axis, sides) in sides.iter_mut().enumerate() {
                sides[(round >> axis & 1) as usize] = true;
            }
            let Some(bend) = self.bends.get(&cell) else { continue };
            for (bone, part) in bend.shares() {
                match shares.iter_mut().find(|share| share.0 == bone) {
                    Some(share) => share.1 += part,
                    None => shares.push((bone, part)),
                }
            }
        }
        shares.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        shares.resize(4, (0, 0.0));
        // Cubes on one side of it alone have it stand out on the other.
        for (out, [far, near]) in out.iter_mut().zip(sides) {
            *out = i32::from(near) - i32::from(far);
        }
        let joints = std::array::from_fn(|slot| shares[slot].0 as u16);
        let skin = SkinVertex::new(joints, std::array::from_fn(|slot| shares[slot].1));
        Corner { skin, moves: 0, out: if self.out == 0.0 { [0; 3] } else { out } }
    }

    /// How the shapes move the corner at `at`: as those of the cubes `of`
    /// round it that show are moved on average.
    fn moves(&self, at: [i32; 3], of: u8) -> Vec<ShapeMove> {
        let cells = (0..8).filter(|round| of >> round & 1 != 0);
        let cells = cells.map(|round| -> [i32; 3] { std::array::from_fn(|axis| at[axis] - (round >> axis & 1)) });
        let cells: Vec<[i32; 3]> = cells.filter(|cell| self.bends.contains_key(cell)).collect();
        shapes::middle(cells.iter().filter_map(|cell| self.moves.get(cell)).copied().flatten(), cells.len())
    }
}

/// What moves a corner of the cubes, and which way it stands out.
#[derive(Clone, Copy, PartialEq)]
struct Corner {
    skin: SkinVertex,
    /// How the shapes move it, by the place of its [`MoveLists`].
    moves: u32,
    out: [i32; 3],
}

/// A cube's side that shows: its colour, and what moves its corners, in the
/// order they are drawn.
struct Side {
    color: u8,
    corners: [Corner; 4],
}

impl Side {
    /// Whether one side can be drawn for both, as those of one colour whose
    /// corners all move alike are.
    fn joins(&self, other: &Self) -> bool {
        self.color == other.color && self.corners.iter().chain(&other.corners).all(|corner| *corner == self.corners[0])
    }
}

/// Builds a model's stretching boxes into `data`, its bones where `bones`
/// puts them. `sheet` is how wide and tall the model's texture is.
pub(super) fn build(data: &mut MeshData, model: &BoxModel, rest: &[Mat4], bones: &[Mat4], sheet: [f32; 2]) {
    let Some(whole) = Whole::of(model, rest) else { return };
    let moves: Vec<Mat4> = bones.iter().zip(rest).map(|(bone, rest)| *bone * rest.inverse()).collect();
    let still = moves.iter().all(|moves| moves.abs_diff_eq(Mat4::IDENTITY, 1e-5));
    let size = whole.cubes.size();
    let mut known: HashMap<([i32; 3], u8), Corner> = HashMap::new();
    let (start, mut lists, mut moved_by) = (data.vertices.len(), MoveLists::new(), Vec::new());
    for face in Face::ALL {
        let normal = face.normal();
        let (across, down) = face.across_and_down();
        let axis_of = |way: Vec3| way.abs().max_position();
        let (n, u, v) = (axis_of(normal), axis_of(across), axis_of(down));
        let side = SIDES.iter().position(|by| *by == normal.as_ivec3().to_array()).unwrap_or(0);
        let corners = [-across - down, across - down, across + down, down - across];
        // Every side that shows this way, layer by layer and row by row.
        let mut showing: Vec<[i32; 3]> = whole.bends.keys().copied().filter(|cell| whole.shows(*cell, side)).collect();
        showing.sort_unstable_by_key(|cell| (cell[n], cell[v], cell[u]));
        let wide = size[u] as usize;
        let mut place = vec![0u32; wide * size[v] as usize];
        for layer in showing.chunk_by(|a, b| a[n] == b[n]) {
            let at = |cell: [i32; 3]| cell[u] as usize + wide * cell[v] as usize;
            let sides: Vec<Side> = layer
                .iter()
                .map(|cell| {
                    let middle = Vec3::from(cell.map(|at| at as f32)) + Vec3::splat(0.5) + normal * 0.5;
                    let corners = corners.map(|corner| {
                        let corner = (middle + corner * 0.5).round().as_ivec3().to_array();
                        let of = whole.round(corner, *cell);
                        *known.entry((corner, of)).or_insert_with(|| {
                            let moves = if whole.moves.is_empty() { Vec::new() } else { whole.moves(corner, of) };
                            Corner { moves: lists.place_of(moves), ..whole.corner(corner, of) }
                        })
                    });
                    Side { color: whole.cubes.get(size, *cell), corners }
                })
                .collect();
            for (index, cell) in layer.iter().enumerate() {
                place[at(*cell)] = index as u32 + 1;
            }
            for (cell, side) in layer.iter().zip(&sides) {
                if place[at(*cell)] == 0 {
                    continue;
                }
                let (a, b) = (cell[u] as usize, cell[v] as usize);
                let joins =
                    |at: usize| place[at].checked_sub(1).is_some_and(|other| side.joins(&sides[other as usize]));
                let run = 1 + (a + 1..wide).take_while(|a| joins(a + wide * b)).count();
                let rows =
                    1 + (b + 1..size[v] as usize).take_while(|b| (a..a + run).all(|a| joins(a + wide * b))).count();
                for row in b..b + rows {
                    place[a + wide * row..a + run + wide * row].fill(0);
                }
                let mut half = Vec3::ZERO;
                (half[u], half[v]) = (run as f32 * 0.5, rows as f32 * 0.5);
                let mut middle = Vec3::from(cell.map(|at| at as f32)) + half;
                middle[n] += 0.5 + 0.5 * normal[n];
                let [x, y] = model.palette_pixel(side.color);
                let uv = [(x as f32 + 0.5) / sheet[0], (y as f32 + 0.5) / sheet[1]];
                let first = data.vertices.len() as u32;
                for (corner, Corner { skin, moves: by, out }) in corners.iter().zip(side.corners) {
                    let at = (whole.origin + middle + *corner * half + Vec3::from(out.map(|by| by as f32)) * whole.out)
                        * model.pixel_size();
                    let (position, normal) = if still { (at, normal) } else { moved(at, normal, skin, &moves) };
                    data.vertices.push(Vertex {
                        position: position.into(),
                        normal: normal.into(),
                        uv,
                        wind: NO_WIND_MASKS,
                        ..Vertex::default()
                    });
                    data.skin.push(skin);
                    moved_by.push(by);
                }
                data.indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
            }
        }
    }
    // Shapes are worn where the model stands at rest, and its bones take them from there.
    if !still || model.shapes.is_empty() {
        return;
    }
    let count = data.vertices.len();
    let mut worn: Vec<BlendShape> = model
        .shapes
        .iter()
        .map(|name| BlendShape { name: name.clone(), positions: vec![[0.0; 3]; count], normals: Vec::new() })
        .collect();
    for (vertex, by) in moved_by.into_iter().enumerate() {
        for moved in lists.get(by) {
            if let Some(shape) = worn.get_mut(usize::from(moved.shape)) {
                shape.positions[start + vertex] = (moved.pixels() * model.pixel_size()).into();
            }
        }
    }
    data.shapes = worn;
}

/// A point and the way it faces where its bones take them.
fn moved(at: Vec3, normal: Vec3, skin: SkinVertex, moves: &[Mat4]) -> (Vec3, Vec3) {
    let shares = || skin.joints.into_iter().zip(skin.weights).filter(|share| share.1 > 0);
    let sum = |of: &dyn Fn(&Mat4) -> Vec3| {
        shares().fold(Vec3::ZERO, |sum, (joint, weight)| {
            sum + of(&moves[usize::from(joint)]) * (f32::from(weight) / f32::from(u16::MAX))
        })
    };
    (sum(&|moves| moves.transform_point3(at)), sum(&|moves| moves.transform_vector3(normal)).normalize_or_zero())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::box_model::BoxBone;
    use voxear_core::math::Quat;

    /// A bar of 8 cubes standing on end, its lower half on one bone and its
    /// upper on another that turns about the middle, the cubes either side
    /// of the middle moved by both.
    fn bar() -> BoxModel {
        let mut model = BoxModel { palette: vec![[200, 0, 0, 255]], ..BoxModel::default() };
        model.bones.push(BoxBone::new("Low", None, Vec3::ZERO));
        model.bones.push(BoxBone::new("High", Some(0), Vec3::new(0.0, 4.0, 0.0)));
        let size = [2, 4, 2];
        for (bone, from) in [(0, Vec3::new(-1.0, 0.0, -1.0)), (1, Vec3::new(-1.0, 0.0, -1.0))] {
            let mut cubes = Voxels::filled(size, 1);
            for cell in 0..16u32 {
                let y = (cell / 2) % 4;
                let shared = if bone == 0 { y == 3 } else { y == 0 };
                let bend = if shared { Bend::new(&[(0, 0.5), (1, 0.5)]).unwrap() } else { Bend::whole(bone) };
                cubes.set_bend([cell % 2, y, cell / 8], bend);
            }
            model.add_box(bone, from, size, [0, 0]).voxels = Some(cubes);
        }
        model
    }

    /// How many edges of the mesh have a side on one of theirs alone: none,
    /// where nothing is open.
    fn open_edges(mesh: &MeshData) -> usize {
        let key = |index: u32| {
            Vec3::from(mesh.vertices[index as usize].position).to_array().map(|p| (p * 1e4).round() as i32)
        };
        let mut edges: HashMap<[[i32; 3]; 2], usize> = HashMap::new();
        for triangle in mesh.indices.chunks(3) {
            for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                let mut edge = [key(triangle[a]), key(triangle[b])];
                edge.sort_unstable();
                *edges.entry(edge).or_default() += 1;
            }
        }
        edges.values().filter(|sides| **sides % 2 != 0).count()
    }

    #[test]
    fn a_bent_bar_stays_closed_and_has_no_sides_inside() {
        let model = bar();
        let mut bones = model.rest_matrices();
        let area = |mesh: &MeshData| -> f32 {
            let at = |index: u32| Vec3::from(mesh.vertices[index as usize].position);
            mesh.indices.chunks(3).map(|t| (at(t[1]) - at(t[0])).cross(at(t[2]) - at(t[0])).length() * 0.5).sum()
        };
        let straight = model.mesh_posed(&bones);
        let pixel = model.pixel_size();
        assert!((area(&straight) - 72.0 * pixel * pixel).abs() < 1e-4, "the bar's outside alone");
        bones[1] *= Mat4::from_quat(Quat::from_rotation_x(1.2));
        let bent = model.mesh_posed(&bones);
        let far = |mesh: &MeshData| mesh.vertices.iter().map(|v| v.position[2].abs()).fold(0.0, f32::max);
        assert!(far(&bent) > far(&straight) * 2.0, "bent over");
        // Each corner drawn is where every side that meets there has it.
        let corners = |mesh: &MeshData| {
            let points = mesh.vertices.iter().map(|v| v.position.map(|p| (p * 1e4).round() as i32));
            points.collect::<std::collections::HashSet<_>>().len()
        };
        assert_eq!(corners(&bent), corners(&straight));
        assert_eq!(open_edges(&bent), open_edges(&straight));
    }

    #[test]
    fn cubes_that_meet_at_an_edge_hold_on_to_each_other_unless_one_is_marked() {
        let mut model = BoxModel { palette: vec![[200, 0, 0, 255]], ..BoxModel::default() };
        model.bones.push(BoxBone::new("One", None, Vec3::ZERO));
        model.bones.push(BoxBone::new("Other", Some(0), Vec3::ZERO));
        for (bone, from) in [(0, Vec3::new(-1.0, -1.0, 0.0)), (1, Vec3::ZERO)] {
            let mut cubes = Voxels::filled([1, 1, 1], 1);
            cubes.set_bend([0, 0, 0], Bend::whole(bone));
            model.add_box(bone, from, [1, 1, 1], [0, 0]).voxels = Some(cubes);
        }
        let pixel = model.pixel_size();
        let mut bones = model.rest_matrices();
        bones[1] = Mat4::from_translation(Vec3::ONE * 3.0 * pixel) * bones[1];
        let area = |model: &BoxModel| -> f32 {
            let mesh = model.mesh_posed(&bones);
            let at = |index: u32| Vec3::from(mesh.vertices[index as usize].position) / pixel;
            mesh.indices.chunks(3).map(|t| (at(t[1]) - at(t[0])).cross(at(t[2]) - at(t[0])).length() * 0.5).sum()
        };
        assert!(area(&model) > 14.0, "pulled out: {}", area(&model));
        // SIDES has right at 1, which nothing is on.
        let cubes = model.bones[0].boxes[0].voxels.as_mut().unwrap();
        cubes.set_bend([0, 0, 0], Bend { apart: 1 << 1, ..Bend::whole(0) });
        assert!((area(&model) - 12.0).abs() < 1e-3, "two cubes: {}", area(&model));
    }

    #[test]
    fn a_fifth_bone_as_strong_as_the_fourth_leaves_neither() {
        let bend = |fourth: f32, fifth: f32| {
            let bend = Bend::new(&[(0, 0.4), (1, 0.2), (2, 0.2), (3, fourth), (4, fifth)]).unwrap();
            bend.shares().collect::<Vec<_>>()
        };
        let of = |shares: &[(usize, f32)], bone: usize| {
            shares.iter().filter(|share| share.0 == bone).map(|share| share.1).sum::<f32>()
        };
        // Whichever of the two is the more by a hair, the cube goes to the same place.
        for (shares, bone) in [(bend(0.101, 0.099), 3), (bend(0.099, 0.101), 4)] {
            assert!(of(&shares, bone) < 0.02 * 255.0, "{shares:?}");
            assert!((of(&shares, 0) - 0.6 * 255.0).abs() < 3.0, "{shares:?}");
        }
    }

    #[test]
    fn a_bar_parted_in_the_middle_opens_there_with_both_ends_closed() {
        let mut model = bar();
        for bone in 0..2 {
            let cubes = model.bones[bone].boxes[0].voxels.as_mut().unwrap();
            for cell in 0..16u32 {
                let (at, y) = ([cell % 2, (cell / 2) % 4, cell / 8], (cell / 2) % 4);
                // SIDES has up at 3 and down at 2.
                let apart = [(y == 3, 1 << 3), (y == 0, 1 << 2)][bone];
                let bend = Bend { apart: if apart.0 { apart.1 } else { 0 }, ..Bend::whole(bone) };
                cubes.set_bend(at, bend);
            }
        }
        let read = BoxModel::parse(&model.to_text()).unwrap();
        assert_eq!(read.bones[0].boxes[0].voxels, model.bones[0].boxes[0].voxels, "the parting is in the file");
        let mut bones = model.rest_matrices();
        let pixel = model.pixel_size();
        bones[1] = Mat4::from_translation(Vec3::Y * 4.0 * pixel) * bones[1];
        let open = model.mesh_posed(&bones);
        // Two bars of 2 by 4 by 2, each with its six sides, and nothing between them.
        let at = |index: u32| Vec3::from(open.vertices[index as usize].position);
        let area: f32 =
            open.indices.chunks(3).map(|t| (at(t[1]) - at(t[0])).cross(at(t[2]) - at(t[0])).length() * 0.5).sum();
        assert!((area - 80.0 * pixel * pixel).abs() < 1e-4, "{}", area / (pixel * pixel));
        assert!(open.vertices.iter().all(|v| !(4.1 * pixel..7.9 * pixel).contains(&v.position[1])));
    }

    #[test]
    fn bends_come_back_from_the_file_and_follow_their_bones() {
        let model = bar();
        let mut read = BoxModel::parse(&model.to_text()).unwrap();
        assert_eq!(read.bones[1].boxes[0].voxels, model.bones[1].boxes[0].voxels);
        let bend = |model: &BoxModel, bone: usize| model.bones[bone].boxes[0].voxels.as_ref().unwrap().bend([0, 0, 0]);
        read.bones.insert(0, BoxBone::new("First", None, Vec3::ZERO));
        read.renumber_bends(|old| Some(old + 1));
        assert_eq!(bend(&read, 1), Some(Bend::whole(1)));
        read.renumber_bends(|old| (old != 1).then_some(old));
        assert_eq!(bend(&read, 1), None, "its only bone gone");
        assert_eq!(bend(&read, 2), Some(Bend::whole(2)), "its other bone takes all of it");
    }
}
