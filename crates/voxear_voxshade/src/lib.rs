//! VoxShade shaders: nodes wired together into a shader, compiled to Slang
//! that costs what Slang written by hand does.
//!
//! A graph is compiled in three steps:
//!
//! 1. **Lowering** ([`lower`]): from each output node back through the
//!    wires into a list of typed steps, a program a stage. Nodes no output
//!    reaches are never lowered.
//! 2. **Working out what can be** ([`ir::Builder`], as each step is made):
//!    numbers known now are worked out, work that changes nothing goes, the
//!    same work asked for twice is done once, and what no output reads is
//!    left out. Each step knows how often its value changes: never, once a
//!    draw (from properties and the time), or from place to place.
//! 3. **Writing Slang** ([`emit`]): the same properties struct and
//!    `surface`, `vertex` and `light` functions a hand-written `.shader`
//!    has, so the engine compiles it as it compiles any. A Branch whose
//!    sides are worth skipping is a real `if` with only that side's work in
//!    it; the rest are selects.
//!
//! What it costs comes with it ([`cost`]): each node's instructions and
//! picture reads once all of that is done, and each stage's.

pub mod cost;
pub mod emit;
pub mod eval;
pub mod graph;
pub mod hoist;
pub mod ir;
pub mod lower;
mod moved;
pub mod nodes;
pub mod starters;
pub mod types;

use std::collections::HashMap;
use std::fmt::Write;

pub use cost::{NodeCost, StageCost};
pub use graph::{Comment, Graph, Link, Literal, Node, NodeId, Property, PropertyId, PropertyKind};
pub use hoist::Derived;
pub use lower::{CompileError, Library};
pub use nodes::{CompareOp, Component, Input, MathOp, NodeKind, Pin, Port, PortTy, Stage};
pub use types::Ty;

/// A graph compiled: the shader's Slang, what each stage and node costs,
/// and what a material using it works out on the CPU from its properties.
#[derive(Clone, Debug, PartialEq)]
pub struct Compiled {
    pub source: String,
    pub stages: Vec<(Stage, StageCost)>,
    pub nodes: HashMap<NodeId, NodeCost>,
    pub derived: hoist::Derived,
}

/// How a graph is compiled.
#[derive(Clone, Copy)]
pub struct Options<'a> {
    /// Work the properties alone decide is worked out on the CPU, once a
    /// material, rather than on the GPU.
    pub hoist: bool,
    /// The project's sub-graphs, which its Sub-graph nodes use.
    pub library: Option<&'a dyn Library>,
    /// A surface's work that changes across a triangle as a straight line
    /// does is worked out at its vertices, rather than at every pixel.
    pub vertex_stage: bool,
}

impl Default for Options<'_> {
    fn default() -> Self {
        Self { hoist: true, library: None, vertex_stage: true }
    }
}

/// The whole-number hash the Random node runs, as `ir::random` works it out.
const RANDOM: &str = "float graphRandom(float seed)
{
    uint state = asuint(seed) * 747796405u + 2891336453u;
    state = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return float((state >> 22u) ^ state) / 4294967296.0;
}
";

/// Compiles `graph` into a shader's Slang, or says everything that stops it.
pub fn compile(graph: &Graph) -> Result<Compiled, Vec<CompileError>> {
    compile_with(graph, Options::default())
}

