//! Animators: an Obj drawing a model made to animate plays a clip, from any
//! model file whose skeleton names its bones as the model's does (see
//! [`clips`] and [`retarget`]), posing the model's skinned parts
//! (`voxear_render::Pose`).
//! A change of clip never pops: the pose the Obj had and how it was moving
//! are kept as an offset from the new clip's, which dies away over the
//! blend time, as a spring settling (inertialization). With root motion,
//! the clip's root bone's travel along the ground moves the Obj itself.

mod actions;
mod bone_attachment;
pub(crate) mod bones;
pub mod boxes;
mod clips;
pub mod crowd_search;
pub mod follow;
mod graph;
mod graph_play;
mod graph_scripts;
pub mod grip;
pub mod ik;
pub(crate) mod pose_ops;
mod mob_motion;
mod motion_database;
mod motion_matching;
mod motion_set;
pub(crate) mod retarget;
pub mod rig;
mod settling;
mod states;

use std::{collections::BTreeMap, sync::Arc};

use serde::{Deserialize, Serialize};
use voxear_core::math::{Quat, Vec3};
use voxear_ecs::{Component, Entity, World};
use voxear_render::{BonePose, Clip, ModelAnimation, ModelRenderer, Pose};
use voxear_scene::{Destroying, Transform};

pub use actions::{ActionCommand, MotionMarks, take_marks};
pub use bone_attachment::{BoneAttachment, attach_to_bones, register as register_bone_attachments};
pub(crate) use bone_attachment::{hide, hide_only, show_all};
pub use clips::{CLIP_PART, ClipSource, Clips, clips_found_for_scripts, give_clips, give_clips_behind, read_ahead};
pub use follow::{FollowSkeleton, follow_skeletons, followed};
pub use graph::{
    AnimationGraph, BlendTree, Condition, GRAPH_STATE_PART, GraphLayer, GraphParameter, GraphState, LayerBlending,
    ParameterKind, Test, Transition, TreeChild, TreeKind,
};
pub use graph_play::{GraphPlay, LayerPlay, tree_weights};
pub use graph_scripts::register as register_graph_scripts;
/// What scripts and tools ask of an Animator's graph, by number.
pub mod graph_texts {
    pub use super::graph_scripts::{GO_TO, LAYERS, PARAMETER, PARAMETERS, SET, STATE, STATES, TRIGGER, texts};
}
pub use mob_motion::{
    MobBones, MobMotion, MobMotionState, MobPoser, MotionInput, animate_mobs, attack as mob_attack, give_mob_bones,
    hurt as mob_hurt, register as register_mob_motion,
};
pub use motion_database::{ClipRun, MotionDatabase};
pub use pose_ops::ScriptClips;
pub use motion_matching::{MotionMatcher, MotionMatcherState, StateChoice, match_motion, register};
pub use crowd_search::{CrowdSearchStats, SearchOn};
pub use states::StatePlay;
pub use motion_set::{
    ACTION_PART, ActionMark, ActionMovement, BodyPart, MARK_PART, MotionAction, MotionSet, MotionState, STATE_PART,
    StateClip, StateRole,
};
use settling::Settling;

/// Plays a clip on its Obj's model, or an Animation Graph's state machines.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Animator {
    /// The clip it plays, `Models/Walks.glb#clip:Walk_Loop`, or one of the
    /// model's own by its name alone; none holds the model at rest.
    pub clip: String,
    /// How fast it plays: 1 as made, 2 twice as fast.
    pub speed: f32,
    /// Going round from the end to the start, or holding the last frame.
    pub looping: bool,
    /// How long, in seconds, a change of clip takes to settle into the new.
    pub blend: f32,
    /// Moving the Obj along the ground as the clip's root bone travels,
    /// rather than the model away from the Obj.
    pub root_motion: bool,
    /// The Animation Graph it plays in place of its clip,
    /// `Graphs/Guard.animgraph`; none plays the clip.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub graph: String,
    /// The graph's parameters as set, by name, over what the graph starts
    /// them at: a number, 1 for a switch on or a trigger set.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub parameters: BTreeMap<String, f32>,
}

impl Component for Animator {}

impl Default for Animator {
    fn default() -> Self {
        Self {
            clip: String::new(),
            speed: 1.0,
            looping: true,
            blend: 0.2,
            root_motion: false,
            graph: String::new(),
            parameters: BTreeMap::new(),
        }
    }
}

