//! An Animation Graph played: each layer's state and how far through it,
//! moved on a tick at a time, its transitions taken as their conditions
//! hold, and the layers' poses laid one over another.
//!
//! A layer's time is kept as how far through its state it is, so a blend
//! tree's clips of different lengths keep in step: a walk and a run blended
//! put their feet down together. The settling from one state's pose into
//! another's is the Animator's own (see [`super::settling`]).

use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use voxear_core::math::{Quat, Vec2, Vec3};
use voxear_render::{BonePose, Clip, Skeleton};

use super::graph::{AnimationGraph, BlendTree, GraphState, LayerBlending, ParameterKind, TreeKind};

/// What a graph's layers are playing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GraphPlay {
    pub layers: Vec<LayerPlay>,
}

/// A layer's state, by its place, and how far through it the layer is: 0 at
/// its start, 1 at its end, and on past 1 as a loop goes round.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LayerPlay {
    pub state: usize,
    pub through: f32,
    /// How long the layer has been in its state, in seconds.
    pub seconds: f32,
}

/// What a tick of a graph did.
#[derive(Debug, Default)]
pub struct GraphStep {
    /// The longest blend of the transitions taken, if any were.
    pub changed: Option<f32>,
    /// Triggers the transitions taken used up, by their place.
    pub used: Vec<usize>,
    /// How far the first layer's clips moved their root along the ground,
    /// and turned about Y, in the model's space.
    pub travelled: (Vec3, f32),
}

/// The clips a graph plays, made to fit a character's skeleton, by
/// reference.
pub type GraphClips = HashMap<String, Arc<Clip>>;

impl GraphPlay {
    /// Each layer in the state it starts in.
    pub fn start(graph: &AnimationGraph) -> Self {
        let layers = graph.layers.iter().map(|layer| LayerPlay { state: layer.entry_state(), ..Default::default() });
        Self { layers: layers.collect() }
    }

    /// Moves every layer on by `delta`, and takes the first transition of
    /// each whose conditions hold on `values`, the parameters' values.
    pub fn advance(
        &mut self,
        graph: &AnimationGraph,
        values: &[f32],
        clips: &GraphClips,
        root: Option<usize>,
        delta: f32,
    ) -> GraphStep {
        if self.layers.len() != graph.layers.len() {
            *self = Self::start(graph);
        }
        let mut step = GraphStep::default();
        for (index, (layer, play)) in graph.layers.iter().zip(&mut self.layers).enumerate() {
            let Some(state) = layer.states.get(play.state) else { continue };
            let length = state_length(state, values, graph, clips);
            let was = play.through;
            let rate = state.speed * speed_from(state, values, graph);
            if length > 0.0 {
                play.through += delta * rate / length;
            }
            if !state.looping {
                play.through = play.through.min(1.0);
            }
            play.seconds += delta;
            if index == 0
                && let Some(root) = root
            {
                step.travelled = state_travel(state, values, graph, clips, root, was, play.through);
            }
            let used = &step.used;
            let unused = |parameter: usize| !used.contains(&parameter);
            let from_any = layer.any.iter().filter(|transition| layer.state(&transition.to) != Some(play.state));
            let taken = from_any.chain(&state.transitions).find(|transition| {
                let through = match state.looping {
                    true if transition.exit_time < 1.0 => play.through.fract(),
                    _ => play.through,
                };
                let ended = transition.exit_time <= 0.0 || through >= transition.exit_time;
                ended
                    && transition.conditions.iter().all(|condition| {
                        let Some(parameter) = graph.parameter(&condition.parameter) else { return false };
                        let trigger = graph.parameters[parameter].kind == ParameterKind::Trigger;
                        (!trigger || unused(parameter))
                            && condition.holds(values.get(parameter).copied().unwrap_or(0.0))
                    })
            });
            let Some(transition) = taken else { continue };
            let Some(to) = layer.state(&transition.to) else { continue };
            for condition in &transition.conditions {
                let parameter = graph.parameter(&condition.parameter);
                if let Some(parameter) = parameter.filter(|&p| graph.parameters[p].kind == ParameterKind::Trigger) {
                    step.used.push(parameter);
                }
            }
            *play = LayerPlay { state: to, through: 0.0, seconds: 0.0 };
            step.changed = Some(step.changed.unwrap_or(0.0).max(transition.blend));
        }
        step
    }

