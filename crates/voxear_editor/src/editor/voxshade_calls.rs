//! The calls a tool builds a VoxShade shader by, node by node or whole:
//! `voxshade.read` and `voxshade.kinds` to see one and what it can hold,
//! `voxshade.node.add`, `.set` and `.remove`, `voxshade.wire` and
//! `voxshade.unwire`, `voxshade.property.set` and `.remove`, and
//! `voxshade.write` for a whole graph at once. A graph open in its panel is
//! changed there, as a step to undo, and saved as the panel saves; one that
//! is not is read from its file and written again, and either way compiled
//! into the project's shaders.

use std::collections::HashMap;

use serde_json::{Value as Json, json};
use voxear_assets::AssetKind;
use voxear_engine::local_link::{ErrorKind, LinkError};
use voxear_render::Renderer;
use voxear_voxshade::{
    CompareOp, Graph, Input, MathOp, NodeId, NodeKind, Port, Property, PropertyKind, Ty, compile_with,
};

use super::{
    Editor,
    link_calls::{Called, done},
};
use crate::{
    link::{self, bad, need, need_text, numbers, opt_pair, opt_text, refuse},
    voxshade_panel::{allows, title},
};

impl Editor {
    pub(super) fn voxshade_read(&mut self, args: &Json) -> Called {
        let path = self.voxshade_path(args)?;
        let graph = self.voxshade_graph(&path)?;
        let library: HashMap<_, _> =
            self.voxshade.sub_graphs().iter().map(|(guid, _, graph)| (*guid, graph.clone())).collect();
        let options = voxear_voxshade::Options { library: Some(&library), ..Default::default() };
        let compiled = compile_with(&graph, options);
        let ports: Vec<Json> = graph.nodes.iter().map(|node| node_ports(&graph, node.id, &node.kind)).collect();
        let mut answer = json!({
            "graph": serde_json::to_value(&graph).unwrap_or_default(),
            "ports": ports,
            "compiled": compiled.is_ok(),
        });
        match &compiled {
            Ok(made) if link::opt_bool(args, "slang") == Some(true) => answer["slang"] = json!(made.source),
            Ok(_) => {}
            Err(errors) => {
                let errors: Vec<Json> = errors
                    .iter()
                    .map(|error| json!({ "node": error.node.map(|node| node.0), "message": error.message }))
                    .collect();
                answer["errors"] = json!(errors);
            }
        }
        done(answer)
    }

    pub(super) fn voxshade_kinds(&self) -> Called {
        // Each kind's choices as a node's file spells them.
        let (inputs, ops, compares) = (json!(Input::ALL), json!(MathOp::ALL), json!(CompareOp::ALL));
        let tys = json!([Ty::Float, Ty::Float2, Ty::Float3, Ty::Float4, Ty::Bool]);
        let properties = json!(PropertyKind::ALL);
        done(json!({
            "kinds": [
                { "kind": "surface_output", "about": "What the surface is: colour, opacity, normal, metal, rough, emission." },
                { "kind": "vertex_output", "about": "How far each vertex moves, in metres, in the world." },
                { "kind": "light_output", "about": "How much of a light the surface sends to the camera." },
                { "kind": "update_output", "about": "A particle graph's step: a force, and how fast it goes." },
                { "kind": "look_output", "about": "How a particle graph's particle is drawn: colour, opacity, width." },
                { "kind": "input", "input": inputs, "about": "Something the shader is given where it runs." },
                { "kind": "surface", "about": "The surface as it stands." },
                { "kind": "constant", "ty": tys, "value": [0.0, 0.0, 0.0, 0.0] },
                { "kind": "color", "value": [1.0, 1.0, 1.0, 1.0], "about": "A colour as it looks on screen." },
                { "kind": "property", "property": "a property's number, as `voxshade.read` gives it" },
                { "kind": "sample_picture", "property": "a picture property's number" },
                { "kind": "math", "op": ops },
                { "kind": "compare", "op": compares },
                { "kind": "branch", "about": "One value or another, as a condition holds." },
                { "kind": "split" },
                { "kind": "combine", "ty": tys },
                { "kind": "swizzle", "components": ["x", "y", "z", "w"] },
                { "kind": "random" },
                { "kind": "code", "name": "text", "inputs": [{ "name": "text", "ty": "float" }],
                  "outputs": [{ "name": "text", "ty": "float" }], "code": "Slang that sets its outputs" },
                { "kind": "sample", "about": "The picture wired into it, read at a place." },
            ],
            "property_kinds": properties,
        }))
    }

