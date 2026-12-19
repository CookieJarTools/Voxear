//! Far meshes: the still models of a level merged, area by area, into one
//! cheap mesh for each material, so towns and ruins stay in sight to the
//! horizon for a few thousand triangles each.
//!
//! - **The bake** ([`bake`]) puts each still Obj in the square cell of the
//!   level its middle stands over, `cell_size` metres a side. A cell's parts
//!   are merged into one mesh for each material and tint, each part at the
//!   LOD of its own chain that would be drawn at the cell's switch distance,
//!   and the lot simplified with meshoptimizer to the cell's triangle budget,
//!   shared between its materials by how many triangles each has.
//! - **Drawing**: past `distance` from the camera to the nearest point of a
//!   cell's box, its Objs are not drawn and its far mesh is, as ordinary
//!   instances, so it is shadowed, lit and hazed as anything is; nearer, its
//!   Objs are drawn and the far mesh is not. Nothing is drawn twice. The
//!   Objs stay in the world, for physics and scripts.
//! - **Out of date**: once one of a cell's Objs has moved, gone, been
//!   switched off or drawn something else since the bake, the cell draws its
//!   Objs at any distance in place of its far mesh, until baked again (see
//!   [`stale`]).
//!
//! The engine keeps a bake beside its level and puts it on the world as a
//! [`FarMeshes`] resource as the level opens; the renderer uploads its
//! meshes the first frame it sees it.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use meshopt::{SimplifyOptions, VertexDataAdapter, simplify_sloppy, simplify_with_attributes_and_locks};
use voxear_core::math::{Mat3, Mat4, Vec3, Vec4};
use voxear_ecs::{Entity, EntitySet, World};

mod stale;

pub use stale::{StaleCells, StaleWatch, model_print};

use crate::{
    MaterialHandle, MeshHandle,
    gpu::{GpuInstance, cols},
    lod::LodInfo,
    mesh::{MeshData, Vertex},
};

/// A level's far meshes: whether its still models are merged far off, and
/// how. Kept in the level's file as `[far_meshes]`.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FarMeshSettings {
    /// Whether the far meshes are drawn: off, every Obj is drawn as itself
    /// at any distance.
    pub enabled: bool,
    /// How wide each square cell of the level is, in metres.
    pub cell_size: f32,
    /// How far from the camera a cell's nearest point is before its far mesh
    /// is drawn in place of its Objs, in metres.
    pub distance: f32,
    /// The most triangles a cell's far mesh has, all its materials together.
    pub triangles: u32,
}

impl Default for FarMeshSettings {
    fn default() -> Self {
        Self { enabled: true, cell_size: 128.0, distance: 300.0, triangles: 20_000 }
    }
}

impl FarMeshSettings {
    /// The settings within sensible bounds: a cell 8 m to 4 km wide, a
    /// distance from 10 m, and at least 64 triangles a cell.
    pub fn bounded(self) -> Self {
        let finite = |value: f32, default: f32| if value.is_finite() { value } else { default };
        let default = Self::default();
        Self {
            enabled: self.enabled,
            cell_size: finite(self.cell_size, default.cell_size).clamp(8.0, 4096.0),
            distance: finite(self.distance, default.distance).max(10.0),
            triangles: self.triangles.clamp(64, 4_000_000),
        }
    }
}

/// One part of a still Obj, as the bake takes it.
#[derive(Clone, Debug)]
pub struct FarSource {
    /// Which of the caller's Objs it is part of: the cells say which they
    /// hold by these.
    pub obj: u32,
    /// Which of the caller's looks it is drawn with, a material and its
    /// tints: parts of one look are merged into one mesh.
    pub look: u32,
    /// Where it sits in the level.
    pub model: Mat4,
    /// Its mesh's vertices and its LODs' triangles, shared between the
    /// parts that draw one mesh.
    pub mesh: Arc<SourceMesh>,
}

