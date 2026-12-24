//! Box models made from rigged, animated models: [`from_model`] makes a
//! `.gltf`, `.glb` or `.fbx` character into one of cubes that keeps its
//! skeleton and plays its clips, as an animal bought with its animations
//! becomes a blocky one for a world of blocks.
//!
//! The model is voxelised whole in the pose its skins were bound in, at a
//! size of cubes a metre or cubes across its longest side, solid all
//! through and coloured from its pictures, as a Voxel Print is. Each cube
//! on the outside keeps the bones that move the skin there and how much
//! each does, so its cubes stretch between bones where the model's own
//! skin does (see `stretch`).
//!
//! Meshes of its own can be left out of it, or made items to wear: box
//! models beside it on the same bones, in cubes of the same size.
//!
//! With `stretch` off each cube goes whole with one of those bones, the one
//! that keeps it nearest where the skin goes through its clips, and skin
//! two bones share to bones moving part of the way from one to the other; a
//! cube inside goes to the bone of the skin nearest it. With `overlap`,
//! each bone's cubes then also take in those of its parent and children a
//! cube or more round them, so a bent knee or elbow shows less of a gap.
//!
//! Every bone of the source becomes a bone of the box model, its pivot
//! where the source bone stands in that pose, standing straight in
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

use std::collections::{BTreeSet, HashMap, HashSet};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use voxear_core::math::{Mat4, Quat, Vec3};

use super::{
    Bend, BoneRole, BoxBone, BoxClip, BoxKey, BoxModel, BoxSkin, BoxTrack, Ease, KEY_STEP, LARGEST_GRID, LONGEST_CLIP,
    MOST_BONES, MOST_SHAPES, ModelBox, Sheet, Voxels,
    apart::bends_of,
    bone_changes::{BoneChange, MeshOnBone, Rig},
    degrees,
    eyes::{self, ModelEye},
    follow::Motion,
    shapes::{Moves, ShapeMove, moves_of},
    voxels::cell_index,
};
use crate::{
    VoxelPicture, VoxelPrintFill, VoxelPrintPicture, VoxelPrintSettings,
    gltf_import::PreparedModel,
    skeleton::{Bone, BonePose, Clip, ModelAnimation, Skeleton, Skin},
    voxel_volume::voxelize::{self, PointBones, PointFrom},
};

/// Makes a clip made for one skeleton, the first, play on another, the
/// last, as a model plays a clip of another file; the bones named slide
/// from where they hang in the clips, as feathers of a wing that folds.
pub type FitClip<'a> = &'a dyn Fn(&Skeleton, &Clip, &Skeleton, &HashSet<String>) -> Clip;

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
    /// Whether skin two bones share, as a wing's membrane between its
    /// fingers or the skin round a shoulder, goes to bones of its own that
    /// move a quarter or half of the way from one to the other, so it
    /// stretches across in steps rather than tearing open.
    pub in_between: bool,
    /// Whether each cube keeps the bones that move the skin there and how
    /// much each does, so cubes stretch between bones as the model's own
    /// skin does and no gap opens (see `stretch`). Cubes then need no
    /// overlap and no bones between. Without it each cube goes whole with
    /// one bone, never out of shape.
    pub stretch: bool,
    /// How many cubes thick it is inwards from its outside, hollow within, as
    /// an egg that breaks into shell or a pot: 0 for solid all through.
    #[serde(skip_serializing_if = "is_zero")]
    pub walls: u32,
    /// Whether its eyes are found by their look where none are given, and
    /// kept clear: painted into a skin a cube or two wide, they are lost
    /// otherwise.
    pub find_eyes: bool,
    /// Where its eyes are, in place of those found.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub eyes: Vec<ModelEye>,
    /// The names of the model's meshes it is made without, as a saddle or
    /// the spare antlers and lower-detail copies packs keep in one file.
    pub leave_out: Vec<String>,
    /// The names of meshes the model's file hides that it is made with, as
    /// another mane in place of one left out. Hidden meshes are otherwise
    /// part of it only as items.
    pub bring_in: Vec<String>,
    /// What it wears, made apart from it: a saddle, reins or armour, each a
    /// box model of its own on the same bones at the same size, for an Obj
    /// under the model's that follows its parent.
    pub items: Vec<WornItem>,
    /// Its bones made otherwise than the model's: merged, hung elsewhere,
    /// renamed, moved or given another role.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bones: Vec<BoneChange>,
    /// Its meshes that go whole with one bone, whatever the file says moves
    /// them, as antlers that should go with the head.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub on_bones: Vec<MeshOnBone>,
    /// The model's other shapes it is made in, its cubes placed as each
    /// moves the skin: a dragon with its longer horns.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shapes: Vec<ShapeWorn>,
    /// The names of the model's shapes it can still take once made, worn by
    /// an Obj as blend shapes are, its cubes stretching to them. Only cubes
    /// that `stretch` can.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub live_shapes: Vec<String>,
    /// The other skins its model comes in, as an animal's coats: its cubes'
    /// colours are chosen to stand for all of them, and each is made a
    /// picture an Obj drawing it takes as its sheet.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skins: Vec<ModelSkin>,
}

/// Another skin of a model: what it is called, and the pictures its parts
/// have in place of those it is otherwise made with.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelSkin {
    pub name: String,
    pub pictures: Vec<VoxelPrintPicture>,
}

/// One of a model's shapes, and how much of it is worn: 0 for none, 1 for
/// all of it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShapeWorn {
    pub name: String,
    pub weight: f32,
}

/// What a box model is made from: its model, the models whose clips it
/// plays too, the pictures its parts are coloured from in place of their
/// own, each by reference, and how it is made.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BoxModelSource {
    pub model: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<VoxelPrintPicture>,
    pub settings: FromModel,
}

/// What a box model was made from, kept with it so it can be made again
/// with some of it changed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MadeFrom {
    /// Whether it has been changed by hand since, which making it again
    /// would undo.
    #[serde(skip_serializing_if = "is_false")]
    pub changed: bool,
    /// The item of it this is, by its name, or none for the body.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// The eyes found for it, where none were given.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub found_eyes: Vec<ModelEye>,
    pub source: BoxModelSource,
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

fn is_false(value: &bool) -> bool {
    !value
}

/// A part of a model made as a box model of its own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WornItem {
    pub name: String,
    /// The names of the meshes it is, shown or hidden: the model's, or
    /// those of `file`. None is all that `file` shows.
    pub meshes: Vec<String>,
    /// Another model it comes from, made to go on this one, as a pack's
    /// horns or manes: skinned to bones of the same names, or standing
    /// where it goes on the model.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Where on the model it goes, for a `file` made at its own origin, as
    /// horns are; without it, where the file has it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<WornOn>,
    /// Pictures the parts of `file` are coloured from in place of their own.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<VoxelPrintPicture>,
    /// Skins of its own, picked apart from the model's: horns in several
    /// colours. One with none comes in the model's skins, where they change
    /// its parts.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skins: Vec<ModelSkin>,
}

/// Where on a model an item's origin goes: at a bone, whole with it, and
/// from there moved, turned and scaled along the model's own axes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WornOn {
    pub bone: String,
    /// In metres.
    pub position: [f32; 3],
    /// About X, Y and Z in degrees, as an Obj is turned.
    pub rotation: [f32; 3],
    pub scale: f32,
}

impl Default for WornOn {
    fn default() -> Self {
        Self { bone: String::new(), position: [0.0; 3], rotation: [0.0; 3], scale: 1.0 }
    }
}

/// The pictures a box model's parts are coloured from in place of their own,
/// by part.
pub type PartPictures = HashMap<String, VoxelPicture>;

/// Every picture given for a box model made from a model's file.
#[derive(Default)]
pub struct GivenPictures {
    /// The model's own.
    pub model: PartPictures,
    /// Those of each of its other skins.
    pub skins: Vec<PartPictures>,
    /// Those of items that come from files of their own, by the item.
    pub items: HashMap<usize, PartPictures>,
    /// Those of the skins of items that have their own, by the item.
    pub item_skins: HashMap<usize, Vec<PartPictures>>,
}

/// An item's own model, read from its file, with its pictures by part.
pub(super) struct ItemModel {
    item: usize,
    model: PreparedModel,
    pictures: HashMap<String, VoxelPicture>,
}

/// A mesh of a model's file, as one that makes a box model picks from them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelMesh {
    pub name: String,
    /// The materials its faces use, as pictures are given for them.
    pub materials: Vec<String>,
    pub triangles: usize,
    /// Whether the file hides it, or it is a collision mesh or a
    /// lower-detail copy: made into nothing unless asked for.
    pub hidden: bool,
}

/// What the model at a path has to make a box model of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelContents {
    /// Its meshes, those its file hides last.
    pub meshes: Vec<ModelMesh>,
    /// Its materials: each one's part, as pictures are given for it, and
    /// its name.
    pub materials: Vec<(String, String)>,
    /// Its bones, each after the one it hangs from.
    pub bones: Vec<SourceBone>,
    /// The names of the other shapes its meshes can take.
    pub shapes: Vec<String>,
    /// How many clips of its own it has.
    pub clips: usize,
}

