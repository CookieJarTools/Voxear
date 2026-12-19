//! A level's far meshes: its still models merged, cell by cell, into one
//! cheap mesh for each material (see `voxear_render::far_meshes`), baked by
//! the editor and saved beside the level as its `.farmeshes` file (see
//! [`far_meshes_file`]). The level's `[far_meshes]` says whether they are
//! drawn, how wide a cell is and from how far.
//!
//! As the level opens, the file is read and put on the world as a
//! [`FarMeshes`] resource: each cell's meshes, the Objs it stands for, and
//! for each mesh the material of a part it was made from. Objs and parts are
//! named by their scene's GUID and their path in it, as a lighting bake
//! names them, so the file holds no names in strings.
//!
//! An Obj is merged when it has a Model Renderer whose `far_mesh` is on (the
//! default), is switched on and shown, and neither it nor any Obj above it
//! moves: none has a Rigidbody, an Animator or a pose, or is in a LOD
//! Group's level. Its skinned parts are left out.
//!
//! The file is small and quick to read: a short header, then, compressed
//! with LZ4, the looks (a part's material, by its Obj, and its tints), and
//! each cell's box, its Objs with where each stood, and its meshes'
//! vertices and triangles as the GPU takes them.
//!
//! Where each Obj stood, and what its Model Renderer drew as the level
//! opened, tell the renderer when the bake is out of date for a cell: one
//! of its Objs moved, was taken away, switched off or changed its model.
//! That cell then draws its Objs at any distance until baked again.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use voxear_assets::{AssetGuid, AssetKind};
use voxear_core::math::{Mat4, Vec3};
use voxear_ecs::{Entity, World};
use voxear_render::far_meshes::{BakedCell, FarSource, SourceMesh};
use voxear_render::{FarCell, FarMember, FarMeshSettings, FarMeshes, FarSection, MaterialHandle, MeshHandle, Renderer};
use voxear_render::{LodGroup, ModelRenderer, Vertex};
use voxear_scene::{Destroying, EditorOnly, Hidden, Parent, Transform, WorldTransform};

use crate::scene_file::ModelSource;
use crate::{content::Content, levels::Levels, prefab::ObjPath};

const MAGIC: [u8; 4] = *b"VXFM";
/// The file's version: 3 keeps each look's custom values; 2, read still,
/// where each Obj stood; 1, read still, neither.
const VERSION: u16 = 3;
const MOST_PAYLOAD: usize = 1 << 31;

/// Where a level's far meshes are kept: beside it, named as it is, as
/// `Levels/Main.level`'s in `Levels/Main.farmeshes`.
pub fn far_meshes_file(level: &str) -> String {
    let stem = level.strip_suffix(".level").unwrap_or(level);
    format!("{stem}.farmeshes")
}

/// An Obj by its scene and its path in it.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjPlace {
    pub scene: AssetGuid,
    pub obj: ObjPath,
}

/// What a far mesh is drawn with: the material of one part it was made
/// from, by its Obj and the part's place in its Model Renderer, and the
/// tints and custom values its Obj gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct FarLook {
    pub place: ObjPlace,
    pub part: u32,
    pub tints: [u32; 3],
    /// As `ModelRenderer::gpu_custom`; 0 in a file before version 3.
    pub custom: [f32; 4],
}

/// One cell as its file keeps it.
#[derive(Clone, Debug, Default)]
pub struct FarFileCell {
    pub low: Vec3,
    pub high: Vec3,
    pub origin: Vec3,
    pub objs: Vec<ObjPlace>,
    /// Where each of `objs` stood in the level as it was baked, in their
    /// order; empty in a file of version 1.
    pub placed: Vec<Mat4>,
    /// Each mesh, by its look's place in [`BakedFarMeshes::looks`].
    pub sections: Vec<(u32, voxear_render::MeshData)>,
}

/// A level's far meshes as their file keeps them.
#[derive(Clone, Debug, Default)]
pub struct BakedFarMeshes {
    pub looks: Vec<FarLook>,
    pub cells: Vec<FarFileCell>,
}

impl BakedFarMeshes {
    pub fn triangles(&self) -> usize {
        self.cells.iter().flat_map(|cell| &cell.sections).map(|(_, mesh)| mesh.indices.len() / 3).sum()
    }
}

