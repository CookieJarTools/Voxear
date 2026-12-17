//! A plant's cubes as one grid, for its voxel impostor (see
//! `crate::plant_voxels`): every cube of a model of one bone, sculpted or
//! plain, at its place in the model's space, each cell empty or the place
//! in the model's texture its colour is read from. It is made when the
//! model is cooked and kept with it.

use voxear_core::math::Vec3;

use super::{BoxModel, Face};

/// The most cells a plant's grid may have along a side; a larger plant
/// keeps its mesh at every distance.
pub const MOST_CELLS: u32 = 160;

/// A plant's cubes in one grid in the model's space.
#[derive(Clone, Debug, PartialEq)]
pub struct PlantCubes {
    /// How many cells it has along X, Y and Z.
    pub size: [u32; 3],
    /// How wide a cell is, in metres.
    pub cube: f32,
    /// The grid's least corner in the model's space, in metres.
    pub corner: [f32; 3],
    /// Each cell, along X, then Y, then Z: 0 for none, else one more than
    /// its colour's place in `uvs`.
    pub cells: Vec<u8>,
    /// Each colour's place in the model's texture, as its mesh reads it.
    pub uvs: Vec<[f32; 2]>,
}

impl PlantCubes {
    fn index(&self, [x, y, z]: [u32; 3]) -> usize {
        x as usize + self.size[0] as usize * (y as usize + self.size[1] as usize * z as usize)
    }

    /// The cell at `cell`, 0 for none or outside.
    pub fn get(&self, cell: [i32; 3]) -> u8 {
        if (0..3).any(|axis| cell[axis] < 0 || cell[axis] >= self.size[axis] as i32) {
            return 0;
        }
        self.cells[self.index(cell.map(|at| at as u32))]
    }

    /// How many cells hold a cube.
    pub fn solid(&self) -> usize {
        self.cells.iter().filter(|cell| **cell != 0).count()
    }

    /// Its bytes as the cooked model keeps them.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(32 + self.cells.len() + self.uvs.len() * 8);
        for side in self.size {
            bytes.extend(side.to_le_bytes());
        }
        bytes.extend(self.cube.to_le_bytes());
        for at in self.corner {
            bytes.extend(at.to_le_bytes());
        }
        bytes.extend((self.uvs.len() as u32).to_le_bytes());
        for [u, v] in &self.uvs {
            bytes.extend(u.to_le_bytes());
            bytes.extend(v.to_le_bytes());
        }
        bytes.extend(&self.cells);
        bytes
    }

    /// Read back from [`to_bytes`](Self::to_bytes).
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let word = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
        let float = |at: usize| word(at).map(f32::from_bits);
        let size = [word(0)?, word(4)?, word(8)?];
        let cube = float(12)?;
        let corner = [float(16)?, float(20)?, float(24)?];
        let colors = word(28)? as usize;
        let uvs = (0..colors).map(|at| Some([float(32 + at * 8)?, float(36 + at * 8)?])).collect::<Option<Vec<_>>>()?;
        let start = 32 + colors * 8;
        let count = size.iter().map(|side| *side as usize).product::<usize>();
        let cells = bytes.get(start..start + count)?.to_vec();
        let fits = size.iter().all(|side| (1..=MOST_CELLS).contains(side)) && bytes.len() == start + count;
        let colored = cells.iter().all(|cell| (*cell as usize) <= colors);
        (fits && colored && cube > 0.0).then_some(Self { size, cube, corner, cells, uvs })
    }
}