impl Animator {
    /// Each of `graph`'s parameters' values: as set here, or as the graph
    /// starts it.
    pub fn values(&self, graph: &AnimationGraph) -> Vec<f32> {
        let set = |parameter: &GraphParameter| self.parameters.get(&parameter.name).copied();
        graph.parameters.iter().map(|parameter| set(parameter).unwrap_or_else(|| parameter.start())).collect()
    }
}

/// What an Animator is doing, kept by the engine: the clip playing and how
/// far in, the last two poses it showed, and the offset a change of clip is
/// still settling.
#[derive(Clone, Debug, Default)]
pub struct AnimatorState {
    /// The clip playing, as its reference names it.
    pub playing: Option<String>,
    pub time: f32,
    shown: Vec<BonePose>,
    before: Vec<BonePose>,
    settling: Option<Settling>,
    /// With a graph: the graph it plays, as its reference names it, and
    /// what its layers are playing.
    pub graph: Option<(String, GraphPlay)>,
}

impl Component for AnimatorState {}

/// How finely Animators beyond a crowd's near tier share their poses: each
/// such pose stands for this share of a second of its clip.
pub const SHARED_POSE_RATE: f32 = 15.0;

/// Plays every Animator `delta` seconds on, and poses its model, but for
/// Objs a Motion Matcher animates.
///
/// Beyond a crowd's near tier (see `crowds`), an Animator whose clip loops,
/// with no root motion and no change of clip settling, is posed as its clip
/// stands at the nearest fifteenth of a second, and every such Obj playing
/// the same clip of the same model there shares that one pose: the renderer
/// skins it once for all of them. In the far tier, where nothing hangs from
/// its Obj to follow its bones, it is not posed at all: its time moves on,
/// and the renderer plays the clip from its baked frames
/// (`voxear_render::PlayedClip`).
pub fn animate(world: &mut World, delta: f32) {
    let animators: Vec<(Entity, Animator, Arc<ModelAnimation>)> = world
        .query_ref::<(Entity, &Animator, &ModelRenderer)>()
        .without::<Destroying>()
        .without::<MotionMatcher>()
        .into_iter()
        .filter_map(|(entity, animator, model)| Some((entity, animator.clone(), model.animation.clone()?)))
        .collect();
    let mut shared: std::collections::HashMap<(usize, String, i64), Arc<[voxear_core::math::Mat4]>> =
        std::collections::HashMap::new();
    // Objs something hangs from, whose bones it may follow, are always posed.
    let held: std::collections::HashSet<Entity> = world
        .query_ref::<&voxear_scene::Parent>()
        .into_iter()
        .map(|parent| parent.0)
        .collect();
    for (entity, animator, animation) in animators {
        let mut state = world.get::<AnimatorState>(entity).cloned().unwrap_or_default();
        let graph = world.resource::<Clips>().and_then(|clips| clips.graph(&animator.graph)).cloned();
        if let Some(graph) = graph {
            play_graph(world, entity, &animator, &graph, &animation, &mut state, delta);
            continue;
        }
        state.graph = None;
        let clip = clip_for(world, &animator.clip, &animation);
        let tier = world.resource::<crate::crowds::CrowdTiers>().map_or_else(Default::default, |tiers| tiers.of(entity));
        // Far off, playing on as it was with nothing to settle, its clip plays on the GPU.
        let baked = tier == crate::crowds::CrowdTier::Far
            && animator.looping
            && !animator.root_motion
            && state.settling.is_none()
            && state.playing.as_deref() == Some(animator.clip.as_str())
            && !held.contains(&entity)
            && world.get::<voxear_render::HiddenBones>(entity).is_none()
            && !wears_shapes(world, entity, clip.as_deref());
        if let (true, Some(clip)) = (baked, clip.as_ref()) {
            state.time += delta * animator.speed;
            set_clip_glow(world, entity, clip.glow_at(state.time, true));
            set_clip_shapes(world, entity, clip.shapes_at(state.time, true));
            let played = voxear_render::PlayedClip { clip: clip.clone(), time: state.time, looping: true };
            world.insert(entity, played);
            world.insert(entity, state);
            continue;
        }
        if world.has::<voxear_render::PlayedClip>(entity) {
            world.remove::<voxear_render::PlayedClip>(entity);
        }
        let wanted = clip.as_ref().map(|clip| (animator.clip.as_str(), clip.as_ref()));
        let travelled = step(&mut state, &animator, &animation, wanted, delta);
        if animator.root_motion && travelled != (Vec3::ZERO, 0.0) {
            if let Some(transform) = world.get_mut::<Transform>(entity) {
                let (moved, turned) = travelled;
                transform.position += transform.rotation * moved;
                transform.rotation = (transform.rotation * Quat::from_rotation_y(turned)).normalize();
            }
        }
        let shares = tier != crate::crowds::CrowdTier::Near
            && animator.looping
            && !animator.root_motion
            && state.settling.is_none()
            && world.get::<voxear_render::HiddenBones>(entity).is_none();
        let bones = match (clip.as_ref(), shares) {
            (Some(clip), true) if clip.duration() > 0.0 => {
                let slice = (state.time.rem_euclid(clip.duration()) * SHARED_POSE_RATE).floor();
                let key = (Arc::as_ptr(&animation) as usize, animator.clip.clone(), slice as i64);
                shared
                    .entry(key)
                    .or_insert_with(|| {
                        let mut pose = animation.skeleton.rest();
                        clip.sample(slice / SHARED_POSE_RATE, true, &mut pose);
                        animation.skeleton.model_matrices(&pose).into()
                    })
                    .clone()
            }
            _ => animation.skeleton.model_matrices(&state.shown).into(),
        };
        let glow = clip.as_ref().and_then(|clip| clip.glow_at(state.time, animator.looping));
        set_clip_glow(world, entity, glow);
        if let Some(clip) = &clip {
            set_clip_shapes(world, entity, clip.shapes_at(state.time, animator.looping));
        }
        world.insert(entity, Pose { bones });
        world.insert(entity, state);
    }
}

