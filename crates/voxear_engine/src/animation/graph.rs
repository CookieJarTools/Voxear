//! Animation Graphs: a `.animgraph` file holds state machines an Animator
//! plays in place of one clip, shared by every character that plays it.
//!
//! Its parameters are the numbers, switches and triggers scripts set. Its
//! layers each play one state at a time, over the whole body or a part of
//! it, the layers after the first laid over those before it or added to
//! them. A state plays a clip, or a blend tree of clips weighed by one
//! parameter along a line or two across a plane. Transitions move a layer
//! from state to state when their conditions hold, settling from the old
//! pose into the new as any change of clip does.
//!
//! ```toml
//! [[parameter]]
//! name = "Speed"
//!
//! [[parameter]]
//! name = "Jump"
//! kind = "trigger"
//!
//! [[layer]]
//! name = "Base"
//! entry = "Moving"
//!
//! [[layer.state]]
//! name = "Moving"
//! [layer.state.tree]
//! x = "Speed"
//! [[layer.state.tree.child]]
//! clip = "…#clip:Idle_Loop"
//! [[layer.state.tree.child]]
//! clip = "…#clip:Walk_Loop"
//! x = 1.5
//! [[layer.state.transition]]
//! to = "Jumping"
//! [[layer.state.transition.when]]
//! parameter = "Jump"
//!
//! [[layer.state]]
//! name = "Jumping"
//! clip = "…#clip:Jump"
//! looping = false
//! [[layer.state.transition]]
//! to = "Moving"
//! exit_time = 1.0
//! ```
//!
//! Clips are referenced as clip assets are (see [`super::clips`]); states
//! and parameters by their names in the same graph, which the editor picks
//! from lists.

use serde::{Deserialize, Serialize};

use super::motion_set::BodyPart;

/// What a reference to a graph's state has after the graph's file, as
/// `Graphs/Guard.animgraph#state:Moving`.
pub const GRAPH_STATE_PART: &str = "state:";

/// State machines an Animator plays: its parameters and its layers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AnimationGraph {
    #[serde(rename = "parameter", skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<GraphParameter>,
    #[serde(rename = "layer", skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<GraphLayer>,
}

impl AnimationGraph {
    /// A graph of one layer playing one clip, for a start.
    pub fn of_clip(clip: &str) -> Self {
        let state = GraphState { name: "Playing".into(), clip: clip.to_string(), ..Default::default() };
        let layer = GraphLayer { entry: state.name.clone(), states: vec![state], ..Default::default() };
        Self { parameters: Vec::new(), layers: vec![layer] }
    }

    /// Every clip the graph plays, by reference, each once.
    pub fn clips(&self) -> Vec<&str> {
        let mut clips: Vec<&str> = self
            .layers
            .iter()
            .flat_map(|layer| &layer.states)
            .flat_map(|state| {
                let tree = state.tree.iter().flat_map(|tree| tree.children.iter().map(|child| child.clip.as_str()));
                std::iter::once(state.clip.as_str()).chain(tree)
            })
            .filter(|clip| !clip.is_empty())
            .collect();
        clips.sort_unstable();
        clips.dedup();
        clips
    }

    /// The parameter named `name`.
    pub fn parameter(&self, name: &str) -> Option<usize> {
        self.parameters.iter().position(|parameter| parameter.name == name)
    }

    /// The layer named `name`.
    pub fn layer(&self, name: &str) -> Option<usize> {
        self.layers.iter().position(|layer| layer.name == name)
    }

    /// Each parameter's value as the graph starts it.
    pub fn starting_values(&self) -> Vec<f32> {
        self.parameters.iter().map(|parameter| parameter.start()).collect()
    }