/// A bone of a model a box model can be made of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceBone {
    pub name: String,
    /// The bone it hangs from, by its place among them.
    pub parent: Option<usize>,
    /// The part of the body its name says it moves.
    pub role: BoneRole,
}

/// What the model at `path` has to make a box model of.
pub fn model_contents(path: &str, read: &mut crate::gltf_import::ReadFile) -> Result<ModelContents> {
    let (model, shown) = voxelize::prepare_for_voxels(path, read, true)?;
    let mut meshes: Vec<ModelMesh> = Vec::new();
    for (index, node) in model.nodes.iter().enumerate() {
        let triangles = model.meshes.get(node.mesh).map_or(0, |(mesh, _)| mesh.indices.len() / 3);
        let hidden = index >= shown;
        let at = meshes.iter().position(|mesh| mesh.name == node.name && mesh.hidden == hidden);
        let at = at.unwrap_or_else(|| {
            meshes.push(ModelMesh { name: node.name.clone(), materials: Vec::new(), triangles: 0, hidden });
            meshes.len() - 1
        });
        meshes[at].triangles += triangles;
        let mesh = &mut meshes[at];
        if let Some(part) = node.material_part.clone().filter(|part| !mesh.materials.contains(part)) {
            mesh.materials.push(part);
        }
    }
    let mut materials: Vec<(String, String)> = Vec::new();
    for node in &model.nodes {
        let (Some(part), Some(material)) = (&node.material_part, node.material) else { continue };
        if !materials.iter().any(|(known, _)| known == part) {
            materials.push((part.clone(), model.materials[material].name.clone()));
        }
    }
    materials.sort_by_key(|(part, _)| (part.len(), part.clone()));
    let bones = model.animation.iter().flat_map(|animation| &animation.skeleton.bones);
    let bones =
        bones.map(|bone| SourceBone { name: bone.name.clone(), parent: bone.parent, role: role_of(&bone.name) });
    let bones = bones.collect();
    let mut shapes: Vec<String> = Vec::new();
    for shape in
        model.nodes[..shown].iter().filter_map(|node| model.meshes.get(node.mesh)).flat_map(|mesh| &mesh.0.shapes)
    {
        if !shapes.contains(&shape.name) {
            shapes.push(shape.name.clone());
        }
    }
    Ok(ModelContents {
        meshes,
        materials,
        bones,
        shapes,
        clips: model.animation.map_or(0, |animation| animation.clips.len()),
    })
}

/// How far an item's cubes stand out from their places, in cubes, so they
/// show over the body's where both have one.
const ITEM_STANDS_OUT: f32 = 0.15;

/// A box model made from a model, and its items by name.
pub struct MadeFromModel {
    pub model: BoxModel,
    pub items: Vec<(String, BoxModel)>,
    /// Its other skins, and those of its items that look otherwise in them.
    pub skins: Vec<MadeSkin>,
    /// The eyes its cubes show, given or found.
    pub eyes: Vec<ModelEye>,
}

/// Another skin of a made box model: the picture that is its sheet and its
/// palette in one.
pub struct MadeSkin {
    pub name: String,
    /// The item it is a skin of, by name, or none for the model itself.
    pub item: Option<String>,
    pub sheet: Sheet,
}

impl Default for FromModel {
    fn default() -> Self {
        Self {
            cubes: 32,
            measure: CubeMeasure::Across,
            colours: 32,
            overlap: 1,
            roles: true,
            in_between: true,
            stretch: true,
            walls: 0,
            find_eyes: true,
            eyes: Vec::new(),
            leave_out: Vec::new(),
            bring_in: Vec::new(),
            items: Vec::new(),
            bones: Vec::new(),
            on_bones: Vec::new(),
            shapes: Vec::new(),
            live_shapes: Vec::new(),
            skins: Vec::new(),
        }
    }
}

/// The most cubes across or a metre [`from_model`] makes.
pub const MOST_CUBES: u32 = 512;

/// The most of a shape a model is made in, either way: more folds its skin
/// through itself.
pub const MOST_WORN: f32 = 2.0;

/// The most skins a box model is made in besides its own.
pub const MOST_SKINS: usize = voxelize::MOST_OTHERS;

/// The most colours a box model made from a model has.
pub const MOST_MADE_COLOURS: u32 = super::MOST_COLORS as u32;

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
/// or shorter then turns the model's bones without stretching them. The
/// clips are the model's alone: its items follow its bones.
pub fn from_model(
    model: &PreparedModel,
    pictures: HashMap<String, VoxelPicture>,
    more: &[(String, &ModelAnimation)],
    fit: Option<FitClip>,
    settings: &FromModel,
) -> Result<MadeFromModel> {
    let given = GivenPictures { model: pictures, ..GivenPictures::default() };
    from_parts(model, given, more, fit, settings, Vec::new())
}