/// What a bake made, and how much it took in.
#[derive(Clone, Debug, Default)]
pub struct FarBake {
    pub baked: BakedFarMeshes,
    /// The Objs merged, and their parts' triangles as they were taken.
    pub objs: usize,
    pub source_triangles: usize,
    pub seconds: f32,
}

/// Merges the open level's still models into far meshes, at `settings`.
/// Their meshes are read back from the GPU, so this takes the renderer.
pub fn bake(levels: &Levels, world: &World, renderer: &Renderer, settings: &FarMeshSettings) -> FarBake {
    let started = std::time::Instant::now();
    let places: HashMap<Entity, ObjPlace> = levels
        .open_scenes()
        .into_iter()
        .flat_map(|(scene, _)| levels.tracked_in(scene).into_iter().map(move |(entity, obj)| (entity, scene, obj)))
        .filter(|(_, _, obj)| !obj.is_root())
        .map(|(entity, scene, obj)| (entity, ObjPlace { scene, obj }))
        .collect();
    // What is in a LOD Group's level shows one level at a time, so is not merged.
    let grouped: voxear_ecs::EntitySet = world
        .query_ref::<&LodGroup>()
        .into_iter()
        .flat_map(|group| group.levels.iter().flat_map(|level| level.objs.iter().copied()).collect::<Vec<_>>())
        .collect();
    let offset = voxear_scene::WorldOrigin::of(world).0.as_vec3();
    let mut meshes: HashMap<MeshHandle, Option<Arc<SourceMesh>>> = HashMap::new();
    let mut looks: Vec<FarLook> = Vec::new();
    let mut look_of: HashMap<(MaterialHandle, [u32; 3], [u32; 4]), u32> = HashMap::new();
    let mut objs: Vec<(ObjPlace, Mat4)> = Vec::new();
    let mut sources = Vec::new();
    let drawn = world.query_ref::<(Entity, &ModelRenderer, &Transform, Option<&WorldTransform>)>();
    let mut drawn: Vec<_> = drawn.without::<Destroying>().into_iter().collect();
    // In the order the scenes keep them, so a bake comes out the same every time.
    drawn.sort_by_key(|(entity, ..)| places.get(entity).map(|place| (place.scene.to_u128(), place.obj.ids().to_vec())));
    for (entity, model, transform, placed) in drawn {
        let Some(place) = places.get(&entity) else { continue };
        if !merged(world, entity, &grouped) {
            continue;
        }
        let matrix = placed.map_or_else(
            || Mat4::from_scale_rotation_translation(transform.scale, transform.rotation, transform.position),
            |placed| placed.0,
        );
        let matrix = Mat4::from_translation(offset) * matrix;
        let tints = model.gpu_tints();
        let custom = model.gpu_custom();
        let obj = objs.len() as u32;
        let mut any = false;
        for (index, part) in model.parts.iter().enumerate() {
            if part.skin.is_some() {
                continue;
            }
            let mesh = meshes.entry(part.mesh).or_insert_with(|| renderer.mesh_source(part.mesh).map(Arc::new));
            let Some(mesh) = mesh.clone() else { continue };
            let look = *look_of.entry((part.material, tints, custom.map(f32::to_bits))).or_insert_with(|| {
                looks.push(FarLook { place: place.clone(), part: index as u32, tints, custom });
                looks.len() as u32 - 1
            });
            sources.push(FarSource { obj, look, model: matrix * part.transform, mesh });
            any = true;
        }
        if any {
            objs.push((place.clone(), matrix));
        }
    }
    let source_triangles =
        sources.iter().map(|source| source.mesh.lods.first().map_or(0, |(indices, _)| indices.len() / 3)).sum();
    let cells = voxear_render::far_meshes::bake(&sources, settings);
    let cells = cells.into_iter().map(|cell| file_cell(cell, &objs)).collect();
    FarBake {
        baked: BakedFarMeshes { looks, cells },
        objs: objs.len(),
        source_triangles,
        seconds: started.elapsed().as_secs_f32(),
    }
}

fn file_cell(cell: BakedCell, objs: &[(ObjPlace, Mat4)]) -> FarFileCell {
    let (objs, placed) = cell.objs.iter().filter_map(|&obj| objs.get(obj as usize).cloned()).unzip();
    FarFileCell { low: cell.low, high: cell.high, origin: cell.origin, objs, placed, sections: cell.sections }
}