    /// What is wrong with the graph, each as a sentence: a transition to a
    /// state it does not have, a condition on a parameter it does not have,
    /// a tree weighed by none.
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let named = |name: &str| name.is_empty() || self.parameter(name).is_some();
        for layer in &self.layers {
            if !layer.entry.is_empty() && layer.state(&layer.entry).is_none() {
                problems.push(format!("Layer {} starts in {}, which it does not have.", layer.name, layer.entry));
            }
            if !named(&layer.weight_parameter) {
                problems.push(format!(
                    "Layer {} is weighed by {}, which is not a parameter.",
                    layer.name, layer.weight_parameter
                ));
            }
            let from_any = layer.any.iter().map(|transition| ("any state", transition));
            let from_states = layer
                .states
                .iter()
                .flat_map(|state| state.transitions.iter().map(move |transition| (state.name.as_str(), transition)));
            for (from, transition) in from_any.chain(from_states) {
                if layer.state(&transition.to).is_none() {
                    problems
                        .push(format!("{} in {} goes to {}, which it does not have.", from, layer.name, transition.to));
                }
                for condition in &transition.conditions {
                    if self.parameter(&condition.parameter).is_none() {
                        problems.push(format!(
                            "{} to {} asks for {}, which is not a parameter.",
                            from, transition.to, condition.parameter
                        ));
                    }
                }
            }
            for state in &layer.states {
                if !named(&state.speed_parameter) {
                    problems.push(format!(
                        "{} is sped by {}, which is not a parameter.",
                        state.name, state.speed_parameter
                    ));
                }
                let Some(tree) = &state.tree else { continue };
                if self.parameter(&tree.x).is_none() {
                    problems.push(format!(
                        "{}'s blend tree is weighed by {}, which is not a parameter.",
                        state.name, tree.x
                    ));
                }
                if tree.kind == TreeKind::Plane && self.parameter(&tree.y).is_none() {
                    problems.push(format!(
                        "{}'s blend tree is weighed by {}, which is not a parameter.",
                        state.name, tree.y
                    ));
                }
            }
        }
        problems
    }
}

/// A value scripts set and transitions ask about.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GraphParameter {
    pub name: String,
    pub kind: ParameterKind,
    /// What it starts at: a number, or 1 for a switch on.
    pub value: f32,
}

impl Default for GraphParameter {
    fn default() -> Self {
        Self { name: "Parameter".into(), kind: ParameterKind::Number, value: 0.0 }
    }
}

impl GraphParameter {
    /// What it starts at: a trigger always unset.
    pub fn start(&self) -> f32 {
        match self.kind {
            ParameterKind::Trigger => 0.0,
            _ => self.value,
        }
    }
}

/// What a parameter holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ParameterKind {
    /// Any number, as a speed or an angle.
    #[default]
    Number,
    /// On or off, as being on the ground.
    Switch,
    /// Set once, as a jump, and unset again by the transition it starts.
    Trigger,
}

impl ParameterKind {
    pub const ALL: [Self; 3] = [Self::Number, Self::Switch, Self::Trigger];

    pub fn label(self) -> &'static str {
        match self {
            Self::Number => "Number",
            Self::Switch => "Switch",
            Self::Trigger => "Trigger",
        }
    }
}

/// A state machine over the whole body or a part of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GraphLayer {
    pub name: String,
    /// The part of the body it poses; the first layer always poses all of it.
    pub body: BodyPart,
    /// With `body` a bone: the bone it poses, and every bone under it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bone: String,
    /// How it is laid over the layers before it.
    pub blending: LayerBlending,
    /// How much it counts, from 0 to 1.
    pub weight: f32,
    /// A number parameter its weight follows in place of `weight`; none for none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub weight_parameter: String,
    /// The state it starts in; none for its first.
    pub entry: String,
    #[serde(rename = "state", skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<GraphState>,
    /// Transitions taken from whichever state it is in.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub any: Vec<Transition>,
}

impl Default for GraphLayer {
    fn default() -> Self {
        Self {
            name: "Base".into(),
            body: BodyPart::Full,
            bone: String::new(),
            blending: LayerBlending::Override,
            weight: 1.0,
            weight_parameter: String::new(),
            entry: String::new(),
            states: Vec::new(),
            any: Vec::new(),
        }
    }
}

