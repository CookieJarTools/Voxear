//! An Animation Graph in the Inspector: its parameters, each with its kind
//! and starting value; and its layers, each with the part of the body it
//! poses, how it is laid over the others and its weight, its states (a clip
//! or a blend tree of clips, how fast, whether it loops) and their
//! transitions and conditions, and its transitions from any state. States
//! and parameters named elsewhere in the graph are picked from dropdowns of
//! the graph's own. What is wrong with the graph shows at its top. Typing
//! changes a value as it is; adding, taking out, moving or picking redraws
//! the lists. Clip fields open the object picker, and take clips dropped
//! from the Project panel.

use voxear_engine::animation::{
    AnimationGraph, BlendTree, BodyPart, Condition, GraphLayer, GraphParameter, GraphState, LayerBlending,
    ParameterKind, Test, Transition, TreeChild, TreeKind,
};
use voxear_ui::{DragSource, NodeId, Ui};

use crate::{
    asset_inspector::{Slot, part},
    collection,
    inspector::{number, prop},
    motion_set_inspector::{choice, clip_slot, text, toggle, typed, typed_number},
};

/// A clip field of a graph's: a state's own, one of its tree's children's,
/// or a new child's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GraphClip {
    State(usize, usize),
    Child(usize, usize, usize),
    NewChild(usize, usize),
}

/// What was done to a graph's fields this frame.
pub enum GraphChange {
    /// A value typed: the graph is to be saved as it is shown.
    Typed,
    /// Something added, taken out, moved or picked: saved, and shown again.
    Shape,
    /// A clip field's arrow clicked, under this node.
    Browse(GraphClip, NodeId),
    /// Something dropped onto a clip field.
    Drop(GraphClip, DragSource),
}

/// Where a transition starts: a state of a layer's, or any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum From {
    State(usize, usize),
    Any(usize),
}

/// What a field of the graph's edits.
#[derive(Clone, Copy, Debug)]
enum Field {
    ParameterName(usize),
    ParameterKind(usize),
    ParameterValue(usize),
    LayerName(usize),
    LayerBody(usize),
    LayerBone(usize),
    LayerBlending(usize),
    LayerWeight(usize),
    LayerWeightParameter(usize),
    LayerEntry(usize),
    StateName(usize, usize),
    StateTree(usize, usize),
    StateSpeed(usize, usize),
    StateSpeedParameter(usize, usize),
    StateLooping(usize, usize),
    TreeKind(usize, usize),
    TreeX(usize, usize),
    TreeY(usize, usize),
    ChildX(usize, usize, usize),
    ChildY(usize, usize, usize),
    ChildSpeed(usize, usize, usize),
    TransitionTo(From, usize),
    TransitionBlend(From, usize),
    TransitionExit(From, usize),
    ConditionParameter(From, usize, usize),
    ConditionTest(From, usize, usize),
    ConditionValue(From, usize, usize),
}

/// A list of the graph's, for adding to, taking from and moving in.
#[derive(Clone, Copy, Debug)]
enum List {
    Parameters,
    Layers,
    States(usize),
    Children(usize, usize),
    Transitions(From),
    Conditions(From, usize),
}

/// How a field shows its value.
enum Shown {
    Text,
    Number(f32, f32),
    /// A dropdown of these names; with `none`, its first is none.
    Names(Vec<String>, bool),
    Choice,
    Toggle,
}

/// A graph's fields, and the graph as they show it.
pub struct GraphFields {
    pub graph: AnimationGraph,
    fields: Vec<(NodeId, Shown, Field)>,
    adds: Vec<(NodeId, List)>,
    removes: Vec<(NodeId, List, usize)>,
    lists: Vec<(NodeId, List)>,
    clips: Vec<(Slot, GraphClip)>,
    drops: Vec<(NodeId, GraphClip)>,
}