impl BoxModel {
    /// Its cubes as one grid, for a plant or a rock: a model of one bone
    /// with a sculpted box, its plain boxes filled with the colour of their
    /// tops. `None` for a model of more bones, whose boxes move apart, one
    /// with no sculpted box, or one too large across.
    pub fn plant_cubes(&self) -> Option<PlantCubes> {
        let sculpted = self.boxes().any(|(_, _, model_box)| model_box.voxels.is_some());
        if self.bones.len() != 1 || !sculpted {
            return None;
        }
        let texture = self.texture();
        let sheet = [texture.width.max(1) as f32, texture.height.max(1) as f32];
        let bone = self.rest_matrices()[0];
        // Every cube's middle in the model's space, with its colour's place in the texture.
        let mut cubes: Vec<(Vec3, [f32; 2])> = Vec::new();
        let mut cube = f32::INFINITY;
        for model_box in &self.bones[0].boxes {
            let (place, reach) = self.box_place(&bone, model_box);
            let size = model_box.size.map(|side| side.max(1));
            let each = reach * 2.0 / Vec3::from(size.map(|side| side as f32));
            let wide = (0..3).map(|axis| place.transform_vector3(Vec3::AXES[axis] * each[axis]).length());
            let middle = |cell: [u32; 3]| (Vec3::from(cell.map(|at| at as f32)) + Vec3::splat(0.5)) * each - reach;
            match &model_box.voxels {
                Some(voxels) => {
                    cube = wide.fold(cube, f32::min);
                    voxels.each(|cell, color| {
                        let [x, y] = self.palette_pixel(color);
                        let uv = [(x as f32 + 0.5) / sheet[0], (y as f32 + 0.5) / sheet[1]];
                        cubes.push((place.transform_point3(middle(cell)), uv));
                    });
                }
                // A plain box filled in its top's colour, a cell each of the grid's size, which is known once every
                // sculpted box has been met: kept as a box for now.
                None => {
                    let Some(rect) = model_box.face_rect(Face::Top) else { continue };
                    let [left, top, right, bottom] = rect;
                    let uv = [(left + right) * 0.5 / sheet[0], (top + bottom) * 0.5 / sheet[1]];
                    let corners: Vec<Vec3> = (0..8)
                        .map(|corner| {
                            let sign = |bit: u32| if corner >> bit & 1 == 0 { -1.0 } else { 1.0 };
                            place.transform_point3(reach * Vec3::new(sign(0), sign(1), sign(2)))
                        })
                        .collect();
                    let low = corners.iter().copied().fold(Vec3::INFINITY, Vec3::min);
                    let high = corners.iter().copied().fold(Vec3::NEG_INFINITY, Vec3::max);
                    // The box's bounds, marked by a NaN colour to be filled below.
                    cubes.push((low, [f32::NAN, uv[0]]));
                    cubes.push((high, [f32::NAN, uv[1]]));
                }
            }
        }
        if !cube.is_finite() || cube <= 0.0 {
            return None;
        }
        // Plain boxes as cells of the sculpted cubes' size.
        let mut filled = Vec::with_capacity(cubes.len());
        let mut pairs = cubes.into_iter().peekable();
        while let Some((at, uv)) = pairs.next() {
            if !uv[0].is_nan() {
                filled.push((at, uv));
                continue;
            }
            let Some((high, other)) = pairs.next() else { break };
            let uv = [uv[1], other[1]];
            let steps = ((high - at) / cube).ceil().max(Vec3::ONE);
            for z in 0..steps.z as u32 {
                for y in 0..steps.y as u32 {
                    for x in 0..steps.x as u32 {
                        filled.push((at + (Vec3::new(x as f32, y as f32, z as f32) + 0.5) * cube, uv));
                    }
                }
            }
        }
        let low = filled.iter().map(|(at, _)| *at).fold(Vec3::INFINITY, Vec3::min) - Vec3::splat(cube * 0.5);
        let high = filled.iter().map(|(at, _)| *at).fold(Vec3::NEG_INFINITY, Vec3::max) + Vec3::splat(cube * 0.5);
        let size = ((high - low) / cube).round().max(Vec3::ONE);
        let size = [size.x as u32, size.y as u32, size.z as u32];
        if size.iter().any(|side| *side > MOST_CELLS) {
            return None;
        }
        let mut grid = PlantCubes {
            size,
            cube,
            corner: low.to_array(),
            cells: vec![0; size.iter().map(|side| *side as usize).product()],
            uvs: Vec::new(),
        };
        for (at, uv) in filled {
            let cell = ((at - low) / cube - 0.5).round();
            let cell = [cell.x, cell.y, cell.z].map(|at| at.clamp(0.0, f32::MAX) as u32);
            let cell = [0, 1, 2].map(|axis| cell[axis].min(size[axis] - 1));
            let color = match grid.uvs.iter().position(|other| *other == uv) {
                Some(found) => found,
                None if grid.uvs.len() < 255 => {
                    grid.uvs.push(uv);
                    grid.uvs.len() - 1
                }
                None => grid.uvs.len() - 1,
            };
            let index = grid.index(cell);
            grid.cells[index] = color as u8 + 1;
        }
        Some(grid)
    }
}