/// A mesh as the bake reads it: its vertices, and each of its LODs'
/// triangles with its error, the most detailed first.
#[derive(Clone, Debug, Default)]
pub struct SourceMesh {
    pub vertices: Vec<Vertex>,
    pub lods: Vec<(Vec<u32>, f32)>,
}

impl SourceMesh {
    /// The LOD drawn `distance` metres off at `scale`, as the GPU would pick
    /// it at 1080 pixels high and a 60° field of view: the coarsest whose
    /// error stays within a pixel.
    fn lod_at(&self, distance: f32, scale: f32) -> &[u32] {
        let infos: Vec<LodInfo> = self
            .lods
            .iter()
            .map(|(indices, error)| LodInfo { triangles: (indices.len() / 3) as u32, error: *error })
            .collect();
        let at = crate::lod::lod_at(&infos, distance, scale, PIXELS_A_METRE, 1.0);
        self.lods.get(at).map_or(&[], |(indices, _)| indices.as_slice())
    }
}

/// Pixels a metre a metre away at 1080 pixels high and a 60° field of view.
const PIXELS_A_METRE: f32 = 935.0;

/// One cell's far mesh as the bake made it.
#[derive(Clone, Debug, Default)]
pub struct BakedCell {
    /// Its box in the level, round every Obj it holds.
    pub low: Vec3,
    pub high: Vec3,
    /// Where its meshes' vertices are measured from, in the level.
    pub origin: Vec3,
    /// The caller's Objs it holds, by their numbers.
    pub objs: Vec<u32>,
    /// One mesh for each look, by the caller's numbers.
    pub sections: Vec<(u32, MeshData)>,
}

impl BakedCell {
    pub fn triangles(&self) -> usize {
        self.sections.iter().map(|(_, mesh)| mesh.indices.len() / 3).sum()
    }
}

/// The square cell `point` stands over, by its column and row.
pub fn cell_of(point: Vec3, cell_size: f32) -> [i32; 2] {
    [(point.x / cell_size).floor() as i32, (point.z / cell_size).floor() as i32]
}

/// Merges the parts in each cell into one mesh for each look, simplified to
/// the cell's budget. Cells come in order of their column then row, each
/// Obj in the cell its box's middle stands over.
pub fn bake(sources: &[FarSource], settings: &FarMeshSettings) -> Vec<BakedCell> {
    let settings = settings.bounded();
    // Each Obj's box, from its parts' corners.
    let mut boxes: BTreeMap<u32, (Vec3, Vec3)> = BTreeMap::new();
    for source in sources {
        let Some((low, high)) = mesh_box(&source.mesh.vertices) else { continue };
        for corner in 0..8 {
            let pick = |bit: usize, a: f32, b: f32| if corner & bit == 0 { a } else { b };
            let local = Vec3::new(pick(1, low.x, high.x), pick(2, low.y, high.y), pick(4, low.z, high.z));
            let point = source.model.transform_point3(local);
            let (low, high) = boxes.entry(source.obj).or_insert((point, point));
            (*low, *high) = (low.min(point), high.max(point));
        }
    }
    let mut cells: BTreeMap<[i32; 2], Vec<&FarSource>> = BTreeMap::new();
    for source in sources {
        let Some((low, high)) = boxes.get(&source.obj) else { continue };
        cells.entry(cell_of((*low + *high) * 0.5, settings.cell_size)).or_default().push(source);
    }
    let cells: Vec<Vec<&FarSource>> = cells.into_values().collect();
    // Cells are merged and simplified apart, on as many threads as there are cores.
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(cells.len()).max(1);
    let mut baked: Vec<Option<BakedCell>> = vec![None; cells.len()];
    let next = std::sync::atomic::AtomicUsize::new(0);
    let made = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                let mut own = Vec::new();
                loop {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some(parts) = cells.get(at) else { break };
                    own.push((at, bake_cell(parts, &boxes, &settings)));
                }
                made.lock().unwrap_or_else(|p| p.into_inner()).extend(own);
            });
        }
    });
    for (at, cell) in made.into_inner().unwrap_or_else(|p| p.into_inner()) {
        baked[at] = cell;
    }
    baked.into_iter().flatten().collect()
}