pub fn compile_with(graph: &Graph, options: Options) -> Result<Compiled, Vec<CompileError>> {
    graph.check().map_err(|e| vec![CompileError { node: None, message: format!("{e:#}") }])?;
    let misplaced = misplaced_outputs(graph);
    if !misplaced.is_empty() {
        return Err(misplaced);
    }
    if graph.sub_graph {
        return compile_sub_graph(graph, options);
    }
    if graph.particles {
        return compile_particles(graph, options);
    }
    let mut programs = Vec::new();
    let mut errors = Vec::new();
    for stage in Stage::ALL {
        match lower::lower(graph, stage, options.library) {
            Ok(Some(program)) => programs.push((stage, program)),
            Ok(None) => {}
            Err(error) => errors.push(error),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    if programs.is_empty() && !graph.unlit {
        return Err(vec![CompileError { node: None, message: "wire something into an output node".into() }]);
    }
    // What each stage works out on the CPU, as many as the material has room for after its own properties.
    let mut room = if options.hoist { hoist::SLOTS.saturating_sub(graph.properties.len()) } else { 0 };
    let mut derived = hoist::Derived { runs: Vec::new(), properties: graph.properties.iter().map(|p| p.id).collect() };
    let mut plans = Vec::new();
    // A surface's work that changes across a triangle as a straight line does, worked out at its vertices.
    let mut varying = None;
    for (stage, program) in &programs {
        let roots = hoist::roots(program, room);
        room -= roots.len();
        let first = derived.types().len();
        let moved = match (stage, options.vertex_stage) {
            (Stage::Surface, true) => moved::roots(program),
            _ => Vec::new(),
        };
        plans.push(emit::Plan::with_moved(program, &roots, first, &moved));
        if !moved.is_empty() {
            let outputs = (0..).zip(moved.iter().map(|(id, _)| *id)).collect();
            let at_vertices = ir::Program { outputs, ..program.clone() };
            let plan = emit::Plan::new(&at_vertices, &roots, first);
            varying = Some(emit::varying_body(graph, &at_vertices, &plan, &moved));
        }
        derived.runs.push((program.clone(), roots));
    }
    let mut nodes = HashMap::new();
    let stages = programs
        .iter()
        .zip(&plans)
        .map(|((stage, program), plan)| (*stage, cost::program(program, plan, &mut nodes)))
        .collect();
    let mut source = String::new();
    let _ = writeln!(source, "// {}: made in VoxShade. Change it there, not here.\n", graph.name);
    if graph.unlit {
        source.push_str("[Unlit]\n");
    }
    if graph.max_offset > 0.0 {
        let _ = writeln!(source, "[MaxOffset({})]", graph.max_offset);
    }
    let _ = writeln!(source, "struct {}\n{{", graph.name);
    for property in &graph.properties {
        source.push_str(&declaration(property));
    }
    // What a material works out from its properties, on the CPU, read here as it reads them.
    for (slot, ty) in derived.types().iter().enumerate() {
        let _ = writeln!(source, "    {} {};", ty.slang(), emit::derived_name(slot));
    }
    source.push_str("}\n");
    source += &helpers(&programs);
    for ((stage, program), plan) in programs.iter().zip(&plans) {
        let head = match stage {
            Stage::Surface => {
                format!("void surface({} props, SurfaceInput input, inout SurfaceOutput surface)", graph.name)
            }
            Stage::Vertex => format!("float3 vertex({} props, VertexInput input)", graph.name),
            Stage::Light => format!("float3 light({} props, LightInput light, SurfaceOutput surface)", graph.name),
            Stage::Update | Stage::Look | Stage::Spawn => unreachable!("a shader has no particle stages"),
        };
        let _ = write!(source, "\n{head}\n{{\n{}}}\n", emit::body(graph, program, *stage, plan));
    }
    if let Some(body) = varying {
        let _ = write!(source, "\nfloat4 varying({} props, VertexInput input)\n{{\n{body}}}\n", graph.name);
    }
    if derived.is_empty() {
        derived.runs.clear();
    }
    Ok(Compiled { source, stages, nodes, derived })
}

/// What the stages' code calls besides the engine's own: the Random
/// node's hash, and each Slang node's function, once however many nodes
/// and stages call it.
fn helpers(programs: &[(Stage, ir::Program)]) -> String {
    let mut text = String::new();
    let random = programs.iter().any(|(_, p)| p.steps.iter().any(|s| s.op == ir::Op::Unary(ir::Unary::Random)));
    if random {
        text.push('\n');
        text.push_str(RANDOM);
    }
    let mut declared = std::collections::HashSet::new();
    for (_, program) in programs {
        for step in &program.steps {
            if let ir::Op::Call(function) = &step.op
                && declared.insert(function.slang_name())
            {
                text.push('\n');
                text.push_str(&function.declaration());
            }
        }
    }
    text
}

/// The output nodes that do not belong in `graph`: a shader's in a particle
/// graph, a particle graph's in a shader, either in a sub-graph.
fn misplaced_outputs(graph: &Graph) -> Vec<CompileError> {
    let what = if graph.sub_graph {
        "a sub-graph gives what it works out through its Sub-graph Output"
    } else if graph.particles {
        "a particle graph draws no surface: it ends in an Update, Look or Spawn Output"
    } else {
        "a shader's graph ends in a Surface, Vertex or Light Output; \
         an Update, Look or Spawn Output is a particle graph's"
    };
    graph
        .nodes
        .iter()
        .filter(|node| {
            node.kind.output_stage().is_some_and(|stage| graph.sub_graph || stage.is_particles() != graph.particles)
        })
        .map(|node| CompileError { node: Some(node.id), message: what.to_string() })
        .collect()
}

/// How many pictures a particle graph reads at most: a system hands them
/// to its graph in the room of three numbers.
pub const PARTICLE_PICTURES: usize = 3;

/// How many of a particle graph's properties each system that runs it sets
/// for itself: its first numbers, vectors and colours, in its order. Any
/// past them are worked in as their defaults.
pub const PARTICLE_VALUES: usize = 8;

/// Where a particle graph's property `property` is among the values a
/// system hands its graph: its place among the graph's properties that are
/// not pictures, when within `PARTICLE_VALUES`.
pub fn particle_value_slot(graph: &Graph, property: PropertyId) -> Option<usize> {
    let values = graph.properties.iter().filter(|p| p.kind != PropertyKind::Picture);
    values.take(PARTICLE_VALUES).position(|p| p.id == property)
}

/// The value a system hands a particle graph for `property` when it sets
/// none of its own: its default, a colour in linear light.
pub fn particle_value_default(property: &graph::Property) -> [f32; 4] {
    match property.kind {
        PropertyKind::Color | PropertyKind::ColorAlpha => lower::linear(property.default),
        _ => property.default,
    }
}

/// A particle graph compiled: its Update stage as `particleUpdate`, which
/// the simulation calls for each particle at each step, its Look stage as
/// `particleLook`, which drawing calls, and its Spawn stage as
/// `particleSpawn`, which the simulation calls as each is sent out; any
/// left out that sets nothing. Its first properties are read from the
/// values its system hands it (`PARTICLE_VALUES`).
fn compile_particles(graph: &Graph, options: Options) -> Result<Compiled, Vec<CompileError>> {
    let pictures = graph.properties.iter().filter(|p| p.kind == PropertyKind::Picture).count();
    if pictures > PARTICLE_PICTURES {
        let message =
            format!("a particle graph has {PARTICLE_PICTURES} picture properties at most; this one has {pictures}");
        return Err(vec![CompileError { node: None, message }]);
    }
    let mut programs = Vec::new();
    let mut errors = Vec::new();
    for stage in Stage::PARTICLES {
        match lower::lower(graph, stage, options.library) {
            Ok(Some(program)) => programs.push((stage, program)),
            Ok(None) => {}
            Err(error) => errors.push(error),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    if programs.is_empty() {
        let message = "wire something into an Update, Look or Spawn Output".to_string();
        return Err(vec![CompileError { node: None, message }]);
    }
    let mut nodes = HashMap::new();
    let mut stages = Vec::new();
    let mut source = format!("// {}: a VoxShade particle graph. Change it there, not here.\n", graph.name);
    source += &helpers(&programs);
    for (stage, program) in &programs {
        let plan = emit::Plan::new(program, &[], 0);
        stages.push((*stage, cost::program(program, &plan, &mut nodes)));
        let head = match stage {
            Stage::Update => "void particleUpdate(ParticleUpdateInput input, inout ParticleUpdateOutput output)",
            Stage::Spawn => "void particleSpawn(ParticleSpawnInput input, inout ParticleSpawnOutput output)",
            _ => "void particleLook(ParticleLookInput input, inout ParticleLookOutput output)",
        };
        let _ = write!(source, "\n{head}\n{{\n{}}}\n", emit::body(graph, program, *stage, &plan));
    }
    Ok(Compiled { source, stages, nodes, derived: hoist::Derived::default() })
}

/// A sub-graph compiled on its own, to be shown: what its nodes cost and
/// what is wrong with them, and its work as a Slang function of its
/// inputs. It is compiled in the first stage its nodes can all run in.
fn compile_sub_graph(graph: &Graph, options: Options) -> Result<Compiled, Vec<CompileError>> {
    let mut first_wrong = None;
    for stage in [Stage::Surface, Stage::Light, Stage::Vertex, Stage::Update, Stage::Look, Stage::Spawn] {
        let program = match lower::lower(graph, stage, options.library) {
            Ok(Some(program)) => program,
            Ok(None) => {
                return Err(vec![CompileError {
                    node: None,
                    message: "wire something into the Sub-graph Output".into(),
                }]);
            }
            Err(wrong) => {
                first_wrong.get_or_insert(wrong);
                continue;
            }
        };
        let plan = emit::Plan::new(&program, &[], 0);
        let mut nodes = HashMap::new();
        let cost = cost::program(&program, &plan, &mut nodes);
        let given = match stage {
            Stage::Surface => "SurfaceInput input, SurfaceOutput surface",
            Stage::Light => "LightInput light, SurfaceOutput surface",
            Stage::Vertex => "VertexInput input",
            Stage::Update => "ParticleUpdateInput input",
            Stage::Look => "ParticleLookInput input",
            Stage::Spawn => "ParticleSpawnInput input",
        };
        let inputs = graph.inputs.iter().map(|pin| match pin.picture {
            true => format!("Picture {}", pin.name),
            false => format!("{} {}", pin.ty.slang(), pin.name),
        });
        let outputs = graph.outputs.iter().map(|pin| format!("out {} {}", pin.ty.slang(), pin.name));
        let parameters: Vec<String> = std::iter::once(given.to_string()).chain(inputs).chain(outputs).collect();
        let mut source = format!(
            "// {}: a VoxShade sub-graph, worked into each shader that uses it.\n\nvoid {}({})\n{{\n",
            graph.name,
            graph.name,
            parameters.join(", ")
        );
        source += &emit::body(graph, &program, stage, &plan);
        source += "}\n";
        return Ok(Compiled { source, stages: vec![(stage, cost)], nodes, derived: hoist::Derived::default() });
    }
    Err(vec![first_wrong.expect("one stage at least was tried")])
}

/// A property as its struct declares it.
fn declaration(property: &Property) -> String {
    let mut attributes = vec!["Property".to_string()];
    if matches!(property.kind, PropertyKind::Color | PropertyKind::ColorAlpha) {
        attributes.push("Color".into());
    }
    if let Some([low, high]) = property.range {
        attributes.push(format!("Range({low}, {high})"));
    }
    if !property.tooltip.is_empty() {
        attributes.push(format!("Tooltip(\"{}\")", property.tooltip.replace(['"', '\\'], "'")));
    }
    let attributes = attributes.join(", ");
    let name = &property.name;
    match property.kind.ty() {
        None => format!("    [{attributes}] Picture {name};\n"),
        Some(ty) => {
            let value = &property.default[..ty.width()];
            let numbers: Vec<String> = value.iter().map(|v| format!("{v:?}")).collect();
            let default =
                if ty == Ty::Float { numbers[0].clone() } else { format!("{}({})", ty.slang(), numbers.join(", ")) };
            format!("    [{attributes}] {} {name} = {default};\n", ty.slang())
        }
    }
}

#[cfg(test)]
mod tests;
