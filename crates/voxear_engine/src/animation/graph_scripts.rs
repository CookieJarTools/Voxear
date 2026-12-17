//! An Animator's graph from scripts, through `kind_text` as
//! `ComponentKind::Animator`: its parameters set and read by name, a
//! trigger set, the state each layer is in and how far through it, and a
//! layer sent straight to a state. The C# side is `Animator` in
//! Voxear.Core, whose numbers these are.

use voxear_ecs::{Entity, World};

use super::{Animator, AnimatorState, GraphPlay, clips::Clips};

/// Sets a parameter: the text is its name, a line break and its value.
pub const SET: i32 = 1;
/// Sets a trigger by its name.
pub const TRIGGER: i32 = 2;
/// A parameter's value by its name: as set, or as the graph starts it.
pub const PARAMETER: i32 = 3;
/// A layer's state, by the layer's name or place (none for the first): its
/// name, how far through it, and how many seconds in, a line each.
pub const STATE: i32 = 4;
/// Sends a layer straight to a state: the layer's name or place, a line
/// break and the state's name.
pub const GO_TO: i32 = 5;
/// The graph's parameters, a line each: name, kind and starting value.
pub const PARAMETERS: i32 = 6;
/// The graph's layers' names, a line each.
pub const LAYERS: i32 = 7;
/// A layer's states' names, a line each.
pub const STATES: i32 = 8;

/// Sets what answers `Animator`'s graph calls in scripts.
pub fn register() {
    voxear_scripting::set_kind_values(voxear_scripting::ComponentKind::Animator, values);
    voxear_scripting::set_kind_texts(voxear_scripting::ComponentKind::Animator, texts);
}

fn values(world: &mut World, entity: Entity, what: i32, _written: Option<[f32; 4]>) -> Option<[f32; 4]> {
    let animator = world.get::<Animator>(entity)?;
    match what {
        0 => Some([1.0, 0.0, 0.0, 0.0]),
        _ => Some([animator.parameters.len() as f32, 0.0, 0.0, 0.0]),
    }
}

/// Answers a script's graph call `what` with `text`, as the constants say.
pub fn texts(world: &mut World, entity: Entity, what: i32, text: &str) -> Option<String> {
    let animator = world.get::<Animator>(entity)?.clone();
    let graph = world.resource::<Clips>().and_then(|clips| clips.graph(&animator.graph)).cloned();
    match what {
        SET => {
            let (name, value) = text.split_once('\n')?;
            let value: f32 = value.trim().parse().ok()?;
            world.get_mut::<Animator>(entity)?.parameters.insert(name.to_string(), value);
            Some(String::new())
        }
        TRIGGER => {
            world.get_mut::<Animator>(entity)?.parameters.insert(text.to_string(), 1.0);
            Some(String::new())
        }
        PARAMETER => {
            let set = animator.parameters.get(text).copied();
            let start = graph.as_ref().and_then(|graph| Some(graph.parameters[graph.parameter(text)?].start()));
            Some(set.or(start)?.to_string())
        }
        STATE => {
            let graph = graph?;
            let layer = layer_of(&graph, text)?;
            let state = world.get::<AnimatorState>(entity)?;
            let (_, play) = state.graph.as_ref()?;
            let at = play.layers.get(layer)?;
            let name = &graph.layers[layer].states.get(at.state)?.name;
            Some(format!("{name}\n{}\n{}", at.through, at.seconds))
        }
        GO_TO => {
            let graph = graph?;
            let (layer, state) = text.split_once('\n')?;
            let layer = layer_of(&graph, layer)?;
            let state = graph.layers[layer].state(state)?;
            if world.get::<AnimatorState>(entity).is_none() {
                world.insert(entity, AnimatorState::default());
            }
            let held = world.get_mut::<AnimatorState>(entity)?;
            let fresh = held.graph.as_ref().is_none_or(|(reference, _)| *reference != animator.graph);
            if fresh {
                held.graph = Some((animator.graph.clone(), GraphPlay::start(&graph)));
            }
            let (_, play) = held.graph.as_mut()?;
            play.go_to(&graph, layer, state).then(String::new)
        }
        PARAMETERS => {
            let graph = graph?;
            let lines = graph.parameters.iter().map(|p| format!("{}\t{}\t{}", p.name, p.kind.label(), p.start()));
            Some(lines.collect::<Vec<_>>().join("\n"))
        }
        LAYERS => Some(graph?.layers.iter().map(|layer| layer.name.as_str()).collect::<Vec<_>>().join("\n")),
        STATES => {
            let graph = graph?;
            let layer = layer_of(&graph, text)?;
            Some(graph.layers[layer].states.iter().map(|state| state.name.as_str()).collect::<Vec<_>>().join("\n"))
        }
        _ => None,
    }
}

/// A layer by its name, or its place as a number; the first for none.
fn layer_of(graph: &super::AnimationGraph, text: &str) -> Option<usize> {
    let text = text.trim();
    if text.is_empty() {
        return (!graph.layers.is_empty()).then_some(0);
    }
    if let Ok(place) = text.parse::<usize>() {
        return (place < graph.layers.len()).then_some(place);
    }
    graph.layer(text)
}