    /// Goes straight to state `state` of layer `layer`, from its start.
    pub fn go_to(&mut self, graph: &AnimationGraph, layer: usize, state: usize) -> bool {
        if self.layers.len() != graph.layers.len() {
            *self = Self::start(graph);
        }
        let exists = graph.layers.get(layer).is_some_and(|l| state < l.states.len());
        if exists {
            self.layers[layer] = LayerPlay { state, through: 0.0, seconds: 0.0 };
        }
        exists
    }

    /// The pose of every layer laid one over another, each `back` seconds
    /// before where it is, onto `pose`, which starts at rest.
    pub fn pose(
        &self,
        graph: &AnimationGraph,
        values: &[f32],
        clips: &GraphClips,
        masks: &[Vec<f32>],
        back: f32,
        pose: &mut [BonePose],
    ) {
        let rest: Vec<BonePose> = pose.to_vec();
        let mut layer_pose = rest.clone();
        let mut reference = rest.clone();
        for (index, (layer, play)) in graph.layers.iter().zip(&self.layers).enumerate() {
            let Some(state) = layer.states.get(play.state) else { continue };
            let weight = match graph.parameter(&layer.weight_parameter) {
                Some(parameter) => values.get(parameter).copied().unwrap_or(0.0),
                None => layer.weight,
            }
            .clamp(0.0, 1.0);
            if index > 0 && weight <= 0.0 {
                continue;
            }
            let length = state_length(state, values, graph, clips);
            let rate = state.speed * speed_from(state, values, graph);
            // A state only just begun is held at its start rather than wrapped round to its end.
            let through = match length > 0.0 {
                true if play.seconds <= back => (play.through - back * rate / length).max(0.0),
                true => play.through - back * rate / length,
                false => 0.0,
            };
            layer_pose.copy_from_slice(&rest);
            state_pose(state, values, graph, clips, through, &mut layer_pose);
            if index == 0 {
                pose.copy_from_slice(&layer_pose);
                continue;
            }
            let full = Vec::new();
            let mask = masks.get(index).unwrap_or(&full);
            let taken = |bone: usize| weight * mask.get(bone).copied().unwrap_or(1.0);
            match layer.blending {
                LayerBlending::Override => {
                    for (bone, (now, to)) in pose.iter_mut().zip(&layer_pose).enumerate() {
                        *now = blend(*now, *to, taken(bone));
                    }
                }
                LayerBlending::Additive => {
                    reference.copy_from_slice(&rest);
                    state_pose(state, values, graph, clips, 0.0, &mut reference);
                    for (bone, now) in pose.iter_mut().enumerate() {
                        let (to, from) = (layer_pose[bone], reference[bone]);
                        let amount = taken(bone);
                        now.translation += (to.translation - from.translation) * amount;
                        let turn = Quat::IDENTITY.slerp(from.rotation.inverse() * to.rotation, amount);
                        now.rotation = (now.rotation * turn).normalize();
                    }
                }
            }
        }
    }
}

impl GraphPlay {
    /// The blend shapes its states' clips key now, by name, as their poses
    /// are blended: a tree's children's by their weights, a layer over the
    /// ones under it by its weight, an additive layer's added. A shape no
    /// state keys is not among them.
    pub fn shapes(&self, graph: &AnimationGraph, values: &[f32], clips: &GraphClips) -> BTreeMap<String, f32> {
        let mut shapes: BTreeMap<String, f32> = BTreeMap::new();
        for (index, (layer, play)) in graph.layers.iter().zip(&self.layers).enumerate() {
            let Some(state) = layer.states.get(play.state) else { continue };
            let weight = match graph.parameter(&layer.weight_parameter) {
                Some(parameter) => values.get(parameter).copied().unwrap_or(0.0),
                None => layer.weight,
            }
            .clamp(0.0, 1.0);
            let weight = if index == 0 { 1.0 } else { weight };
            for (name, value) in state_shapes(state, values, graph, clips, play.through) {
                let now = shapes.entry(name).or_insert(0.0);
                *now = match layer.blending {
                    LayerBlending::Additive if index > 0 => *now + value * weight,
                    _ => *now + (value - *now) * weight,
                };
            }
        }
        shapes
    }
}