    pub(super) fn voxshade_change(&mut self, call: &str, args: &Json, renderer: &mut Renderer) -> Called {
        let path = self.voxshade_path(args)?;
        let mut graph = match call {
            "voxshade.write" => read_graph(need(args, "graph")?)?,
            _ => self.voxshade_graph(&path)?,
        };
        let answer = match call {
            "voxshade.write" => json!({ "nodes": graph.nodes.len(), "wires": graph.links.len() }),
            "voxshade.node.add" => {
                let kind: NodeKind = serde_json::from_value(need(args, "node")?.clone())
                    .map_err(|error| bad(format!("`node` is not a node: {error}")))?;
                check_kind(&graph, &kind)?;
                let id = graph.add(kind, opt_pair(args, "at")?.unwrap_or_else(|| next_place(&graph)));
                set_values(&mut graph, id, args)?;
                json!({ "node": id.0 })
            }
            "voxshade.node.set" => {
                let id = node_arg(&graph, args, "node")?;
                if let Some(kind) = args.get("kind").filter(|kind| !kind.is_null()) {
                    let kind: NodeKind = serde_json::from_value(kind.clone())
                        .map_err(|error| bad(format!("`kind` is not a node: {error}")))?;
                    check_kind(&graph, &kind)?;
                    // Wires to ports it no longer has go.
                    let (ins, outs) = (graph.inputs_of(&kind).len(), graph.outputs_of(&kind).len());
                    graph.nodes.iter_mut().filter(|node| node.id == id).for_each(|node| node.kind = kind.clone());
                    graph
                        .links
                        .retain(|link| (link.to != id || link.input < ins) && (link.from != id || link.output < outs));
                }
                if let Some(at) = opt_pair(args, "at")? {
                    graph.nodes.iter_mut().filter(|node| node.id == id).for_each(|node| node.at = at);
                }
                set_values(&mut graph, id, args)?;
                json!({ "node": id.0 })
            }
            "voxshade.node.remove" => {
                let id = node_arg(&graph, args, "node")?;
                graph.remove(id);
                json!({ "removed": true })
            }
            "voxshade.wire" => {
                let (from, to) = (node_arg(&graph, args, "from")?, node_arg(&graph, args, "to")?);
                let output = port_arg(&graph_outputs(&graph, from), args, "output")?;
                let input = port_arg(&graph_inputs(&graph, to), args, "input")?;
                if !allows(&graph, (from, output), (to, input)) {
                    return Err(refuse(
                        ErrorKind::Failed,
                        "that output cannot go into that input: a truth into numbers, a picture where none is read, or a loop",
                    ));
                }
                graph.link(from, output, to, input);
                json!({ "wired": true })
            }
            "voxshade.unwire" => {
                let to = node_arg(&graph, args, "to")?;
                let input = port_arg(&graph_inputs(&graph, to), args, "input")?;
                let before = graph.links.len();
                graph.links.retain(|link| !(link.to == to && link.input == input));
                json!({ "unwired": graph.links.len() != before })
            }
            "voxshade.property.set" => set_property(&mut graph, args)?,
            _ => {
                let name = need_text(args, "name")?;
                let found = graph.properties.iter().find(|property| property.name == name);
                let id =
                    found.ok_or_else(|| refuse(ErrorKind::Failed, format!("the graph has no property {name}")))?.id;
                graph.properties.retain(|property| property.id != id);
                // The nodes that read it go with it.
                let reading: Vec<NodeId> = graph
                    .nodes
                    .iter()
                    .filter(|node| {
                        matches!(node.kind, NodeKind::Property { property } | NodeKind::SamplePicture { property } if property == id)
                    })
                    .map(|node| node.id)
                    .collect();
                reading.iter().for_each(|&node| graph.remove(node));
                json!({ "removed": true, "nodes_removed": reading.len() })
            }
        };
        graph.check().map_err(|error| bad(format!("the graph would not hold together: {error:#}")))?;
        self.set_voxshade_graph(&path, graph, renderer);
        done(answer)
    }

