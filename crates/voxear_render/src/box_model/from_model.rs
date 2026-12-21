//! Box models made from rigged, animated models: [`from_model`] makes a
//! `.gltf`, `.glb` or `.fbx` character into one of cubes that keeps its
//! skeleton and plays its clips, as an animal bought with its animations
//! becomes a blocky one for a world of blocks.
//!
//! The model is voxelised whole as it is drawn at rest, at a size
//! of cubes a metre or cubes across its longest side, solid all through
//! and coloured from its pictures, as a Voxel Print is. Each cube then goes
//! to the bone that moves its part of the skin most: where a triangle
//! passes through a cube, the triangle's skin weights at its point nearest
//! the cube's middle count for their bones, the nearer triangles counting
//! more; a cube inside goes to the bone of the skin nearest it. So a cube
//! at a knee goes to the thigh or the shin, whichever it lies nearer.
//! With `overlap`, each bone's cubes also take in those of its parent and
//! children a cube or more round them, so a bent knee or elbow shows no
//! gap.
//!
//! Every bone of the source becomes a bone of the box model, its pivot
//! where the source bone stands at rest, standing straight in
//! the model's space: what turns a box model's bones about its own X, as
//! Mob Motion does a leg's, turns this one's as it would a hand-made one's.
//! A bone's cubes are one sculpted box on it.
//!
//! Its clips are baked into the box model's own (see `clips`), a key every
//! `KEY_STEP` with every key a straight line through drops, so the
//! `.boxmodel` stands alone, its clips can be changed in the Model window,
//! and it plays wherever box models play, the source no longer needed.
//! Clips kept in other files of the same skeleton, as packs keep a run and
//! an idle each in their own, are brought too, matched by bone name.

use std::collections::{HashMap, HashSet};

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use voxear_core::math::{Mat4, Vec3};

use super::{
    BoneRole, BoxBone, BoxClip, BoxKey, BoxModel, BoxSkin, BoxTrack, Ease, KEY_STEP, LARGEST_GRID, LONGEST_CLIP,
    MOST_BONES, ModelBox, Sheet, Voxels, degrees,
};
use crate::{
    VoxelPicture, VoxelPrintFill, VoxelPrintSettings,
    gltf_import::PreparedModel,
    skeleton::{Bone, BonePose, Clip, ModelAnimation, Skeleton, Skin},
    voxel_volume::voxelize::{self, PointBones},
};

/// Makes a clip made for one skeleton, the first, play on another, the
/// last, as a model plays a clip of another file.
pub type FitClip<'a> = &'a dyn Fn(&Skeleton, &Clip, &Skeleton) -> Clip;

/// How [`from_model`] measures the size of the cubes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CubeMeasure {
    /// So many cubes across the model's longest side.
    #[default]
    Across,
    /// So many cubes a metre.
    PerMetre,
}

impl CubeMeasure {
    pub const ALL: [CubeMeasure; 2] = [CubeMeasure::Across, CubeMeasure::PerMetre];

    /// As a list offers it.
    pub fn label(self) -> &'static str {
        match self {
            CubeMeasure::Across => "Across",
            CubeMeasure::PerMetre => "Per Metre",
        }
    }
}

/// How a model is made into a box model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FromModel {
    /// How many cubes, measured as `measure` says.
    pub cubes: u32,
    pub measure: CubeMeasure,
    /// The most colours its cubes are in.
    pub colours: u32,
    /// How many cubes round each bone's own it takes in of the bones it
    /// joins, so bent joints show no gaps: 0 for none.
    pub overlap: u32,
    /// Whether its bones are given roles from their names, so Mob Motion
    /// and Block Mob can walk it without clips.
    pub roles: bool,
}

impl Default for FromModel {
    fn default() -> Self {
        Self { cubes: 32, measure: CubeMeasure::Across, colours: 32, overlap: 1, roles: true }
    }
}

/// The most cubes across or a metre [`from_model`] makes.
pub const MOST_CUBES: u32 = 256;

/// The most colours a box model made from a model has.
pub const MOST_MADE_COLOURS: u32 = 128;

/// How far a baked key may be from the line between the keys either side
/// for it to be left out: degrees, pixels and how large.
const KEEP_TURN: f32 = 0.5;
const KEEP_MOVE: f32 = 0.05;
const KEEP_SCALE: f32 = 0.005;