/// One cell's far mesh, from its parts; none when they have no triangles.
fn bake_cell(
    parts: &[&FarSource],
    boxes: &BTreeMap<u32, (Vec3, Vec3)>,
    settings: &FarMeshSettings,
) -> Option<BakedCell> {
    let mut objs: Vec<u32> = parts.iter().map(|part| part.obj).collect();
    objs.sort_unstable();
    objs.dedup();
    let (low, high) = objs
        .iter()
        .filter_map(|obj| boxes.get(obj))
        .fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(l, h), (low, high)| (l.min(*low), h.max(*high)));
    let origin = ((low + high) * 0.5).round();
    // Each part at the LOD drawn where the cell switches: as near as it comes then.
    let mut looks: BTreeMap<u32, MeshData> = BTreeMap::new();
    for part in parts {
        let (obj_low, obj_high) = boxes.get(&part.obj).copied().unwrap_or((low, high));
        let radius = (obj_high - obj_low).length() * 0.5;
        let scale = max_scale(part.model);
        let indices = part.mesh.lod_at((settings.distance - radius).max(1.0), scale);
        merge_into(looks.entry(part.look).or_default(), &part.mesh.vertices, indices, part.model, origin);
    }
    let total: usize = looks.values().map(|mesh| mesh.indices.len() / 3).sum();
    if total == 0 {
        return None;
    }
    let budget = settings.triangles as usize;
    let sections = looks
        .into_iter()
        .filter_map(|(look, mesh)| {
            let own = mesh.indices.len() / 3;
            let target = if total > budget { (budget * own / total).max(4) } else { own };
            let mesh = if target < own { simplified(&mesh, target) } else { mesh };
            (!mesh.indices.is_empty()).then_some((look, mesh))
        })
        .collect();
    Some(BakedCell { low, high, origin, objs, sections })
}

/// The box round a mesh's vertices, in its own space.
fn mesh_box(vertices: &[Vertex]) -> Option<(Vec3, Vec3)> {
    let first = Vec3::from(vertices.first()?.position);
    Some(vertices.iter().fold((first, first), |(low, high), v| {
        let p = Vec3::from(v.position);
        (low.min(p), high.max(p))
    }))
}

fn max_scale(model: Mat4) -> f32 {
    model.x_axis.truncate().length().max(model.y_axis.truncate().length()).max(model.z_axis.truncate().length())
}

/// Adds `indices`' triangles of `vertices`, placed by `model`, to `into`,
/// measured from `origin`: only the vertices they use, and turned the other
/// way round where `model` mirrors them, so their fronts face out still.
fn merge_into(into: &mut MeshData, vertices: &[Vertex], indices: &[u32], model: Mat4, origin: Vec3) {
    let normal_matrix = Mat3::from_mat4(model).inverse().transpose();
    let mirrored = Mat3::from_mat4(model).determinant() < 0.0;
    let mut placed: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
    let mut corner = |index: u32, into: &mut MeshData| -> Option<u32> {
        if let Some(&at) = placed.get(&index) {
            return Some(at);
        }
        let v = vertices.get(index as usize)?;
        let tangent = model.transform_vector3(Vec3::new(v.tangent[0], v.tangent[1], v.tangent[2])).normalize_or_zero();
        let sign = if mirrored { -v.tangent[3] } else { v.tangent[3] };
        let at = into.vertices.len() as u32;
        into.vertices.push(Vertex {
            position: (model.transform_point3(Vec3::from(v.position)) - origin).to_array(),
            normal: (normal_matrix * Vec3::from(v.normal)).normalize_or_zero().to_array(),
            uv: v.uv,
            tangent: [tangent.x, tangent.y, tangent.z, sign],
            wind: v.wind,
        });
        placed.insert(index, at);
        Some(at)
    };
    for triangle in indices.chunks_exact(3) {
        let (Some(a), Some(b), Some(c)) =
            (corner(triangle[0], into), corner(triangle[1], into), corner(triangle[2], into))
        else {
            continue;
        };
        let triangle = if mirrored { [a, c, b] } else { [a, b, c] };
        into.indices.extend_from_slice(&triangle);
    }
}