#[cfg(test)]
mod tests {
    use super::super::plants::StarterPlant;
    use super::*;

    #[test]
    fn a_plants_grid_holds_every_cube_where_its_mesh_has_it() {
        for plant in [StarterPlant::Tuft, StarterPlant::Bush, StarterPlant::Tree, StarterPlant::Boulder] {
            let model = plant.model();
            let grid = model.plant_cubes().unwrap_or_else(|| panic!("{plant:?} has a grid"));
            let cubes: usize = model.boxes().filter_map(|(_, _, b)| b.voxels.as_ref()).map(|v| v.solid()).sum();
            assert_eq!(grid.solid(), cubes, "{plant:?}: one cell for each cube");
            assert!((grid.cube - model.pixel_size()).abs() < 1e-5, "{plant:?}: cells as wide as its cubes");
            // Every vertex of its mesh lies on the grid's bounds or within them.
            let mesh = model.mesh();
            let low = Vec3::from(grid.corner) - 1e-3;
            let high = Vec3::from(grid.corner) + Vec3::from(grid.size.map(|side| side as f32)) * grid.cube + 1e-3;
            for vertex in &mesh.vertices {
                let at = Vec3::from(vertex.position);
                assert!(at.cmpge(low).all() && at.cmple(high).all(), "{plant:?}: {at} outside the grid");
            }
            // A face of the mesh has a cube behind it and none in front, and its colour is the cube's.
            for quad in mesh.indices.chunks(6) {
                let corners: Vec<Vec3> = quad.iter().map(|&i| Vec3::from(mesh.vertices[i as usize].position)).collect();
                let middle = (corners[0] + corners[2]) * 0.5;
                let normal = Vec3::from(mesh.vertices[quad[0] as usize].normal);
                let cell = |at: Vec3| {
                    let at = (at - Vec3::from(grid.corner)) / grid.cube;
                    [at.x.floor() as i32, at.y.floor() as i32, at.z.floor() as i32]
                };
                let inside = grid.get(cell(middle - normal * grid.cube * 0.25));
                assert_ne!(inside, 0, "{plant:?}: a face with no cube behind it at {middle}");
                assert_eq!(grid.get(cell(middle + normal * grid.cube * 0.25)), 0, "{plant:?}: a face buried");
                let uv = mesh.vertices[quad[0] as usize].uv;
                assert_eq!(grid.uvs[inside as usize - 1], uv, "{plant:?}: the face's colour");
            }
        }
    }

    #[test]
    fn a_grid_is_kept_as_bytes_and_none_is_made_for_a_figure() {
        let grid = StarterPlant::Bush.model().plant_cubes().unwrap();
        assert_eq!(PlantCubes::from_bytes(&grid.to_bytes()), Some(grid.clone()));
        let bytes = grid.to_bytes();
        assert_eq!(PlantCubes::from_bytes(&bytes[..bytes.len() - 1]), None, "cut short");
        let mut figure = StarterPlant::Bush.model();
        let mut second = figure.bones[0].clone();
        second.parent = Some(0);
        figure.bones.push(second);
        assert_eq!(figure.plant_cubes(), None, "boxes that move apart have no one grid");
    }
}