impl GraphLayer {
    /// The state named `name`.
    pub fn state(&self, name: &str) -> Option<usize> {
        self.states.iter().position(|state| state.name == name)
    }

    /// The state it starts in.
    pub fn entry_state(&self) -> usize {
        self.state(&self.entry).unwrap_or(0)
    }
}

/// How a layer is laid over those before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LayerBlending {
    /// Its pose in place of theirs, by its weight.
    #[default]
    Override,
    /// How its pose differs from its state's first frame, added to theirs,
    /// as a breath or a flinch over any walk.
    Additive,
}

impl LayerBlending {
    pub const ALL: [Self; 2] = [Self::Override, Self::Additive];

    pub fn label(self) -> &'static str {
        match self {
            Self::Override => "Override",
            Self::Additive => "Additive",
        }
    }
}

/// A state of a layer: a clip, or a blend tree of clips.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GraphState {
    pub name: String,
    /// The clip it plays, where it has no tree.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub clip: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tree: Option<BlendTree>,
    /// How fast it plays: 1 as made.
    pub speed: f32,
    /// A number parameter its speed is multiplied by; none for none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub speed_parameter: String,
    /// Going round from the end to the start, or holding the last frame.
    pub looping: bool,
    #[serde(rename = "transition", skip_serializing_if = "Vec::is_empty")]
    pub transitions: Vec<Transition>,
}

impl Default for GraphState {
    fn default() -> Self {
        Self {
            name: "State".into(),
            clip: String::new(),
            tree: None,
            speed: 1.0,
            speed_parameter: String::new(),
            looping: true,
            transitions: Vec::new(),
        }
    }
}

/// Clips weighed by where one or two parameters stand.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BlendTree {
    pub kind: TreeKind,
    /// The parameter along the line, or across the plane.
    pub x: String,
    /// With a plane: the parameter up it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub y: String,
    #[serde(rename = "child", skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<TreeChild>,
}

/// How a blend tree's children are laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TreeKind {
    /// Along one parameter, as an idle, a walk and a run by speed: the two
    /// children either side of it.
    #[default]
    Line,
    /// Across two, as walks in eight directions by sideways and forward
    /// speed: every child weighed by how near it is.
    Plane,
}

impl TreeKind {
    pub const ALL: [Self; 2] = [Self::Line, Self::Plane];

    pub fn label(self) -> &'static str {
        match self {
            Self::Line => "1D",
            Self::Plane => "2D",
        }
    }
}

/// A clip of a blend tree, and where it stands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TreeChild {
    pub clip: String,
    pub x: f32,
    #[serde(skip_serializing_if = "is_zero")]
    pub y: f32,
    /// How fast it plays against the others: 1 as made.
    pub speed: f32,
}

impl Default for TreeChild {
    fn default() -> Self {
        Self { clip: String::new(), x: 0.0, y: 0.0, speed: 1.0 }
    }
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

/// A way from one state to another.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Transition {
    /// The state it goes to.
    pub to: String,
    /// How long, in seconds, the old pose takes to settle into the new.
    pub blend: f32,
    /// How far through the state, from 0 to 1, it has to be first; 0 for
    /// any time. A state that loops is through again each time round.
    pub exit_time: f32,
    /// Conditions that must all hold; none, with an exit time, for going
    /// on at the end.
    #[serde(rename = "when", skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<Condition>,
}

impl Default for Transition {
    fn default() -> Self {
        Self { to: String::new(), blend: 0.2, exit_time: 0.0, conditions: Vec::new() }
    }
}

/// What a parameter has to be.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Condition {
    pub parameter: String,
    pub test: Test,
    /// What a number is held against.
    #[serde(skip_serializing_if = "is_zero")]
    pub value: f32,
}