/// How strongly normals hold vertices in place as a far mesh is simplified,
/// against how far they move.
const NORMAL_WEIGHT: f32 = 0.5;

/// `mesh` simplified to about `target` triangles, with only the vertices
/// left in use: keeping its seams where that gets near enough, and past them
/// where it does not, as merged Objs are many pieces that never join.
pub fn simplified(mesh: &MeshData, target: usize) -> MeshData {
    let Ok(adapter) = VertexDataAdapter::new(bytemuck::cast_slice(&mesh.vertices), size_of::<Vertex>(), 0) else {
        return mesh.clone();
    };
    let normals: Vec<f32> = mesh.vertices.iter().flat_map(|v| v.normal).collect();
    let locks = vec![false; mesh.vertices.len()];
    let target_indices = target * 3;
    let mut error = 0.0;
    let kept = simplify_with_attributes_and_locks(
        &mesh.indices,
        &adapter,
        &normals,
        &[NORMAL_WEIGHT; 3],
        3 * size_of::<f32>(),
        &locks,
        target_indices,
        f32::MAX,
        SimplifyOptions::Prune,
        Some(&mut error),
    );
    let indices = if kept.len() as f32 > target_indices as f32 * 1.25 {
        let sloppy = simplify_sloppy(&mesh.indices, &adapter, target_indices, f32::MAX, None);
        if !sloppy.is_empty() && sloppy.len() < kept.len() { sloppy } else { kept }
    } else {
        kept
    };
    compact(&mesh.vertices, &indices)
}

/// The vertices `indices` use, in the order they are first used, and the
/// indices into them.
fn compact(vertices: &[Vertex], indices: &[u32]) -> MeshData {
    let mut remap = vec![u32::MAX; vertices.len()];
    let mut out = MeshData::default();
    for &index in indices {
        let slot = &mut remap[index as usize];
        if *slot == u32::MAX {
            *slot = out.vertices.len() as u32;
            out.vertices.push(vertices[index as usize]);
        }
        out.indices.push(*slot);
    }
    out
}

/// A level's far meshes, as the world keeps them: put on it by the engine
/// as the level opens, drawn by the renderer.
#[derive(Clone, Debug)]
pub struct FarMeshes {
    id: u64,
    pub settings: FarMeshSettings,
    pub cells: Arc<[FarCell]>,
    /// Which cells are out of date, as the renderer last looked.
    pub stale: Arc<StaleCells>,
}

/// One cell's far mesh and the Objs it stands for.
#[derive(Clone, Debug)]
pub struct FarCell {
    /// Its box in the level, round every Obj it holds.
    pub low: Vec3,
    pub high: Vec3,
    /// Where its meshes' vertices are measured from, in the level.
    pub origin: Vec3,
    /// The Objs it stands for, not drawn while it is.
    pub members: Vec<FarMember>,
    pub sections: Vec<FarSection>,
}

/// One Obj a cell stands for, and how the bake found it: a cell one of
/// whose Objs no longer stands so is out of date.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FarMember {
    pub entity: Entity,
    /// Where it stood, in the level: its World Transform with the world's
    /// origin added. None to take it where it is first seen.
    pub placed: Option<Mat4>,
    /// What its Model Renderer drew, as [`model_print`]. None to take it as
    /// first seen.
    pub print: Option<u64>,
}

impl From<Entity> for FarMember {
    /// An Obj whose place and model are taken as first seen.
    fn from(entity: Entity) -> Self {
        Self { entity, placed: None, print: None }
    }
}

