//! A model's bones for scripts (`Skeleton` and `Bone` in Voxear.Core): each
//! bone's name and parent, its place at rest, and where it is now, as
//! animation and scripts have posed it this frame. A bone set from a
//! script's PoseUpdate bends the model after animation; what is set stays
//! until animation poses the model again.

use voxear_core::math::{Mat4, Quat, Vec3};
use voxear_ecs::{Entity, World};
use voxear_render::{BonesOff, ModelRenderer, Pose, Skeleton};
use voxear_scene::world_matrix;
use voxear_scripting::ComponentKind;

use super::ik::PoseEdit;

// What `values` reads or writes, in the low byte of its number, as `Bone` in
// Voxear.Core numbers them; the bone is the number's higher bytes.
const COUNT: i32 = 0;
const PARENT: i32 = 1;
const LOCAL_POSITION: i32 = 2;
const LOCAL_ROTATION: i32 = 3;
const POSITION: i32 = 4;
const ROTATION: i32 = 5;
const REST_POSITION: i32 = 6;
const REST_ROTATION: i32 = 7;
const LOCAL_SCALE: i32 = 8;
const REST_SCALE: i32 = 9;
const HIDDEN: i32 = 10;

// What `texts` answers. CLIP_NAME is a bone of a clip's own skeleton, by the clip's reference, as `ClipFrame` in
// Voxear.Core reads one, with no Obj.
const NAME: i32 = 0;
const FIND: i32 = 1;
const CLIP_NAME: i32 = 2;

pub(crate) fn register() {
    voxear_scripting::set_kind_values(ComponentKind::Skeleton, values);
    voxear_scripting::set_kind_texts(ComponentKind::Skeleton, texts);
}

fn values(world: &mut World, entity: Entity, what: i32, written: Option<[f32; 4]>) -> Option<[f32; 4]> {
    if !world.is_alive(entity) {
        return None;
    }
    let animation = world.get::<ModelRenderer>(entity)?.animation.clone()?;
    let skeleton = &animation.skeleton;
    let (bone, value) = ((what >> 8) as usize, what & 0xff);
    if value == COUNT {
        return Some([skeleton.bones.len() as f32, 0.0, 0.0, 0.0]);
    }
    let rest = skeleton.bones.get(bone)?.rest;
    if value == HIDDEN {
        return hide(world, entity, skeleton, bone, written);
    }
    let matrices = posed(world, entity, skeleton);
    let Some(written) = written else {
        return read(world, entity, skeleton, &matrices, bone, value, rest);
    };
    let mut edit = PoseEdit::new(skeleton, &matrices);
    let model = world_matrix(world, entity);
    let into_parent = |edit: &PoseEdit| {
        let parent = skeleton.bones[bone].parent.map_or(Mat4::IDENTITY, |parent| edit.matrices()[parent]);
        parent.inverse() * model.inverse()
    };
    let point = Vec3::new(written[0], written[1], written[2]);
    match value {
        LOCAL_POSITION => edit.local[bone].translation = point,
        LOCAL_ROTATION => edit.local[bone].rotation = Quat::from_array(written).normalize(),
        POSITION => edit.local[bone].translation = into_parent(&edit).transform_point3(point),
        // Never quite nothing, so the bones under it can still be told where they are; hiding takes it away.
        LOCAL_SCALE if point.is_finite() => {
            edit.local[bone].scale = point
                .map(|side| side.signum() * side.abs().clamp(1e-3, 1e3))
                .map(|side| if side == 0.0 { 1e-3 } else { side })
        }
        ROTATION => {
            let turn = model.to_scale_rotation_translation().1.inverse() * Quat::from_array(written);
            edit.set_rotation(bone, turn.normalize());
        }
        _ => return None,
    }
    world.insert(entity, Pose { bones: edit.matrices().into() });
    Some(written)
}

/// A value of a bone as it is posed now, or at rest.
fn read(
    world: &World,
    entity: Entity,
    skeleton: &Skeleton,
    matrices: &[Mat4],
    bone: usize,
    value: i32,
    rest: voxear_render::BonePose,
) -> Option<[f32; 4]> {
    let point = |p: Vec3| [p.x, p.y, p.z, 0.0];
    let in_world = || world_matrix(world, entity) * matrices[bone];
    Some(match value {
        PARENT => [skeleton.bones[bone].parent.map_or(-1.0, |parent| parent as f32), 0.0, 0.0, 0.0],
        LOCAL_POSITION => point(PoseEdit::new(skeleton, matrices).local[bone].translation),
        LOCAL_ROTATION => PoseEdit::new(skeleton, matrices).local[bone].rotation.to_array(),
        LOCAL_SCALE => point(PoseEdit::new(skeleton, matrices).local[bone].scale),
        POSITION => point(in_world().w_axis.truncate()),
        ROTATION => in_world().to_scale_rotation_translation().1.to_array(),
        REST_POSITION => point(rest.translation),
        REST_ROTATION => rest.rotation.to_array(),
        REST_SCALE => point(rest.scale),
        _ => return None,
    })
}