impl Default for Condition {
    fn default() -> Self {
        Self { parameter: String::new(), test: Test::On, value: 0.0 }
    }
}

impl Condition {
    pub fn holds(&self, value: f32) -> bool {
        match self.test {
            Test::On => value != 0.0,
            Test::Off => value == 0.0,
            Test::Above => value > self.value,
            Test::Below => value < self.value,
        }
    }
}

/// How a condition tests its parameter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Test {
    /// A switch on, or a trigger set.
    #[default]
    On,
    Off,
    /// A number over the condition's value.
    Above,
    Below,
}

impl Test {
    pub const ALL: [Self; 4] = [Self::On, Self::Off, Self::Above, Self::Below];

    pub fn label(self) -> &'static str {
        match self {
            Self::On => "Is On",
            Self::Off => "Is Off",
            Self::Above => "Above",
            Self::Below => "Below",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = r#"
[[parameter]]
name = "Speed"

[[parameter]]
name = "Jump"
kind = "trigger"

[[layer]]
name = "Base"
entry = "Moving"

[[layer.state]]
name = "Moving"
[layer.state.tree]
x = "Speed"
[[layer.state.tree.child]]
clip = "Models/A.glb#clip:Idle"
[[layer.state.tree.child]]
clip = "Models/A.glb#clip:Walk"
x = 1.5
[[layer.state.transition]]
to = "Jumping"
[[layer.state.transition.when]]
parameter = "Jump"

[[layer.state]]
name = "Jumping"
clip = "Models/A.glb#clip:Jump"
looping = false
[[layer.state.transition]]
to = "Moving"
exit_time = 1.0

[[layer]]
name = "Arms"
body = "arms"
blending = "additive"
weight_parameter = "Speed"
[[layer.state]]
name = "Breathing"
clip = "Models/A.glb#clip:Idle"
"#;

    #[test]
    fn a_graph_reads_and_writes_as_its_file_shows_it() {
        let graph: AnimationGraph = toml::from_str(TEXT).unwrap();
        assert_eq!(graph.parameters[1].kind, ParameterKind::Trigger);
        assert_eq!(graph.layers[0].entry_state(), 0);
        assert_eq!(graph.layers[0].states[0].tree.as_ref().unwrap().children[1].x, 1.5);
        assert_eq!(graph.layers[0].states[1].transitions[0].blend, 0.2, "unsaid, the default");
        assert_eq!(graph.layers[1].blending, LayerBlending::Additive);
        assert_eq!(graph.layers[1].body, BodyPart::Arms);
        assert_eq!(graph.clips(), ["Models/A.glb#clip:Idle", "Models/A.glb#clip:Jump", "Models/A.glb#clip:Walk"]);
        assert!(graph.problems().is_empty(), "{:?}", graph.problems());
        let back: AnimationGraph = toml::from_str(&toml::to_string(&graph).unwrap()).unwrap();
        assert_eq!(back, graph);
    }

    #[test]
    fn a_graph_says_what_it_names_and_does_not_have() {
        let mut graph: AnimationGraph = toml::from_str(TEXT).unwrap();
        graph.layers[0].states[0].transitions[0].to = "Flying".into();
        graph.layers[0].states[1].transitions[0]
            .conditions
            .push(Condition { parameter: "Wings".into(), ..Default::default() });
        graph.layers[0].states[0].tree.as_mut().unwrap().x = "Pace".into();
        let problems = graph.problems();
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(problems[0].contains("Flying"));
    }

    #[test]
    fn conditions_test_their_parameter() {
        let above = Condition { parameter: "Speed".into(), test: Test::Above, value: 2.0 };
        assert!(above.holds(2.5) && !above.holds(2.0));
        let off = Condition { test: Test::Off, ..Default::default() };
        assert!(off.holds(0.0) && !off.holds(1.0));
        assert!(Condition::default().holds(1.0), "a trigger set");
    }
}