/// [`from_model`], with the pictures of its other skins and its items', and
/// the models of items that come from files of their own.
fn from_parts(
    model: &PreparedModel,
    given: GivenPictures,
    more: &[(String, &ModelAnimation)],
    fit: Option<FitClip>,
    settings: &FromModel,
    others: Vec<ItemModel>,
) -> Result<MadeFromModel> {
    let (mut surface, mut paints, mut point_bones, mut point_from) = voxelize::surface_of(model, given.model);
    if surface.triangles.is_empty() {
        bail!("the model has no triangles");
    }
    // Its paints in each of its other skins: its own but for the parts a skin has pictures for.
    let paint_parts = voxelize::paint_parts(model);
    let mut in_skins = in_each_skin(&paints, &paint_parts, 0, &settings.skins, given.skins)?;
    // Where each item's paints start among all of them, and the parts they are.
    let mut parts_of: HashMap<usize, (usize, Vec<Option<String>>)> = HashMap::new();
    let skeleton = match model.animation.as_ref().filter(|animation| !animation.skeleton.bones.is_empty()) {
        Some(animation) => animation.skeleton.clone(),
        None => Skeleton { bones: vec![Bone { name: "Root".into(), parent: None, rest: BonePose::default() }] },
    };
    if skeleton.bones.len() > MOST_BONES {
        bail!("the model has {} bones, more than a box model's {MOST_BONES}", skeleton.bones.len());
    }
    // Its own clips, then those of the other files, fitted to its skeleton where they can be.
    let itself: Vec<Option<usize>> = (0..skeleton.bones.len()).map(Some).collect();
    let own = model.animation.iter().map(|animation| (String::new(), animation));
    let mut takes: Vec<Take> = Vec::new();
    let slid = sliding(more.iter().map(|(_, animation)| *animation));
    for (file, animation) in own.chain(more.iter().map(|(file, animation)| (file.clone(), *animation))) {
        let map: Vec<Option<usize>> = skeleton.bones.iter().map(|bone| animation.skeleton.find(&bone.name)).collect();
        if map.iter().all(Option::is_none) {
            continue;
        }
        let take = match (file.is_empty(), fit) {
            (false, Some(fit)) => Take {
                clips: animation.clips.iter().map(|clip| fit(&animation.skeleton, clip, &skeleton, &slid)).collect(),
                skeleton: &skeleton,
                map: itself.clone(),
                file,
            },
            _ => Take { clips: animation.clips.clone(), skeleton: &animation.skeleton, map, file },
        };
        takes.push(take);
    }

    // The skin posed as it was bound, which is how it was modelled: its wings open and its legs apart, nothing folded
    // or stretched. Each point is moved from where it was bound to its bones in that pose, as a file whose axes differ
    // from the engine's is stood up by its skeleton. Each bone keeps its scale at rest, which its clips move it from: a
    // pack may bind an eye a hundred times over, centimetres to metres, that its clips never scale.
    let skins = model.animation.as_ref().map_or(&[][..], |animation| &animation.skins[..]);
    let at_rest = skeleton.model_matrices(&skeleton.rest());
    let bound: Vec<Mat4> = skeleton
        .model_matrices(&bound_pose(skins, &skeleton))
        .iter()
        .zip(&at_rest)
        .map(|(bound, at_rest)| {
            let (_, turn, at) = bound.to_scale_rotation_translation();
            Mat4::from_scale_rotation_translation(at_rest.to_scale_rotation_translation().0, turn, at)
        })
        .collect();
    let in_pose = |pose: &[Mat4], bones: &[PointBones]| {
        posed(&surface.points, &PointSkins { bones, from: &point_from }, skins, &skeleton, (pose, &at_rest))
    };
    let resting = in_pose(&at_rest, &point_bones);
    hang_loose_parts(&mut point_bones, &point_from, &resting, 0);
    let points = in_pose(&bound, &point_bones);
    // A file whose skins were each bound in a pose of their own has no one pose they all were: it is made at rest.
    let whole = reach(&points, &surface.triangles) <= reach(&resting, &surface.triangles) * FURTHEST_POSE;
    let rest = if whole { bound } else { at_rest.clone() };
    let base = if whole { points } else { resting };
    // How far its shapes move each point in that pose: those it is made in move it now, those kept are laid on its cubes.
    let shapes = voxelize::shapes_of(model);
    let mut shaped = base.clone();
    let mut live: Vec<(String, Vec<Vec3>)> = Vec::new();
    for ShapeWorn { name, weight } in &settings.shapes {
        shape_named(&shapes, name)?;
        ensure!(weight.is_finite() && weight.abs() <= MOST_WORN, "{name} worn at {weight}: at most {MOST_WORN}");
    }
    for name in &settings.live_shapes {
        shape_named(&shapes, name)?;
        ensure!(settings.stretch, "{name} cannot stay live: only cubes that stretch take shapes once made");
    }
    ensure!(
        settings.live_shapes.len() <= MOST_SHAPES,
        "{} live shapes, more than {MOST_SHAPES}",
        settings.live_shapes.len()
    );
    for (name, moves) in shapes {
        let weight = settings.shapes.iter().filter(|shape| shape.name == name).map(|shape| shape.weight).sum::<f32>();
        let kept = settings.live_shapes.contains(&name);
        if weight == 0.0 && !kept {
            continue;
        }
        let moved: Vec<Vec3> = surface.points.iter().zip(&moves).map(|(point, by)| *point + *by).collect();
        let point_skins = PointSkins { bones: &point_bones, from: &point_from };
        let moved = posed(&moved, &point_skins, skins, &skeleton, (&rest, &at_rest));
        let moves: Vec<Vec3> = moved.iter().zip(&base).map(|(moved, base)| *moved - *base).collect();
        shaped.iter_mut().zip(&moves).for_each(|(point, by)| *point += *by * weight);
        if kept {
            live.push((name, moves));
        }
    }
    surface.points = shaped;

    // Its items apart from the rest, each its own cubes on the same bones at the same size.
    let in_item = |triangle: usize| {
        let part = point_from[surface.triangles[triangle][0] as usize].part;
        settings.items.iter().position(|item| item.file.is_none() && item.meshes.contains(&model.nodes[part].name))
    };
    let mut worn: Vec<Option<usize>> = (0..surface.triangles.len()).map(in_item).collect();
    // Those of files of their own stand as the files have them, which is as the model was modelled.
    let first = model.nodes.len();
    let on = StandsOn { skeleton: &skeleton, places: &rest, moving: bones_moving(&point_bones) };
    for ItemModel { item, model: other, pictures } in others {
        parts_of.insert(item, (paints.len(), voxelize::paint_parts(&other)));
        let (mut theirs, their_paints, mut bones, mut from) = standing(&other, pictures, &on);
        if let Some(on) = &settings.items[item].on {
            let bone = skeleton.find(&on.bone).with_context(|| format!("the model has no bone called {}", on.bone))?;
            let [x, y, z] = on.rotation.map(f32::to_radians);
            let turn = Quat::from_euler(voxear_core::math::EulerRot::YXZ, y, x, z);
            let at = rest[bone].transform_point3(Vec3::ZERO) + Vec3::from(on.position);
            let place = Mat4::from_scale_rotation_translation(Vec3::splat(on.scale), turn, at);
            theirs.points.iter_mut().for_each(|point| *point = place.transform_point3(*point));
            bones.fill([(bone as u16, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)]);
            from.iter_mut().for_each(|from| from.skin = Some(0));
        }
        let (points, paint, part) = (surface.points.len() as u32, paints.len() as u16, first + point_from.len());
        worn.resize(worn.len() + theirs.triangles.len(), Some(item));
        surface.points.extend(theirs.points);
        surface.uvs.extend(theirs.uvs);
        surface.triangles.extend(theirs.triangles.iter().map(|triangle| triangle.map(|point| point + points)));
        surface.paints.extend(theirs.paints.iter().map(|own| own + paint));
        in_skins.iter_mut().for_each(|paints| paints.extend(their_paints.iter().cloned()));
        paints.extend(their_paints);
        point_bones.extend(bones);
        point_from.extend(from.into_iter().map(|from| PointFrom { part: part + from.part, skin: from.skin }));
    }
    hang_loose_parts(&mut point_bones, &point_from, &surface.points, first);
    for MeshOnBone { mesh, bone } in &settings.on_bones {
        let on = skeleton.find(bone).with_context(|| format!("the model has no bone called {bone}"))? as u16;
        let theirs = point_from.iter().zip(&mut point_bones);
        for (_, bones) in theirs.filter(|(from, _)| model.nodes.get(from.part).is_some_and(|node| node.name == *mesh)) {
            *bones = [(on, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)];
        }
    }
    // Points of items' own files have no shapes of the model's.
    live.iter_mut().for_each(|(_, moves)| moves.resize(surface.points.len(), Vec3::ZERO));
    let rig = Rig::of(&skeleton, &settings.bones)?;
    rig.merge_skin(&mut point_bones);
    let body = PartSkin::some_of(&surface, &point_bones, &live, |triangle| worn[triangle].is_none());
    if body.surface.triangles.is_empty() {
        bail!("every mesh of the model is one of its items: some must be the model itself");
    }

    // Cubes a metre, from the model's size where it is measured across.
    let (low, high) = bounds(&body.surface);
    let longest = (high - low).max_element().max(1e-4);
    let cubes = settings.cubes.clamp(1, MOST_CUBES) as f32;
    let per = match settings.measure {
        CubeMeasure::Across => cubes / longest,
        CubeMeasure::PerMetre => cubes,
    };
    let names: Vec<String> = live.iter().map(|(name, _)| name.clone()).collect();
    let build = Build {
        skeleton: &skeleton,
        paints: &paints,
        in_skins: &in_skins,
        rest: &rest,
        per,
        settings,
        shapes: &names,
        eyes: &[],
    };
    let mut item_skins = given.item_skins;
    let moves = moments(&takes, &skeleton, &rest);
    let mut items = Vec::new();
    let mut skins = Vec::new();
    let mut add_skins = |model: &BoxModel, item: Option<&WornItem>, palettes: Vec<Vec<[u8; 4]>>| {
        let own = item.map(|item| &item.skins).filter(|own| !own.is_empty());
        for (skin, palette) in
            own.unwrap_or(&settings.skins).iter().zip(palettes).filter(|(_, palette)| *palette != model.palette)
        {
            let sheet = BoxModel { sheet: model.sheet.clone(), palette, ..BoxModel::default() }.texture();
            skins.push(MadeSkin { name: skin.name.clone(), item: item.map(|item| item.name.clone()), sheet });
        }
    };
    for (index, item) in settings.items.iter().enumerate() {
        let skin = PartSkin::some_of(&surface, &point_bones, &live, |triangle| worn[triangle] == Some(index));
        // One with skins of its own comes in those alone.
        let own_skins = match item_skins.remove(&index).filter(|_| !item.skins.is_empty()) {
            Some(pictures) => {
                let (first, parts) = parts_of.get(&index).map_or((0, &paint_parts), |(first, parts)| (*first, parts));
                let own = in_each_skin(&paints, parts, first, &item.skins, pictures);
                Some(own.with_context(|| format!("making {}", item.name))?)
            }
            None => None,
        };
        let build = Build { in_skins: own_skins.as_deref().unwrap_or(&in_skins), ..build };
        let settled = build.cubes_of(skin, &moves, false).with_context(|| format!("making {}", item.name))?;
        let mut made = settled.model;
        rig.apply(&mut made)?;
        add_skins(&made, Some(item), settled.palettes);
        // A little out from the body's cubes, which it shares places with where it lies on them.
        made.bones.iter_mut().flat_map(|bone| &mut bone.boxes).for_each(|cubes| cubes.inflate = ITEM_STANDS_OUT);
        items.push((item.name.clone(), made));
    }
    let eyes = match settings.find_eyes && settings.eyes.is_empty() {
        true => eyes::found(&body.surface, &paints, &body.bones, heads(&skeleton)),
        false => settings.eyes.clone(),
    };
    let build = Build { eyes: &eyes, ..build };
    let Cubes { model: mut made, palettes, blends, blend_at } = build.cubes_of(body, &moves, true)?;
    let were = rig.apply(&mut made)?;
    add_skins(&made, None, palettes);
    let stands: Vec<Vec3> =
        rest.iter().enumerate().map(|(bone, place)| place.w_axis.truncate() + rig.moved(bone)).collect();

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
            let between = Blends { blends: &blends, at: &blend_at };
            let baked = bake_clip(&name, clip, (&source, &skeleton, &rest, &stands), &between, (&made, &were), per);
            // Another model beside it, as the same character in other colours, repeats the take it was bound in.
            if !take.file.is_empty() && made.clips.iter().any(|made| same_moves(made, &baked)) {
                names.remove(&name);
                continue;
            }
            made.clips.push(baked);
        }
    }
    Ok(MadeFromModel { model: made, items, skins, eyes })
}