impl GraphFields {
    /// The fields of `graph` under `root`; `label` names a clip as fields
    /// show it, and `bones` names the bones of the skeleton of the first
    /// clip the graph plays, once read.
    pub fn new(
        ui: &mut Ui,
        root: NodeId,
        graph: AnimationGraph,
        label: &dyn Fn(&str) -> String,
        bones: &dyn Fn(&str) -> Vec<String>,
    ) -> Self {
        let mut fields = Self {
            graph: AnimationGraph::default(),
            fields: Vec::new(),
            adds: Vec::new(),
            removes: Vec::new(),
            lists: Vec::new(),
            clips: Vec::new(),
            drops: Vec::new(),
        };
        let problems = graph.problems();
        if !problems.is_empty() {
            let rows = part(ui, root, "Problems", "warning");
            for problem in &problems {
                let line = ui.add_label(rows, problem);
                ui.add_class(line, "graph-problem");
            }
        }
        let rows = part(ui, root, "Parameters", "sliders");
        let list = fields.list(ui, rows, graph.parameters.len(), "Add Parameter", List::Parameters);
        for (at, parameter) in graph.parameters.iter().enumerate() {
            fields.parameter_row(ui, list, at, parameter);
        }
        let skeleton_bones = graph.clips().first().map(|clip| bones(clip)).unwrap_or_default();
        let rows = part(ui, root, "Layers", "layers");
        let list = fields.list(ui, rows, graph.layers.len(), "Add Layer", List::Layers);
        for (at, layer) in graph.layers.iter().enumerate() {
            fields.layer_row(ui, list, at, layer, &graph, label, &skeleton_bones);
        }
        fields.graph = graph;
        fields
    }

    /// A list under `rows` of `count` items with an add button, its items'
    /// node given back.
    fn list(&mut self, ui: &mut Ui, rows: NodeId, count: usize, add: &str, list: List) -> NodeId {
        let made = collection::collection(ui, rows, count, true, Some(add));
        self.adds.push((made.add.expect("graph lists take items"), list));
        self.lists.push((made.items, list));
        made.items
    }

    /// An item of a list, its body given back.
    fn item(&mut self, ui: &mut Ui, items: NodeId, at: usize, list: List) -> NodeId {
        let item = collection::item(ui, items, at, true);
        self.removes.push((item.remove.expect("graph items can be taken out"), list, at));
        item.body
    }

    fn text(&mut self, ui: &mut Ui, rows: NodeId, label: &str, value: &str, field: Field) {
        let node = text(ui, rows, label, value);
        self.fields.push((node, Shown::Text, field));
    }

    fn number(&mut self, ui: &mut Ui, rows: NodeId, label: &str, value: f32, range: (f32, f32), field: Field) {
        let node = text(ui, rows, label, &number(value));
        self.fields.push((node, Shown::Number(range.0, range.1), field));
    }

    fn choice(&mut self, ui: &mut Ui, rows: NodeId, label: &str, options: &[&str], at: usize, field: Field) {
        let node = choice(ui, rows, label, options, at);
        self.fields.push((node, Shown::Choice, field));
    }

    fn toggle(&mut self, ui: &mut Ui, rows: NodeId, label: &str, on: bool, field: Field) {
        let node = toggle(ui, rows, label, on);
        self.fields.push((node, Shown::Toggle, field));
    }

    /// A dropdown of `names`, none first when `none`, showing `value`.
    fn names(
        &mut self,
        ui: &mut Ui,
        rows: NodeId,
        label: &str,
        names: Vec<String>,
        none: bool,
        value: &str,
        field: Field,
    ) {
        let options: Vec<String> = none.then(|| "None".to_string()).into_iter().chain(names.iter().cloned()).collect();
        let at = names.iter().position(|name| name == value).map_or(0, |at| at + usize::from(none));
        let shown: Vec<&str> = options.iter().map(String::as_str).collect();
        let node = choice(ui, rows, label, &shown, at);
        self.fields.push((node, Shown::Names(names, none), field));
    }

    fn clip(
        &mut self,
        ui: &mut Ui,
        rows: NodeId,
        label: &str,
        clip: &str,
        show: &dyn Fn(&str) -> String,
        slot: GraphClip,
    ) {
        let field = clip_slot(ui, rows, label, clip, show);
        self.clips.push((field, slot));
    }