/// Makes `model` into a box model of cubes as `settings` say, its parts
/// coloured from `pictures` by material part where given, and from their
/// own pictures where not. `more` are other files' animations, by name,
/// whose clips it plays too where their bones' names are its own, each
/// made to fit the model's skeleton by `fit` first where given, as the
/// model itself would play it: a clip from a file whose bones are longer
/// or shorter then turns the model's bones without stretching them.
pub fn from_model(
    model: &PreparedModel,
    pictures: HashMap<String, VoxelPicture>,
    more: &[(String, &ModelAnimation)],
    fit: Option<FitClip>,
    settings: &FromModel,
) -> Result<BoxModel> {
    let (mut surface, paints, point_bones, point_skins) = voxelize::surface_of(model, pictures);
    if surface.triangles.is_empty() {
        bail!("the model has no triangles");
    }
    let skeleton = match model.animation.as_ref().filter(|animation| !animation.skeleton.bones.is_empty()) {
        Some(animation) => animation.skeleton.clone(),
        None => Skeleton { bones: vec![Bone { name: "Root".into(), parent: None, rest: BonePose::default() }] },
    };
    if skeleton.bones.len() > MOST_BONES {
        bail!("the model has {} bones, more than a box model's {MOST_BONES}", skeleton.bones.len());
    }
    // The skin as the model is drawn when nothing animates it: each point moved from where it was bound to its
    // bones as they stand at rest, as a file whose axes differ from the engine's is stood up by its skeleton.
    // Each skin by its own binds: a model's eyes or horns may be bound apart from its body, in another pose.
    let rest = skeleton.model_matrices(&skeleton.rest());
    let skins = model.animation.as_ref().map_or(&[][..], |animation| &animation.skins[..]);
    let at_rest_by: Vec<Vec<Mat4>> = (0..skins.len().max(1))
        .map(|skin| {
            let binds = bind_matrices(skins.get(skin), &skeleton);
            rest.iter().zip(&binds).map(|(rest, bind)| *rest * bind.inverse()).collect()
        })
        .collect();
    for ((point, bones), skin) in surface.points.iter_mut().zip(&point_bones).zip(&point_skins) {
        let at_rest = &at_rest_by[skin.unwrap_or(0).min(at_rest_by.len() - 1)];
        let weighed: f32 = bones.iter().map(|(_, weight)| weight).sum();
        let moving = bones.iter().filter(|(bone, weight)| *weight > 0.0 && usize::from(*bone) < at_rest.len());
        if weighed > 0.0 {
            let moved = moving.fold(Vec3::ZERO, |sum, &(bone, weight)| {
                sum + at_rest[usize::from(bone)].transform_point3(*point) * weight
            });
            *point = moved / weighed;
        }
    }

    // Cubes a metre, from the model's size where it is measured across.
    let (low, high) = bounds(&surface);
    let longest = (high - low).max_element().max(1e-4);
    let cubes = settings.cubes.clamp(1, MOST_CUBES) as f32;
    let per = match settings.measure {
        CubeMeasure::Across => cubes / longest,
        CubeMeasure::PerMetre => cubes,
    };
    surface.points.iter_mut().for_each(|point| *point *= per);
    let print_settings = VoxelPrintSettings {
        voxels_per_metre: 1,
        scale: 1.0,
        colours: settings.colours.clamp(1, MOST_MADE_COLOURS),
        fill: VoxelPrintFill::Solid,
        ..VoxelPrintSettings::default()
    };
    let print = voxelize::voxelize(&surface, &paints, &print_settings)?;

    // Its own clips, then those of the other files, fitted to its skeleton where they can be.
    let itself: Vec<Option<usize>> = (0..skeleton.bones.len()).map(Some).collect();
    let own = model.animation.iter().map(|animation| (String::new(), animation));
    let mut takes: Vec<Take> = Vec::new();
    for (file, animation) in own.chain(more.iter().map(|(file, animation)| (file.clone(), *animation))) {
        let map: Vec<Option<usize>> = skeleton.bones.iter().map(|bone| animation.skeleton.find(&bone.name)).collect();
        if map.iter().all(Option::is_none) {
            continue;
        }
        let take = match (file.is_empty(), fit) {
            (false, Some(fit)) => Take {
                clips: animation.clips.iter().map(|clip| fit(&animation.skeleton, clip, &skeleton)).collect(),
                skeleton: &skeleton,
                map: itself.clone(),
                file,
            },
            _ => Take { clips: animation.clips.clone(), skeleton: &animation.skeleton, map, file },
        };
        takes.push(take);
    }

    let grid = Grid { size: print.size, solid: |cell: [i32; 3]| print.get(cell) != 0 };
    let parents: Vec<Option<usize>> = skeleton.bones.iter().map(|bone| bone.parent).collect();
    let skin = Skinned { points: &surface.points, triangles: &surface.triangles, bones: &point_bones };
    let moves = moments(&takes, &skeleton, &rest);
    let owners = owners(&grid, &skin, &parents, &moves, print.origin, per);
    let cells = cells_of_bones(&grid, &owners, &parents, settings.overlap);

    // Pivots in pixels in the model's space, where each bone stood as the skin was bound.
    let pivots: Vec<Vec3> = rest.iter().map(|place| place.w_axis.truncate() * per).collect();
    let mut made = BoxModel {
        pixels_per_block: per,
        sheet: Sheet::filled(16, 16, [0; 4]),
        palette: print.palette.clone(),
        ..BoxModel::default()
    };
    for (index, bone) in skeleton.bones.iter().enumerate() {
        let pivot = match bone.parent {
            Some(parent) => pivots[index] - pivots[parent],
            None => pivots[index],
        };
        let mut made_bone = BoxBone::new(&bone.name, bone.parent, pivot);
        if let Some(sculpted) = sculpted_box(&cells[index], &print, pivots[index]) {
            made_bone.boxes.push(sculpted?);
        }
        made.bones.push(made_bone);
    }
    if settings.roles {
        give_roles(&mut made);
    }

    // The clips baked, each name once.
    let mut names: HashSet<String> = HashSet::new();
    for take in &takes {
        let source = Source { skeleton: take.skeleton, map: &take.map };
        for clip in &take.clips {
            // A file of one clip names it, as packs name a file a clip.
            let name = match (take.file.is_empty(), take.clips.len()) {
                (false, 1) => take.file.clone(),
                _ => clip.name.clone(),
            };
            let mut name = if name.is_empty() { "Clip".to_string() } else { name };
            let base = name.clone();
            let mut count = 1;
            while !names.insert(name.clone()) {
                count += 1;
                name = format!("{base} {count}");
            }
            let baked = bake_clip(&name, clip, &source, &skeleton, &rest, &made, per);
            // Another model beside it, as the same character in other colours, repeats the take it was bound in.
            if !take.file.is_empty() && made.clips.iter().any(|made| same_moves(made, &baked)) {
                names.remove(&name);
                continue;
            }
            made.clips.push(baked);
        }
    }
    Ok(made)
}