/// Plays an Animator's graph `delta` seconds on and poses its model: its
/// layers moved on and their transitions taken, the triggers they used
/// unset, and a change of state settled into as a change of clip is.
fn play_graph(
    world: &mut World,
    entity: Entity,
    animator: &Animator,
    graph: &AnimationGraph,
    animation: &Arc<ModelAnimation>,
    state: &mut AnimatorState,
    delta: f32,
) {
    if world.has::<voxear_render::PlayedClip>(entity) {
        world.remove::<voxear_render::PlayedClip>(entity);
    }
    let clips: graph_play::GraphClips = graph
        .clips()
        .into_iter()
        .filter_map(|reference| Some((reference.to_string(), clip_for(world, reference, animation)?)))
        .collect();
    let values = animator.values(graph);
    let rest = animation.skeleton.rest();
    let fresh = state.shown.len() != rest.len();
    if fresh {
        state.shown = rest.clone();
        state.before = rest.clone();
    }
    let mut changed = None;
    if state.graph.as_ref().is_none_or(|(reference, _)| *reference != animator.graph) {
        state.graph = Some((animator.graph.clone(), GraphPlay::start(graph)));
        state.playing = None;
        state.time = 0.0;
        changed = (!fresh).then_some(animator.blend);
    }
    let Some((_, play)) = state.graph.as_mut() else { return };
    let root = root_bone(animation);
    let step = play.advance(graph, &values, &clips, root.filter(|_| animator.root_motion), delta * animator.speed);
    let masks = graph_play::masks(graph, &animation.skeleton);
    let mut pose = rest.clone();
    play.pose(graph, &values, &clips, &masks, 0.0, &mut pose);
    let shapes = play.shapes(graph, &values, &clips);
    if let Some(blend) = step.changed.or(changed).filter(|blend| *blend > 0.0 && delta > 0.0) {
        let mut pose_before = rest.clone();
        play.pose(graph, &values, &clips, &masks, delta * animator.speed, &mut pose_before);
        let old = [state.shown.as_slice(), &state.before];
        state.settling = Some(Settling::between(old, [&pose, &pose_before], delta, blend * 0.5));
    }
    state.time += delta * animator.speed;
    if animator.root_motion
        && let Some(root) = root
    {
        pose[root].translation.x = rest[root].translation.x;
        pose[root].translation.z = rest[root].translation.z;
        pose[root].rotation = rest[root].rotation;
        let (moved, turned) = step.travelled;
        if let Some(transform) = world.get_mut::<Transform>(entity) {
            transform.position += transform.rotation * moved;
            transform.rotation = (transform.rotation * Quat::from_rotation_y(turned)).normalize();
        }
    }
    if let Some(settling) = &mut state.settling
        && !settling.settle(delta, &mut pose)
    {
        state.settling = None;
    }
    if !step.used.is_empty()
        && let Some(animator) = world.get_mut::<Animator>(entity)
    {
        for parameter in step.used {
            animator.parameters.remove(&graph.parameters[parameter].name);
        }
    }
    state.before = std::mem::replace(&mut state.shown, pose);
    set_clip_shapes(world, entity, shapes.iter().map(|(name, &weight)| (name.as_str(), weight)));
    let bones = animation.skeleton.model_matrices(&state.shown).into();
    set_clip_glow(world, entity, None);
    world.insert(entity, Pose { bones });
    world.insert(entity, std::mem::take(state));
}