/// Reads whether a bone is switched off, or switches it off or on. A model
/// no animation poses is posed at rest, so its skin is drawn by its bones.
fn hide(
    world: &mut World,
    entity: Entity,
    skeleton: &Skeleton,
    bone: usize,
    written: Option<[f32; 4]>,
) -> Option<[f32; 4]> {
    let off =
        |world: &World| world.get::<BonesOff>(entity).is_some_and(|off| off.off.get(bone).copied().unwrap_or(false));
    let Some([on, ..]) = written else { return Some([f32::from(u8::from(off(world))), 0.0, 0.0, 0.0]) };
    let mut bones = world.get::<BonesOff>(entity).cloned().unwrap_or_default();
    bones.off.resize(skeleton.bones.len(), false);
    bones.off[bone] = on != 0.0;
    if bones.off.iter().any(|off| *off) {
        world.insert(entity, bones);
    } else {
        world.remove::<BonesOff>(entity);
    }
    if !world.has::<Pose>(entity) {
        world.insert(entity, Pose { bones: skeleton.model_matrices(&skeleton.rest()).into() });
    }
    Some([f32::from(u8::from(on != 0.0)), 0.0, 0.0, 0.0])
}

fn texts(world: &mut World, entity: Entity, what: i32, text: &str) -> Option<String> {
    if what & 0xff == CLIP_NAME {
        let source = world.resource::<super::clips::Clips>()?.get(text)?;
        return source.animation.skeleton.bones.get((what >> 8) as usize).map(|bone| bone.name.clone());
    }
    let animation = world.get::<ModelRenderer>(entity)?.animation.clone()?;
    let bones = &animation.skeleton.bones;
    match what & 0xff {
        NAME => bones.get((what >> 8) as usize).map(|bone| bone.name.clone()),
        FIND => {
            let exact = bones.iter().position(|bone| bone.name == text);
            let found = exact.or_else(|| bones.iter().position(|bone| bone.name.eq_ignore_ascii_case(text)));
            Some(found.map_or(-1, |index| index as i64).to_string())
        }
        _ => None,
    }
}