/// Whether two clips move the same bones the same way, to a hundredth of
/// a degree and a pixel, whatever they are called.
fn same_moves(one: &BoxClip, other: &BoxClip) -> bool {
    let near = |a: Vec3, b: Vec3| (a - b).abs().max_element() < 0.01;
    let same_key = |a: &BoxKey, b: &BoxKey| {
        (a.time - b.time).abs() < 1e-4
            && near(a.rotation, b.rotation)
            && near(a.offset, b.offset)
            && near(a.scale, b.scale)
    };
    let same_track = |a: &BoxTrack, b: &BoxTrack| {
        a.bone == b.bone && a.keys.len() == b.keys.len() && a.keys.iter().zip(&b.keys).all(|(a, b)| same_key(a, b))
    };
    (one.length - other.length).abs() < 1e-4
        && one.looping == other.looping
        && one.tracks.len() == other.tracks.len()
        && one.tracks.iter().zip(&other.tracks).all(|(a, b)| same_track(a, b))
}

/// [`from_model`] of the model file at `path`, read as its import settings
/// say, with the clips of the model files at `clip_files` too.
pub fn from_model_file(
    path: &str,
    read: &mut crate::gltf_import::ReadFile,
    clip_files: &[String],
    pictures: HashMap<String, VoxelPicture>,
    fit: Option<FitClip>,
    settings: &FromModel,
) -> Result<BoxModel> {
    let model = voxelize::prepare_for_voxels(path, read)?;
    let mut more: Vec<(String, ModelAnimation)> = Vec::new();
    for file in clip_files {
        let import = clip_import(file, read);
        let read_clips = crate::gltf_import::prepare_with(file, read, &import)?;
        let stem = std::path::Path::new(file).file_stem().map(|stem| stem.to_string_lossy().into_owned());
        if let Some(animation) = read_clips.animation {
            more.push((stem.unwrap_or_default(), animation));
        }
    }
    let more: Vec<(String, &ModelAnimation)> = more.iter().map(|(name, animation)| (name.clone(), animation)).collect();
    from_model(&model, pictures, &more, fit, settings)
}

/// How a file read only for its clips is imported: as its settings say,
/// without its materials or LODs.
fn clip_import(path: &str, read: &mut crate::gltf_import::ReadFile) -> voxear_assets::ModelImport {
    let meta = voxear_assets::meta_path(std::path::Path::new(path)).to_string_lossy().into_owned();
    let import = read(&meta).map(|bytes| voxear_assets::ModelImport::from_meta(&String::from_utf8_lossy(&bytes)));
    voxear_assets::ModelImport { lods: false, own_lods: false, materials: false, ..import.unwrap_or_default() }
}

/// Where a model's skin points are, least and most, in metres.
fn bounds(surface: &voxelize::Surface) -> (Vec3, Vec3) {
    let mut low = Vec3::splat(f32::MAX);
    let mut high = Vec3::splat(f32::MIN);
    for &point in surface.triangles.iter().flatten().map(|&i| &surface.points[i as usize]) {
        low = low.min(point);
        high = high.max(point);
    }
    (low, high)
}

/// Each bone's place in the model's space as `skin` was bound to it: a
/// joint of a skin where its inverse bind says, any other where its rest
/// puts it under its parent's.
fn bind_matrices(skin: Option<&Skin>, skeleton: &Skeleton) -> Vec<Mat4> {
    let mut bound: Vec<Option<Mat4>> = vec![None; skeleton.bones.len()];
    let joints = skin.iter().flat_map(|skin| skin.joints.iter().zip(&skin.inverse_binds));
    for (&bone, inverse) in joints {
        if let Some(slot) = bound.get_mut(bone) {
            *slot = Some(inverse.inverse());
        }
    }
    let mut out: Vec<Mat4> = Vec::with_capacity(skeleton.bones.len());
    for (index, bone) in skeleton.bones.iter().enumerate() {
        let rest = bone.rest.matrix();
        let matrix = bound[index].unwrap_or_else(|| bone.parent.map_or(rest, |parent| out[parent] * rest));
        out.push(matrix);
    }
    out
}

/// The voxels a model was made into, as the bone split reads them.
struct Grid<F: Fn([i32; 3]) -> bool> {
    size: [u32; 3],
    solid: F,
}

impl<F: Fn([i32; 3]) -> bool> Grid<F> {
    fn index(&self, [x, y, z]: [i32; 3]) -> u32 {
        x as u32 + self.size[0] * (y as u32 + self.size[1] * z as u32)
    }

    fn cell(&self, index: u32) -> [i32; 3] {
        let [sx, sy, _] = self.size;
        [(index % sx) as i32, (index / sx % sy) as i32, (index / (sx * sy)) as i32]
    }

    /// The six cells beside `cell` that are in the grid and solid.
    fn beside(&self, cell: [i32; 3]) -> impl Iterator<Item = [i32; 3]> + '_ {
        const SIDES: [[i32; 3]; 6] = [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]];
        SIDES.into_iter().map(move |[dx, dy, dz]| [cell[0] + dx, cell[1] + dy, cell[2] + dz]).filter(|&next| {
            (0..3).all(|axis| next[axis] >= 0 && (next[axis] as u32) < self.size[axis]) && (self.solid)(next)
        })
    }
}