    /// The `.voxshade` a call's `asset` names.
    fn voxshade_path(&self, args: &Json) -> Result<String, LinkError> {
        let (_, path, kind) = link::resolve_project_asset(&self.game, need(args, "asset")?)?;
        match kind {
            AssetKind::VoxShade => Ok(path),
            _ => Err(bad(format!("{path} is not a VoxShade shader"))),
        }
    }

    /// A VoxShade shader's graph: as its panel has it where it is open there.
    fn voxshade_graph(&self, path: &str) -> Result<Graph, LinkError> {
        if let Some(open) = self.voxshade.graph().filter(|_| self.voxshade.path() == Some(path)) {
            return Ok(open.clone());
        }
        let text = std::fs::read_to_string(self.game.content.db().file(path));
        let read = text.map_err(anyhow::Error::from).and_then(|text| Graph::from_toml(&text));
        read.map_err(|error| refuse(ErrorKind::Failed, format!("could not read {path}: {error:#}")))
    }

    /// Gives a VoxShade shader this graph: in its panel, as a step to undo, where it is open there; else in its
    /// file, compiled into the project's shaders.
    fn set_voxshade_graph(&mut self, path: &str, graph: Graph, renderer: &mut Renderer) {
        if self.voxshade.path() == Some(path) && self.voxshade.graph().is_some() {
            self.voxshade.change(graph);
            return;
        }
        self.save_voxshade(path, &graph, renderer);
    }
}

/// A whole graph from a tool: as `voxshade.read` gives it.
fn read_graph(value: &Json) -> Result<Graph, LinkError> {
    serde_json::from_value(value.clone()).map_err(|error| bad(format!("`graph` is not a VoxShade graph: {error}")))
}

/// Refuses a node that reads a property the graph does not have.
fn check_kind(graph: &Graph, kind: &NodeKind) -> Result<(), LinkError> {
    match kind {
        NodeKind::Property { property } | NodeKind::SamplePicture { property }
            if graph.property(*property).is_none() =>
        {
            Err(bad(format!("the graph has no property {}", property.0)))
        }
        _ => Ok(()),
    }
}

/// Where a node added without a place goes: right of the rightmost.
fn next_place(graph: &Graph) -> [f32; 2] {
    let right = graph.nodes.iter().map(|node| node.at[0]).fold(f32::MIN, f32::max);
    if right == f32::MIN { [0.0, 0.0] } else { [right + 220.0, 0.0] }
}

/// A node an argument names, by its number.
fn node_arg(graph: &Graph, args: &Json, name: &str) -> Result<NodeId, LinkError> {
    let id = need(args, name)?.as_u64().ok_or_else(|| bad(format!("`{name}` is a node's number")))?;
    let id = NodeId(u32::try_from(id).map_err(|_| bad(format!("`{name}` is a node's number")))?);
    graph.node(id).map(|_| id).ok_or_else(|| refuse(ErrorKind::Failed, format!("the graph has no node {}", id.0)))
}

fn graph_inputs(graph: &Graph, node: NodeId) -> Vec<Port> {
    graph.node(node).map(|node| graph.inputs_of(&node.kind)).unwrap_or_default()
}

fn graph_outputs(graph: &Graph, node: NodeId) -> Vec<Port> {
    graph.node(node).map(|node| graph.outputs_of(&node.kind)).unwrap_or_default()
}

/// A port an argument names: by its number among its node's, or by its label.
fn port_arg(ports: &[Port], args: &Json, name: &str) -> Result<usize, LinkError> {
    port_named(ports, need(args, name)?).ok_or_else(|| {
        let labels: Vec<&str> = ports.iter().map(|port| port.label.as_str()).collect();
        bad(format!("`{name}` is one of the node's ports, by number or by label: {labels:?}"))
    })
}