/// Whether an Obj's model is merged: it wants to be, is on and shown, and
/// neither it nor any Obj above it moves or is in a LOD Group's level.
fn merged(world: &World, entity: Entity, grouped: &voxear_ecs::EntitySet) -> bool {
    // A model with bones moves only where something poses it: an Animator or a pose, looked for below.
    if world.get::<ModelSource>(entity).is_some_and(|source| !source.0.far_mesh) {
        return false;
    }
    if !voxear_scene::is_active(world, entity) {
        return false;
    }
    let mut at = Some(entity);
    for _ in 0..256 {
        let Some(obj) = at else { return true };
        let moves = world.has::<voxear_physics::scene::Rigidbody>(obj)
            || world.has::<crate::animation::Animator>(obj)
            || world.has::<voxear_render::Pose>(obj);
        if moves || world.has::<Hidden>(obj) || world.has::<EditorOnly>(obj) || grouped.contains(&obj) {
            return false;
        }
        at = world.get::<Parent>(obj).map(|parent| parent.0);
    }
    true
}

/// A level's far mesh settings, from its `[far_meshes]`: the defaults where
/// it has none, or will not read.
pub fn level_settings(content: &mut Content, level: &str) -> FarMeshSettings {
    let mut read = || -> Result<Option<FarMeshSettings>> {
        let guid = content.parse(level)?.guid().with_context(|| format!("`{level}` is not a level asset"))?;
        let (text, _) = content.asset_text(guid, AssetKind::Level)?;
        Ok(crate::levels::parse_level(&text, level)?.far_meshes)
    };
    read().ok().flatten().unwrap_or_default()
}

/// Puts the open level's far meshes on the world as it opens, in place of
/// any before; a level without a `.farmeshes` file has none, and a file that
/// cannot be read is passed over with a warning. Returns how many cells.
pub fn put_on_level(levels: &Levels, world: &mut World, content: &mut Content) -> usize {
    world.remove_resource::<FarMeshes>();
    let Some(level) = levels.current().map(str::to_string) else { return 0 };
    let path = far_meshes_file(&level);
    let Ok(bytes) = content.read(&path) else { return 0 };
    let settings = level_settings(content, &level);
    match read(&bytes) {
        Ok(baked) => put_on(levels, world, &baked, settings),
        Err(error) => {
            tracing::warn!("could not read {path}: {error:#}");
            0
        }
    }
}

/// Puts far meshes on the world: each cell's meshes with the materials of
/// the parts they were made from, standing for the Objs it names, each as
/// it stood when baked and drawing what it draws now. A mesh whose part is
/// gone is left out. Returns how many cells.
pub fn put_on(levels: &Levels, world: &mut World, baked: &BakedFarMeshes, settings: FarMeshSettings) -> usize {
    let entity = |place: &ObjPlace| levels.obj_at(place.scene, &place.obj);
    let looks: Vec<Option<(MaterialHandle, [u32; 3], [f32; 4])>> = baked
        .looks
        .iter()
        .map(|look| {
            let model = world.get::<ModelRenderer>(entity(&look.place)?)?;
            Some((model.parts.get(look.part as usize)?.material, look.tints, look.custom))
        })
        .collect();
    let cells: Vec<FarCell> = baked
        .cells
        .iter()
        .map(|cell| FarCell {
            low: cell.low,
            high: cell.high,
            origin: cell.origin,
            members: cell
                .objs
                .iter()
                .enumerate()
                .filter_map(|(at, place)| {
                    let entity = entity(place)?;
                    let print = world.get::<ModelRenderer>(entity).map(voxear_render::far_meshes::model_print);
                    Some(FarMember { entity, placed: cell.placed.get(at).copied(), print })
                })
                .collect(),
            sections: cell
                .sections
                .iter()
                .filter_map(|(look, mesh)| {
                    let (material, tints, custom) = looks.get(*look as usize).copied().flatten()?;
                    Some(FarSection { mesh: Arc::new(mesh.clone()), material, tints, custom })
                })
                .collect(),
        })
        .collect();
    let count = cells.len();
    world.insert_resource(FarMeshes::new(settings, cells));
    count
}

/// Changes the far mesh settings of the world's far meshes, as the level's
/// were changed, without uploading them again.
pub fn set_settings(world: &mut World, settings: FarMeshSettings) {
    if let Some(far) = world.resource_mut::<FarMeshes>() {
        far.settings = settings;
    }
}