/// Whether a bone is a head, as its name says, or hangs from one.
fn heads(skeleton: &Skeleton) -> impl Fn(u16) -> bool + use<> {
    let mut heads: Vec<bool> = Vec::with_capacity(skeleton.bones.len());
    for bone in &skeleton.bones {
        let under = bone.parent.is_some_and(|parent| heads.get(parent).copied().unwrap_or(false));
        heads.push(under || role_of(&bone.name) == BoneRole::Head);
    }
    move |bone| heads.get(usize::from(bone)).copied().unwrap_or(false)
}

/// `paints` as they are in each of `skins`: the same but for those a skin has
/// a picture for. `parts` are the parts of the paints from `first` on.
fn in_each_skin(
    paints: &[voxelize::Paint],
    parts: &[Option<String>],
    first: usize,
    skins: &[ModelSkin],
    pictures: Vec<PartPictures>,
) -> Result<Vec<Vec<voxelize::Paint>>> {
    let in_one = |(skin, mut pictures): (&ModelSkin, PartPictures)| {
        let mut theirs = paints.to_vec();
        for (paint, part) in theirs[first..].iter_mut().zip(parts) {
            if let Some(picture) = part.as_ref().and_then(|part| pictures.remove(part)) {
                paint.colour = [1.0; 4];
                paint.picture = Some(std::sync::Arc::new(picture));
            }
        }
        if let Some(part) = pictures.keys().min() {
            bail!("the skin {} has a picture for {part}, which the model has not", skin.name);
        }
        Ok(theirs)
    };
    skins.iter().zip(pictures).map(in_one).collect()
}

/// Refuses skins with no name, or two of one name.
fn skins_named(skins: &[ModelSkin]) -> Result<()> {
    for (index, skin) in skins.iter().enumerate() {
        ensure!(!skin.name.trim().is_empty(), "a skin with no name");
        let twice = skins[..index].iter().any(|other| other.name == skin.name);
        ensure!(!twice, "two skins are called {}", skin.name);
    }
    Ok(())
}

/// What a model or an item of it is made of cubes with: the skeleton both
/// share, where it stands and how many cubes a metre.
#[derive(Clone, Copy)]
struct Build<'a> {
    skeleton: &'a Skeleton,
    paints: &'a [voxelize::Paint],
    /// The same in each of its other skins.
    in_skins: &'a [Vec<voxelize::Paint>],
    rest: &'a [Mat4],
    per: f32,
    settings: &'a FromModel,
    /// The names of the shapes kept live.
    shapes: &'a [String],
    eyes: &'a [ModelEye],
}

/// Cubes on their bones, with the bones between two that were made for them.
struct Cubes {
    model: BoxModel,
    /// Its palette in each of the model's other skins.
    palettes: Vec<Vec<[u8; 4]>>,
    blends: Vec<Blend>,
    blend_at: Vec<Vec3>,
}

impl Build<'_> {
    /// The box model of `skin`, without its clips, whose bones move as
    /// `moves` through them. `between` allows bones between two.
    fn cubes_of(&self, skin: PartSkin, moves: &[Vec<Mat4>], between: bool) -> Result<Cubes> {
        let PartSkin { mut surface, bones, mut shapes } = skin;
        let per = self.per;
        surface.points.iter_mut().chain(shapes.iter_mut().flatten()).for_each(|point| *point *= per);
        let print_settings = VoxelPrintSettings {
            voxels_per_metre: 1,
            scale: 1.0,
            colours: self.settings.colours.clamp(1, MOST_MADE_COLOURS),
            fill: VoxelPrintFill::Solid,
            ..VoxelPrintSettings::default()
        };
        let closer = eyes::closer(self.eyes, &surface, per);
        let making = voxelize::Making { walls: self.settings.walls, closer: &closer };
        let (print, palettes) = voxelize::voxelize_in(&surface, self.paints, self.in_skins, &print_settings, &making)?;
        let grid = Grid { size: print.size, solid: |cell: [i32; 3]| print.get(cell) != 0 };
        let parents: Vec<Option<usize>> = self.skeleton.bones.iter().map(|bone| bone.parent).collect();
        let skin = Skinned { points: &surface.points, triangles: &surface.triangles, bones: &bones };
        let first = self.skeleton.bones.len();
        let room = if between && self.settings.in_between && !self.settings.stretch {
            MOST_BONES.saturating_sub(first)
        } else {
            0
        };
        let between = Between { first, room, fewest: FEWEST_BETWEEN };
        let (owners, blends, passes) = owners(&grid, &skin, &parents, moves, (print.origin, per), &between);
        // A bone between two hangs from the upper one, and joins both and the others between the same two.
        let hangs: Vec<usize> = blends.iter().map(|blend| hangs_from(*blend, &parents)).collect();
        let mut all_parents = parents.clone();
        all_parents.extend(hangs.iter().copied().map(Some));
        let mut links: Vec<(usize, usize)> = Vec::new();
        for (index, blend) in blends.iter().enumerate() {
            links.push((first + index, usize::from(blend.from)));
            links.push((first + index, usize::from(blend.to)));
            for (other, same) in blends.iter().enumerate().skip(index + 1) {
                if (same.from, same.to) == (blend.from, blend.to) {
                    links.push((first + index, first + other));
                }
            }
        }
        let cells = cells_of_bones(
            &grid,
            &owners,
            &all_parents,
            &links,
            if self.settings.stretch { 0 } else { self.settings.overlap },
        );
        let (bends, sources) = match self.settings.stretch {
            true => bends_of(&grid, &skin, &passes, print.origin, Motion { moves, per, parents: &parents }),
            false => Default::default(),
        };
        let worn = moves_of(&skin, &passes, &bends, &sources, &shapes);
        let laid = (&bends, &worn);

        // Pivots in pixels in the model's space: where each bone stood as the skin was bound, and a bone between two
        // in the middle of its cubes.
        let mut pivots: Vec<Vec3> = self.rest.iter().map(|place| place.w_axis.truncate() * per).collect();
        for index in first..first + blends.len() {
            let middle = cells[index].iter().fold(Vec3::ZERO, |sum, &cell| {
                sum + Vec3::from(grid.cell(cell).map(|v| v as f32 + 0.5)) - print.origin
            });
            pivots.push((middle / cells[index].len().max(1) as f32).round());
        }
        let blend_at: Vec<Vec3> = pivots[first..].iter().map(|pivot| *pivot / per).collect();
        let mut made = BoxModel {
            pixels_per_block: per,
            sheet: Sheet::filled(16, 16, [0; 4]),
            palette: print.palette.clone(),
            shapes: self.shapes.to_vec(),
            ..BoxModel::default()
        };
        for (index, bone) in self.skeleton.bones.iter().enumerate() {
            let pivot = match bone.parent {
                Some(parent) => pivots[index] - pivots[parent],
                None => pivots[index],
            };
            let mut made_bone = BoxBone::new(&bone.name, bone.parent, pivot);
            if let Some(sculpted) = sculpted_box(&cells[index], &print, pivots[index], laid) {
                made_bone.boxes.push(sculpted?);
            }
            made.bones.push(made_bone);
        }
        for (index, blend) in blends.iter().enumerate() {
            let (from, to) = (usize::from(blend.from), usize::from(blend.to));
            let part = (blend.part * 100.0).round();
            let name = format!("{} to {} {part}%", self.skeleton.bones[from].name, self.skeleton.bones[to].name);
            let at = first + index;
            let mut made_bone = BoxBone::new(&name, Some(hangs[index]), pivots[at] - pivots[hangs[index]]);
            if let Some(sculpted) = sculpted_box(&cells[at], &print, pivots[at], laid) {
                made_bone.boxes.push(sculpted?);
            }
            made.bones.push(made_bone);
        }
        made.prune_shapes();
        if self.settings.roles {
            give_roles(&mut made);
        }
        Ok(Cubes { model: made, palettes, blends, blend_at })
    }
}

/// Some of a model's triangles, with the bones that move their points.
struct PartSkin {
    surface: voxelize::Surface,
    bones: Vec<PointBones>,
    /// How far each shape kept live moves each point.
    shapes: Vec<Vec<Vec3>>,
}

