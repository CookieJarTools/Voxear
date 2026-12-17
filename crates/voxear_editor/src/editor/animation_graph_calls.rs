//! Animation Graphs and Animators' graphs through the editor's link, as
//! `vox editor call` and `vox mcp` reach them: a graph read whole with what
//! is wrong with it, and written whole; an Animator's parameters and each
//! layer's state read, a parameter or trigger set, and a layer sent to a
//! state.

use serde_json::{Value as Json, json};
use voxear_assets::AssetKind;
use voxear_engine::animation::{AnimationGraph, Animator, AnimatorState, graph_texts};

use super::{
    Editor,
    link_calls::{Called, done},
};
use crate::link::{self, bad, need, need_text, opt_text};

impl Editor {
    /// `animation_graph.get`: the graph as its file has it, what is wrong
    /// with it, and the clips it plays.
    pub(super) fn graph_get(&self, args: &Json) -> Called {
        let (path, graph) = self.graph_arg(args)?;
        let problems = graph.problems();
        let clips = graph.clips();
        done(
            json!({ "asset": path, "graph": serde_json::to_value(&graph).unwrap_or_default(), "problems": problems, "clips": clips }),
        )
    }

    /// `animation_graph.set`: writes the graph whole, as `animation_graph.get`
    /// gives it, and plays it so from the next frame.
    pub(super) fn graph_set(&mut self, args: &Json) -> Called {
        let (path, _) = self.graph_arg(args)?;
        let graph: AnimationGraph =
            serde_json::from_value(need(args, "graph")?.clone()).map_err(|error| bad(format!("`graph`: {error}")))?;
        let problems = graph.problems();
        self.save_graph(&path, &graph, true);
        done(json!({ "asset": path, "problems": problems }))
    }

    /// `animator.get`: an Obj's Animator's graph, its parameters' values and
    /// each layer's state, how far through it and how long in.
    pub(super) fn animator_get(&self, args: &Json) -> Called {
        let entity = self.obj_arg(args)?;
        let world = &self.game.engine.world;
        let animator = world.get::<Animator>(entity).ok_or_else(|| bad("the Obj has no Animator"))?;
        let graph = world.resource::<voxear_engine::animation::Clips>().and_then(|clips| clips.graph(&animator.graph));
        let Some(graph) = graph else {
            return done(json!({ "graph": animator.graph, "clip": animator.clip, "read": false }));
        };
        let values = animator.values(graph);
        let parameters: Vec<Json> = graph
            .parameters
            .iter()
            .zip(values)
            .map(|(parameter, value)| json!({ "name": parameter.name, "kind": parameter.kind.label(), "value": value }))
            .collect();
        let playing = world.get::<AnimatorState>(entity).and_then(|state| state.graph.as_ref());
        let layers: Vec<Json> = graph
            .layers
            .iter()
            .enumerate()
            .map(|(at, layer)| {
                let at = playing.and_then(|(_, play)| play.layers.get(at));
                let state = at.and_then(|at| layer.states.get(at.state)).map(|state| state.name.clone());
                json!({
                    "name": layer.name,
                    "state": state,
                    "through": at.map(|at| at.through),
                    "seconds": at.map(|at| at.seconds),
                })
            })
            .collect();
        done(json!({ "graph": animator.graph, "read": true, "parameters": parameters, "layers": layers }))
    }

    /// `animator.set`, `animator.trigger` and `animator.go_to`: a parameter
    /// set, a trigger set, or a layer sent to a state, on the Obj as it is
    /// now; in Play, the game's.
    pub(super) fn animator_call(&mut self, call: &str, args: &Json) -> Called {
        let entity = self.obj_arg(args)?;
        let world = &mut self.game.engine.world;
        if world.get::<Animator>(entity).is_none() {
            return Err(bad("the Obj has no Animator"));
        }
        let (what, text) = match call {
            "animator.set" => {
                let value = need(args, "value")?;
                let value = match value {
                    Json::Bool(on) => f32::from(u8::from(*on)),
                    _ => value.as_f64().ok_or_else(|| bad("`value` is a number, or true or false"))? as f32,
                };
                (graph_texts::SET, format!("{}\n{value}", need_text(args, "parameter")?))
            }
            "animator.trigger" => (graph_texts::TRIGGER, need_text(args, "parameter")?.to_string()),
            _ => (
                graph_texts::GO_TO,
                format!("{}\n{}", opt_text(args, "layer").unwrap_or_default(), need_text(args, "state")?),
            ),
        };
        match graph_texts::texts(world, entity, what, &text) {
            Some(_) => done(json!({})),
            None => Err(bad("the Animator's graph has no such layer or state, or is not read yet")),
        }
    }

    /// The graph an `asset` argument names, by its path, as its file has it.
    fn graph_arg(&self, args: &Json) -> Result<(String, AnimationGraph), voxear_engine::local_link::LinkError> {
        let (_, path, kind) = link::resolve_project_asset(&self.game, need(args, "asset")?)?;
        if kind != AssetKind::AnimationGraph {
            return Err(bad(format!("{path} is not an Animation Graph")));
        }
        let file = self.game.content.db().mounts().file(&path);
        let text = std::fs::read_to_string(&file).map_err(|error| bad(format!("reading {path}: {error}")))?;
        let graph = toml::from_str(&text).map_err(|error| bad(format!("reading {path}: {error}")))?;
        Ok((path, graph))
    }
}