/// Copies an edited world's far meshes into a world made from it to play,
/// standing for the play copy's Objs of the same places.
pub fn copy_to(world: &World, into: &mut World, matching: impl FnMut(Entity) -> Option<Entity>) {
    if let Some(far) = world.resource::<FarMeshes>() {
        into.insert_resource(far.mapped(matching));
    }
}

/// The `.farmeshes` file of a bake.
pub fn write(baked: &BakedFarMeshes) -> Vec<u8> {
    let mut p = Vec::new();
    let u32s = |p: &mut Vec<u8>, v: u32| p.extend_from_slice(&v.to_le_bytes());
    let vec3s = |p: &mut Vec<u8>, v: Vec3| v.to_array().iter().for_each(|c| p.extend_from_slice(&c.to_le_bytes()));
    let place = |p: &mut Vec<u8>, place: &ObjPlace| {
        p.extend_from_slice(&place.scene.to_u128().to_le_bytes());
        let ids = place.obj.ids();
        p.extend_from_slice(&(ids.len() as u32).to_le_bytes());
        ids.iter().for_each(|id| p.extend_from_slice(&id.to_le_bytes()));
    };
    u32s(&mut p, baked.looks.len() as u32);
    for look in &baked.looks {
        place(&mut p, &look.place);
        u32s(&mut p, look.part);
        look.tints.iter().for_each(|&tint| u32s(&mut p, tint));
        look.custom.iter().for_each(|&value| u32s(&mut p, value.to_bits()));
    }
    u32s(&mut p, baked.cells.len() as u32);
    for cell in &baked.cells {
        vec3s(&mut p, cell.low);
        vec3s(&mut p, cell.high);
        vec3s(&mut p, cell.origin);
        u32s(&mut p, cell.objs.len() as u32);
        cell.objs.iter().for_each(|obj| place(&mut p, obj));
        for at in 0..cell.objs.len() {
            let placed = cell.placed.get(at).copied().unwrap_or(Mat4::NAN);
            placed.to_cols_array().iter().for_each(|c| p.extend_from_slice(&c.to_le_bytes()));
        }
        u32s(&mut p, cell.sections.len() as u32);
        for (look, mesh) in &cell.sections {
            u32s(&mut p, *look);
            u32s(&mut p, mesh.vertices.len() as u32);
            p.extend_from_slice(bytemuck::cast_slice(&mesh.vertices));
            u32s(&mut p, mesh.indices.len() as u32);
            p.extend_from_slice(bytemuck::cast_slice(&mesh.indices));
        }
    }
    let mut file = Vec::with_capacity(p.len() / 2 + 10);
    file.extend_from_slice(&MAGIC);
    file.extend_from_slice(&VERSION.to_le_bytes());
    file.extend_from_slice(&(p.len() as u32).to_le_bytes());
    file.extend_from_slice(&lz4_flex::block::compress(&p));
    file
}

