//! Animation Graphs in the Inspector (see `animation_graph_inspector`): saved as they
//! are typed into, shown again when something is added, taken out, moved
//! or picked, and their clip fields filled from the object picker or by
//! clips dropped from the Project panel. Several clips dropped on a blend
//! tree's state become its clips, in a row along its first parameter.

use voxear_engine::animation::AnimationGraph;
use voxear_ui::{DragSource, NodeId};

use super::Editor;
use crate::{
    animation_graph_inspector::{GraphClip, put_clip},
    fields::Pick,
    object_picker::{self, PickFor},
    props,
};

/// What a new graph's file starts with, above its parameters and layers.
const HEADER: &str =
    "# Voxear Animation Graph: state machines an Animator plays, their parameters, layers, states and transitions.\n";

impl Editor {
    /// Writes an Animation Graph, plays it as written from the next frame,
    /// and when `rebuild`, shows it again.
    pub(super) fn save_graph(&mut self, path: &str, graph: &AnimationGraph, rebuild: bool) {
        let text = match toml::to_string(graph) {
            Ok(text) => format!("{HEADER}{text}"),
            Err(error) => return self.notify(&format!("Could not save {path}: {error}")),
        };
        if let Err(error) = std::fs::write(self.game.project.root.join(path), text) {
            return self.notify(&format!("Could not save {path}: {error}"));
        }
        self.files_seen();
        if let Some(guid) = self.game.content.db().guid_of(path) {
            self.game.content.forget_animation_graph(guid);
        }
        if let Some(item) = self.project.item(path).filter(|_| rebuild) {
            self.inspector.show_asset(&mut self.ui, &self.game, &item);
        }
    }

    /// Opens the object picker under `anchor` for a clip of the graph at
    /// `graph`.
    pub(super) fn browse_graph_clip(&mut self, graph: &str, slot: GraphClip, anchor: NodeId) {
        let mut choices = vec![("None".to_string(), Pick::Asset(None))];
        choices.extend(props::model_clips(&self.game));
        let choices = object_picker::decorate(&self.game, choices);
        let target = PickFor::GraphClip { graph: graph.to_string(), slot };
        self.picker.open(&mut self.ui, (target, anchor), "Select Clip", choices, "");
    }

    /// Puts clips dragged from the Project panel in a clip field, or, onto a
    /// blend tree's state, each as a clip of its tree.
    pub(super) fn drop_graph_clip(&mut self, graph: &str, slot: GraphClip, source: &DragSource) {
        let dragged = self.dragged_assets(source);
        let mut clips = Vec::new();
        for choice in &dragged {
            match props::clip_reference(&mut self.game, choice) {
                Some(clip) => clips.push(clip),
                None => return self.notify("Only a clip, or a model file with clips, goes there"),
            }
        }
        let Some(mut read) = self.read_graph(graph) else { return };
        match slot {
            GraphClip::NewChild(..) => clips.into_iter().for_each(|clip| put_clip(&mut read, &slot, clip)),
            _ => match clips.into_iter().next() {
                Some(clip) => put_clip(&mut read, &slot, clip),
                None => return,
            },
        }
        self.save_graph(graph, &read, true);
    }

    /// Puts a clip picked in a clip field of the graph at `graph`, or takes
    /// it out for none, and saves the graph.
    pub(super) fn pick_graph_clip(&mut self, graph: &str, slot: &GraphClip, pick: &Pick) {
        let Pick::Asset(choice) = pick else { return };
        let clip = match choice {
            None => String::new(),
            Some(choice) => match props::clip_reference(&mut self.game, choice) {
                Some(clip) => clip,
                None => return self.notify("Only a clip, or a model file with clips, goes there"),
            },
        };
        let Some(mut read) = self.read_graph(graph) else { return };
        put_clip(&mut read, slot, clip);
        self.save_graph(graph, &read, true);
    }

    /// The graph at `path` as its file has it, or `None` and a note why.
    fn read_graph(&mut self, path: &str) -> Option<AnimationGraph> {
        let text = std::fs::read_to_string(self.game.project.root.join(path)).unwrap_or_default();
        match toml::from_str(&text) {
            Ok(graph) => Some(graph),
            Err(error) => {
                self.notify(&format!("Could not read {path}: {error}"));
                None
            }
        }
    }
}