/// Of the bones a cube at `at` (in metres) is moved by, with their shares,
/// the one that keeps it nearest where they move it together, through all
/// the `moves`: a bone the skin bends round, as a hip, and the one that
/// carries the skin whole, as a wing's finger its membrane.
fn keeps_nearest(vote: &[(u16, f32)], at: Vec3, moves: &[Vec<Mat4>]) -> u16 {
    let total: f32 = vote.iter().map(|(_, share)| share).sum();
    let mut off = vec![0.0f32; vote.len()];
    for moved in moves {
        let goes: Vec<Vec3> = vote.iter().map(|&(bone, _)| moved[usize::from(bone)].transform_point3(at)).collect();
        let skin = vote.iter().zip(&goes).fold(Vec3::ZERO, |sum, ((_, share), goes)| sum + *goes * (*share / total));
        for (off, goes) in off.iter_mut().zip(&goes) {
            *off += goes.distance_squared(skin);
        }
    }
    let best = (0..vote.len()).min_by(|&a, &b| off[a].total_cmp(&off[b]).then(vote[b].1.total_cmp(&vote[a].1)));
    best.map_or(0, |best| vote[best].0)
}

/// How much of a child bone's share of a cube's skin its parent needs to
/// keep the cube: skin both move goes with the parent, so a cube of a hip
/// stays on the body where the skin there would stretch.
const PARENT_KEEPS: f32 = 0.5;

/// No bone yet.
const NO_BONE: u16 = u16::MAX;

/// A model's skin: its points, in cubes, its triangles, and the bones that
/// move each point.
struct Skinned<'a> {
    points: &'a [Vec3],
    triangles: &'a [[u32; 3]],
    bones: &'a [PointBones],
}

/// The bone each solid cell goes to, by its place in the grid. A cell the
/// skin passes through goes to one of the bones its triangles' weights
/// there move it by, the nearer triangles counting more: the one that,
/// through the `moves` of its clips, keeps it nearest where the skin goes,
/// or with no clips the one its weights favour, but its parent while the
/// parent's share is [`PARENT_KEEPS`] of its or more. A cell inside goes to
/// the bone of the skin nearest it, a face at a time inwards. `per` is
/// cubes a metre, for the moves in metres.
fn owners<F: Fn([i32; 3]) -> bool>(
    grid: &Grid<F>,
    skin: &Skinned,
    parents: &[Option<usize>],
    moves: &[Vec<Mat4>],
    origin: Vec3,
    per: f32,
) -> HashMap<u32, u16> {
    let Skinned { points, triangles, bones: point_bones } = *skin;
    let mut votes: HashMap<u32, HashMap<u16, f32>> = HashMap::new();
    for triangle in triangles {
        let corners = triangle.map(|i| points[i as usize] + origin);
        let [a, b, c] = corners;
        let low = a.min(b).min(c).floor().max(Vec3::ZERO);
        let top = Vec3::from(grid.size.map(|side| side as f32 - 1.0));
        let high = a.max(b).max(c).floor().min(top);
        for z in low.z as i32..=high.z as i32 {
            for y in low.y as i32..=high.y as i32 {
                for x in low.x as i32..=high.x as i32 {
                    let cell = [x, y, z];
                    let middle = Vec3::new(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5);
                    if !(grid.solid)(cell) || !voxelize::overlaps([a - middle, b - middle, c - middle]) {
                        continue;
                    }
                    let (u, v, w) = voxelize::nearest_on(middle, a, b, c);
                    let nearest = a * u + b * v + c * w;
                    let closeness = 1.0 / (nearest.distance(middle) + 0.1);
                    let vote = votes.entry(grid.index(cell)).or_default();
                    for (share, &corner) in [u, v, w].into_iter().zip(triangle) {
                        let bones = &point_bones[corner as usize];
                        let weighed: f32 = bones.iter().map(|(_, weight)| weight).sum();
                        // A point no skin moves goes with the first bone.
                        let bones = if weighed > 0.0 { &bones[..] } else { &[(0, 1.0)][..] };
                        for &(bone, weight) in bones.iter().filter(|(_, weight)| *weight > 0.0) {
                            *vote.entry(bone).or_default() += share * weight * closeness;
                        }
                    }
                }
            }
        }
    }
    let mut owners: HashMap<u32, u16> = votes
        .into_iter()
        .map(|(cell, vote)| {
            let mut vote: Vec<(u16, f32)> = vote.into_iter().collect();
            vote.sort_unstable_by_key(|(bone, _)| *bone);
            if !moves.is_empty() && vote.len() > 1 {
                let at = (Vec3::from(grid.cell(cell).map(|v| v as f32 + 0.5)) - origin) / per;
                return (cell, keeps_nearest(&vote, at, moves));
            }
            let best = vote.iter().max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)));
            let Some(&(mut bone, mut share)) = best else { return (cell, 0) };
            // Skin the parent moves too stays with it, as a hip's with the body, not swung out by the leg.
            while let Some(&parent) = parents.get(usize::from(bone)).and_then(|parent| parent.as_ref()) {
                let theirs =
                    vote.iter().find(|(bone, _)| usize::from(*bone) == parent).map_or(0.0, |(_, share)| *share);
                if theirs < share * PARENT_KEEPS {
                    break;
                }
                (bone, share) = (parent as u16, theirs);
            }
            (cell, bone)
        })
        .collect();
    // Inwards from the skin, a face at a time.
    let mut front: Vec<u32> = owners.keys().copied().collect();
    front.sort_unstable();
    while !front.is_empty() {
        let mut next = Vec::new();
        for index in front {
            let bone = owners[&index];
            for beside in grid.beside(grid.cell(index)) {
                let at = grid.index(beside);
                if let std::collections::hash_map::Entry::Vacant(entry) = owners.entry(at) {
                    entry.insert(bone);
                    next.push(at);
                }
            }
        }
        next.sort_unstable();
        front = next;
    }
    owners
}