/// The blend shapes a state's clips key `through` its length, by name: a
/// tree's children's by their weights.
fn state_shapes(
    state: &GraphState,
    values: &[f32],
    graph: &AnimationGraph,
    clips: &GraphClips,
    through: f32,
) -> BTreeMap<String, f32> {
    let mut shapes = BTreeMap::new();
    let mut add = |clip: &Clip, weight: f32| {
        for (name, value) in clip.shapes_at(through * clip.duration(), state.looping) {
            *shapes.entry(name.to_string()).or_insert(0.0) += value * weight;
        }
    };
    match &state.tree {
        None => clips.get(&state.clip).into_iter().for_each(|clip| add(clip, 1.0)),
        Some(tree) => {
            for (child, weight) in tree.children.iter().zip(tree_weights(tree, values, graph)) {
                clips.get(&child.clip).filter(|_| weight > 0.0).into_iter().for_each(|clip| add(clip, weight));
            }
        }
    }
    shapes
}

/// What a layer's mask over a skeleton is: how much of each bone it poses.
pub fn masks(graph: &AnimationGraph, skeleton: &Skeleton) -> Vec<Vec<f32>> {
    let spine: Vec<usize> = skeleton
        .bones
        .iter()
        .enumerate()
        .filter(|(_, bone)| ["spine", "chest"].iter().any(|part| bone.name.to_lowercase().contains(part)))
        .map(|(index, _)| index)
        .collect();
    graph.layers.iter().map(|layer| super::actions::mask(skeleton, &spine, layer.body, &layer.bone)).collect()
}

/// A number parameter a state's speed is multiplied by, or 1.
fn speed_from(state: &GraphState, values: &[f32], graph: &AnimationGraph) -> f32 {
    graph.parameter(&state.speed_parameter).and_then(|parameter| values.get(parameter).copied()).unwrap_or(1.0)
}

/// How long a state takes to go through once, in seconds at speed 1: its
/// clip's length, or its tree's children's by their weights.
fn state_length(state: &GraphState, values: &[f32], graph: &AnimationGraph, clips: &GraphClips) -> f32 {
    match &state.tree {
        Some(tree) => tree_weights(tree, values, graph)
            .into_iter()
            .enumerate()
            .filter(|(_, weight)| *weight > 0.0)
            .map(|(child, weight)| {
                let child = &tree.children[child];
                let length = clips.get(&child.clip).map_or(0.0, |clip| clip.duration());
                weight * length / child.speed.max(1e-3)
            })
            .sum(),
        None => clips.get(&state.clip).map_or(0.0, |clip| clip.duration()),
    }
}

/// A state's pose `through` its length onto `pose`.
fn state_pose(
    state: &GraphState,
    values: &[f32],
    graph: &AnimationGraph,
    clips: &GraphClips,
    through: f32,
    pose: &mut [BonePose],
) {
    let Some(tree) = &state.tree else {
        if let Some(clip) = clips.get(&state.clip) {
            clip.sample(through * clip.duration(), state.looping, pose);
        }
        return;
    };
    let weights = tree_weights(tree, values, graph);
    let rest: Vec<BonePose> = pose.to_vec();
    let mut child_pose = rest.clone();
    let mut sums: Vec<(Vec3, rotation_sum::Sum, Vec3)> = vec![(Vec3::ZERO, Default::default(), Vec3::ZERO); pose.len()];
    let mut total = 0.0;
    for (child, weight) in tree.children.iter().zip(weights) {
        let Some(clip) = clips.get(&child.clip).filter(|_| weight > 0.0) else { continue };
        child_pose.copy_from_slice(&rest);
        clip.sample(through * clip.duration(), state.looping, &mut child_pose);
        for (sum, bone) in sums.iter_mut().zip(&child_pose) {
            sum.0 += bone.translation * weight;
            sum.1.add(bone.rotation, weight);
            sum.2 += bone.scale * weight;
        }
        total += weight;
    }
    if total <= 0.0 {
        return;
    }
    for (bone, (translation, rotation, scale)) in pose.iter_mut().zip(sums) {
        bone.translation = translation / total;
        bone.rotation = rotation.mean();
        bone.scale = scale / total;
    }
}