/// The far meshes a `.farmeshes` file holds.
pub fn read(file: &[u8]) -> Result<BakedFarMeshes> {
    ensure!(file.len() >= 10 && file[..4] == MAGIC, "not a far meshes file");
    let version = u16::from_le_bytes([file[4], file[5]]);
    ensure!(
        (1..=VERSION).contains(&version),
        "far meshes file version {version}, where this engine reads up to {VERSION}"
    );
    let size = u32::from_le_bytes(file[6..10].try_into().expect("four bytes")) as usize;
    ensure!(size <= MOST_PAYLOAD, "a far meshes file that says it holds more than any bake");
    let payload = lz4_flex::block::decompress(&file[10..], size).context("uncompressing far meshes")?;
    ensure!(payload.len() == size, "a far meshes file cut short");
    let mut r = Reader { bytes: &payload, at: 0 };
    let mut baked = BakedFarMeshes::default();
    for _ in 0..r.u32()? {
        let place = r.place()?;
        let part = r.u32()?;
        let tints = [r.u32()?, r.u32()?, r.u32()?];
        let custom = if version >= 3 { [r.f32()?, r.f32()?, r.f32()?, r.f32()?] } else { [0.0; 4] };
        baked.looks.push(FarLook { place, part, tints, custom });
    }
    for _ in 0..r.u32()? {
        let (low, high, origin) = (r.vec3()?, r.vec3()?, r.vec3()?);
        let objs: Vec<ObjPlace> = (0..r.u32()?).map(|_| r.place()).collect::<Result<_>>()?;
        let mut placed = Vec::new();
        if version >= 2 {
            for _ in 0..objs.len() {
                let mut cols = [0.0; 16];
                for col in &mut cols {
                    *col = r.f32()?;
                }
                placed.push(Mat4::from_cols_array(&cols));
            }
        }
        // An Obj whose place was not known is taken where it stands as the level opens.
        if placed.iter().any(|placed: &Mat4| placed.is_nan()) {
            placed.clear();
        }
        let mut sections = Vec::new();
        for _ in 0..r.u32()? {
            let look = r.u32()?;
            ensure!((look as usize) < baked.looks.len(), "a far mesh drawn with look {look}, which is not there");
            let count = r.u32()? as usize;
            let vertices: Vec<Vertex> = bytemuck::pod_collect_to_vec(r.take(count * size_of::<Vertex>())?);
            let count = r.u32()? as usize;
            let indices: Vec<u32> = bytemuck::pod_collect_to_vec(r.take(count * 4)?);
            ensure!(indices.len() % 3 == 0, "a far mesh with a triangle cut short");
            ensure!(indices.iter().all(|&i| (i as usize) < vertices.len()), "a far mesh's triangle past its vertices");
            sections.push((look, voxear_render::MeshData { vertices, indices, ..Default::default() }));
        }
        baked.cells.push(FarFileCell { low, high, origin, objs, placed, sections });
    }
    Ok(baked)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, count: usize) -> Result<&[u8]> {
        let end =
            self.at.checked_add(count).filter(|&end| end <= self.bytes.len()).context("a far meshes file cut short")?;
        let taken = &self.bytes[self.at..end];
        self.at = end;
        Ok(taken)
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().expect("four bytes")))
    }

    fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().expect("four bytes")))
    }

    fn vec3(&mut self) -> Result<Vec3> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }

    fn place(&mut self) -> Result<ObjPlace> {
        let scene = AssetGuid::from_u128(u128::from_le_bytes(self.take(16)?.try_into().expect("sixteen bytes")));
        let depth = self.u32()? as usize;
        ensure!(depth <= 64, "an Obj path {depth} deep");
        let ids: Vec<String> = (0..depth).map(|_| self.u32().map(|id| id.to_string())).collect::<Result<_>>()?;
        Ok(ObjPlace { scene, obj: ObjPath::parse(&ids.join("/"))? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bake_reads_back_as_it_was_written() {
        let scene = AssetGuid::from_u128(0x1234_5678_9abc_def0_1122_3344_5566_7788);
        let place = |path: &str| ObjPlace { scene, obj: ObjPath::parse(path).unwrap() };
        let cube = voxear_render::MeshData::cube();
        let baked = BakedFarMeshes {
            looks: vec![FarLook { place: place("3"), part: 2, tints: [0, 0xff00ff00, 0], custom: [0.5, 0.0, -2.0, 1.0] }],
            cells: vec![FarFileCell {
                low: Vec3::new(-1.0, 0.0, -2.0),
                high: Vec3::new(30.0, 12.0, 40.0),
                origin: Vec3::new(15.0, 6.0, 19.0),
                objs: vec![place("3"), place("4/1")],
                placed: vec![Mat4::from_translation(Vec3::new(2.0, 3.0, 4.0)), Mat4::IDENTITY],
                sections: vec![(0, cube.clone())],
            }],
        };
        let back = read(&write(&baked)).unwrap();
        assert_eq!(back.looks, baked.looks);
        let (cell, was) = (&back.cells[0], &baked.cells[0]);
        assert_eq!((cell.low, cell.high, cell.origin), (was.low, was.high, was.origin));
        assert_eq!(cell.objs, was.objs);
        assert_eq!(cell.placed, was.placed, "where each stood");
        assert_eq!(cell.sections[0].1.vertices, cube.vertices);
        assert_eq!(cell.sections[0].1.indices, cube.indices);
        assert_eq!(far_meshes_file("Levels/Main.level"), "Levels/Main.farmeshes");
    }

    #[test]
    fn a_broken_file_is_refused() {
        let file = write(&BakedFarMeshes::default());
        assert!(read(&file[..file.len() - 1]).is_err());
        assert!(read(b"VXLM\x01\x00\x00\x00\x00\x00").is_err());
    }
}