impl PartSkin {
    fn some_of(
        surface: &voxelize::Surface,
        bones: &[PointBones],
        shapes: &[(String, Vec<Vec3>)],
        keep: impl Fn(usize) -> bool,
    ) -> Self {
        let mut some =
            Self { surface: voxelize::Surface::default(), bones: Vec::new(), shapes: vec![Vec::new(); shapes.len()] };
        let mut now: HashMap<u32, u32> = HashMap::new();
        for (index, triangle) in surface.triangles.iter().enumerate().filter(|(index, _)| keep(*index)) {
            let triangle = triangle.map(|point| {
                *now.entry(point).or_insert_with(|| {
                    some.surface.points.push(surface.points[point as usize]);
                    some.surface.uvs.push(surface.uvs[point as usize]);
                    some.bones.push(bones[point as usize]);
                    some.shapes.iter_mut().zip(shapes).for_each(|(some, (_, all))| some.push(all[point as usize]));
                    some.bones.len() as u32 - 1
                })
            });
            some.surface.triangles.push(triangle);
            some.surface.paints.push(surface.paints[index]);
        }
        some
    }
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
    mut given: GivenPictures,
    fit: Option<FitClip>,
    settings: &FromModel,
) -> Result<MadeFromModel> {
    let (mut model, shown) = voxelize::prepare_for_voxels(path, read, true)?;
    let of_model = settings.items.iter().filter(|item| item.file.is_none()).flat_map(|item| &item.meshes);
    for name in settings
        .leave_out
        .iter()
        .chain(&settings.bring_in)
        .chain(of_model.clone())
        .chain(settings.on_bones.iter().map(|on| &on.mesh))
    {
        ensure_mesh(&model, name)?;
    }
    let of_model: HashSet<&String> = of_model.collect();
    let mut index = 0;
    model.nodes.retain(|node| {
        index += 1;
        let wanted = index <= shown || of_model.contains(&node.name) || settings.bring_in.contains(&node.name);
        wanted && !settings.leave_out.contains(&node.name)
    });
    for (index, item) in settings.items.iter().enumerate() {
        if settings.items[..index].iter().any(|other| other.name == item.name) {
            bail!("two items are called {}", item.name);
        }
    }
    skins_named(&settings.skins)?;
    for item in &settings.items {
        skins_named(&item.skins).with_context(|| format!("making {}", item.name))?;
    }
    let mut others = Vec::new();
    for (index, item) in settings.items.iter().enumerate() {
        let Some(file) = &item.file else { continue };
        let (mut other, shown) = voxelize::prepare_for_voxels(file, read, true)?;
        for name in &item.meshes {
            ensure_mesh(&other, name).with_context(|| format!("reading {file}"))?;
        }
        match item.meshes.is_empty() {
            true => other.nodes.truncate(shown),
            false => other.nodes.retain(|node| item.meshes.contains(&node.name)),
        }
        let pictures = given.items.remove(&index).unwrap_or_default();
        others.push(ItemModel { item: index, model: other, pictures });
    }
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
    from_parts(&model, given, &more, fit, settings, others)
}

/// The model an item from a file of its own goes on: its bones, where each
/// stands as it is made, and those that move some of it.
struct StandsOn<'a> {
    skeleton: &'a Skeleton,
    places: &'a [Mat4],
    moving: BTreeSet<usize>,
}

/// The bones that move any of the points `bones` are of.
fn bones_moving(bones: &[PointBones]) -> BTreeSet<usize> {
    bones.iter().flatten().filter(|(_, weight)| *weight > 0.0).map(|(bone, _)| usize::from(*bone)).collect()
}

/// The model of an item's own file as it stands there, in the pose its skins
/// were bound in, its points given to the bones of the model of the names of
/// its own, or of the nearest above that the model has. The first bone that
/// moves some of both puts it on the model, as a mesh may be bound somewhere
/// apart from its skeleton.
fn standing(
    model: &PreparedModel,
    pictures: HashMap<String, VoxelPicture>,
    on: &StandsOn,
) -> (voxelize::Surface, Vec<voxelize::Paint>, Vec<PointBones>, Vec<PointFrom>) {
    let (mut surface, paints, mut bones, mut from) = voxelize::surface_of(model, pictures);
    let Some(animation) = &model.animation else {
        from.iter_mut().for_each(|from| from.skin = None);
        return (surface, paints, bones, from);
    };
    let own = &animation.skeleton;
    let rest = own.model_matrices(&own.rest());
    let bound = own.model_matrices(&bound_pose(&animation.skins, own));
    let skins = PointSkins { bones: &bones, from: &from };
    surface.points = posed(&surface.points, &skins, &animation.skins, own, (&bound, &rest));
    let theirs = |bone: usize| on.skeleton.find(&own.bones.get(bone)?.name).filter(|bone| on.moving.contains(bone));
    let shared = bones_moving(&bones).into_iter().find_map(|bone| Some((bone, theirs(bone)?)));
    if let Some((bone, theirs)) = shared {
        let by = (on.places[theirs].w_axis - bound[bone].w_axis).truncate();
        surface.points.iter_mut().for_each(|point| *point += by);
    }
    let now: Vec<Option<usize>> = (0..own.bones.len())
        .map(|bone| {
            std::iter::successors(Some(bone), |&at| own.bones[at].parent)
                .find_map(|at| on.skeleton.find(&own.bones[at].name))
        })
        .collect();
    for (bones, from) in bones.iter_mut().zip(&mut from) {
        let mut mapped = PointBones::default();
        let moved = bones.iter().filter(|(_, weight)| *weight > 0.0);
        let shares = moved.filter_map(|(bone, weight)| Some((now[usize::from(*bone)]? as u16, *weight)));
        mapped.iter_mut().zip(shares).for_each(|(slot, share)| *slot = share);
        *bones = mapped;
        // One whose bones the model has none of hangs from the skin nearest it.
        from.skin = from.skin.filter(|_| mapped[0].1 > 0.0);
    }
    (surface, paints, bones, from)
}

/// Refuses a `name` that none of the model's meshes has, with those they do.
fn ensure_mesh(model: &PreparedModel, name: &str) -> Result<()> {
    if model.nodes.iter().any(|node| node.name == name) {
        return Ok(());
    }
    let mut has: Vec<&str> = model.nodes.iter().map(|node| node.name.as_str()).collect();
    has.sort_unstable();
    has.dedup();
    bail!("the model has no mesh called {name}: its meshes are {}", has.join(", "));
}

/// Refuses a `name` that none of the model's `shapes` has, with those it has.
fn shape_named(shapes: &[(String, Vec<Vec3>)], name: &str) -> Result<()> {
    if shapes.iter().any(|(own, _)| own == name) {
        return Ok(());
    }
    if shapes.is_empty() {
        bail!("the model has no shape called {name}: it has none");
    }
    let has: Vec<&str> = shapes.iter().map(|(own, _)| own.as_str()).collect();
    bail!("the model has no shape called {name}: its shapes are {}", has.join(", "));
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

/// Each bone's place in the model's space as `skins` were bound to it: a
/// joint of a skin where its inverse bind says, the last skin's that has
/// it, any other where its rest puts it under its parent's.
fn bind_matrices<'a>(skins: impl IntoIterator<Item = &'a Skin>, skeleton: &Skeleton) -> Vec<Mat4> {
    let mut bound: Vec<Option<Mat4>> = vec![None; skeleton.bones.len()];
    let joints = skins.into_iter().flat_map(|skin| skin.joints.iter().zip(&skin.inverse_binds));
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

/// How much further than at rest a pose the model is made in may reach,
/// across its longest side.
const FURTHEST_POSE: f32 = 1.5;

/// The bones each point of a model's skin is moved by, and the part and skin
/// it is of.
struct PointSkins<'a> {
    bones: &'a [PointBones],
    from: &'a [PointFrom],
}

/// How many points of a part, and of the skin, are measured between to find
/// where the part hangs.
const HUNG_POINTS: usize = 400;
const SKIN_POINTS: usize = 20_000;

/// Gives each part no skin moves and that hangs from no bone (see
/// `hung_meshes`) to the bone of the skin nearest it, as the model stands in
/// `points`: a cube must go with some bone. Parts before the `first` have
/// theirs already.
fn hang_loose_parts(bones: &mut [PointBones], from: &[PointFrom], points: &[Vec3], first: usize) {
    let thinned = |points: Vec<usize>, most: usize| {
        let every = points.len().div_ceil(most).max(1);
        points.into_iter().step_by(every).collect::<Vec<_>>()
    };
    let skinned = thinned((0..points.len()).filter(|&point| from[point].skin.is_some()).collect(), SKIN_POINTS);
    let mut parts: HashMap<usize, Vec<usize>> = HashMap::new();
    for point in (0..points.len()).filter(|&point| from[point].skin.is_none() && from[point].part >= first) {
        if bones[point].iter().any(|(_, weight)| *weight > 0.0) {
            continue;
        }
        parts.entry(from[point].part).or_default().push(point);
    }
    for part in parts.into_values() {
        let near = thinned(part.clone(), HUNG_POINTS)
            .into_iter()
            .flat_map(|point| skinned.iter().map(move |&skin| (points[point].distance_squared(points[skin]), skin)))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, skin)) = near else { return };
        let Some(&(bone, _)) = bones[skin].iter().max_by(|a, b| a.1.total_cmp(&b.1)) else { continue };
        for point in part {
            bones[point] = [(bone, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)];
        }
    }
}