/// How far a state's clips moved their root along the ground and turned
/// about Y going from `from` to `to` through it.
fn state_travel(
    state: &GraphState,
    values: &[f32],
    graph: &AnimationGraph,
    clips: &GraphClips,
    root: usize,
    from: f32,
    to: f32,
) -> (Vec3, f32) {
    let travel = |clip: &Clip| {
        let length = clip.duration();
        super::root_travel(clip, root, from * length, to * length, state.looping)
    };
    let Some(tree) = &state.tree else {
        return clips.get(&state.clip).map_or((Vec3::ZERO, 0.0), |clip| travel(clip));
    };
    let mut sum = (Vec3::ZERO, 0.0);
    for (child, weight) in tree.children.iter().zip(tree_weights(tree, values, graph)) {
        let Some(clip) = clips.get(&child.clip).filter(|_| weight > 0.0) else { continue };
        let (moved, turned) = travel(clip);
        sum.0 += moved * weight;
        sum.1 += turned * weight;
    }
    sum
}

/// How much each child of a tree counts where its parameters stand now,
/// adding to 1.
pub fn tree_weights(tree: &BlendTree, values: &[f32], graph: &AnimationGraph) -> Vec<f32> {
    let value = |name: &str| graph.parameter(name).and_then(|parameter| values.get(parameter).copied()).unwrap_or(0.0);
    let at = Vec2::new(value(&tree.x), value(&tree.y));
    let places: Vec<Vec2> = tree.children.iter().map(|child| Vec2::new(child.x, child.y)).collect();
    match tree.kind {
        TreeKind::Line => line_weights(&places.iter().map(|place| place.x).collect::<Vec<_>>(), at.x),
        TreeKind::Plane => plane_weights(&places, at),
    }
}

/// Along a line: the two children either side of `at`, by how near each
/// is; the end one past either end.
fn line_weights(places: &[f32], at: f32) -> Vec<f32> {
    let mut weights = vec![0.0; places.len()];
    let mut order: Vec<usize> = (0..places.len()).collect();
    order.sort_by(|&a, &b| places[a].total_cmp(&places[b]));
    let (Some(&first), Some(&last)) = (order.first(), order.last()) else { return weights };
    if at <= places[first] {
        weights[first] = 1.0;
        return weights;
    }
    if at >= places[last] {
        weights[last] = 1.0;
        return weights;
    }
    for pair in order.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if at >= places[a] && at <= places[b] {
            let span = places[b] - places[a];
            let along = if span > 0.0 { (at - places[a]) / span } else { 0.0 };
            weights[a] = 1.0 - along;
            weights[b] = along;
            break;
        }
    }
    weights
}

/// Across a plane: each child by how far `at` is from it towards each other
/// child, the nearest counting most and one on `at` counting alone
/// (gradient band interpolation).
fn plane_weights(places: &[Vec2], at: Vec2) -> Vec<f32> {
    let mut weights: Vec<f32> = places
        .iter()
        .enumerate()
        .map(|(i, &from)| {
            places
                .iter()
                .enumerate()
                .filter(|&(j, _)| j != i)
                .map(|(_, &to)| {
                    let span = to - from;
                    let length = span.length_squared();
                    if length <= 1e-8 { 1.0 } else { 1.0 - (at - from).dot(span) / length }
                })
                .fold(1.0f32, f32::min)
                .max(0.0)
        })
        .collect();
    let total: f32 = weights.iter().sum();
    if total > 0.0 {
        weights.iter_mut().for_each(|weight| *weight /= total);
    } else if let Some(nearest) =
        (0..places.len()).min_by(|&a, &b| places[a].distance_squared(at).total_cmp(&places[b].distance_squared(at)))
    {
        weights[nearest] = 1.0;
    }
    weights
}

fn blend(now: BonePose, to: BonePose, weight: f32) -> BonePose {
    if weight <= 0.0 {
        return now;
    }
    BonePose {
        translation: now.translation.lerp(to.translation, weight),
        rotation: now.rotation.slerp(to.rotation, weight).normalize(),
        scale: now.scale.lerp(to.scale, weight),
    }
}