/// Has an Obj's Model Renderer glow as its clip keys it now, or as made
/// where the clip keys no glow.
fn set_clip_glow(world: &mut World, entity: Entity, glow: Option<f32>) {
    let glow = glow.unwrap_or(1.0);
    if let Some(drawn) = world.get_mut::<ModelRenderer>(entity)
        && drawn.clip_glow != glow
    {
        drawn.clip_glow = glow;
    }
}

/// Whether an Obj wears blend shapes of its own, past those `clip` keys, so
/// it is posed: a clip played on the GPU draws none.
fn wears_shapes(world: &World, entity: Entity, clip: Option<&Clip>) -> bool {
    let Some(worn) = world.get::<voxear_render::BlendShapes>(entity) else { return false };
    let keyed = |name: &str| clip.is_some_and(|clip| clip.shapes.iter().any(|shape| shape.name == name));
    worn.weights.iter().any(|(name, weight)| *weight != 0.0 && !keyed(name))
}

/// Has an Obj wear the blend shapes its clips key now, at the weights they
/// key; the shapes they do not key keep the weights they have.
fn set_clip_shapes<'a>(world: &mut World, entity: Entity, keyed: impl Iterator<Item = (&'a str, f32)>) {
    let mut keyed = keyed.peekable();
    if keyed.peek().is_none() {
        return;
    }
    if !world.has::<voxear_render::BlendShapes>(entity) {
        world.insert(entity, voxear_render::BlendShapes::default());
    }
    let Some(worn) = world.get_mut::<voxear_render::BlendShapes>(entity) else { return };
    for (name, weight) in keyed {
        worn.set(name, weight);
    }
}

/// The clip a reference names, made to fit `model`'s skeleton, for what
/// plays it elsewhere, as a record's ghost does (see `crowd_records`).
pub(crate) fn fitted_clip(world: &mut World, reference: &str, model: &Arc<ModelAnimation>) -> Option<Arc<Clip>> {
    clip_for(world, reference, model)
}

/// The clip a reference names, made to fit `model`'s skeleton: a clip
/// asset the game resolved, or one of the model's own by its name alone.
fn clip_for(world: &mut World, reference: &str, model: &Arc<ModelAnimation>) -> Option<Arc<Clip>> {
    if reference.is_empty() {
        return None;
    }
    if let Some(source) = world.resource::<Clips>().and_then(|clips| clips.get(reference)).cloned() {
        return Some(retarget::fitted(world, &source, model));
    }
    let index = model.clips.iter().position(|clip| clip.name == reference)?;
    let own = ClipSource { animation: model.clone(), index, settings: Default::default() };
    Some(retarget::fitted(world, &own, model))
}