/// Each bone's cells: its own, and with `overlap`, those of its parent and
/// children that far round them, a face at a time.
fn cells_of_bones<F: Fn([i32; 3]) -> bool>(
    grid: &Grid<F>,
    owners: &HashMap<u32, u16>,
    parents: &[Option<usize>],
    overlap: u32,
) -> Vec<Vec<u32>> {
    let mut cells: Vec<Vec<u32>> = vec![Vec::new(); parents.len()];
    for (&cell, &bone) in owners {
        if let Some(list) = cells.get_mut(usize::from(bone)) {
            list.push(cell);
        }
    }
    let joined = |a: usize, b: usize| parents[a] == Some(b) || parents[b] == Some(a);
    for (bone, list) in cells.iter_mut().enumerate() {
        list.sort_unstable();
        let mut have: HashSet<u32> = list.iter().copied().collect();
        let mut front = list.clone();
        for _ in 0..overlap {
            let mut next = Vec::new();
            for &index in &front {
                for beside in grid.beside(grid.cell(index)) {
                    let at = grid.index(beside);
                    let other = owners.get(&at).map_or(NO_BONE, |&owner| owner);
                    if other != NO_BONE && joined(bone, usize::from(other)) && have.insert(at) {
                        next.push(at);
                    }
                }
            }
            next.sort_unstable();
            list.extend_from_slice(&next);
            front = next;
        }
    }
    cells
}

/// One sculpted box of `cells`, measured from a bone whose pivot is at
/// `pivot`, in pixels in the model's space; none for no cells, and an error
/// for a part larger than a box holds.
fn sculpted_box(cells: &[u32], print: &crate::VoxelPrint, pivot: Vec3) -> Option<Result<ModelBox>> {
    let size = print.size;
    let cell = |index: u32| -> [i32; 3] {
        [(index % size[0]) as i32, (index / size[0] % size[1]) as i32, (index / (size[0] * size[1])) as i32]
    };
    let first = cell(*cells.first()?);
    let (mut low, mut high) = (first, first);
    for &index in cells {
        let at = cell(index);
        for axis in 0..3 {
            low[axis] = low[axis].min(at[axis]);
            high[axis] = high[axis].max(at[axis]);
        }
    }
    let across: [u32; 3] = std::array::from_fn(|axis| (high[axis] - low[axis] + 1) as u32);
    if across.iter().any(|&side| side > LARGEST_GRID) {
        let error = anyhow::anyhow!(
            "a part is {across:?} cubes, more than a box's {LARGEST_GRID} a side: fewer cubes make it smaller"
        );
        return Some(Err(error));
    }
    let mut voxels = Voxels::filled(across, 0);
    for &index in cells {
        let at = cell(index);
        let within = std::array::from_fn(|axis| at[axis] - low[axis]);
        voxels.set(across, within, print.get(at));
    }
    let least = Vec3::new(low[0] as f32, low[1] as f32, low[2] as f32) - print.origin;
    let mut sculpted = ModelBox::new(least - pivot, across, [0, 0]);
    sculpted.skin = BoxSkin::Faces([None; 6]);
    sculpted.voxels = Some(voxels);
    Some(Ok(sculpted))
}

/// The clips of one file, or the model's own: as made for `skeleton`,
/// whose bone of each of the model's names `map` gives.
struct Take<'a> {
    /// The file's name, or none for the model's own.
    file: String,
    clips: Vec<Clip>,
    skeleton: &'a Skeleton,
    map: Vec<Option<usize>>,
}

/// How many moments of its clips a model is looked at in, at most, to say
/// which bone each cube goes with.
const MOST_MOMENTS: usize = 96;

/// Moments of the clips, each as how every bone moves the model's space
/// from where it stands at rest: what a cube on that bone goes through.
fn moments(takes: &[Take], skeleton: &Skeleton, rest: &[Mat4]) -> Vec<Vec<Mat4>> {
    let clips: usize = takes.iter().map(|take| take.clips.len()).sum();
    if clips == 0 {
        return Vec::new();
    }
    let each = (MOST_MOMENTS / clips).clamp(2, 8);
    let unrest: Vec<Mat4> = rest.iter().map(Mat4::inverse).collect();
    let mut moments = Vec::new();
    for take in takes {
        let mut sampled = take.skeleton.rest();
        for clip in &take.clips {
            let duration = clip.duration().clamp(0.0, LONGEST_CLIP);
            for step in 0..each {
                clip.sample(duration * (step as f32 + 0.5) / each as f32, false, &mut sampled);
                let pose: Vec<BonePose> = skeleton
                    .bones
                    .iter()
                    .zip(&take.map)
                    .map(|(bone, from)| from.map_or(bone.rest, |from| sampled[from]))
                    .collect();
                let moved = skeleton.model_matrices(&pose);
                moments.push(moved.iter().zip(&unrest).map(|(moved, unrest)| *moved * *unrest).collect());
            }
        }
    }
    moments
}

/// The skeleton a clip was made for, and for each of the box model's bones
/// the one of that skeleton of its name.
struct Source<'a> {
    skeleton: &'a Skeleton,
    map: &'a [Option<usize>],
}

