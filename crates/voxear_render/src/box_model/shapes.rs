//! The other shapes a model of stretching cubes can take, as a fatter belly
//! or longer horns: for each cube on the outside, how far each shape moves
//! it at full weight. They are drawn as any mesh's blend shapes are, so an
//! Obj wears them by the same weights (see `blend_shapes`): a corner moves
//! by the middle of what the cubes round it do, so none part.
//!
//! In the file a model lists its `shapes` by name, and a stretching box has
//! `moves` beside its `bends`, packed as text.

use std::collections::HashMap;

use anyhow::{Context, Result, ensure};
use voxear_core::math::Vec3;

use super::{
    BoxModel,
    from_model::{Pass, Passes, Skinned},
    stretch::Bend,
};

/// The most shapes a model keeps.
pub const MOST_SHAPES: usize = 255;

/// How many steps a pixel is kept in.
const STEPS: f32 = 32.0;

/// How far a shape moves a cube at full weight: the shape, by its place
/// among the model's, and X, Y and Z in steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ShapeMove {
    pub shape: u8,
    by: [i16; 3],
}

impl ShapeMove {
    /// A move in pixels; none for one too small to keep.
    pub fn new(shape: u8, by: Vec3) -> Option<Self> {
        let by = (by * STEPS).round().to_array().map(|by| by as i16);
        (by != [0; 3]).then_some(Self { shape, by })
    }

    pub fn pixels(self) -> Vec3 {
        Vec3::from(self.by.map(f32::from)) / STEPS
    }
}

/// How the shapes move a box's cubes, each cube by its place run along X,
/// then Y, then Z, in order, and its shapes in order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Moves(Vec<(u32, ShapeMove)>);

/// The bytes the file keeps for each move: how far on from the last its
/// cube is, its shape, and its move as it differs from the shape's last.
const BYTES: usize = 11;

impl Moves {
    pub fn new(mut rows: Vec<(u32, ShapeMove)>) -> Self {
        rows.sort_unstable_by_key(|(at, moved)| (*at, moved.shape));
        rows.dedup_by_key(|(at, moved)| (*at, moved.shape));
        Self(rows)
    }

    /// The moves of the cube at `at`.
    pub fn of(&self, at: u32) -> &[(u32, ShapeMove)] {
        let first = self.0.partition_point(|row| row.0 < at);
        let count = self.0[first..].iter().take_while(|row| row.0 == at).count();
        &self.0[first..first + count]
    }

    /// With each cube where `now` says it went, those gone left out.
    pub fn placed(&self, now: impl Fn(u32) -> Option<u32>) -> Self {
        Self::new(self.0.iter().filter_map(|&(at, moved)| Some((now(at)?, moved))).collect())
    }

    /// The moves as the file keeps them: every row's first byte, then every
    /// second, and so on, compressed.
    pub fn to_text(&self) -> String {
        let count = self.0.len();
        let mut bytes = vec![0u8; count * BYTES];
        let (mut last, mut last_of) = (0, [[0i16; 3]; 256]);
        for (row, &(at, moved)) in self.0.iter().enumerate() {
            let before = std::mem::replace(&mut last_of[usize::from(moved.shape)], moved.by);
            let steps = (0..3).flat_map(|axis| moved.by[axis].wrapping_sub(before[axis]).to_le_bytes());
            let on: u32 = at - std::mem::replace(&mut last, at);
            for (column, byte) in on.to_le_bytes().into_iter().chain([moved.shape]).chain(steps).enumerate() {
                bytes[column * count + row] = byte;
            }
        }
        base64::encode(lz4_flex::compress_prepend_size(&bytes))
    }