/// A model's bones in its space as posed now: by its Pose, or at rest
/// without one.
pub(super) fn posed(world: &World, entity: Entity, skeleton: &Skeleton) -> Vec<Mat4> {
    match world.get::<Pose>(entity).filter(|pose| pose.bones.len() == skeleton.bones.len()) {
        Some(pose) => pose.bones.to_vec(),
        None => skeleton.model_matrices(&skeleton.rest()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use voxear_render::{Bone, BonePose, ModelAnimation};
    use voxear_scene::Transform;

    use super::*;

    /// An arm: a shoulder at the Obj's middle, an elbow 30 cm out along X.
    fn arm() -> (World, Entity) {
        let rest = |translation| BonePose { translation, ..BonePose::default() };
        let skeleton = Skeleton {
            bones: vec![
                Bone { name: "Shoulder".into(), parent: None, rest: rest(Vec3::ZERO) },
                Bone { name: "Elbow".into(), parent: Some(0), rest: rest(Vec3::new(0.3, 0.0, 0.0)) },
            ],
        };
        let animation = Arc::new(ModelAnimation { skeleton, skins: Vec::new(), clips: Vec::new() });
        let model = ModelRenderer { animation: Some(animation), ..ModelRenderer::new(Vec::new()) };
        let mut world = World::new();
        let at = Transform::new(Vec3::new(0.0, 1.0, 0.0), Quat::IDENTITY, Vec3::ONE);
        let entity = world.spawn((at, model));
        (world, entity)
    }

    fn at(world: &mut World, entity: Entity, bone: i32, value: i32) -> [f32; 4] {
        values(world, entity, bone << 8 | value, None).unwrap()
    }

    #[test]
    fn a_scripts_bones_read_where_they_are_and_turning_one_carries_those_under_it() {
        let (mut world, arm) = arm();
        assert_eq!(values(&mut world, arm, COUNT, None), Some([2.0, 0.0, 0.0, 0.0]));
        assert_eq!(texts(&mut world, arm, 1 << 8 | NAME, ""), Some("Elbow".into()));
        assert_eq!(texts(&mut world, arm, FIND, "elbow"), Some("1".into()), "found whatever its case");
        assert_eq!(texts(&mut world, arm, FIND, "Wrist"), Some("-1".into()));
        assert_eq!(at(&mut world, arm, 1, PARENT)[0], 0.0);
        let elbow = at(&mut world, arm, 1, POSITION);
        assert!((Vec3::new(elbow[0], elbow[1], elbow[2]) - Vec3::new(0.3, 1.0, 0.0)).length() < 1e-5, "{elbow:?}");

        // The shoulder turned a quarter about Y, in the world: the elbow swings round with it.
        let quarter = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        values(&mut world, arm, ROTATION, Some(quarter.to_array()));
        let elbow = at(&mut world, arm, 1, POSITION);
        assert!((Vec3::new(elbow[0], elbow[1], elbow[2]) - Vec3::new(0.0, 1.0, -0.3)).length() < 1e-5, "{elbow:?}");
        let rest = at(&mut world, arm, 1, REST_POSITION);
        assert_eq!(rest[0], 0.3, "its rest stays as it was");

        // The elbow put somewhere in the world: its local place follows, in the turned shoulder's space.
        values(&mut world, arm, 1 << 8 | POSITION, Some([0.0, 1.0, -0.5, 0.0]));
        let local = at(&mut world, arm, 1, LOCAL_POSITION);
        assert!((Vec3::new(local[0], local[1], local[2]) - Vec3::new(0.5, 0.0, 0.0)).length() < 1e-5, "{local:?}");
        assert!(values(&mut world, arm, 7 << 8 | POSITION, None).is_none(), "no such bone");
    }

    #[test]
    fn a_bone_is_sized_and_hidden_with_those_under_it() {
        let (mut world, arm) = arm();
        assert_eq!(at(&mut world, arm, 1, LOCAL_SCALE), [1.0, 1.0, 1.0, 0.0]);
        // The shoulder made twice as large: the elbow stands twice as far out.
        values(&mut world, arm, LOCAL_SCALE, Some([2.0, 2.0, 2.0, 0.0]));
        let scale = at(&mut world, arm, 0, LOCAL_SCALE);
        assert!((Vec3::new(scale[0], scale[1], scale[2]) - Vec3::splat(2.0)).length() < 1e-5, "{scale:?}");
        let elbow = at(&mut world, arm, 1, POSITION);
        assert!((Vec3::new(elbow[0], elbow[1], elbow[2]) - Vec3::new(0.6, 1.0, 0.0)).length() < 1e-5, "{elbow:?}");
        assert_eq!(at(&mut world, arm, 0, REST_SCALE), [1.0, 1.0, 1.0, 0.0], "its rest stays as made");
        // Never quite nothing, so the elbow can still be told where it is.
        values(&mut world, arm, LOCAL_SCALE, Some([0.0; 4]));
        assert!(at(&mut world, arm, 1, LOCAL_POSITION).iter().all(|n| n.is_finite()));

        // Hiding the elbow keeps it switched off until shown, and a model nothing posed is posed at rest.
        let (mut world, arm) = self::arm();
        assert_eq!(at(&mut world, arm, 1, HIDDEN)[0], 0.0);
        values(&mut world, arm, 1 << 8 | HIDDEN, Some([1.0, 0.0, 0.0, 0.0]));
        assert_eq!(at(&mut world, arm, 1, HIDDEN)[0], 1.0);
        assert_eq!(at(&mut world, arm, 0, HIDDEN)[0], 0.0, "the shoulder is not");
        assert_eq!(world.get::<BonesOff>(arm).unwrap().off, vec![false, true]);
        assert!(world.get::<Pose>(arm).is_some(), "posed at rest, so its skin goes by its bones");
        values(&mut world, arm, 1 << 8 | HIDDEN, Some([0.0; 4]));
        assert!(world.get::<BonesOff>(arm).is_none(), "every bone shown again");
    }

    #[test]
    fn a_clips_own_bones_are_named_by_the_clip_with_no_obj() {
        let (mut world, arm) = arm();
        let reference = "Models/Wave.glb#clip:Wave";
        let none = Entity::from_bits(0);
        assert_eq!(texts(&mut world, none, 1 << 8 | CLIP_NAME, reference), None, "not found yet");

        let animation = world.get::<ModelRenderer>(arm).unwrap().animation.clone().unwrap();
        let clip =
            voxear_render::Clip { name: "Wave".into(), frames: 1, poses: animation.skeleton.rest(), glow: Vec::new(), shapes: Vec::new() };
        let source = Arc::new(ModelAnimation { clips: vec![clip], ..(*animation).clone() });
        let mut clips = super::super::clips::Clips::default();
        clips.put(reference, super::super::clips::ClipSource { animation: source, index: 0, settings: Default::default() });
        world.insert_resource(clips);
        assert_eq!(texts(&mut world, none, CLIP_NAME, reference), Some("Shoulder".into()));
        assert_eq!(texts(&mut world, none, 1 << 8 | CLIP_NAME, reference), Some("Elbow".into()));
        assert_eq!(texts(&mut world, none, 2 << 8 | CLIP_NAME, reference), None, "past the last");
    }
}