/// One look's mesh in a cell.
#[derive(Clone, Debug)]
pub struct FarSection {
    pub mesh: Arc<MeshData>,
    pub material: MaterialHandle,
    /// As `ModelRenderer::gpu_tints`.
    pub tints: [u32; 3],
    /// As `ModelRenderer::gpu_custom`.
    pub custom: [f32; 4],
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

impl FarMeshes {
    pub fn new(settings: FarMeshSettings, cells: Vec<FarCell>) -> Self {
        let stale = Arc::new(StaleCells::new(cells.len()));
        Self { id: NEXT_ID.fetch_add(1, Ordering::Relaxed), settings, cells: cells.into(), stale }
    }

    /// The same meshes at other settings, uploaded once for both.
    pub fn with_settings(&self, settings: FarMeshSettings) -> Self {
        Self { settings, ..self.clone() }
    }

    /// Tells this bake from any other, so its meshes are uploaded once.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The same meshes, standing for other Objs: as a played copy of the
    /// level has them. A member with none is left out.
    pub fn mapped(&self, mut map: impl FnMut(Entity) -> Option<Entity>) -> Self {
        let cells: Arc<[FarCell]> = self
            .cells
            .iter()
            .map(|cell| FarCell {
                members: cell
                    .members
                    .iter()
                    .filter_map(|member| Some(FarMember { entity: map(member.entity)?, ..*member }))
                    .collect(),
                ..cell.clone()
            })
            .collect();
        let stale = Arc::new(StaleCells::new(cells.len()));
        Self { id: self.id, settings: self.settings, cells, stale }
    }

    pub fn triangles(&self) -> usize {
        self.cells.iter().flat_map(|cell| &cell.sections).map(|section| section.mesh.indices.len() / 3).sum()
    }
}

/// The renderer's uploads of the world's far meshes: each cell's sections'
/// meshes, in the order of the resource's; and which cells are out of date.
#[derive(Default)]
pub(crate) struct Uploads {
    id: Option<u64>,
    uploaded: Vec<Vec<MeshHandle>>,
    /// What is drawn: the uploads, but none for a cell out of date.
    pub meshes: Arc<[Vec<MeshHandle>]>,
    watch: StaleWatch,
}

impl Uploads {
    /// Uploads the world's far meshes when they are new, and frees the last;
    /// and leaves out those of cells now out of date.
    pub fn update(&mut self, world: &World, gpu: &voxear_rhi::Gpu, assets: &mut crate::assets::Assets, frame: u64) {
        let uploaded = self.upload(world, gpu, assets, frame);
        let watching = voxear_core::profile_marker!("Far Mesh Changes").scope();
        let changed = self.watch.update(world);
        drop(watching);
        if uploaded || changed {
            let watch = &self.watch;
            self.meshes = self
                .uploaded
                .iter()
                .enumerate()
                .map(|(cell, meshes)| if watch.is_stale(cell) { Vec::new() } else { meshes.clone() })
                .collect();
        }
    }