/// A clip of the source baked into the box model's own: a key every
/// `KEY_STEP`, each bone where the source's moves the skin it was bound to,
/// with every key a straight line through the keys either side would give
/// left out, and every bone that never moves from rest left out.
fn bake_clip(
    name: &str,
    clip: &Clip,
    source: &Source,
    skeleton: &Skeleton,
    rest: &[Mat4],
    made: &BoxModel,
    per: f32,
) -> BoxClip {
    let duration = clip.duration().clamp(0.0, LONGEST_CLIP);
    let steps = (duration / KEY_STEP).round().max(1.0) as usize;
    // A box bone stands straight where its source bone was bound: from the source bone's space to it.
    let unbinds: Vec<Mat4> =
        rest.iter().map(|place| place.inverse() * Mat4::from_translation(place.w_axis.truncate())).collect();
    let mut sampled = source.skeleton.rest();
    let mut tracks: Vec<Vec<BoxKey>> = vec![Vec::with_capacity(steps + 1); skeleton.bones.len()];
    for step in 0..=steps {
        let time = (step as f32 * KEY_STEP).min(duration);
        clip.sample(time, false, &mut sampled);
        let pose: Vec<BonePose> = skeleton
            .bones
            .iter()
            .zip(source.map)
            .map(|(bone, from)| from.map_or(bone.rest, |from| sampled[from]))
            .collect();
        let moved = skeleton.model_matrices(&pose);
        // Each box bone where the source's bone moves what was bound to it.
        let placed: Vec<Mat4> = moved.iter().zip(&unbinds).map(|(moved, unbind)| *moved * *unbind).collect();
        for (index, bone) in made.bones.iter().enumerate() {
            let local = match bone.parent {
                Some(parent) => placed[parent].inverse() * placed[index],
                None => placed[index],
            };
            let (scale, rotation, translation) = local.to_scale_rotation_translation();
            let mut turn = degrees(rotation);
            if let Some(last) = tracks[index].last() {
                turn = nearest_turn(turn, last.rotation);
            }
            let scale = if (scale - Vec3::ONE).abs().max_element() < 1e-3 { Vec3::ONE } else { scale };
            tracks[index].push(BoxKey {
                time: step as f32 * KEY_STEP,
                rotation: turn,
                offset: translation * per - bone.pivot,
                scale,
                ease: Ease::Linear,
            });
        }
    }
    // A clip that ends as it starts loops, its last key the first again.
    let looping = steps > 1 && tracks.iter().all(|keys| alike(&keys[0], &keys[keys.len() - 1], 1.0, 0.25));
    let length = steps as f32 * KEY_STEP;
    let tracks = made
        .bones
        .iter()
        .zip(tracks)
        .filter_map(|(bone, mut keys)| {
            if looping {
                keys.pop();
            }
            let at_rest = BoxKey::at_rest(0.0);
            if keys.iter().all(|key| alike(key, &at_rest, KEEP_TURN, KEEP_MOVE)) {
                return None;
            }
            Some(BoxTrack { bone: bone.name.clone(), keys: fewer_keys(keys) })
        })
        .collect();
    BoxClip { name: name.to_string(), length, looping, tracks, glow: Vec::new() }
}

/// `turn` in degrees as near `last` as it can be written: as it is, or as
/// the same turn the other way round its middle axis (X half a turn less,
/// Y and Z half a turn more), each part a whole turn either way, so keys
/// between go the short way round and never flip through a quarter turn
/// about X.
fn nearest_turn(turn: Vec3, last: Vec3) -> Vec3 {
    let other = Vec3::new(180.0 - turn.x, turn.y + 180.0, turn.z + 180.0);
    let [this, that] = [turn, other].map(|written| unwound(written, last));
    let away = |written: Vec3| (written - last).abs().element_sum();
    if away(this) <= away(that) { this } else { that }
}

/// `turn` in degrees, each part a whole turn either way if that brings it
/// nearer `last`.
fn unwound(turn: Vec3, last: Vec3) -> Vec3 {
    let part = |now: f32, was: f32| now + ((was - now) / 360.0).round() * 360.0;
    Vec3::new(part(turn.x, last.x), part(turn.y, last.y), part(turn.z, last.z))
}

/// Whether two keys stand alike, to `turn` degrees and `moved` pixels.
fn alike(a: &BoxKey, b: &BoxKey, turn: f32, moved: f32) -> bool {
    (a.rotation - b.rotation).abs().max_element() <= turn
        && (a.offset - b.offset).abs().max_element() <= moved
        && (a.scale - b.scale).abs().max_element() <= KEEP_SCALE
}

/// `keys` with each left out that the line between those kept either side
/// gives near enough.
fn fewer_keys(keys: Vec<BoxKey>) -> Vec<BoxKey> {
    if keys.len() < 3 {
        return keys;
    }
    let between = |a: &BoxKey, b: &BoxKey, time: f32| {
        let t = (time - a.time) / (b.time - a.time).max(1e-6);
        BoxKey {
            time,
            rotation: a.rotation.lerp(b.rotation, t),
            offset: a.offset.lerp(b.offset, t),
            scale: a.scale.lerp(b.scale, t),
            ease: Ease::Linear,
        }
    };
    let mut kept = vec![keys[0]];
    let mut from = 0;
    let mut to = 2;
    while to < keys.len() {
        let fits = keys[from + 1..to]
            .iter()
            .all(|key| alike(key, &between(&keys[from], &keys[to], key.time), KEEP_TURN, KEEP_MOVE));
        if fits {
            to += 1;
            continue;
        }
        kept.push(keys[to - 1]);
        from = to - 1;
        to = from + 2;
    }
    kept.push(keys[keys.len() - 1]);
    kept
}

/// Gives each bone the role its name says, if it says one: legs, arms,
/// the head, tail, wings and body. An arm that reaches the ground is a leg,
/// as a four-legged animal's front legs are.
fn give_roles(model: &mut BoxModel) {
    let rest = model.rest_matrices();
    let lowest = rest.iter().map(|place| place.w_axis.y).fold(f32::INFINITY, f32::min);
    let highest = rest.iter().map(|place| place.w_axis.y).fold(f32::NEG_INFINITY, f32::max);
    let ground = lowest + (highest - lowest) * 0.15;
    let roles: Vec<BoneRole> = model.bones.iter().map(|bone| role_of(&bone.name)).collect();
    for (index, role) in roles.into_iter().enumerate() {
        model.bones[index].role = role;
    }
    // An arm limb whose lowest bone stands near the ground walks.
    let count = model.bones.len();
    for top in 0..count {
        let is_top = model.bones[top].role == BoneRole::Arm
            && model.bones[top].parent.is_none_or(|parent| model.bones[parent].role != BoneRole::Arm);
        if !is_top {
            continue;
        }
        let limb: Vec<usize> = (top..count).filter(|&bone| bone == top || under(model, bone, top)).collect();
        let reaches = limb.iter().any(|&bone| rest[bone].w_axis.y <= ground);
        if reaches {
            for bone in limb {
                if model.bones[bone].role == BoneRole::Arm {
                    model.bones[bone].role = BoneRole::Leg;
                }
            }
        }
    }
}