fn port_named(ports: &[Port], value: &Json) -> Option<usize> {
    let place = match value {
        Json::Number(number) => number.as_u64().map(|n| n as usize),
        Json::String(text) => {
            text.parse().ok().or_else(|| ports.iter().position(|port| port.label.eq_ignore_ascii_case(text)))
        }
        _ => None,
    };
    place.filter(|&place| place < ports.len())
}

/// Sets the numbers a node's unwired inputs take, from `values`: each input by number or label, to up to four
/// numbers.
fn set_values(graph: &mut Graph, node: NodeId, args: &Json) -> Result<(), LinkError> {
    let Some(values) = args.get("values").filter(|values| !values.is_null()) else { return Ok(()) };
    let values = values.as_object().ok_or_else(|| bad("`values` is each input's numbers, by its number or label"))?;
    let ports = graph_inputs(graph, node);
    for (input, value) in values {
        let place = port_named(&ports, &Json::String(input.clone()))
            .ok_or_else(|| bad(format!("the node has no input {input}")))?;
        let given = numbers(value).or_else(|| value.as_f64().map(|n| vec![n as f32]));
        let given = given
            .filter(|n| (1..=4).contains(&n.len()))
            .ok_or_else(|| bad(format!("`{input}` is one to four numbers")))?;
        let mut numbers = [0.0; 4];
        numbers[..given.len()].copy_from_slice(&given);
        graph.set_literal(node, place, numbers);
    }
    Ok(())
}

/// Adds a property, or changes the one of that name.
fn set_property(graph: &mut Graph, args: &Json) -> Result<Json, LinkError> {
    let name = need_text(args, "name")?;
    if !voxear_voxshade::graph::is_identifier(name) {
        return Err(bad(format!(
            "`{name}` is not a name the shader can use: letters, digits and _, not first a digit"
        )));
    }
    let kind = match args.get("kind").filter(|kind| !kind.is_null()) {
        Some(kind) => Some(
            serde_json::from_value::<PropertyKind>(kind.clone())
                .map_err(|_| bad("`kind` is number, vector2, vector3, vector4, color, color_alpha or picture"))?,
        ),
        None => None,
    };
    let default = match args.get("default").filter(|value| !value.is_null()) {
        Some(value) => {
            let given = numbers(value).or_else(|| value.as_f64().map(|n| vec![n as f32]));
            let given =
                given.filter(|n| (1..=4).contains(&n.len())).ok_or_else(|| bad("`default` is one to four numbers"))?;
            let mut numbers = [0.0; 4];
            numbers[..given.len()].copy_from_slice(&given);
            Some(numbers)
        }
        None => None,
    };
    let added = !graph.properties.iter().any(|property| property.name == name);
    if added {
        graph.add_property(name, kind.unwrap_or(PropertyKind::Number), default.unwrap_or_default());
    }
    let property: &mut Property = graph.properties.iter_mut().find(|property| property.name == name).expect("there");
    if !added {
        property.kind = kind.unwrap_or(property.kind);
        property.default = default.unwrap_or(property.default);
    }
    if let Some(range) = opt_pair(args, "range")? {
        property.range = Some(range);
    }
    if let Some(tooltip) = opt_text(args, "tooltip") {
        property.tooltip = tooltip.to_string();
    }
    Ok(json!({ "property": property.id.0, "added": added }))
}

/// A node's title and ports as `voxshade.read` lists them: each input with what it takes and whether it is wired,
/// each output with what it gives.
fn node_ports(graph: &Graph, id: NodeId, kind: &NodeKind) -> Json {
    let inputs: Vec<Json> = graph
        .inputs_of(kind)
        .iter()
        .enumerate()
        .map(|(place, port)| {
            json!({ "label": port.label, "type": port.ty.name(), "wired": graph.link_into(id, place).is_some() })
        })
        .collect();
    let outputs: Vec<Json> =
        graph.outputs_of(kind).iter().map(|port| json!({ "label": port.label, "type": port.ty.name() })).collect();
    json!({ "node": id.0, "title": title(graph, kind), "inputs": inputs, "outputs": outputs })
}