    /// Uploads the world's far meshes when they are new, and frees the last.
    /// Returns whether it did.
    fn upload(&mut self, world: &World, gpu: &voxear_rhi::Gpu, assets: &mut crate::assets::Assets, frame: u64) -> bool {
        let far = world.resource::<FarMeshes>();
        if far.map(FarMeshes::id) == self.id {
            return false;
        }
        for &mesh in self.uploaded.iter().flatten() {
            assets.free_mesh(mesh, frame);
        }
        self.id = far.map(FarMeshes::id);
        let Some(far) = far else {
            self.uploaded.clear();
            return true;
        };
        let mut meshes = Vec::with_capacity(far.cells.len());
        for cell in far.cells.iter() {
            let mut own = Vec::with_capacity(cell.sections.len());
            for section in &cell.sections {
                match assets.add_mesh(gpu, &section.mesh) {
                    Ok(mesh) => own.push(mesh),
                    Err(error) => {
                        tracing::error!("could not upload a far mesh: {error:#}");
                        own.clear();
                        break;
                    }
                }
            }
            meshes.push(own);
        }
        self.uploaded = meshes;
        true
    }
}

/// What a view draws of the far meshes: the Objs it leaves out, and the far
/// meshes' instances with each one's cell and section.
#[derive(Default)]
pub(crate) struct FarChoice {
    pub hidden: EntitySet,
    pub instances: Vec<(GpuInstance, u32)>,
}

/// Which cells a camera at `camera`, in the world, sees as far meshes: those
/// whose nearest point is past the distance, each of whose meshes are
/// uploaded.
pub(crate) fn choose(world: &World, camera: Vec3, uploaded: &[Vec<MeshHandle>]) -> FarChoice {
    let mut choice = FarChoice::default();
    let Some(far) = world.resource::<FarMeshes>().filter(|far| far.settings.enabled) else { return choice };
    if uploaded.len() != far.cells.len() {
        return choice;
    }
    let offset = voxear_scene::WorldOrigin::of(world).0.as_vec3();
    let distance = far.settings.bounded().distance;
    for (index, (cell, meshes)) in far.cells.iter().zip(uploaded).enumerate() {
        if meshes.len() != cell.sections.len() || meshes.is_empty() {
            continue;
        }
        let (low, high) = (cell.low - offset, cell.high - offset);
        if camera.clamp(low, high).distance(camera) <= distance {
            continue;
        }
        choice.hidden.extend(cell.members.iter().map(|member| member.entity));
        let model = Mat4::from_translation(cell.origin - offset);
        for (at, (section, mesh)) in cell.sections.iter().zip(meshes).enumerate() {
            let instance = GpuInstance {
                model: cols(model),
                prev_model: cols(model),
                normal: [Vec4::X.to_array(), Vec4::Y.to_array(), Vec4::Z.to_array()],
                mesh: mesh.0,
                material: section.material.0,
                tints: section.tints,
                custom: section.custom,
                ..GpuInstance::default()
            };
            choice.instances.push((instance, (index as u32) << 12 | at as u32));
        }
    }
    choice
}

#[cfg(test)]
mod tests {
    use super::*;
    use voxear_core::math::Quat;

    fn cube() -> Arc<SourceMesh> {
        let data = MeshData::cube();
        Arc::new(SourceMesh { vertices: data.vertices, lods: vec![(data.indices, 0.0)] })
    }

    fn at(obj: u32, look: u32, x: f32, z: f32) -> FarSource {
        FarSource { obj, look, model: Mat4::from_translation(Vec3::new(x, 0.5, z)), mesh: cube() }
    }

    #[test]
    fn objs_go_in_the_cell_their_middle_stands_over() {
        let settings = FarMeshSettings { cell_size: 100.0, ..FarMeshSettings::default() };
        let sources = [at(0, 0, 10.0, 10.0), at(1, 0, 90.0, 20.0), at(2, 0, 150.0, 10.0), at(3, 0, -5.0, 10.0)];
        let cells = bake(&sources, &settings);
        let held: Vec<Vec<u32>> = cells.iter().map(|cell| cell.objs.clone()).collect();
        assert_eq!(held, vec![vec![3], vec![0, 1], vec![2]], "by column: -1, 0, 1");
        assert_eq!(cell_of(Vec3::new(-0.1, 0.0, 99.9), 100.0), [-1, 0]);
    }

    #[test]
    fn a_cells_parts_merge_into_one_mesh_a_look_where_they_stand() {
        let sources = [at(0, 7, 1.0, 1.0), at(1, 7, 5.0, 1.0), at(1, 3, 5.0, 4.0)];
        let cells = bake(&sources, &FarMeshSettings::default());
        assert_eq!(cells.len(), 1);
        let cell = &cells[0];
        let looks: Vec<u32> = cell.sections.iter().map(|(look, _)| *look).collect();
        assert_eq!(looks, vec![3, 7], "one mesh a look");
        let seven = &cell.sections[1].1;
        assert_eq!(seven.indices.len(), 2 * 36, "both cubes, whole: under the budget");
        // Every vertex where its cube stands, measured from the cell's origin.
        let placed: Vec<Vec3> = seven.vertices.iter().map(|v| Vec3::from(v.position) + cell.origin).collect();
        assert!(placed.iter().all(|p| (p.y - 0.5).abs() <= 0.5 + 1e-4), "{placed:?}");
        assert!(placed.iter().any(|p| p.x > 4.0) && placed.iter().any(|p| p.x < 2.0));
        assert!((cell.low - Vec3::new(0.5, 0.0, 0.5)).abs().max_element() < 1e-4, "{:?}", cell.low);
        assert!((cell.high - Vec3::new(5.5, 1.0, 4.5)).abs().max_element() < 1e-4, "{:?}", cell.high);
    }

