//! A model's meshes with no skin, hung from its bones. A file may hold a
//! part of a body as a mesh of its own beside the skinned one: antlers under
//! the head's bone, a hat, a sword in a hand. Such a mesh is given a skin of
//! one bone, so it is posed as every skinned part is, and keeps its own
//! place in the model for when nothing poses it (see
//! [`Skin::place`](crate::Skin::place)).
//!
//! It hangs from what the file joins it to: the nearest bone among its own
//! node and those above it, where that bone is of a skeleton or a clip moves
//! it. One the file joins to nothing that moves hangs from the bone of the
//! skin nearest it, if it lies on the skin and is small beside it. Anything
//! else, as the ground a character was modelled on, stays where it is.

use std::collections::HashSet;

use voxear_core::math::{Mat4, Vec3};

use crate::{
    gltf_import::{PreparedModel, PreparedNode},
    skeleton::{ModelAnimation, Skin, SkinVertex},
};

/// The furthest from the skin a mesh joined to no bone may lie to hang from
/// it, and the longest it may be, both beside the skin's longest side.
const ON_THE_SKIN: f32 = 0.05;
const SMALL_BESIDE: f32 = 0.75;

/// How many points of a mesh, and of the skin, are measured between.
const MESH_POINTS: usize = 400;
const SKIN_POINTS: usize = 20_000;

/// How far a bone may drift in a clip that leaves it still, in metres and in
/// scale, and by how much the cosine of half its turn may fall.
const STILL: f32 = 1e-4;
const STILL_TURN: f32 = 1e-6;

/// Hangs each mesh of `model` with no skin from its bone. `under` has, for
/// each of the model's nodes, the nearest bone among its own node and those
/// above it in the file, and `called` the bones the file calls bones.
pub(crate) fn hang(model: &mut PreparedModel, under: &[Option<usize>], called: &HashSet<usize>) {
    let Some(mut animation) = model.animation.take() else { return };
    let loose: Vec<usize> = (0..model.nodes.len()).filter(|&node| model.nodes[node].skin.is_none()).collect();
    if !loose.is_empty() {
        let rest = animation.skeleton.model_matrices(&animation.skeleton.rest());
        let joined = joined_bones(&animation, called);
        let skin = SkinPoints::of(model, &animation, &rest);
        for node in loose {
            let own = under.get(node).copied().flatten().filter(|&bone| joined[bone]);
            let Some(bone) = own.or_else(|| skin.bone_beside(model, &model.nodes[node])) else { continue };
            hang_from(model, &mut animation, node, (bone, rest[bone]));
        }
    }
    model.animation = Some(animation);
}

/// Gives a node a skin of one bone, which stands at `rest`.
fn hang_from(model: &mut PreparedModel, animation: &mut ModelAnimation, node: usize, (bone, rest): (usize, Mat4)) {
    let place = place_of(&model.nodes[node]);
    let bind = rest.inverse() * place;
    // A bone or a mesh squashed flat has no way back out of it.
    if !bind.is_finite() || !place.inverse().is_finite() {
        return;
    }
    let mesh = &mut model.meshes[model.nodes[node].mesh].0;
    if mesh.skin.is_empty() {
        mesh.skin = vec![SkinVertex::new([0; 4], [1.0, 0.0, 0.0, 0.0]); mesh.vertices.len()];
    }
    model.nodes[node].skin = Some(animation.skins.len());
    let skin = Skin { joints: vec![bone], inverse_binds: vec![bind], place: Some(place), ..Skin::default() };
    animation.skins.push(skin);
}

fn place_of(node: &PreparedNode) -> Mat4 {
    Mat4::from_scale_rotation_translation(node.scale, node.rotation, node.position)
}