/// `points` moved from where they were bound to their bones as they stand
/// in `pose`, the bones' places in the model's space. Each skin by its own
/// binds: a model's eyes or horns may be bound apart from its body. A part
/// with no skin is where the model has it `at_rest`.
fn posed(
    points: &[Vec3],
    skin: &PointSkins,
    skins: &[Skin],
    skeleton: &Skeleton,
    (pose, at_rest): (&[Mat4], &[Mat4]),
) -> Vec<Vec3> {
    let from_rest: Vec<Mat4> = pose.iter().zip(at_rest).map(|(pose, rest)| *pose * rest.inverse()).collect();
    let by_skin: Vec<Vec<Mat4>> = (0..skins.len())
        .map(|index| {
            let binds = bind_matrices(skins.get(index), skeleton);
            pose.iter().zip(&binds).map(|(pose, bind)| *pose * bind.inverse()).collect()
        })
        .collect();
    let mut out = points.to_vec();
    for ((point, bones), from) in out.iter_mut().zip(skin.bones).zip(skin.from) {
        let moves = from.skin.and_then(|skin| by_skin.get(skin)).unwrap_or(&from_rest);
        let weighed: f32 = bones.iter().map(|(_, weight)| weight).sum();
        let moving = bones.iter().filter(|(bone, weight)| *weight > 0.0 && usize::from(*bone) < moves.len());
        if weighed > 0.0 {
            let moved = moving.fold(Vec3::ZERO, |sum, &(bone, weight)| {
                sum + moves[usize::from(bone)].transform_point3(*point) * weight
            });
            *point = moved / weighed;
        }
    }
    out
}

/// The skeleton's pose as `skins` were bound to it, each bone by the first
/// skin that has it: where it was bound from its parent, a top bone where it
/// stands at rest.
fn bound_pose(skins: &[Skin], skeleton: &Skeleton) -> Vec<BonePose> {
    // A mesh hung from a bone was bound to none.
    let bound = skins.iter().rev().filter(|skin| skin.place.is_none());
    let binds = bind_matrices(bound, skeleton);
    let pose = skeleton.bones.iter().enumerate().map(|(index, bone)| match bone.parent {
        None => bone.rest,
        Some(parent) => {
            let (scale, rotation, translation) =
                (binds[parent].inverse() * binds[index]).to_scale_rotation_translation();
            BonePose { translation, rotation, scale }
        }
    });
    pose.collect()
}

/// How far `triangles` of `points` reach across their longest side.
fn reach(points: &[Vec3], triangles: &[[u32; 3]]) -> f32 {
    let mut low = Vec3::splat(f32::MAX);
    let mut high = Vec3::splat(f32::MIN);
    for &point in triangles.iter().flatten().map(|&i| &points[i as usize]) {
        (low, high) = (low.min(point), high.max(point));
    }
    (high - low).max_element().max(0.0)
}

/// The voxels a model was made into, as the bone split reads them.
pub(super) struct Grid<F: Fn([i32; 3]) -> bool> {
    pub(super) size: [u32; 3],
    pub(super) solid: F,
}

impl<F: Fn([i32; 3]) -> bool> Grid<F> {
    pub(super) fn index(&self, [x, y, z]: [i32; 3]) -> u32 {
        x as u32 + self.size[0] * (y as u32 + self.size[1] * z as u32)
    }

    pub(super) fn cell(&self, index: u32) -> [i32; 3] {
        let [sx, sy, _] = self.size;
        [(index % sx) as i32, (index / sx % sy) as i32, (index / (sx * sy)) as i32]
    }

    /// Whether `cell` is in the grid and solid.
    pub(super) fn holds(&self, cell: [i32; 3]) -> bool {
        (0..3).all(|axis| cell[axis] >= 0 && (cell[axis] as u32) < self.size[axis]) && (self.solid)(cell)
    }

    /// The six cells beside `cell` that are in the grid and solid.
    pub(super) fn beside(&self, cell: [i32; 3]) -> impl Iterator<Item = [i32; 3]> + '_ {
        const SIDES: [[i32; 3]; 6] = [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]];
        SIDES
            .into_iter()
            .map(move |[dx, dy, dz]| [cell[0] + dx, cell[1] + dy, cell[2] + dz])
            .filter(|&next| self.holds(next))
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
pub(super) struct Skinned<'a> {
    pub points: &'a [Vec3],
    pub triangles: &'a [[u32; 3]],
    pub bones: &'a [PointBones],
}

/// The bones the skin through each cell is moved by, and how much each does.
type Votes = Vec<(u32, Vec<(u16, f32)>)>;

/// A triangle through a cell: how much its corners each count there, more
/// the nearer it is to the cell's middle.
#[derive(Clone, Copy)]
pub(super) struct Pass {
    pub triangle: u32,
    pub shares: [f32; 3],
}

/// The triangles through each cell.
pub(super) type Passes = HashMap<u32, Vec<Pass>>;

/// The bones triangles through a cell are moved by there, in their order.
pub(super) fn shares_at(skin: &Skinned, passes: &[Pass]) -> Vec<(u16, f32)> {
    let mut vote: Vec<(u16, f32)> = Vec::new();
    for pass in passes {
        for (share, corner) in pass.shares.into_iter().zip(skin.triangles[pass.triangle as usize]) {
            let bones = &skin.bones[corner as usize];
            let weighed: f32 = bones.iter().map(|(_, weight)| weight).sum();
            // A point no skin moves goes with the first bone.
            let bones = if weighed > 0.0 { &bones[..] } else { &[(0, 1.0)][..] };
            for &(bone, weight) in bones.iter().filter(|(_, weight)| *weight > 0.0) {
                match vote.iter_mut().find(|vote| vote.0 == bone) {
                    Some(vote) => vote.1 += share * weight,
                    None => vote.push((bone, share * weight)),
                }
            }
        }
    }
    vote.sort_unstable_by_key(|(bone, _)| *bone);
    vote
}