    fn parameter_row(&mut self, ui: &mut Ui, items: NodeId, at: usize, parameter: &GraphParameter) {
        let rows = self.item(ui, items, at, List::Parameters);
        self.text(ui, rows, "Name", &parameter.name, Field::ParameterName(at));
        let kinds = ParameterKind::ALL.map(ParameterKind::label);
        let kind = ParameterKind::ALL.iter().position(|&k| k == parameter.kind).unwrap_or(0);
        self.choice(ui, rows, "Kind", &kinds, kind, Field::ParameterKind(at));
        match parameter.kind {
            ParameterKind::Number => {
                self.number(ui, rows, "Value", parameter.value, (-1e6, 1e6), Field::ParameterValue(at))
            }
            ParameterKind::Switch => self.toggle(ui, rows, "On", parameter.value != 0.0, Field::ParameterValue(at)),
            ParameterKind::Trigger => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn layer_row(
        &mut self,
        ui: &mut Ui,
        items: NodeId,
        at: usize,
        layer: &GraphLayer,
        graph: &AnimationGraph,
        label: &dyn Fn(&str) -> String,
        bones: &[String],
    ) {
        let rows = self.item(ui, items, at, List::Layers);
        let numbers = numbers_of(graph);
        let states: Vec<String> = layer.states.iter().map(|state| state.name.clone()).collect();
        self.text(ui, rows, "Name", &layer.name, Field::LayerName(at));
        if at > 0 {
            let parts = BodyPart::ALL.map(BodyPart::label);
            let body = BodyPart::ALL.iter().position(|&b| b == layer.body).unwrap_or(0);
            self.choice(ui, rows, "Body", &parts, body, Field::LayerBody(at));
            if layer.body == BodyPart::Bone {
                self.names(ui, rows, "Bone", bones.to_vec(), true, &layer.bone, Field::LayerBone(at));
            }
            let blendings = LayerBlending::ALL.map(LayerBlending::label);
            let blending = LayerBlending::ALL.iter().position(|&b| b == layer.blending).unwrap_or(0);
            self.choice(ui, rows, "Blending", &blendings, blending, Field::LayerBlending(at));
            self.number(ui, rows, "Weight", layer.weight, (0.0, 1.0), Field::LayerWeight(at));
            let weight_by = &layer.weight_parameter;
            self.names(ui, rows, "Weight From", numbers.clone(), true, weight_by, Field::LayerWeightParameter(at));
        }
        self.names(ui, rows, "Entry", states.clone(), false, &layer.entry, Field::LayerEntry(at));
        let list_rows = prop(ui, rows, "States");
        let list = self.list(ui, list_rows, layer.states.len(), "Add State", List::States(at));
        for (place, state) in layer.states.iter().enumerate() {
            self.state_row(ui, list, at, place, state, graph, &states, label);
        }
        let any_rows = prop(ui, rows, "From Any State");
        self.transitions(ui, any_rows, From::Any(at), &layer.any, graph, &states);
    }

    #[allow(clippy::too_many_arguments)]
    fn state_row(
        &mut self,
        ui: &mut Ui,
        items: NodeId,
        layer: usize,
        at: usize,
        state: &GraphState,
        graph: &AnimationGraph,
        states: &[String],
        label: &dyn Fn(&str) -> String,
    ) {
        let rows = self.item(ui, items, at, List::States(layer));
        let numbers = numbers_of(graph);
        self.text(ui, rows, "Name", &state.name, Field::StateName(layer, at));
        self.toggle(ui, rows, "Blend Tree", state.tree.is_some(), Field::StateTree(layer, at));
        match &state.tree {
            None => self.clip(ui, rows, "Clip", &state.clip, label, GraphClip::State(layer, at)),
            Some(tree) => self.tree_rows(ui, rows, layer, at, tree, &numbers, label),
        }
        self.number(ui, rows, "Speed", state.speed, (-10.0, 10.0), Field::StateSpeed(layer, at));
        let speed_by = &state.speed_parameter;
        self.names(ui, rows, "Speed From", numbers, true, speed_by, Field::StateSpeedParameter(layer, at));
        self.toggle(ui, rows, "Loop", state.looping, Field::StateLooping(layer, at));
        let transitions = prop(ui, rows, "Transitions");
        self.transitions(ui, transitions, From::State(layer, at), &state.transitions, graph, states);
        ui.accept_drops(rows, true);
        if state.tree.is_some() {
            self.drops.push((rows, GraphClip::NewChild(layer, at)));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn tree_rows(
        &mut self,
        ui: &mut Ui,
        rows: NodeId,
        layer: usize,
        state: usize,
        tree: &BlendTree,
        numbers: &[String],
        label: &dyn Fn(&str) -> String,
    ) {
        let kinds = TreeKind::ALL.map(TreeKind::label);
        let kind = TreeKind::ALL.iter().position(|&k| k == tree.kind).unwrap_or(0);
        self.choice(ui, rows, "Tree", &kinds, kind, Field::TreeKind(layer, state));
        self.names(ui, rows, "Parameter X", numbers.to_vec(), true, &tree.x, Field::TreeX(layer, state));
        if tree.kind == TreeKind::Plane {
            self.names(ui, rows, "Parameter Y", numbers.to_vec(), true, &tree.y, Field::TreeY(layer, state));
        }
        let children = prop(ui, rows, "Clips");
        let list = self.list(ui, children, tree.children.len(), "Add Clip", List::Children(layer, state));
        for (at, child) in tree.children.iter().enumerate() {
            let rows = self.item(ui, list, at, List::Children(layer, state));
            self.clip(ui, rows, "Clip", &child.clip, label, GraphClip::Child(layer, state, at));
            self.number(ui, rows, "X", child.x, (-1e6, 1e6), Field::ChildX(layer, state, at));
            if tree.kind == TreeKind::Plane {
                self.number(ui, rows, "Y", child.y, (-1e6, 1e6), Field::ChildY(layer, state, at));
            }
            self.number(ui, rows, "Speed", child.speed, (0.01, 10.0), Field::ChildSpeed(layer, state, at));
        }
    }

    fn transitions(
        &mut self,
        ui: &mut Ui,
        rows: NodeId,
        from: From,
        transitions: &[Transition],
        graph: &AnimationGraph,
        states: &[String],
    ) {
        let list = self.list(ui, rows, transitions.len(), "Add Transition", List::Transitions(from));
        let parameters: Vec<String> = graph.parameters.iter().map(|p| p.name.clone()).collect();
        for (at, transition) in transitions.iter().enumerate() {
            let rows = self.item(ui, list, at, List::Transitions(from));
            self.names(ui, rows, "To", states.to_vec(), false, &transition.to, Field::TransitionTo(from, at));
            self.number(ui, rows, "Blend Time", transition.blend, (0.0, 5.0), Field::TransitionBlend(from, at));
            self.number(ui, rows, "Exit Time", transition.exit_time, (0.0, 100.0), Field::TransitionExit(from, at));
            let when = prop(ui, rows, "Conditions");
            let conditions = transition.conditions.len();
            let list = self.list(ui, when, conditions, "Add Condition", List::Conditions(from, at));
            for (place, condition) in transition.conditions.iter().enumerate() {
                let rows = self.item(ui, list, place, List::Conditions(from, at));
                let field = Field::ConditionParameter(from, at, place);
                self.names(ui, rows, "Parameter", parameters.clone(), false, &condition.parameter, field);
                let tests = Test::ALL.map(Test::label);
                let test = Test::ALL.iter().position(|&t| t == condition.test).unwrap_or(0);
                self.choice(ui, rows, "Test", &tests, test, Field::ConditionTest(from, at, place));
                if matches!(condition.test, Test::Above | Test::Below) {
                    let field = Field::ConditionValue(from, at, place);
                    self.number(ui, rows, "Value", condition.value, (-1e6, 1e6), field);
                }
            }
        }
    }

    /// What was done this frame, the graph changed to match.
    pub fn update(&mut self, ui: &mut Ui) -> Option<GraphChange> {
        for &(add, list) in &self.adds {
            if ui.clicked(add) {
                add_to(&mut self.graph, list);
                return Some(GraphChange::Shape);
            }
        }
        for &(remove, list, at) in &self.removes {
            if ui.clicked(remove) {
                take_from(&mut self.graph, list, at);
                return Some(GraphChange::Shape);
            }
        }
        for &(items, list) in &self.lists {
            if let Some((from, to)) = collection::moved(ui, items) {
                move_in(&mut self.graph, list, from, to);
                return Some(GraphChange::Shape);
            }
        }
        for (field, slot) in &self.clips {
            if let Some(source) = ui.dropped_onto(field.field) {
                return Some(GraphChange::Drop(slot.clone(), source));
            }
            if ui.clicked(field.arrow) || ui.clicked(field.field) {
                return Some(GraphChange::Browse(slot.clone(), field.field));
            }
        }
        for (rows, slot) in &self.drops {
            if let Some(source) = ui.dropped_onto(*rows) {
                return Some(GraphChange::Drop(slot.clone(), source));
            }
        }
        for (node, shown, field) in &self.fields {
            let node = *node;
            let change = match shown {
                Shown::Text => {
                    let Some(shown) = text_of(&mut self.graph, *field) else { continue };
                    typed(ui, node, &shown).map(|text| {
                        set_text(&mut self.graph, *field, text);
                        GraphChange::Typed
                    })
                }
                Shown::Number(low, high) => {
                    let Some(shown) = number_of(&mut self.graph, *field) else { continue };
                    typed_number(ui, node, shown, *low, *high).map(|value| {
                        set_number(&mut self.graph, *field, value);
                        GraphChange::Typed
                    })
                }
                Shown::Toggle => ui.changed(node).then(|| {
                    set_number(&mut self.graph, *field, if ui.is_checked(node) { 1.0 } else { 0.0 });
                    GraphChange::Shape
                }),
                Shown::Choice => ui.changed(node).then(|| {
                    set_number(&mut self.graph, *field, ui.selected_option(node) as f32);
                    GraphChange::Shape
                }),
                Shown::Names(names, none) => ui.changed(node).then(|| {
                    let picked = ui.selected_option(node);
                    let name = match none {
                        true => picked.checked_sub(1).and_then(|at| names.get(at)),
                        false => names.get(picked),
                    };
                    set_text(&mut self.graph, *field, name.cloned().unwrap_or_default());
                    GraphChange::Shape
                }),
            };
            if change.is_some() {
                return change;
            }
        }
        None
    }
}

/// The graph's number parameters' names, as speeds, weights and trees pick.
fn numbers_of(graph: &AnimationGraph) -> Vec<String> {
    let numbers = graph.parameters.iter().filter(|parameter| parameter.kind == ParameterKind::Number);
    numbers.map(|parameter| parameter.name.clone()).collect()
}

fn layer(graph: &mut AnimationGraph, at: usize) -> Option<&mut GraphLayer> {
    graph.layers.get_mut(at)
}

fn state(graph: &mut AnimationGraph, layer: usize, at: usize) -> Option<&mut GraphState> {
    graph.layers.get_mut(layer)?.states.get_mut(at)
}

fn tree(graph: &mut AnimationGraph, layer: usize, at: usize) -> Option<&mut BlendTree> {
    state(graph, layer, at)?.tree.as_mut()
}

fn transitions(graph: &mut AnimationGraph, from: From) -> Option<&mut Vec<Transition>> {
    match from {
        From::State(layer, at) => Some(&mut state(graph, layer, at)?.transitions),
        From::Any(layer) => Some(&mut graph.layers.get_mut(layer)?.any),
    }
}

fn condition(graph: &mut AnimationGraph, from: From, at: usize, place: usize) -> Option<&mut Condition> {
    transitions(graph, from)?.get_mut(at)?.conditions.get_mut(place)
}

/// The text a text field of the graph's shows.
fn text_of(graph: &mut AnimationGraph, field: Field) -> Option<String> {
    Some(match field {
        Field::ParameterName(at) => graph.parameters.get(at)?.name.clone(),
        Field::LayerName(at) => layer(graph, at)?.name.clone(),
        Field::StateName(layer, at) => state(graph, layer, at)?.name.clone(),
        _ => return None,
    })
}

/// The number a number field of the graph's shows.
fn number_of(graph: &mut AnimationGraph, field: Field) -> Option<f32> {
    Some(match field {
        Field::ParameterValue(at) => graph.parameters.get(at)?.value,
        Field::LayerWeight(at) => layer(graph, at)?.weight,
        Field::StateSpeed(layer, at) => state(graph, layer, at)?.speed,
        Field::ChildX(layer, at, child) => tree(graph, layer, at)?.children.get(child)?.x,
        Field::ChildY(layer, at, child) => tree(graph, layer, at)?.children.get(child)?.y,
        Field::ChildSpeed(layer, at, child) => tree(graph, layer, at)?.children.get(child)?.speed,
        Field::TransitionBlend(from, at) => transitions(graph, from)?.get(at)?.blend,
        Field::TransitionExit(from, at) => transitions(graph, from)?.get(at)?.exit_time,
        Field::ConditionValue(from, at, place) => condition(graph, from, at, place)?.value,
        _ => return None,
    })
}

/// Sets a name, or a name picked, keeping what names the old name naming
/// the new.
fn set_text(graph: &mut AnimationGraph, field: Field, text: String) {
    match field {
        Field::ParameterName(at) => {
            let Some(old) = graph.parameters.get(at).map(|parameter| parameter.name.clone()) else { return };
            rename_parameter(graph, &old, &text);
            graph.parameters[at].name = text;
        }
        Field::LayerName(at) => {
            if let Some(layer) = layer(graph, at) {
                layer.name = text;
            }
        }
        Field::StateName(at, place) => {
            let Some(layer) = layer(graph, at) else { return };
            let Some(old) = layer.states.get(place).map(|state| state.name.clone()) else { return };
            rename_state(layer, &old, &text);
            layer.states[place].name = text;
        }
        Field::LayerBone(at) => {
            if let Some(layer) = layer(graph, at) {
                layer.bone = text;
            }
        }
        Field::LayerWeightParameter(at) => {
            if let Some(layer) = layer(graph, at) {
                layer.weight_parameter = text;
            }
        }
        Field::LayerEntry(at) => {
            if let Some(layer) = layer(graph, at) {
                layer.entry = text;
            }
        }
        Field::StateSpeedParameter(layer, at) => {
            if let Some(state) = state(graph, layer, at) {
                state.speed_parameter = text;
            }
        }
        Field::TreeX(layer, at) => {
            if let Some(tree) = tree(graph, layer, at) {
                tree.x = text;
            }
        }
        Field::TreeY(layer, at) => {
            if let Some(tree) = tree(graph, layer, at) {
                tree.y = text;
            }
        }
        Field::TransitionTo(from, at) => {
            if let Some(transition) = transitions(graph, from).and_then(|all| all.get_mut(at)) {
                transition.to = text;
            }
        }
        Field::ConditionParameter(from, at, place) => {
            let kind = graph.parameter(&text).map(|p| graph.parameters[p].kind);
            if let Some(condition) = condition(graph, from, at, place) {
                condition.parameter = text;
                // A number is tested against a value; a switch or trigger on or off.
                condition.test = match (kind, condition.test) {
                    (Some(ParameterKind::Number), Test::On | Test::Off) => Test::Above,
                    (Some(ParameterKind::Switch | ParameterKind::Trigger), Test::Above | Test::Below) => Test::On,
                    (_, test) => test,
                };
            }
        }
        _ => {}
    }
}

/// Sets a number, a switch (1 for on) or a choice (by its place).
fn set_number(graph: &mut AnimationGraph, field: Field, value: f32) {
    let place = value as usize;
    match field {
        Field::ParameterKind(at) => {
            if let Some(parameter) = graph.parameters.get_mut(at) {
                parameter.kind = ParameterKind::ALL.get(place).copied().unwrap_or_default();
            }
        }
        Field::ParameterValue(at) => {
            if let Some(parameter) = graph.parameters.get_mut(at) {
                parameter.value = value;
            }
        }
        Field::LayerBody(at) => {
            if let Some(layer) = layer(graph, at) {
                layer.body = BodyPart::ALL.get(place).copied().unwrap_or_default();
            }
        }
        Field::LayerBlending(at) => {
            if let Some(layer) = layer(graph, at) {
                layer.blending = LayerBlending::ALL.get(place).copied().unwrap_or_default();
            }
        }
        Field::LayerWeight(at) => {
            if let Some(layer) = layer(graph, at) {
                layer.weight = value;
            }
        }
        Field::StateTree(layer, at) => {
            if let Some(state) = state(graph, layer, at) {
                state.tree = match value != 0.0 {
                    true => {
                        let first = (!state.clip.is_empty())
                            .then(|| TreeChild { clip: state.clip.clone(), ..Default::default() });
                        Some(BlendTree { children: first.into_iter().collect(), ..Default::default() })
                    }
                    false => None,
                };
            }
        }
        Field::StateSpeed(layer, at) => {
            if let Some(state) = state(graph, layer, at) {
                state.speed = value;
            }
        }
        Field::StateLooping(layer, at) => {
            if let Some(state) = state(graph, layer, at) {
                state.looping = value != 0.0;
            }
        }
        Field::TreeKind(layer, at) => {
            if let Some(tree) = tree(graph, layer, at) {
                tree.kind = TreeKind::ALL.get(place).copied().unwrap_or_default();
            }
        }
        Field::ChildX(layer, at, child) | Field::ChildY(layer, at, child) | Field::ChildSpeed(layer, at, child) => {
            let Some(child_of) = tree(graph, layer, at).and_then(|tree| tree.children.get_mut(child)) else { return };
            match field {
                Field::ChildX(..) => child_of.x = value,
                Field::ChildY(..) => child_of.y = value,
                _ => child_of.speed = value,
            }
        }
        Field::TransitionBlend(from, at) | Field::TransitionExit(from, at) => {
            let Some(transition) = transitions(graph, from).and_then(|all| all.get_mut(at)) else { return };
            match field {
                Field::TransitionBlend(..) => transition.blend = value,
                _ => transition.exit_time = value,
            }
        }
        Field::ConditionTest(from, at, place_of) => {
            if let Some(condition) = condition(graph, from, at, place_of) {
                condition.test = Test::ALL.get(place).copied().unwrap_or_default();
            }
        }
        Field::ConditionValue(from, at, place_of) => {
            if let Some(condition) = condition(graph, from, at, place_of) {
                condition.value = value;
            }
        }
        _ => {}
    }
}

/// Every name of parameter `old` in the graph made `new`.
fn rename_parameter(graph: &mut AnimationGraph, old: &str, new: &str) {
    let rename = |name: &mut String| {
        if name == old {
            *name = new.to_string();
        }
    };
    for layer in &mut graph.layers {
        rename(&mut layer.weight_parameter);
        let from_states = layer.states.iter_mut().flat_map(|state| {
            rename(&mut state.speed_parameter);
            if let Some(tree) = &mut state.tree {
                rename(&mut tree.x);
                rename(&mut tree.y);
            }
            state.transitions.iter_mut()
        });
        let all: Vec<&mut Transition> = from_states.collect();
        for transition in all.into_iter().chain(layer.any.iter_mut()) {
            transition.conditions.iter_mut().for_each(|condition| rename(&mut condition.parameter));
        }
    }
}

/// Every name of state `old` in a layer made `new`.
fn rename_state(layer: &mut GraphLayer, old: &str, new: &str) {
    if layer.entry == old {
        layer.entry = new.to_string();
    }
    let from_states = layer.states.iter_mut().flat_map(|state| state.transitions.iter_mut());
    let all: Vec<&mut Transition> = from_states.collect();
    for transition in all.into_iter().chain(layer.any.iter_mut()) {
        if transition.to == old {
            transition.to = new.to_string();
        }
    }
}

/// Adds a new item to a list, named so as to differ from the rest.
fn add_to(graph: &mut AnimationGraph, list: List) {
    match list {
        List::Parameters => {
            let name = unused("Parameter", graph.parameters.iter().map(|p| p.name.as_str()));
            graph.parameters.push(GraphParameter { name, ..Default::default() });
        }
        List::Layers => {
            let name = unused("Layer", graph.layers.iter().map(|l| l.name.as_str()));
            let body = if graph.layers.is_empty() { BodyPart::Full } else { BodyPart::Upper };
            graph.layers.push(GraphLayer { name, body, ..Default::default() });
        }
        List::States(at) => {
            let Some(layer) = layer(graph, at) else { return };
            let name = unused("State", layer.states.iter().map(|s| s.name.as_str()));
            if layer.states.is_empty() {
                layer.entry = name.clone();
            }
            layer.states.push(GraphState { name, ..Default::default() });
        }
        List::Children(layer, at) => {
            if let Some(tree) = tree(graph, layer, at) {
                let x = tree.children.last().map_or(0.0, |child| child.x + 1.0);
                tree.children.push(TreeChild { x, ..Default::default() });
            }
        }
        List::Transitions(from) => {
            let (layer_at, skip) = match from {
                From::State(layer, at) => (layer, Some(at)),
                From::Any(layer) => (layer, None),
            };
            let Some(layer) = graph.layers.get(layer_at) else { return };
            let other = layer.states.iter().enumerate().find(|(at, _)| Some(*at) != skip);
            let to = other.map(|(_, state)| state.name.clone()).unwrap_or_default();
            if let Some(all) = transitions(graph, from) {
                all.push(Transition { to, ..Default::default() });
            }
        }
        List::Conditions(from, at) => {
            let parameter = graph.parameters.first().map(|p| (p.name.clone(), p.kind));
            let Some(transition) = transitions(graph, from).and_then(|all| all.get_mut(at)) else { return };
            let (parameter, kind) = parameter.unwrap_or_default();
            let test = if kind == ParameterKind::Number { Test::Above } else { Test::On };
            transition.conditions.push(Condition { parameter, test, value: 0.0 });
        }
    }
}

fn take_from(graph: &mut AnimationGraph, list: List, at: usize) {
    fn take<T>(items: Option<&mut Vec<T>>, at: usize) {
        if let Some(items) = items.filter(|items| at < items.len()) {
            items.remove(at);
        }
    }
    match list {
        List::Parameters => take(Some(&mut graph.parameters), at),
        List::Layers => take(Some(&mut graph.layers), at),
        List::States(layer_at) => take(layer(graph, layer_at).map(|layer| &mut layer.states), at),
        List::Children(layer, state) => take(tree(graph, layer, state).map(|tree| &mut tree.children), at),
        List::Transitions(from) => take(transitions(graph, from), at),
        List::Conditions(from, transition) => {
            let conditions =
                transitions(graph, from).and_then(|all| all.get_mut(transition)).map(|t| &mut t.conditions);
            take(conditions, at);
        }
    }
}

fn move_in(graph: &mut AnimationGraph, list: List, from_at: usize, to: usize) {
    fn shift<T>(items: Option<&mut Vec<T>>, from: usize, to: usize) {
        if let Some(items) = items.filter(|items| from < items.len() && to < items.len()) {
            let item = items.remove(from);
            items.insert(to, item);
        }
    }
    match list {
        List::Parameters => shift(Some(&mut graph.parameters), from_at, to),
        List::Layers => shift(Some(&mut graph.layers), from_at, to),
        List::States(layer_at) => shift(layer(graph, layer_at).map(|layer| &mut layer.states), from_at, to),
        List::Children(layer, state) => shift(tree(graph, layer, state).map(|tree| &mut tree.children), from_at, to),
        List::Transitions(from) => shift(transitions(graph, from), from_at, to),
        List::Conditions(from, transition) => {
            let conditions =
                transitions(graph, from).and_then(|all| all.get_mut(transition)).map(|t| &mut t.conditions);
            shift(conditions, from_at, to);
        }
    }
}

/// `base`, or `base 2` and on, whichever `taken` does not have.
fn unused<'a>(base: &str, taken: impl Iterator<Item = &'a str> + Clone) -> String {
    (1..)
        .map(|n| if n == 1 { base.to_string() } else { format!("{base} {n}") })
        .find(|name| !taken.clone().any(|taken| taken == name))
        .expect("some name is free")
}

/// Puts a clip in a clip field of `graph`'s, or takes it out for none.
pub fn put_clip(graph: &mut AnimationGraph, slot: &GraphClip, clip: String) {
    match *slot {
        GraphClip::State(layer, at) => {
            if let Some(state) = state(graph, layer, at) {
                state.clip = clip;
            }
        }
        GraphClip::Child(layer, at, child) => {
            let Some(tree) = tree(graph, layer, at) else { return };
            match clip.is_empty() {
                true if child < tree.children.len() => drop(tree.children.remove(child)),
                _ => {
                    if let Some(entry) = tree.children.get_mut(child) {
                        entry.clip = clip;
                    }
                }
            }
        }
        GraphClip::NewChild(layer, at) => {
            let Some(tree) = tree(graph, layer, at).filter(|_| !clip.is_empty()) else { return };
            let x = tree.children.last().map_or(0.0, |child| child.x + 1.0);
            tree.children.push(TreeChild { clip, x, ..Default::default() });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph() -> AnimationGraph {
        let mut graph = AnimationGraph::of_clip("Models/A.glb#clip:Idle");
        graph.parameters.push(GraphParameter { name: "Speed".into(), ..Default::default() });
        add_to(&mut graph, List::States(0));
        add_to(&mut graph, List::Transitions(From::State(0, 0)));
        add_to(&mut graph, List::Conditions(From::State(0, 0), 0));
        graph
    }

    #[test]
    fn new_items_take_free_names_and_sensible_choices() {
        let graph = graph();
        let layer = &graph.layers[0];
        assert_eq!(layer.states[1].name, "State");
        assert_eq!(layer.states[0].transitions[0].to, "State", "to the other state");
        let condition = &layer.states[0].transitions[0].conditions[0];
        assert_eq!(
            (condition.parameter.as_str(), condition.test),
            ("Speed", Test::Above),
            "a number is held against a value"
        );
        assert!(graph.problems().is_empty(), "{:?}", graph.problems());
    }

    #[test]
    fn renaming_a_state_or_parameter_renames_what_names_it() {
        let mut graph = graph();
        set_text(&mut graph, Field::StateName(0, 1), "Walking".into());
        set_text(&mut graph, Field::ParameterName(0), "Pace".into());
        let layer = &graph.layers[0];
        assert_eq!(layer.states[0].transitions[0].to, "Walking");
        assert_eq!(layer.states[0].transitions[0].conditions[0].parameter, "Pace");
        assert!(graph.problems().is_empty(), "{:?}", graph.problems());
    }

    #[test]
    fn a_state_made_a_tree_keeps_its_clip_as_the_first_child_and_clips_fill_it() {
        let mut graph = graph();
        set_number(&mut graph, Field::StateTree(0, 0), 1.0);
        put_clip(&mut graph, &GraphClip::NewChild(0, 0), "Models/A.glb#clip:Walk".into());
        let tree = graph.layers[0].states[0].tree.as_ref().unwrap();
        assert_eq!(tree.children.len(), 2);
        assert_eq!((tree.children[0].clip.as_str(), tree.children[1].x), ("Models/A.glb#clip:Idle", 1.0));
        put_clip(&mut graph, &GraphClip::Child(0, 0, 0), String::new());
        assert_eq!(graph.layers[0].states[0].tree.as_ref().unwrap().children.len(), 1, "none takes it out");
    }
}