    /// Moves of a model of `shapes` shapes, from [`to_text`](Self::to_text)'s text.
    pub fn from_text(text: &str, shapes: usize) -> Result<Self> {
        let packed = base64::decode(text.trim()).context("the cubes' moves are not base64")?;
        let bytes = lz4_flex::decompress_size_prepended(&packed).context("the cubes' moves could not be unpacked")?;
        ensure!(bytes.len() % BYTES == 0, "the cubes' moves are cut short");
        let count = bytes.len() / BYTES;
        let (mut at, mut last_of) = (0u32, [[0i16; 3]; 256]);
        let mut rows = Vec::with_capacity(count);
        for row in 0..count {
            let byte = |column: usize| bytes[column * count + row];
            at = at.wrapping_add(u32::from_le_bytes([byte(0), byte(1), byte(2), byte(3)]));
            let shape = byte(4);
            ensure!(usize::from(shape) < shapes, "a cube moved by a shape the model has not");
            let last = &mut last_of[usize::from(shape)];
            for (axis, last) in last.iter_mut().enumerate() {
                *last = last.wrapping_add(i16::from_le_bytes([byte(5 + axis * 2), byte(6 + axis * 2)]));
            }
            rows.push((at, ShapeMove { shape, by: *last }));
        }
        Ok(Self::new(rows))
    }
}

/// Lists of moves, each kept once: corners that move alike have the same.
/// The first is none.
pub(super) struct MoveLists {
    lists: Vec<Vec<ShapeMove>>,
    known: HashMap<Vec<ShapeMove>, u32>,
}

impl MoveLists {
    pub fn new() -> Self {
        Self { lists: vec![Vec::new()], known: HashMap::from([(Vec::new(), 0)]) }
    }

    pub fn place_of(&mut self, moves: Vec<ShapeMove>) -> u32 {
        if let Some(&place) = self.known.get(&moves) {
            return place;
        }
        let place = self.lists.len() as u32;
        self.lists.push(moves.clone());
        self.known.insert(moves, place);
        place
    }

    pub fn get(&self, place: u32) -> &[ShapeMove] {
        &self.lists[place as usize]
    }
}

/// The middle of what `cubes` cubes' `moves` add up to, shape by shape.
pub(super) fn middle<'a>(moves: impl Iterator<Item = &'a (u32, ShapeMove)>, cubes: usize) -> Vec<ShapeMove> {
    let mut sums: Vec<(u8, Vec3)> = Vec::new();
    for (_, moved) in moves {
        match sums.iter_mut().find(|sum| sum.0 == moved.shape) {
            Some(sum) => sum.1 += moved.pixels(),
            None => sums.push((moved.shape, moved.pixels())),
        }
    }
    sums.sort_unstable_by_key(|sum| sum.0);
    sums.into_iter().filter_map(|(shape, sum)| ShapeMove::new(shape, sum / cubes.max(1) as f32)).collect()
}

/// How each of `shapes`, the moves of the skin's points in pixels, moves the
/// cubes of `bends`: as the skin through each does, or for one behind the
/// skin, as through the cube `sources` says it was reached from.
pub(super) fn moves_of(
    skin: &Skinned,
    passes: &Passes,
    bends: &HashMap<u32, Bend>,
    sources: &HashMap<u32, u32>,
    shapes: &[Vec<Vec3>],
) -> HashMap<u32, Vec<ShapeMove>> {
    if shapes.is_empty() {
        return HashMap::new();
    }
    let moved = |passes: &[Pass], points: &[Vec3]| {
        let corners =
            passes.iter().flat_map(|pass| pass.shares.into_iter().zip(skin.triangles[pass.triangle as usize]));
        let (sum, whole) = corners.fold((Vec3::ZERO, 0.0), |(sum, whole), (share, corner)| {
            (sum + points[corner as usize] * share, whole + share)
        });
        sum / whole.max(1e-6)
    };
    let of = |cell: &u32| {
        let passes = passes.get(sources.get(cell).unwrap_or(cell))?;
        let moves =
            shapes.iter().enumerate().filter_map(|(shape, points)| ShapeMove::new(shape as u8, moved(passes, points)));
        Some((*cell, moves.collect::<Vec<_>>())).filter(|(_, moves)| !moves.is_empty())
    };
    bends.keys().filter_map(of).collect()
}