/// Whether `bone` hangs under `top`, however far down.
fn under(model: &BoxModel, bone: usize, top: usize) -> bool {
    let mut at = model.bones[bone].parent;
    while let Some(parent) = at {
        if parent == top {
            return true;
        }
        at = model.bones[parent].parent;
    }
    false
}

/// The role a bone's name says, as rigs name them.
pub fn role_of(name: &str) -> BoneRole {
    let name = name.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if has(&["armature", "root", "ik", "target", "pole"]) {
        return BoneRole::None;
    }
    if has(&["tail"]) {
        BoneRole::Tail
    } else if has(&["wing"]) {
        BoneRole::Wing
    } else if has(&["head"]) {
        BoneRole::Head
    } else if has(&["leg", "thigh", "calf", "shin", "knee", "foot", "toe", "hoof", "ankle", "paw", "hock", "horselink"])
    {
        BoneRole::Leg
    } else if has(&["arm", "hand", "clavicle", "shoulder", "elbow", "finger", "wrist"]) {
        BoneRole::Arm
    } else if has(&["spine", "pelvis", "hips", "chest", "torso", "body"]) {
        BoneRole::Body
    } else {
        BoneRole::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid_of(size: [u32; 3], solid: &[[i32; 3]]) -> Grid<impl Fn([i32; 3]) -> bool + '_> {
        Grid { size, solid: move |cell: [i32; 3]| solid.contains(&cell) }
    }

    /// A strip of cells along X, split by two bones' weights: the left
    /// half's triangle all the first bone's, the right's the second's.
    #[test]
    fn each_cell_goes_to_the_bone_whose_skin_passes_through_it_and_the_inside_to_the_nearest() {
        // A bar 8 cells long, 3 tall, 1 deep: its top and bottom rows the skin, its middle row inside.
        let solid: Vec<[i32; 3]> = (0..8).flat_map(|x| (0..3).map(move |y| [x, y, 0])).collect();
        let grid = grid_of([8, 3, 1], &solid);
        // Two flat triangles along the top and two along the bottom, each half its own bone.
        let points = vec![
            Vec3::new(0.0, 2.5, 0.5),
            Vec3::new(4.0, 2.5, 0.5),
            Vec3::new(4.0, 2.5, 0.6),
            Vec3::new(4.0, 2.5, 0.5),
            Vec3::new(8.0, 2.5, 0.5),
            Vec3::new(8.0, 2.5, 0.6),
            Vec3::new(0.0, 0.5, 0.5),
            Vec3::new(4.0, 0.5, 0.5),
            Vec3::new(4.0, 0.5, 0.6),
            Vec3::new(4.0, 0.5, 0.5),
            Vec3::new(8.0, 0.5, 0.5),
            Vec3::new(8.0, 0.5, 0.6),
        ];
        let first = [(0, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)];
        let second = [(1, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)];
        let point_bones =
            vec![first, first, first, second, second, second, first, first, first, second, second, second];
        let triangles = vec![[0, 1, 2], [3, 4, 5], [6, 7, 8], [9, 10, 11]];
        let skin = Skinned { points: &points, triangles: &triangles, bones: &point_bones };
        let owners = owners(&grid, &skin, &[None, Some(0)], &[], Vec3::ZERO, 1.0);
        let owner = |cell| owners[&grid.index(cell)];
        assert_eq!(owners.len(), 24, "every solid cell has a bone");
        assert_eq!(owner([0, 2, 0]), 0, "the left of the top");
        assert_eq!(owner([7, 0, 0]), 1, "the right of the bottom");
        // Inside, the middle row takes the bone of the skin beside it.
        assert_eq!(owner([1, 1, 0]), 0);
        assert_eq!(owner([6, 1, 0]), 1);
    }

    #[test]
    fn a_weight_split_between_two_bones_goes_to_the_heavier() {
        let solid = [[0, 0, 0]];
        let grid = grid_of([1, 1, 1], &solid);
        let points = vec![Vec3::new(0.0, 0.5, 0.5), Vec3::new(1.0, 0.5, 0.5), Vec3::new(1.0, 0.5, 0.6)];
        let split = [(2, 0.3), (5, 0.7), (0, 0.0), (0, 0.0)];
        let owners_of =
            |parents: &[Option<usize>]| owners(&grid, &skin(&points, &[split; 3]), parents, &[], Vec3::ZERO, 1.0);
        assert_eq!(owners_of(&[None; 6])[&0], 5);
        // Bone 5 a child of 2: 2's share is less than half of 5's, so 5 still takes it.
        let parents = [None, None, None, None, None, Some(2)];
        assert_eq!(owners_of(&parents)[&0], 5);
    }

    /// One triangle across the first cell, its points moved by `bones`.
    fn skin<'a>(points: &'a [Vec3], bones: &'a [PointBones]) -> Skinned<'a> {
        const TRIANGLE: [[u32; 3]; 1] = [[0, 1, 2]];
        Skinned { points, triangles: &TRIANGLE, bones }
    }

    #[test]
    fn a_membrane_goes_with_the_fingers_that_fold_it_though_the_arm_has_most_of_it() {
        let solid = [[0, 0, 0]];
        let grid = grid_of([1, 1, 1], &solid);
        let points = vec![Vec3::new(0.0, 0.5, 0.5), Vec3::new(1.0, 0.5, 0.5), Vec3::new(1.0, 0.5, 0.6)];
        let split = [(0, 0.4), (1, 0.35), (2, 0.25), (0, 0.0)];
        let parents = [None, Some(0), Some(0)];
        // The arm stays; both fingers fold the cube a metre up.
        let folded = Mat4::from_translation(Vec3::Y);
        let moves = vec![vec![Mat4::IDENTITY, folded, folded]];
        assert_eq!(
            owners(&grid, &skin(&points, &[split; 3]), &parents, &[], Vec3::ZERO, 1.0)[&0],
            0,
            "by shares, the arm"
        );
        let owners = owners(&grid, &skin(&points, &[split; 3]), &parents, &moves, Vec3::ZERO, 1.0);
        assert_eq!(owners[&0], 1, "as it moves, the finger");
    }

    #[test]
    fn skin_a_parent_moves_much_of_stays_with_the_parent() {
        let solid = [[0, 0, 0]];
        let grid = grid_of([1, 1, 1], &solid);
        let points = vec![Vec3::new(0.0, 0.5, 0.5), Vec3::new(1.0, 0.5, 0.5), Vec3::new(1.0, 0.5, 0.6)];
        let split = [(1, 0.4), (2, 0.6), (0, 0.0), (0, 0.0)];
        let parents = [None, None, Some(1)];
        let owners = owners(&grid, &skin(&points, &[split; 3]), &parents, &[], Vec3::ZERO, 1.0);
        assert_eq!(owners[&0], 1, "a hip's cube the leg moves a little more of stays on the body");
    }

    #[test]
    fn overlap_takes_in_a_joined_bones_cells_and_no_others() {
        // A row of six cells: bone 0's, then its child 1's, then 2's, a bone of its own.
        let solid: Vec<[i32; 3]> = (0..6).map(|x| [x, 0, 0]).collect();
        let grid = grid_of([6, 1, 1], &solid);
        let owners: HashMap<u32, u16> = [(0, 0), (1, 0), (2, 1), (3, 1), (4, 2), (5, 2)].into();
        let parents = [None, Some(0), None];
        let none = cells_of_bones(&grid, &owners, &parents, 0);
        assert_eq!(none[1], vec![2, 3]);
        let one = cells_of_bones(&grid, &owners, &parents, 1);
        assert_eq!(one[0], vec![0, 1, 2], "the parent takes in its child's first cell");
        assert_eq!(one[1], vec![2, 3, 1], "the child its parent's last, and not bone 2's");
        assert_eq!(one[2], vec![4, 5]);
    }

    #[test]
    fn keys_a_straight_line_gives_are_left_out() {
        let key = |time: f32, x: f32| BoxKey::turned(time, Vec3::new(x, 0.0, 0.0));
        let keys = vec![key(0.0, 0.0), key(0.05, 10.0), key(0.1, 20.0), key(0.15, 30.0), key(0.2, 0.0)];
        let fewer = fewer_keys(keys);
        let times: Vec<f32> = fewer.iter().map(|key| key.time).collect();
        assert_eq!(times, vec![0.0, 0.15, 0.2]);
    }

    #[test]
    fn a_turn_past_a_quarter_about_x_is_written_on_from_the_last_not_flipped() {
        // A hundred degrees about X reads back as 80, with Y and Z half a turn either way.
        let read = degrees(super::super::turned(Vec3::new(100.0, 0.0, 0.0)));
        assert!((read.x - 80.0).abs() < 0.01 && (read.y.abs() - 180.0).abs() < 0.01, "{read}");
        let written = nearest_turn(read, Vec3::new(89.0, 0.0, 0.0));
        assert!((written - Vec3::new(100.0, 0.0, 0.0)).abs().max_element() < 0.01, "{written}");
        let still = nearest_turn(Vec3::new(10.0, 20.0, 30.0), Vec3::new(9.0, 21.0, 29.0));
        assert_eq!(still, Vec3::new(10.0, 20.0, 30.0));
    }

    #[test]
    fn turns_go_the_short_way_round() {
        assert_eq!(unwound(Vec3::new(-179.0, 0.0, 10.0), Vec3::new(179.0, 0.0, 0.0)), Vec3::new(181.0, 0.0, 10.0));
    }

    #[test]
    fn a_clip_that_moves_as_one_already_made_is_the_same_by_any_name() {
        let key = |time: f32, x: f32| BoxKey::turned(time, Vec3::new(x, 0.0, 0.0));
        let clip = |name: &str, x: f32| BoxClip {
            name: name.into(),
            length: 1.0,
            looping: false,
            tracks: vec![BoxTrack { bone: "Leg".into(), keys: vec![key(0.0, 0.0), key(1.0, x)] }],
            glow: Vec::new(),
        };
        assert!(same_moves(&clip("Take 001", 90.0), &clip("Unka Toon", 90.0)));
        assert!(!same_moves(&clip("Take 001", 90.0), &clip("Walk", 45.0)));
    }

    #[test]
    fn names_say_roles() {
        assert_eq!(role_of("Fox_L_Thigh"), BoneRole::Leg);
        assert_eq!(role_of("mixamorig:LeftUpLeg"), BoneRole::Leg);
        assert_eq!(role_of("Bip01 R UpperArm"), BoneRole::Arm);
        assert_eq!(role_of("Tail2"), BoneRole::Tail);
        assert_eq!(role_of("Spine1"), BoneRole::Body);
        assert_eq!(role_of("Head"), BoneRole::Head);
        assert_eq!(role_of("Armature"), BoneRole::None);
    }
}