    #[test]
    fn a_mirrored_part_keeps_its_fronts_facing_out() {
        let mirrored = FarSource {
            model: Mat4::from_scale_rotation_translation(Vec3::new(-1.0, 1.0, 1.0), Quat::IDENTITY, Vec3::ZERO),
            ..at(0, 0, 0.0, 0.0)
        };
        let cell = &bake(&[mirrored], &FarMeshSettings::default())[0];
        let mesh = &cell.sections[0].1;
        for triangle in mesh.indices.chunks_exact(3) {
            let p = |i: usize| Vec3::from(mesh.vertices[triangle[i] as usize].position);
            let face = (p(1) - p(0)).cross(p(2) - p(0));
            let middle = (p(0) + p(1) + p(2)) / 3.0 + cell.origin;
            assert!(face.dot(middle) > 0.0, "a face turned inward");
        }
    }

    #[test]
    fn a_cell_over_its_budget_is_simplified_to_it_shared_by_its_looks() {
        let sphere = MeshData::sphere(64, 32);
        let mesh = Arc::new(SourceMesh { vertices: sphere.vertices, lods: vec![(sphere.indices.clone(), 0.0)] });
        let place = |obj: u32, look: u32, x: f32| FarSource {
            obj,
            look,
            model: Mat4::from_translation(Vec3::new(x, 1.0, 0.0)),
            mesh: mesh.clone(),
        };
        let sources = [place(0, 0, 0.0), place(1, 0, 3.0), place(2, 1, 6.0)];
        let whole = sources.len() * sphere.indices.len() / 3;
        let settings = FarMeshSettings { triangles: 2000, ..FarMeshSettings::default() };
        let cell = &bake(&sources, &settings)[0];
        assert!(cell.triangles() <= 2000 * 5 / 4, "{} of {whole} triangles", cell.triangles());
        assert!(cell.triangles() > 500, "{} triangles: too far", cell.triangles());
        let [a, b] = [0, 1].map(|at| cell.sections[at].1.indices.len() / 3);
        assert!(a > b, "two spheres' look keeps more than one's: {a} and {b}");
        for (_, mesh) in &cell.sections {
            assert!(mesh.indices.iter().all(|&i| (i as usize) < mesh.vertices.len()));
        }
    }

    #[test]
    fn each_part_is_taken_at_the_lod_drawn_at_the_distance() {
        let fine = MeshData::sphere(32, 16);
        let coarse = MeshData::cube();
        // Two LODs sharing no vertices is no matter here: the bake takes the indices of the one it picks.
        let mut vertices = fine.vertices.clone();
        let start = vertices.len() as u32;
        vertices.extend(coarse.vertices);
        let coarse_indices: Vec<u32> = coarse.indices.iter().map(|i| i + start).collect();
        let mesh = Arc::new(SourceMesh { vertices, lods: vec![(fine.indices, 0.0), (coarse_indices, 0.01)] });
        let source = FarSource { obj: 0, look: 0, model: Mat4::IDENTITY, mesh };
        let near = FarMeshSettings { distance: 10.0, ..FarMeshSettings::default() };
        let far = FarMeshSettings { distance: 2000.0, ..FarMeshSettings::default() };
        let near = bake(std::slice::from_ref(&source), &near)[0].triangles();
        let far = bake(&[source], &far)[0].triangles();
        assert_eq!(far, 12, "the cube LOD, far off");
        assert!(near > 12, "the sphere, near");
    }
}