/// Whether each bone is one to hang from: the file calls it a bone, it moves
/// a skin, or a clip moves it, or any of these is so of one above it. The
/// rest are only nodes above a skeleton.
fn joined_bones(animation: &ModelAnimation, called: &HashSet<usize>) -> Vec<bool> {
    let bones = &animation.skeleton.bones;
    let joints: HashSet<usize> = animation.skins.iter().flat_map(|skin| skin.joints.iter().copied()).collect();
    let mut joined: Vec<bool> = Vec::with_capacity(bones.len());
    for (index, bone) in bones.iter().enumerate() {
        let own = called.contains(&index) || joints.contains(&index) || moves(animation, index);
        joined.push(own || bone.parent.is_some_and(|parent| joined[parent]));
    }
    joined
}

/// Whether any clip moves a bone from where it starts.
fn moves(animation: &ModelAnimation, bone: usize) -> bool {
    let count = animation.skeleton.bones.len();
    animation.clips.iter().any(|clip| {
        let mut poses = clip.poses.iter().skip(bone).step_by(count);
        let Some(first) = poses.next() else { return false };
        poses.any(|pose| {
            pose.translation.distance(first.translation) > STILL
                || pose.scale.distance(first.scale) > STILL
                || pose.rotation.dot(first.rotation).abs() < 1.0 - STILL_TURN
        })
    })
}

/// Points of a model's skinned meshes as they stand at rest, each with the
/// bone that moves it most, and how long the skin's longest side is.
struct SkinPoints {
    points: Vec<(Vec3, usize)>,
    longest: f32,
}

impl SkinPoints {
    fn of(model: &PreparedModel, animation: &ModelAnimation, rest: &[Mat4]) -> Self {
        let mut points = Vec::new();
        for node in &model.nodes {
            let Some(skin) = node.skin.and_then(|skin| animation.skins.get(skin)) else { continue };
            let mesh = &model.meshes[node.mesh].0;
            for (vertex, weights) in mesh.vertices.iter().zip(&mesh.skin) {
                points.extend(resting(vertex.position.into(), weights, skin, rest));
            }
        }
        let longest = longest_side(points.iter().map(|&(point, _)| point));
        Self { points: thinned(points, SKIN_POINTS), longest }
    }

    /// The bone of the skin nearest a node's mesh, where the mesh lies on
    /// the skin and is small beside it.
    fn bone_beside(&self, model: &PreparedModel, node: &PreparedNode) -> Option<usize> {
        let place = place_of(node);
        let mesh = &model.meshes[node.mesh].0;
        let points: Vec<Vec3> = mesh.vertices.iter().map(|v| place.transform_point3(v.position.into())).collect();
        if longest_side(points.iter().copied()) > self.longest * SMALL_BESIDE {
            return None;
        }
        let pairs = thinned(points, MESH_POINTS)
            .into_iter()
            .flat_map(|point| self.points.iter().map(move |&(skin, bone)| (point.distance_squared(skin), bone)));
        let (distance, bone) = pairs.min_by(|a, b| a.0.total_cmp(&b.0))?;
        (distance.sqrt() <= self.longest * ON_THE_SKIN).then_some(bone)
    }
}

/// Where a skinned point stands at rest, and the bone that moves it most.
fn resting(point: Vec3, weights: &SkinVertex, skin: &Skin, rest: &[Mat4]) -> Option<(Vec3, usize)> {
    let mut placed = Vec3::ZERO;
    let mut heaviest: Option<(u16, usize)> = None;
    for (&joint, &weight) in weights.joints.iter().zip(&weights.weights).filter(|(_, weight)| **weight > 0) {
        let joint = usize::from(joint);
        let (&bone, bind) = (skin.joints.get(joint)?, skin.inverse_binds.get(joint)?);
        placed += (rest[bone] * *bind).transform_point3(point) * (f32::from(weight) / f32::from(u16::MAX));
        if heaviest.is_none_or(|(most, _)| weight > most) {
            heaviest = Some((weight, bone));
        }
    }
    heaviest.map(|(_, bone)| (placed, bone))
}

fn longest_side(points: impl Iterator<Item = Vec3>) -> f32 {
    let (low, high) =
        points.fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(low, high), point| (low.min(point), high.max(point)));
    (high - low).max_element().max(0.0)
}