impl BoxModel {
    /// Leaves out the shapes that move none of its cubes.
    pub(super) fn prune_shapes(&mut self) {
        let cubes = || self.bones.iter().flat_map(|bone| &bone.boxes).filter_map(|model_box| model_box.voxels.as_ref());
        let mut used = [false; 256];
        for moves in cubes().filter_map(|cubes| cubes.moves()) {
            moves.0.iter().for_each(|(_, moved)| used[usize::from(moved.shape)] = true);
        }
        let mut now = [0u8; 256];
        let mut kept = Vec::new();
        for (shape, name) in std::mem::take(&mut self.shapes).into_iter().enumerate().filter(|(shape, _)| used[*shape])
        {
            now[shape] = kept.len() as u8;
            kept.push(name);
        }
        self.shapes = kept;
        let boxes = self.bones.iter_mut().flat_map(|bone| &mut bone.boxes);
        for cubes in boxes.filter_map(|model_box| model_box.voxels.as_mut()) {
            let Some(moves) = cubes.moves() else { continue };
            let rows =
                moves.0.iter().map(|&(at, moved)| (at, ShapeMove { shape: now[usize::from(moved.shape)], ..moved }));
            let rows = rows.collect();
            cubes.set_moves(Some(Moves::new(rows)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::box_model::{BoxBone, Voxels};

    /// A row of four cubes on one bone, the last two moved up by "Tall", a
    /// pixel and three, and the first back by "Long".
    fn row() -> BoxModel {
        let mut model = BoxModel { palette: vec![[200, 0, 0, 255]], ..BoxModel::default() };
        model.bones.push(BoxBone::new("Body", None, Vec3::ZERO));
        model.shapes = vec!["Unused".into(), "Tall".into(), "Long".into()];
        let mut cubes = Voxels::filled([4, 1, 1], 1);
        (0..4).for_each(|x| cubes.set_bend([x, 0, 0], Bend::whole(0)));
        let moved = |at, shape, by| (at, ShapeMove::new(shape, by).unwrap());
        cubes.set_moves(Some(Moves::new(vec![
            moved(3, 1, Vec3::Y * 3.0),
            moved(2, 1, Vec3::Y),
            moved(0, 2, Vec3::Z * -2.5),
        ])));
        model.add_box(0, Vec3::ZERO, [4, 1, 1], [0, 0]).voxels = Some(cubes);
        model
    }

    #[test]
    fn a_models_shapes_move_the_corners_their_cubes_share_and_come_back_from_its_file() {
        let mut model = row();
        model.prune_shapes();
        assert_eq!(model.shapes, ["Tall", "Long"], "one that moves nothing is left out");
        let back = BoxModel::parse(&model.to_text()).unwrap();
        assert_eq!(back.shapes, model.shapes);
        assert_eq!(back.bones[0].boxes[0].voxels, model.bones[0].boxes[0].voxels, "with their moves");
        let mesh = back.mesh();
        assert_eq!(mesh.shapes.iter().map(|shape| shape.name.as_str()).collect::<Vec<_>>(), ["Tall", "Long"]);
        let pixel = back.pixel_size();
        for (vertex, moved) in mesh.vertices.iter().zip(&mesh.shapes[0].positions) {
            let x = (vertex.position[0] / pixel).round() as i32;
            // A corner two cubes share goes half way between them.
            let up = [0.0, 0.0, 0.5, 2.0, 3.0][x as usize];
            assert!((moved[1] / pixel - up).abs() < 0.05, "at {x}: {moved:?}");
        }
        let prepared = back.prepared("Row.boxmodel");
        assert_eq!(prepared.animation.unwrap().skins[0].shapes, ["Tall", "Long"]);
        assert_eq!(prepared.nodes[0].skin, Some(0), "skinned, so its shapes move it");
    }

    #[test]
    fn cubes_moved_in_their_box_keep_their_moves() {
        let model = row();
        let cubes = model.bones[0].boxes[0].voxels.as_ref().unwrap();
        let cut = cubes.resized([4, 1, 1], [2, 2, 1], [-2, 1, 0]);
        let moves = cut.moves().unwrap();
        assert_eq!(moves.of(2).len(), 1, "the third cube, now the first of the second row");
        assert_eq!(moves.of(3)[0].1.pixels(), Vec3::Y * 3.0);
        assert!(moves.of(0).is_empty());
    }
}