/// Moves `state` on by `delta`, to the `wanted` clip, by its reference: its
/// new pose in `state.shown`, and with root motion, how far its root
/// travelled along the ground in the model's space, and turned about Y.
fn step(
    state: &mut AnimatorState,
    animator: &Animator,
    animation: &ModelAnimation,
    wanted: Option<(&str, &Clip)>,
    delta: f32,
) -> (Vec3, f32) {
    let rest = animation.skeleton.rest();
    if state.shown.len() != rest.len() {
        state.shown = rest.clone();
        state.before = rest.clone();
    }
    // A change of clip starts the new one, settling from where the old one was.
    if wanted.map(|(reference, _)| reference) != state.playing.as_deref() {
        let (mut target, mut target_before) = (rest.clone(), rest.clone());
        if let Some((_, clip)) = wanted {
            clip.sample(0.0, animator.looping, &mut target);
            clip.sample(-delta, animator.looping, &mut target_before);
        }
        let old = [state.shown.as_slice(), &state.before];
        state.settling = (animator.blend > 0.0 && delta > 0.0)
            .then(|| Settling::between(old, [&target, &target_before], delta, animator.blend * 0.5));
        state.playing = wanted.map(|(reference, _)| reference.to_string());
        state.time = 0.0;
    }
    let root = root_bone(animation);
    let mut pose = rest.clone();
    let mut travelled = (Vec3::ZERO, 0.0);
    if let Some((_, clip)) = wanted {
        let was = state.time;
        state.time += delta * animator.speed;
        clip.sample(state.time, animator.looping, &mut pose);
        if animator.root_motion
            && let Some(root) = root
        {
            travelled = root_travel(clip, root, was, state.time, animator.looping);
            // The root kept over the Obj, as the Obj itself moves.
            pose[root].translation.x = rest[root].translation.x;
            pose[root].translation.z = rest[root].translation.z;
            pose[root].rotation = rest[root].rotation;
        }
    }
    if let Some(settling) = &mut state.settling
        && !settling.settle(delta, &mut pose)
    {
        state.settling = None;
    }
    state.before = std::mem::replace(&mut state.shown, pose);
    travelled
}

/// The bone root motion is taken from: the one named "root", or else the
/// first.
fn root_bone(animation: &ModelAnimation) -> Option<usize> {
    let bones = &animation.skeleton.bones;
    bones.iter().position(|bone| bone.name.eq_ignore_ascii_case("root")).or((!bones.is_empty()).then_some(0))
}