/// Rotations averaged by weight, each turned to the same side as the first.
mod rotation_sum {
    use voxear_core::math::{Quat, Vec4};

    #[derive(Clone, Copy, Debug, Default)]
    pub struct Sum {
        first: Option<Quat>,
        sum: Vec4,
    }

    impl Sum {
        pub fn add(&mut self, rotation: Quat, weight: f32) {
            let first = *self.first.get_or_insert(rotation);
            let rotation = if first.dot(rotation) < 0.0 { -rotation } else { rotation };
            self.sum += Vec4::from(rotation) * weight;
        }

        pub fn mean(&self) -> Quat {
            match self.sum.length_squared() > 1e-12 {
                true => Quat::from_vec4(self.sum).normalize(),
                false => Quat::IDENTITY,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::graph::{Condition, GraphLayer, GraphParameter, Test, Transition, TreeChild};
    use voxear_render::{Bone, CLIP_RATE};

    /// A clip of two bones each moving along X from 0 to `to` over a second.
    fn slide(to: f32) -> Arc<Clip> {
        let frames = CLIP_RATE as usize + 1;
        let poses = (0..frames)
            .flat_map(|frame| {
                let pose =
                    BonePose { translation: Vec3::X * to * frame as f32 / (frames - 1) as f32, ..Default::default() };
                [pose, pose]
            })
            .collect();
        Arc::new(Clip { name: format!("slide {to}"), frames, poses, glow: Vec::new(), shapes: Vec::new() })
    }

    fn clips() -> GraphClips {
        [("near", slide(1.0)), ("far", slide(3.0))].into_iter().map(|(name, clip)| (name.to_string(), clip)).collect()
    }

    fn graph() -> AnimationGraph {
        let speed = GraphParameter { name: "Speed".into(), ..Default::default() };
        let go = GraphParameter { name: "Go".into(), kind: ParameterKind::Trigger, ..Default::default() };
        let tree = BlendTree {
            x: "Speed".into(),
            children: vec![
                TreeChild { clip: "near".into(), x: 0.0, ..Default::default() },
                TreeChild { clip: "far".into(), x: 2.0, ..Default::default() },
            ],
            ..Default::default()
        };
        let to_far = Transition {
            to: "Far".into(),
            blend: 0.1,
            conditions: vec![Condition { parameter: "Go".into(), ..Default::default() }],
            ..Default::default()
        };
        let back = Transition { to: "Moving".into(), exit_time: 1.0, ..Default::default() };
        let states = vec![
            GraphState { name: "Moving".into(), tree: Some(tree), transitions: vec![to_far], ..Default::default() },
            GraphState {
                name: "Far".into(),
                clip: "far".into(),
                looping: false,
                transitions: vec![back],
                ..Default::default()
            },
        ];
        AnimationGraph { parameters: vec![speed, go], layers: vec![GraphLayer { states, ..Default::default() }] }
    }

    #[test]
    fn a_line_tree_weighs_the_two_children_either_side() {
        assert_eq!(line_weights(&[0.0, 2.0, 4.0], 1.0), [0.5, 0.5, 0.0]);
        assert_eq!(line_weights(&[4.0, 0.0, 2.0], 3.0), [0.5, 0.0, 0.5], "in any order");
        assert_eq!(line_weights(&[0.0, 2.0], -1.0), [1.0, 0.0]);
        assert_eq!(line_weights(&[0.0, 2.0], 9.0), [0.0, 1.0]);
    }

    #[test]
    fn a_plane_tree_weighs_a_child_alone_on_it_and_all_adding_to_one() {
        let places = [Vec2::ZERO, Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y];
        let on = plane_weights(&places, Vec2::X);
        assert!((on[1] - 1.0).abs() < 1e-5, "{on:?}");
        let between = plane_weights(&places, Vec2::new(0.5, 0.5));
        assert!((between.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        assert!(between[1] > 0.1 && between[2] > 0.1 && between[3] < 1e-5, "{between:?}");
    }

    #[test]
    fn a_tree_blends_its_clips_in_step_by_its_parameter() {
        let (graph, clips) = (graph(), clips());
        let mut play = GraphPlay::start(&graph);
        let values = [1.0, 0.0];
        play.advance(&graph, &values, &clips, None, 0.5);
        assert!((play.layers[0].through - 0.5).abs() < 1e-5, "both clips a second long");
        let mut pose = vec![BonePose::default()];
        play.pose(&graph, &values, &clips, &masks_of(&graph), 0.0, &mut pose);
        // Halfway through both, half of 0.5 and half of 1.5.
        assert!((pose[0].translation.x - 1.0).abs() < 0.02, "{:?}", pose[0].translation);
    }

    fn masks_of(graph: &AnimationGraph) -> Vec<Vec<f32>> {
        let skeleton = Skeleton { bones: vec![Bone { name: "b".into(), parent: None, rest: BonePose::default() }] };
        masks(graph, &skeleton)
    }

    #[test]
    fn a_trigger_takes_its_transition_once_and_a_state_goes_on_at_its_end() {
        let (graph, clips) = (graph(), clips());
        let mut play = GraphPlay::start(&graph);
        let step = play.advance(&graph, &[0.0, 1.0], &clips, None, 0.1);
        assert_eq!(play.layers[0].state, 1);
        assert_eq!(step.changed, Some(0.1));
        assert_eq!(step.used, [1], "the trigger is used up");
        let step = play.advance(&graph, &[0.0, 0.0], &clips, None, 0.5);
        assert_eq!((play.layers[0].state, step.changed), (1, None), "half way through");
        play.advance(&graph, &[0.0, 0.0], &clips, None, 0.6);
        assert_eq!(play.layers[0].state, 0, "back at its end");
    }

    #[test]
    fn a_layer_over_part_of_the_body_poses_only_that_part_by_its_weight() {
        let (mut graph, clips) = (graph(), clips());
        let mut arms = GraphLayer {
            name: "Arms".into(),
            states: vec![GraphState { name: "Far".into(), clip: "far".into(), ..Default::default() }],
            weight: 0.5,
            ..Default::default()
        };
        graph.layers.push(arms.clone());
        let mut play = GraphPlay::start(&graph);
        play.advance(&graph, &[0.0, 0.0], &clips, None, 0.5);
        let masks = vec![vec![1.0, 1.0], vec![0.0, 1.0]];
        let mut pose = vec![BonePose::default(); 2];
        play.pose(&graph, &[0.0, 0.0], &clips, &masks, 0.0, &mut pose);
        assert!((pose[0].translation.x - 0.5).abs() < 0.02, "the base alone: {:?}", pose[0]);
        assert!((pose[1].translation.x - 1.0).abs() < 0.02, "half of 0.5 and of 1.5: {:?}", pose[1]);
        arms.blending = LayerBlending::Additive;
        graph.layers[1] = arms;
        play.pose(&graph, &[0.0, 0.0], &clips, &masks, 0.0, &mut pose);
        assert!((pose[1].translation.x - 1.25).abs() < 0.02, "0.5 and half of 1.5: {:?}", pose[1]);
    }

    #[test]
    fn a_condition_on_a_number_waits_for_it() {
        let (mut graph, clips) = (graph(), clips());
        graph.layers[0].states[0].transitions[0].conditions =
            vec![Condition { parameter: "Speed".into(), test: Test::Above, value: 1.5 }];
        let mut play = GraphPlay::start(&graph);
        play.advance(&graph, &[1.0, 0.0], &clips, None, 0.1);
        assert_eq!(play.layers[0].state, 0);
        let step = play.advance(&graph, &[2.0, 0.0], &clips, None, 0.1);
        assert_eq!(play.layers[0].state, 1);
        assert!(step.used.is_empty(), "a number is not used up");
    }

    #[test]
    fn root_travel_follows_the_tree_weights() {
        let (graph, clips) = (graph(), clips());
        let mut play = GraphPlay::start(&graph);
        let step = play.advance(&graph, &[2.0, 0.0], &clips, Some(0), 0.5);
        assert!((step.travelled.0.x - 1.5).abs() < 0.05, "{:?}", step.travelled);
    }
}