/// At most `most` of `points`, evenly picked.
fn thinned<T>(points: Vec<T>, most: usize) -> Vec<T> {
    let every = points.len().div_ceil(most).max(1);
    points.into_iter().step_by(every).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CookedModel, cooked::tests::bent_bar};

    /// The bent bar, two metres tall on a root and a tip a metre up, with a
    /// mesh of no skin for each of `loose`: its node's fields, and whether
    /// it is under the tip.
    fn bar_with(loose: &[(&str, bool)]) -> PreparedModel {
        let mut text = String::from_utf8(bent_bar()).unwrap();
        let mut put = |from: &str, to: &str| {
            assert_eq!(text.matches(from).count(), 1, "{from}");
            text = text.replacen(from, to, 1);
        };
        put(
            r#""indices": 1 }] }]"#,
            r#""indices": 1 }] }, { "primitives": [{ "attributes": { "POSITION": 0 }, "indices": 1 }] }]"#,
        );
        let nodes: String = loose.iter().map(|(fields, _)| format!(r#", {{ "mesh": 1, {fields} }}"#)).collect();
        put(r#""translation": [5, 0, 0] }"#, &format!(r#""translation": [5, 0, 0] }}{nodes}"#));
        let ids = |tip: bool| -> Vec<String> {
            let of = loose.iter().enumerate().filter(|(_, (_, under))| *under == tip);
            of.map(|(index, _)| (index + 3).to_string()).collect()
        };
        put(
            r#""translation": [0, 1, 0] }"#,
            &format!(r#""translation": [0, 1, 0], "children": [{}] }}"#, ids(true).join(",")),
        );
        let top: String = ids(false).iter().map(|id| format!(", {id}")).collect();
        put(r#""nodes": [0, 2]"#, &format!(r#""nodes": [0, 2{top}]"#));
        let text = text.replace(r#", "children": []"#, "");
        crate::gltf_import::prepare("Models/Bar.gltf", &mut |_| Ok(text.clone().into_bytes())).unwrap()
    }

    fn hung_from(model: &PreparedModel) -> Vec<Option<usize>> {
        let skins = &model.animation.as_ref().unwrap().skins;
        let loose = model.nodes.iter().filter(|node| node.name != "Bar");
        loose.map(|node| node.skin.map(|skin| skins[skin].joints[0])).collect()
    }

    #[test]
    fn a_mesh_under_no_bone_hangs_from_the_skin_it_lies_on() {
        let model = bar_with(&[
            (r#""name": "Flag", "translation": [0, 3, 0]"#, true),
            (r#""name": "Hat", "translation": [0, 2.05, 0], "scale": [0.2, 0.2, 0.2]"#, false),
            (r#""name": "Shoe", "scale": [0.2, 0.05, 0.2]"#, false),
            (r#""name": "Far", "translation": [3, 0, 0], "scale": [0.2, 0.2, 0.2]"#, false),
            (r#""name": "Wall""#, false),
        ]);
        assert_eq!(
            hung_from(&model),
            [Some(1), Some(1), Some(0), None, None],
            "a flag far off on its own bone, a hat on the tip, a shoe on the root, one clear of the bar and one as large"
        );
        let hat = model.nodes.iter().find(|node| node.name == "Hat").unwrap();
        assert_eq!(hat.position, Vec3::new(0.0, 2.05, 0.0), "still where the model puts it");
        let back = CookedModel::from_bytes("Models/Bar.gltf", &model.cook().unwrap().to_bytes()).unwrap();
        assert_eq!(back.animation(), model.animation(), "cooked, the same");
    }

    #[test]
    fn a_model_with_no_loose_mesh_is_left_as_it_was() {
        let model = bar_with(&[]);
        let animation = model.animation.as_ref().unwrap();
        assert_eq!((animation.skins.len(), &animation.skins[0].place, model.nodes.len()), (1, &None, 1));
    }
}