/// How far a clip's root bone travels along the ground, and turns about Y,
/// from `from` to `to` seconds in, going round its loop when it does.
fn root_travel(clip: &voxear_render::Clip, root: usize, from: f32, to: f32, looping: bool) -> (Vec3, f32) {
    let at = |time: f32| {
        let frames = clip.duration() * voxear_render::CLIP_RATE;
        let frame = (time.clamp(0.0, clip.duration()) * voxear_render::CLIP_RATE).round().clamp(0.0, frames) as usize;
        let pose = clip.frame(frame)[root];
        let (yaw, _, _) = pose.rotation.to_euler(voxear_core::math::EulerRot::YXZ);
        (Vec3::new(pose.translation.x, 0.0, pose.translation.z), yaw)
    };
    let duration = clip.duration();
    if !looping || duration <= 0.0 || (from / duration).floor() == (to / duration).floor() {
        let wrap = |t: f32| if looping && duration > 0.0 { t.rem_euclid(duration) } else { t };
        let (a, b) = (at(wrap(from)), at(wrap(to)));
        return (b.0 - a.0, b.1 - a.1);
    }
    // Round the end of the loop: to its end, then from its start.
    let (start, end) = (at(0.0), at(duration));
    let (a, b) = (at(from.rem_euclid(duration)), at(to.rem_euclid(duration)));
    ((end.0 - a.0) + (b.0 - start.0), (end.1 - a.1) + (b.1 - start.1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use voxear_render::{Bone, Clip, Skeleton};

    /// One bone and two clips: standing still at x = 0, and stepping along
    /// Z a metre a second.
    fn walker() -> ModelAnimation {
        let rest = BonePose::default();
        let skeleton = Skeleton { bones: vec![Bone { name: "root".into(), parent: None, rest }] };
        let frames = 61;
        let still = Clip { name: "Still".into(), frames, poses: vec![rest; frames], glow: Vec::new(), shapes: Vec::new() };
        let poses =
            (0..frames).map(|f| BonePose { translation: Vec3::new(0.0, 0.0, f as f32 / 60.0), ..rest }).collect();
        // Its glow keyed up from 1 to 3 over its second.
        let glow = (0..frames).map(|f| 1.0 + 2.0 * f as f32 / 60.0).collect();
        let walk = Clip { name: "Walk".into(), frames, poses, glow, shapes: Vec::new() };
        ModelAnimation { skeleton, skins: Vec::new(), clips: vec![still, walk] }
    }

    #[test]
    fn a_change_of_clip_settles_without_a_jump() {
        let animation = walker();
        let mut state = AnimatorState::default();
        let mut animator = Animator { clip: "Walk".into(), ..Animator::default() };
        let dt = 1.0 / 60.0;
        for _ in 0..30 {
            step(&mut state, &animator, &animation, Some(("Walk", &animation.clips[1])), dt);
        }
        let before = state.shown[0].translation.z;
        assert!((before - 0.5).abs() < 0.02, "half way along: {before}");
        animator.clip = "Still".into();
        step(&mut state, &animator, &animation, Some(("Still", &animation.clips[0])), dt);
        let after = state.shown[0].translation.z;
        assert!((after - before).abs() < 0.03, "no jump back to the start: {before} then {after}");
        for _ in 0..60 {
            step(&mut state, &animator, &animation, Some(("Still", &animation.clips[0])), dt);
        }
        assert!(state.shown[0].translation.z.abs() < 0.01, "settled into the new clip");
    }

/// An Animator playing a graph: a switch moves it from standing to
    /// walking without a jump, a trigger from any state back, used up as it
    /// is taken, and scripts read the state and send it to another.
    #[test]
    fn an_animator_plays_its_graph_as_its_parameters_say() {
        let mut world = World::new();
        let model = Arc::new(walker());
        world.spawn((voxear_render::Camera::default(), Transform::IDENTITY));
        let text = r#"
[[parameter]]
name = "Walking"
kind = "switch"
[[parameter]]
name = "Stop"
kind = "trigger"
[[layer]]
entry = "Standing"
[[layer.any]]
to = "Standing"
[[layer.any.when]]
parameter = "Stop"
[[layer.state]]
name = "Standing"
clip = "Still"
[[layer.state.transition]]
to = "Walking"
[[layer.state.transition.when]]
parameter = "Walking"
[[layer.state]]
name = "Walking"
clip = "Walk"
"#;
        let mut clips = Clips::default();
        clips.put_graph("Graphs/Walker.animgraph", toml::from_str(text).unwrap());
        world.insert_resource(clips);
        let drawn = ModelRenderer { animation: Some(model.clone()), ..ModelRenderer::new(Vec::new()) };
        let animator = Animator { graph: "Graphs/Walker.animgraph".into(), ..Animator::default() };
        let walker = world.spawn((animator, drawn, Transform::IDENTITY));
        crate::crowds::update(&mut world);
        let dt = 1.0 / 60.0;
        let ask = |world: &mut World, what: i32, text: &str| graph_scripts::texts(world, walker, what, text);
        let z = |world: &World| world.get::<AnimatorState>(walker).unwrap().shown[0].translation.z;
        for _ in 0..10 {
            animate(&mut world, dt);
        }
        assert!(ask(&mut world, graph_scripts::STATE, "").unwrap().starts_with("Standing\n"));
        assert_eq!(ask(&mut world, graph_scripts::PARAMETER, "Walking").as_deref(), Some("0"));
        ask(&mut world, graph_scripts::SET, "Walking\n1").unwrap();
        animate(&mut world, dt);
        assert!(ask(&mut world, graph_scripts::STATE, "").unwrap().starts_with("Walking\n"));
        assert!(z(&world).abs() < 0.03, "no jump: {}", z(&world));
        for _ in 0..30 {
            animate(&mut world, dt);
        }
        assert!(z(&world) > 0.3, "walking on: {}", z(&world));
        ask(&mut world, graph_scripts::TRIGGER, "Stop").unwrap();
        animate(&mut world, dt);
        assert!(ask(&mut world, graph_scripts::STATE, "").unwrap().starts_with("Standing\n"), "from any state");
        assert!(!world.get::<Animator>(walker).unwrap().parameters.contains_key("Stop"), "the trigger used up");
        // The switch still on, it walks again, until sent straight back.
        animate(&mut world, dt);
        assert!(ask(&mut world, graph_scripts::STATE, "").unwrap().starts_with("Walking\n"));
        assert_eq!(ask(&mut world, graph_scripts::GO_TO, "\nStanding").as_deref(), Some(""));
        assert!(ask(&mut world, graph_scripts::GO_TO, "\nFlying").is_none(), "no such state");
        assert_eq!(ask(&mut world, graph_scripts::STATES, "").as_deref(), Some("Standing\nWalking"));
        assert!(world.get::<Pose>(walker).is_some());
    }

    /// A clip that keys the glow has its Obj's Model Renderer glow as it
    /// says, and one that keys none leaves it as made.
    #[test]
    fn a_clip_turns_its_objs_glow_up_and_down_as_it_keys_it() {
        let mut world = World::new();
        let model = Arc::new(walker());
        world.spawn((voxear_render::Camera::default(), Transform::IDENTITY));
        let drawn = ModelRenderer { animation: Some(model.clone()), ..ModelRenderer::new(Vec::new()) };
        let walker = world.spawn((Animator { clip: "Walk".into(), ..Animator::default() }, drawn, Transform::IDENTITY));
        crate::crowds::update(&mut world);
        for _ in 0..30 {
            animate(&mut world, 1.0 / 60.0);
        }
        let glow = |world: &World| world.get::<ModelRenderer>(walker).unwrap().clip_glow;
        assert!((glow(&world) - 2.0).abs() < 0.05, "half way up: {}", glow(&world));
        world.get_mut::<Animator>(walker).unwrap().clip = "Still".into();
        animate(&mut world, 1.0 / 60.0);
        assert_eq!(glow(&world), 1.0, "a clip with no glow keys leaves it as made");
    }

    /// A clip that keys a blend shape has its Obj wear it as it says, played
    /// alone or as a graph's state; a shape it does not key keeps its weight.
    #[test]
    fn a_clip_keys_the_blend_shapes_its_obj_wears() {
        let mut animation = walker();
        let weights = (0..animation.clips[1].frames).map(|f| f as f32 / 60.0).collect();
        animation.clips[1].shapes = vec![voxear_render::ShapeCurve { name: "Smile".into(), weights }];
        let model = Arc::new(animation);
        let mut world = World::new();
        world.spawn((voxear_render::Camera::default(), Transform::IDENTITY));
        let mut clips = Clips::default();
        let graph = "[[layer]]\nentry = \"Walking\"\n[[layer.state]]\nname = \"Walking\"\nclip = \"Walk\"\n";
        clips.put_graph("Graphs/Smile.animgraph", toml::from_str(graph).unwrap());
        world.insert_resource(clips);
        let drawn = || ModelRenderer { animation: Some(model.clone()), ..ModelRenderer::new(Vec::new()) };
        let mut blinking = voxear_render::BlendShapes::default();
        blinking.set("Blink", 0.25);
        let walker = world.spawn((Animator { clip: "Walk".into(), ..Animator::default() }, drawn(), blinking));
        world.insert(walker, Transform::IDENTITY);
        let graphed = world.spawn((Animator { graph: "Graphs/Smile.animgraph".into(), ..Animator::default() }, drawn()));
        world.insert(graphed, Transform::IDENTITY);
        crate::crowds::update(&mut world);
        for _ in 0..30 {
            animate(&mut world, 1.0 / 60.0);
        }
        let worn = |entity: Entity, name: &str| world.get::<voxear_render::BlendShapes>(entity).unwrap().weight(name);
        assert!((worn(walker, "Smile") - 0.5).abs() < 0.05, "half way: {}", worn(walker, "Smile"));
        assert_eq!(worn(walker, "Blink"), 0.25, "a shape the clip does not key keeps its weight");
        assert!((worn(graphed, "Smile") - 0.5).abs() < 0.05, "as a graph's state: {}", worn(graphed, "Smile"));
    }

    /// Beyond the near tier, Animators playing the same clip at about the
    /// same time share one pose; a near one keeps its own.
    #[test]
    fn far_animators_on_the_same_clip_share_a_pose() {
        let mut world = World::new();
        let model = Arc::new(walker());
        let camera = voxear_render::Camera::default();
        world.spawn((camera, Transform::IDENTITY));
        let walking = |at: Vec3| {
            let drawn = ModelRenderer { animation: Some(model.clone()), ..ModelRenderer::new(Vec::new()) };
            (Animator { clip: "Walk".into(), ..Animator::default() }, drawn, Transform::from_position(at))
        };
        let far = [world.spawn(walking(Vec3::new(100.0, 0.0, 0.0))), world.spawn(walking(Vec3::new(0.0, 0.0, 120.0)))];
        let near = world.spawn(walking(Vec3::new(2.0, 0.0, 0.0)));
        crate::crowds::update(&mut world);
        // Past the first clip's settling in, which is each one's own, eight half-lives of half its blend.
        for _ in 0..60 {
            animate(&mut world, 1.0 / 60.0);
        }
        let pose = |entity: Entity| world.get::<Pose>(entity).unwrap().bones.clone();
        assert!(Arc::ptr_eq(&pose(far[0]), &pose(far[1])), "the far two share one pose");
        assert!(!Arc::ptr_eq(&pose(far[0]), &pose(near)), "the near one has its own");
        assert_eq!(pose(far[0]).len(), 1);
    }

    /// In the far tier an Animator is not posed but plays its clip on the
    /// GPU, its time moving on; one something hangs from, and a near one,
    /// are posed as ever, and one coming near again leaves the GPU's clip.
    #[test]
    fn far_animators_play_their_clips_on_the_gpu_unless_something_hangs_from_them() {
        let mut world = World::new();
        let model = Arc::new(walker());
        world.spawn((voxear_render::Camera::default(), Transform::IDENTITY));
        let walking = |at: Vec3| {
            let drawn = ModelRenderer { animation: Some(model.clone()), ..ModelRenderer::new(Vec::new()) };
            (Animator { clip: "Walk".into(), ..Animator::default() }, drawn, Transform::from_position(at))
        };
        let far = world.spawn(walking(Vec3::new(400.0, 0.0, 0.0)));
        let held = world.spawn(walking(Vec3::new(0.0, 0.0, 400.0)));
        world.spawn((Transform::IDENTITY, voxear_scene::Parent(held)));
        let near = world.spawn(walking(Vec3::new(2.0, 0.0, 0.0)));
        crate::crowds::update(&mut world);
        // Past the first clip's settling in, which is posed.
        for _ in 0..60 {
            animate(&mut world, 1.0 / 60.0);
        }
        let played = world.get::<voxear_render::PlayedClip>(far).expect("the far one plays on the GPU");
        assert!((played.time - 1.0).abs() < 0.02, "a second in: {}", played.time);
        let posed = world.get::<Pose>(far).unwrap().bones.clone();
        animate(&mut world, 1.0 / 60.0);
        assert!(Arc::ptr_eq(&posed, &world.get::<Pose>(far).unwrap().bones), "and is not posed");
        assert!(world.get::<voxear_render::PlayedClip>(held).is_none(), "one held is posed");
        assert!(world.get::<voxear_render::PlayedClip>(near).is_none(), "and one near");
        // Given a fat belly it is posed, which its clip on the GPU would not show.
        let mut fat = voxear_render::BlendShapes::default();
        fat.set("Belly Fat", 1.0);
        world.insert(far, fat);
        animate(&mut world, 1.0 / 60.0);
        assert!(world.get::<voxear_render::PlayedClip>(far).is_none(), "wearing a shape, posed");
        world.remove::<voxear_render::BlendShapes>(far);
        animate(&mut world, 1.0 / 60.0);
        assert!(world.get::<voxear_render::PlayedClip>(far).is_some(), "and without one, on the GPU again");
        world.get_mut::<Transform>(far).unwrap().position = Vec3::new(1.0, 0.0, 0.0);
        crate::crowds::update(&mut world);
        animate(&mut world, 1.0 / 60.0);
        assert!(world.get::<voxear_render::PlayedClip>(far).is_none(), "come near, posed again");
        assert!(!Arc::ptr_eq(&posed, &world.get::<Pose>(far).unwrap().bones));
    }

    #[test]
    fn root_motion_moves_the_obj_and_keeps_the_root_over_it() {
        let animation = walker();
        let mut state = AnimatorState::default();
        let animator = Animator { clip: "Walk".into(), root_motion: true, blend: 0.0, ..Animator::default() };
        let mut travelled = Vec3::ZERO;
        for _ in 0..90 {
            travelled += step(&mut state, &animator, &animation, Some(("Walk", &animation.clips[1])), 1.0 / 60.0).0;
        }
        assert!((travelled.z - 1.5).abs() < 0.03, "a metre and a half, round the loop: {travelled}");
        assert!(state.shown[0].translation.z.abs() < 1e-5, "the root stays over the Obj");
    }
}