/// The triangles that pass through each solid cell.
pub(super) fn passes_of<F: Fn([i32; 3]) -> bool>(grid: &Grid<F>, skin: &Skinned, origin: Vec3) -> Passes {
    let mut passes = Passes::new();
    for (index, triangle) in skin.triangles.iter().enumerate() {
        let [a, b, c] = triangle.map(|i| skin.points[i as usize] + origin);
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
                    let closeness = 1.0 / ((a * u + b * v + c * w).distance(middle) + 0.1);
                    let shares = [u, v, w].map(|share| share * closeness);
                    passes.entry(grid.index(cell)).or_default().push(Pass { triangle: index as u32, shares });
                }
            }
        }
    }
    passes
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
    (origin, per): (Vec3, f32),
    between: &Between,
) -> (HashMap<u32, u16>, Vec<Blend>, Passes) {
    let passes = passes_of(grid, skin, origin);
    let votes: Votes = passes.iter().map(|(cell, passes)| (*cell, shares_at(skin, passes))).collect();
    let mut owners: HashMap<u32, u16> = votes
        .iter()
        .map(|(cell, vote)| {
            let (cell, vote) = (*cell, vote.clone());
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
    let blends = in_between(&mut owners, &votes, between);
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
    (owners, blends, passes)
}

/// How few cubes a bone between two needs to be worth one.
const FEWEST_BETWEEN: usize = 4;

/// Where bones between two go: after the `first` bones, `room` of them at
/// most, each of `fewest` cubes or more.
struct Between {
    first: usize,
    room: usize,
    fewest: usize,
}

/// A bone between two: it moves `part` of the way from bone `from` to bone
/// `to`, as a quarter or a half.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Blend {
    from: u16,
    to: u16,
    part: f32,
}

/// The bone a bone between two hangs from: the one the other is under, or
/// the one it is nearer. What a clip squashes flat, as an eye that shuts, is
/// the end of a limb, and nothing under it could be put back in shape.
fn hangs_from(blend: Blend, parents: &[Option<usize>]) -> usize {
    let (from, to) = (usize::from(blend.from), usize::from(blend.to));
    let above_from = std::iter::successors(parents[from], |&bone| parents[bone]).any(|bone| bone == to);
    if above_from { to } else { from }
}

/// Whether `place` squashes what it moves flat, or turns it inside out, so
/// no turn can be read from it.
fn is_flat(place: &Mat4) -> bool {
    let sides = place.x_axis.length() * place.y_axis.length() * place.z_axis.length();
    place.determinant() <= sides * 0.05
}

/// How far `bone` is turned: as its parent is while a clip squashes it flat.
fn turn_of(bone: usize, placed: &[Mat4], parents: &[Option<usize>]) -> Quat {
    let standing = std::iter::successors(Some(bone), |&bone| parents[bone]).find(|&bone| !is_flat(&placed[bone]));
    standing.map_or(Quat::IDENTITY, |bone| placed[bone].to_scale_rotation_translation().1)
}

/// Gives the skin cubes two bones share, by the skin weights there, to
/// bones between them, the most cubes first, as many bones as there is
/// room for: each cube whose second bone has a quarter or more of the
/// two's share to the bone a quarter or half of the way to it.
fn in_between(owners: &mut HashMap<u32, u16>, votes: &[(u32, Vec<(u16, f32)>)], between: &Between) -> Vec<Blend> {
    if between.room == 0 {
        return Vec::new();
    }
    let mut groups: HashMap<(u16, u16, u8), Vec<u32>> = HashMap::new();
    for (cell, vote) in votes {
        let mut ranked = vote.clone();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let [(first, most), (second, next), ..] = ranked[..] else { continue };
        let quarters = (next / (most + next) * 4.0).round() as u8;
        // Half way is the same from either end: from the lower bone.
        let key = match quarters {
            0 => continue,
            2 => (first.min(second), first.max(second), 2),
            _ => (first, second, 1),
        };
        groups.entry(key).or_default().push(*cell);
    }
    let mut groups: Vec<((u16, u16, u8), Vec<u32>)> =
        groups.into_iter().filter(|(_, cells)| cells.len() >= between.fewest).collect();
    groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
    groups.truncate(between.room);
    let mut blends = Vec::with_capacity(groups.len());
    for ((from, to, quarters), cells) in groups {
        let bone = (between.first + blends.len()) as u16;
        for cell in cells {
            owners.insert(cell, bone);
        }
        blends.push(Blend { from, to, part: f32::from(quarters) / 4.0 });
    }
    blends
}

/// Each bone's cells: its own, and with `overlap`, those of its parent and
/// children that far round them, a face at a time.
fn cells_of_bones<F: Fn([i32; 3]) -> bool>(
    grid: &Grid<F>,
    owners: &HashMap<u32, u16>,
    parents: &[Option<usize>],
    links: &[(usize, usize)],
    overlap: u32,
) -> Vec<Vec<u32>> {
    let mut cells: Vec<Vec<u32>> = vec![Vec::new(); parents.len()];
    for (&cell, &bone) in owners {
        if let Some(list) = cells.get_mut(usize::from(bone)) {
            list.push(cell);
        }
    }
    let joined = |a: usize, b: usize| {
        parents[a] == Some(b) || parents[b] == Some(a) || links.contains(&(a, b)) || links.contains(&(b, a))
    };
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
fn sculpted_box(
    cells: &[u32],
    print: &crate::VoxelPrint,
    pivot: Vec3,
    (bends, moves): (&HashMap<u32, Bend>, &HashMap<u32, Vec<ShapeMove>>),
) -> Option<Result<ModelBox>> {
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
    let mut moved: Vec<(u32, ShapeMove)> = Vec::new();
    for &index in cells {
        let at = cell(index);
        let within = std::array::from_fn(|axis| at[axis] - low[axis]);
        voxels.set(across, within, print.get(at));
        if let Some(&bend) = bends.get(&index) {
            voxels.set_bend(within.map(|at| at as u32), bend);
        }
        if let Some(moves) = moves.get(&index) {
            let at = cell_index(across, within.map(|at| at as u32)) as u32;
            moved.extend(moves.iter().map(|by| (at, *by)));
        }
    }
    if !moved.is_empty() {
        voxels.set_moves(Some(Moves::new(moved)));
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

/// The bones that slide in files of clips, by name: those that move from
/// where they hang from another within a file, or hang longer in one than in
/// the next, as one file holds a wing open and another holds it folded.
fn sliding<'a>(files: impl Iterator<Item = &'a ModelAnimation>) -> HashSet<String> {
    // The shortest and longest each hangs in any file, and how far it moves in one.
    let mut hung: HashMap<&str, (f32, f32, f32)> = HashMap::new();
    for animation in files {
        let bones = &animation.skeleton.bones;
        let mut within = vec![(Vec3::MAX, Vec3::MIN); bones.len()];
        for pose in animation.clips.iter().flat_map(|clip| clip.poses.chunks_exact(bones.len().max(1))) {
            for ((low, high), pose) in within.iter_mut().zip(pose) {
                (*low, *high) = (low.min(pose.translation), high.max(pose.translation));
            }
        }
        for (bone, (low, high)) in bones.iter().zip(within) {
            if bone.parent.is_none() || low.x > high.x {
                continue;
            }
            let long = ((low + high) * 0.5).length();
            let of = hung.entry(&bone.name).or_insert((long, long, 0.0));
            *of = (of.0.min(long), of.1.max(long), of.2.max(low.distance(high)));
        }
    }
    let slides = |(shortest, longest, moved): &(f32, f32, f32)| moved.max(longest - shortest) > 1e-3 + longest * 0.02;
    hung.iter().filter(|(_, hung)| slides(hung)).map(|(name, _)| name.to_string()).collect()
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

/// The bones between two, and where each stands at rest, in metres in the
/// model's space.
struct Blends<'a> {
    blends: &'a [Blend],
    at: &'a [Vec3],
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
/// left out, and every bone that never moves from rest left out. `stands`
/// is where each of the source's bones turns in the box model, and `were`
/// which of them, or of those between two after them, each of `made` is.
fn bake_clip(
    name: &str,
    clip: &Clip,
    (source, skeleton, rest, stands): (&Source, &Skeleton, &[Mat4], &[Vec3]),
    between: &Blends,
    (made, were): (&BoxModel, &[usize]),
    per: f32,
) -> BoxClip {
    let duration = clip.duration().clamp(0.0, LONGEST_CLIP);
    let steps = (duration / KEY_STEP).round().max(1.0) as usize;
    // A box bone stands straight where its source bone was bound: from the source bone's space to it.
    let unbinds: Vec<Mat4> =
        rest.iter().zip(stands).map(|(place, stand)| place.inverse() * Mat4::from_translation(*stand)).collect();
    let parents: Vec<Option<usize>> = skeleton.bones.iter().map(|bone| bone.parent).collect();
    let mut sampled = source.skeleton.rest();
    let mut tracks: Vec<Vec<BoxKey>> = vec![Vec::with_capacity(steps + 1); made.bones.len()];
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
        let mut placed: Vec<Mat4> = moved.iter().zip(&unbinds).map(|(moved, unbind)| *moved * *unbind).collect();
        // Each bone between two turned that part of the way from one's turn to the other's, and moved as far
        // between where each would take it.
        for (blend, &at) in between.blends.iter().zip(between.at) {
            let [from, to] = [blend.from, blend.to].map(|bone| {
                let bone = usize::from(bone);
                placed[bone] * Mat4::from_translation(-stands[bone])
            });
            let [from_turn, to_turn] = [blend.from, blend.to].map(|bone| turn_of(usize::from(bone), &placed, &parents));
            let turn = from_turn.slerp(to_turn, blend.part);
            let goes = from.transform_point3(at).lerp(to.transform_point3(at), blend.part);
            placed.push(Mat4::from_rotation_translation(turn.normalize(), goes));
        }
        for (index, bone) in made.bones.iter().enumerate() {
            let local = match bone.parent {
                Some(parent) => placed[were[parent]].inverse() * placed[were[index]],
                None => placed[were[index]],
            };
            let (mut scale, rotation, translation) = local.to_scale_rotation_translation();
            let mut turn = degrees(rotation);
            if let Some(last) = tracks[index].last() {
                turn = nearest_turn(turn, last.rotation);
                // Squashed flat aslant, it has no turn or size a key could hold: those of the moment before.
                if is_flat(&local) && scale.abs().min_element() > 1e-3 {
                    (turn, scale) = (last.rotation, last.scale);
                }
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
    // How tall it stands, by its bones that are not arms: a wing raised at rest is no measure.
    let standing = (0..model.bones.len()).filter(|&bone| model.bones[bone].role != BoneRole::Arm);
    let (low, high) = standing.fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), bone| {
        (low.min(rest[bone].w_axis.y), high.max(rest[bone].w_axis.y))
    });
    let tall = (high - low).max(0.0);
    // An arm limb whose lowest bone stands near the ground walks; one that reaches out further than the body
    // stands tall is a wing, as a wyvern's arms are.
    let count = model.bones.len();
    for top in 0..count {
        let is_top = model.bones[top].role == BoneRole::Arm
            && model.bones[top].parent.is_none_or(|parent| model.bones[parent].role != BoneRole::Arm);
        if !is_top {
            continue;
        }
        let limb: Vec<usize> = (top..count).filter(|&bone| bone == top || under(model, bone, top)).collect();
        let reaches = limb.iter().any(|&bone| rest[bone].w_axis.y <= ground);
        let from = rest[top].w_axis.truncate();
        let out = limb.iter().map(|&bone| (rest[bone].w_axis.truncate() - from).length()).fold(0.0, f32::max);
        let role = match (reaches, out > tall) {
            (true, _) => BoneRole::Leg,
            (false, true) => BoneRole::Wing,
            (false, false) => continue,
        };
        for bone in limb {
            if model.bones[bone].role == BoneRole::Arm {
                model.bones[bone].role = role;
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
    fn bones_that_hang_longer_in_one_file_of_clips_than_in_another_slide() {
        let at = |x: f32| BonePose { translation: Vec3::X * x, ..BonePose::default() };
        let bone = |name: &str, parent| Bone { name: name.into(), parent, rest: BonePose::default() };
        let skeleton = Skeleton { bones: vec![bone("Hips", None), bone("Hand", Some(0)), bone("Feather", Some(1))] };
        let file = |poses: Vec<BonePose>| ModelAnimation {
            skeleton: skeleton.clone(),
            clips: vec![Clip { frames: poses.len() / 3, poses, ..Clip::default() }],
            ..ModelAnimation::default()
        };
        let open = file([at(0.0), at(1.0), at(0.5)].to_vec());
        let folded = file([at(3.0), at(1.0), at(0.2)].to_vec());
        let folds = file([at(0.0), at(1.0), at(0.5), at(9.0), at(1.0), at(0.2)].to_vec());
        assert!(sliding([&open].into_iter()).is_empty());
        let feather = HashSet::from(["Feather".to_string()]);
        assert_eq!(sliding([&open, &folded].into_iter()), feather, "longer in one than in the other");
        assert_eq!(sliding([&folds].into_iter()), feather, "it slides in one");
    }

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
        let owners = owners(&grid, &skin, &[None, Some(0)], &[], (Vec3::ZERO, 1.0), &NONE_BETWEEN).0;
        let owner = |cell| owners[&grid.index(cell)];
        assert_eq!(owners.len(), 24, "every solid cell has a bone");
        assert_eq!(owner([0, 2, 0]), 0, "the left of the top");
        assert_eq!(owner([7, 0, 0]), 1, "the right of the bottom");
        // Inside, the middle row takes the bone of the skin beside it.
        assert_eq!(owner([1, 1, 0]), 0);
        assert_eq!(owner([6, 1, 0]), 1);
    }

    #[test]
    fn a_part_with_no_skin_hangs_from_the_skin_nearest_it() {
        let from = |part, skin| PointFrom { part, skin };
        let from = [from(0, Some(0)), from(0, Some(0)), from(1, None), from(1, None)];
        let points = [Vec3::ZERO, Vec3::Y * 2.0, Vec3::Y * 2.1, Vec3::new(0.0, 1.0, 3.0)];
        let mut bones = [PointBones::default(); 4];
        (bones[0][0], bones[1][0]) = ((1, 1.0), (4, 1.0));
        hang_loose_parts(&mut bones, &from, &points, 0);
        assert_eq!([bones[2][0], bones[3][0]], [(4, 1.0); 2], "all of it, though one end is nearer the other");
        (bones[2][0], bones[3][0]) = ((2, 1.0), (2, 1.0));
        hang_loose_parts(&mut bones, &from, &points, 0);
        assert_eq!([bones[2][0], bones[3][0]], [(2, 1.0); 2], "one its file hangs from a bone stays on it");
    }

    #[test]
    fn a_bone_between_two_hangs_from_the_upper_one() {
        let parents = [None, Some(0), Some(1), Some(0)];
        let between = |from, to| hangs_from(Blend { from, to, part: 0.25 }, &parents);
        assert_eq!([between(2, 1), between(1, 2), between(2, 0), between(2, 3)], [1, 1, 0, 2]);
    }

    #[test]
    fn a_bone_squashed_flat_is_turned_as_its_parent() {
        let turned = Mat4::from_rotation_y(0.5);
        let squash = |z: f32| Mat4::from_rotation_x(0.8) * Mat4::from_scale(Vec3::new(1.0, 1.0, z));
        let turn = |z: f32| turn_of(1, &[turned, squash(z) * Mat4::from_rotation_x(0.6)], &[None, Some(0)]);
        assert!(turn(0.0).angle_between(Quat::from_rotation_y(0.5)) < 1e-3);
        assert!(turn(-0.2).angle_between(Quat::from_rotation_y(0.5)) < 1e-3);
        assert!(turn(1.0).angle_between(Quat::from_rotation_x(1.4)) < 1e-3);
    }

    #[test]
    fn a_weight_split_between_two_bones_goes_to_the_heavier() {
        let solid = [[0, 0, 0]];
        let grid = grid_of([1, 1, 1], &solid);
        let points = vec![Vec3::new(0.0, 0.5, 0.5), Vec3::new(1.0, 0.5, 0.5), Vec3::new(1.0, 0.5, 0.6)];
        let split = [(2, 0.3), (5, 0.7), (0, 0.0), (0, 0.0)];
        let owners_of = |parents: &[Option<usize>]| {
            owners(&grid, &skin(&points, &[split; 3]), parents, &[], (Vec3::ZERO, 1.0), &NONE_BETWEEN).0
        };
        assert_eq!(owners_of(&[None; 6])[&0], 5);
        // Bone 5 a child of 2: 2's share is less than half of 5's, so 5 still takes it.
        let parents = [None, None, None, None, None, Some(2)];
        assert_eq!(owners_of(&parents)[&0], 5);
    }

    const NONE_BETWEEN: Between = Between { first: 0, room: 0, fewest: 1 };

    #[test]
    fn skin_two_bones_share_goes_to_bones_between_them_the_most_cubes_first() {
        // Bones 0 and 1. Cells 0 and 1 are 0's alone, 2 and 3 a quarter 1's, 4 half each, 5 three quarters 1's.
        let shares = [1.0, 1.0, 0.75, 0.75, 0.5, 0.25];
        let votes: Vec<(u32, Vec<(u16, f32)>)> =
            shares.iter().enumerate().map(|(cell, &zero)| (cell as u32, vec![(0, zero), (1, 1.0 - zero)])).collect();
        let fresh = || -> HashMap<u32, u16> { (0..6).map(|cell| (cell, 0)).collect() };
        let mut owners = fresh();
        let blends = in_between(&mut owners, &votes, &Between { first: 2, room: 8, fewest: 1 });
        let quarter = Blend { from: 0, to: 1, part: 0.25 };
        let half = Blend { from: 0, to: 1, part: 0.5 };
        let back = Blend { from: 1, to: 0, part: 0.25 };
        assert_eq!(blends, [quarter, half, back], "the quarter of two cubes first, then by their bones");
        let got: Vec<u16> = (0..6).map(|cell| owners[&cell]).collect();
        assert_eq!(got, [0, 0, 2, 2, 3, 4]);
        // Room for one: the group of most cubes takes it, the rest stay as they were.
        let mut owners = fresh();
        assert_eq!(in_between(&mut owners, &votes, &Between { first: 2, room: 1, fewest: 1 }), [quarter]);
        assert_eq!((0..6).map(|cell| owners[&cell]).collect::<Vec<_>>(), [0, 0, 2, 2, 0, 0]);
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
            owners(&grid, &skin(&points, &[split; 3]), &parents, &[], (Vec3::ZERO, 1.0), &NONE_BETWEEN).0[&0],
            0,
            "by shares, the arm"
        );
        let owners = owners(&grid, &skin(&points, &[split; 3]), &parents, &moves, (Vec3::ZERO, 1.0), &NONE_BETWEEN).0;
        assert_eq!(owners[&0], 1, "as it moves, the finger");
    }

    #[test]
    fn skin_a_parent_moves_much_of_stays_with_the_parent() {
        let solid = [[0, 0, 0]];
        let grid = grid_of([1, 1, 1], &solid);
        let points = vec![Vec3::new(0.0, 0.5, 0.5), Vec3::new(1.0, 0.5, 0.5), Vec3::new(1.0, 0.5, 0.6)];
        let split = [(1, 0.4), (2, 0.6), (0, 0.0), (0, 0.0)];
        let parents = [None, None, Some(1)];
        let owners = owners(&grid, &skin(&points, &[split; 3]), &parents, &[], (Vec3::ZERO, 1.0), &NONE_BETWEEN).0;
        assert_eq!(owners[&0], 1, "a hip's cube the leg moves a little more of stays on the body");
    }

    #[test]
    fn overlap_takes_in_a_joined_bones_cells_and_no_others() {
        // A row of six cells: bone 0's, then its child 1's, then 2's, a bone of its own.
        let solid: Vec<[i32; 3]> = (0..6).map(|x| [x, 0, 0]).collect();
        let grid = grid_of([6, 1, 1], &solid);
        let owners: HashMap<u32, u16> = [(0, 0), (1, 0), (2, 1), (3, 1), (4, 2), (5, 2)].into();
        let parents = [None, Some(0), None];
        let none = cells_of_bones(&grid, &owners, &parents, &[], 0);
        assert_eq!(none[1], vec![2, 3]);
        let one = cells_of_bones(&grid, &owners, &parents, &[], 1);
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
    fn arms_that_reach_the_ground_are_legs_and_arms_that_reach_out_past_its_height_wings() {
        // A body a metre up on a leg, with an arm off its side reaching `out` pixels of 16 a metre.
        let made = |out: f32, down: f32| {
            let mut model = BoxModel { pixels_per_block: 16.0, ..BoxModel::default() };
            model.bones.push(BoxBone::new("Spine", None, Vec3::new(0.0, 16.0, 0.0)));
            model.bones.push(BoxBone::new("L Thigh", Some(0), Vec3::ZERO));
            model.bones.push(BoxBone::new("L Foot", Some(1), Vec3::new(0.0, -16.0, 0.0)));
            model.bones.push(BoxBone::new("L UpperArm", Some(0), Vec3::new(2.0, 0.0, 0.0)));
            model.bones.push(BoxBone::new("L Hand", Some(3), Vec3::new(out, -down, 0.0)));
            give_roles(&mut model);
            model.bones[4].role
        };
        assert_eq!(made(8.0, 0.0), BoneRole::Arm, "half its height out: an arm");
        assert_eq!(made(40.0, 0.0), BoneRole::Wing, "two and a half times its height out: a wing");
        assert_eq!(made(2.0, 15.0), BoneRole::Leg, "down to the ground: a leg");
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
