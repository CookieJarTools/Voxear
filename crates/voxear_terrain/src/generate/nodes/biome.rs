//! The Biome node: one biome laid over those under it, where its mask
//! says. Its Biome is a `.biome` file: what it brings to the ground there,
//! its blocks and its land. Its Where is the mask of where it lies, 1 for
//! everywhere with nothing wired in; its Under is the biomes laid before
//! it, wired from another Biome node's Biomes. Its Biomes, wired into the
//! next Biome node's Under or the Output's Biomes, is which biome covers
//! each place: its own where its mask is over a half, the ones under it
//! elsewhere. So a stack of Biome nodes lays its biomes as layers, the last
//! over all the rest, and any mask places one: a Climate Mask, a Height
//! Mask, a painted map, noise.
//!
//! Its border wanders by noise as much as its Ragged says, so none runs
//! along a contour of its mask. Its Where passes on what is wired into it,
//! for its land and for other nodes to read.
//!
//! The biomes are numbered by the order of the nodes' numbers, from 1; 0
//! is no biome, where the world's own ground lies. A world of blocks or a
//! Voxel Terrain whose generator has biomes wired into its Output takes
//! its biomes from these nodes, in that order, and shapes each one's land
//! where its mask lies (see `land::add_layered_land`).

use serde::{Deserialize, Serialize};

use super::{Kind, Port, PortKind, Value, ValueSpec, blend::Mixed, math::Two, node_seed, noise::Fractal};
use crate::{
    generate::{
        compile::{Compiler, Places, V},
        graph::{Graph, NodeId},
    },
    noise::NoiseStyle,
};

/// A Biome node: the biome it lays, by its reference in the project (a
/// GUID, as a world of blocks lists its biomes), and how far its border
/// wanders.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BiomeLayer {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub biome: Option<String>,
    /// How much its border wanders, from 0 for along its mask's half to 1.
    pub ragged: f32,
}

impl Default for BiomeLayer {
    fn default() -> Self {
        Self { biome: None, ragged: 0.4 }
    }
}

impl BiomeLayer {
    /// Its inputs, among its inputs.
    pub const WHERE: usize = 0;
    pub const UNDER: usize = 1;
    /// Its outputs, among its outputs.
    pub const WHERE_OUT: usize = 0;
    pub const BIOMES: usize = 1;

    /// The number of the Biome node `node` of `graph`: its place among the
    /// graph's Biome nodes by their numbers, from 1. 0 for a node that is
    /// none.
    pub fn number_of(graph: &Graph, node: NodeId) -> u32 {
        let mut layers = layers_of(graph);
        layers.sort();
        layers.iter().position(|&layer| layer == node).map_or(0, |at| at as u32 + 1)
    }
}

/// The Biome nodes of `graph`, in no set order.
fn layers_of(graph: &Graph) -> Vec<NodeId> {
    graph.nodes.iter().filter(|node| matches!(node.kind, super::NodeKind::Biome(_))).map(|node| node.id).collect()
}

/// How wide the noise its border wanders by is, in metres.
const RAGGED_SIZE: f32 = 64.0;

/// How sharply its mask's half is cut: past this share of a step either way
/// a place is wholly one biome or the other.
const CUT: f32 = 1.0e4;

const VALUES: &[ValueSpec] = &[ValueSpec::number("ragged", "Ragged", 0.0, 1.0, "")];

const INPUTS: &[Port] =
    &[Port::field("where", "Where"), Port { name: "under", label: "Under", kind: PortKind::Biomes }];

const OUTPUTS: &[Port] =
    &[Port::field("where", "Where"), Port { name: "biomes", label: "Biomes", kind: PortKind::Biomes }];

impl Kind for BiomeLayer {
    const TITLE: &'static str = "Biome";
    const FOLDER: &'static str = "Biomes";

    fn inputs(&self) -> &'static [Port] {
        INPUTS
    }

    fn outputs(&self) -> &'static [Port] {
        OUTPUTS
    }

    fn values(&self) -> &'static [ValueSpec] {
        VALUES
    }

    fn value(&self, at: usize) -> Option<Value> {
        (at == 0).then_some(Value::Number(self.ragged))
    }

    fn set(&mut self, at: usize, value: Value) {
        if let (0, Value::Number(number)) = (at, value) {
            self.ragged = number;
        }
    }

    fn compile(&self, cx: &mut Compiler, node: NodeId, port: usize, at: Places) -> V {
        let mask = cx.input(node, Self::WHERE, at).unwrap_or_else(|| cx.constant(1.0));
        if port == Self::WHERE_OUT {
            return mask;
        }
        let under = cx.input(node, Self::UNDER, at).unwrap_or_else(|| cx.constant(0.0));
        let number = cx.constant(Self::number_of(cx.graph(), node) as f32);
        // Over the half of its mask, wandering by noise either way: built of steps the GPU runs too.
        let half = cx.constant(0.5);
        let over = cx.run(Two(super::Operation::Subtract), &[mask, half]);
        let over = match self.ragged > 0.0 {
            true => {
                let wander = Fractal {
                    style: NoiseStyle::Fractal,
                    size: (RAGGED_SIZE * cx.world.scale.max(0.01)).max(0.01),
                    octaves: 3,
                    seed: node_seed(cx.world, node),
                    low: -0.45 * self.ragged,
                    span: 0.9 * self.ragged,
                };
                let wander = cx.run(wander, &[at.x, at.z]);
                cx.run(Two(super::Operation::Subtract), &[over, wander])
            }
            false => over,
        };
        let cut = cx.constant(CUT);
        let cut = cx.run(Two(super::Operation::Multiply), &[over, cut]);
        cx.run(Mixed, &[under, number, cut])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::{
        NodeKind, WorldGen,
        nodes::{Noise, Output, testing},
    };

    /// A graph of two Biome nodes, the second over the first where a noise
    /// mask is high, their Biomes into the Output's.
    fn stacked(ragged: f32) -> (WorldGen, NodeId, NodeId) {
        let mut graph = Graph::default();
        let low = graph.add(NodeKind::Biome(BiomeLayer { biome: Some("a".into()), ragged }), [0.0, 0.0]);
        let mask =
            graph.add(NodeKind::Noise(Noise { size: 300.0, low: 0.0, high: 1.0, ..Noise::default() }), [0.0, 0.0]);
        let high = graph.add(NodeKind::Biome(BiomeLayer { biome: Some("b".into()), ragged }), [0.0, 0.0]);
        assert!(graph.connect(mask, 0, high, BiomeLayer::WHERE));
        assert!(graph.connect(low, BiomeLayer::BIOMES, high, BiomeLayer::UNDER));
        let output = graph.add(NodeKind::Output(Output::default()), [0.0, 0.0]);
        assert!(graph.connect(high, BiomeLayer::BIOMES, output, Output::BIOMES));
        assert!(!graph.connect(high, BiomeLayer::BIOMES, output, Output::HEIGHT), "biomes are no height");
        assert!(!graph.connect(mask, 0, output, Output::BIOMES), "nor a field biomes");
        (WorldGen::new(5, 1.0, 0.0, graph), low, high)
    }

    #[test]
    fn biome_nodes_lay_the_last_over_those_under_it_where_its_mask_is_over_a_half() {
        let (world, low, high) = stacked(0.0);
        assert_eq!((BiomeLayer::number_of(world.graph(), low), BiomeLayer::number_of(world.graph(), high)), (1, 2));
        let (xs, zs) = testing::flat_places(4000);
        let biomes = world.biomes(&xs, &zs).expect("biomes are wired in");
        let previews = world.previews(&xs, &zs);
        let mask = &previews.iter().find(|preview| preview.node.0 == 2).expect("the mask's preview").values;
        for at in 0..xs.len() {
            let expected = if mask[at] > 0.5 + 1e-3 {
                2
            } else if mask[at] < 0.5 - 1e-3 {
                1
            } else {
                continue;
            };
            assert_eq!(biomes[at], expected, "{} at {}", biomes[at], mask[at]);
        }
        assert!(biomes.contains(&1) && biomes.contains(&2), "both lie somewhere");
        // A batch gets what each place gets alone.
        for at in (0..xs.len()).step_by(97) {
            assert_eq!(world.biomes(&xs[at..at + 1], &zs[at..at + 1]).unwrap()[0], biomes[at]);
        }
        // Read back as written, numbers and all.
        let read = WorldGen::parse(&world.to_text()).expect("reads back");
        assert_eq!(read, world);
        assert_eq!(read.biomes(&xs, &zs).unwrap(), biomes);
        // The Biomes wired in are part of what decides the ground, so a change to them is a new generator.
        let (other, _, _) = stacked(0.5);
        assert_ne!(other.hash(), world.hash());
        assert_eq!(world.biome_layers().len(), 2);
    }

    #[test]
    fn a_ragged_border_wanders_by_noise_and_never_past_the_masks_middle_reaches() {
        let (straight, _, _) = stacked(0.0);
        let (ragged, _, _) = stacked(1.0);
        let (xs, zs) = testing::flat_places(4000);
        let (a, b) = (straight.biomes(&xs, &zs).unwrap(), ragged.biomes(&xs, &zs).unwrap());
        let previews = ragged.previews(&xs, &zs);
        let mask = &previews.iter().find(|preview| preview.node.0 == 2).unwrap().values;
        let moved = (0..xs.len()).filter(|&at| a[at] != b[at]).count();
        assert!(moved > 20, "the border wanders: {moved} places");
        // A place where the mask is all or nothing is never moved.
        assert!((0..xs.len()).all(|at| !(mask[at] >= 0.96 || mask[at] <= 0.04) || a[at] == b[at]));
    }

    #[test]
    fn a_generator_with_no_biomes_wired_in_has_none() {
        let world = testing::world_of(NodeKind::Biome(BiomeLayer::default()), 0, &[]);
        assert_eq!(world.biomes(&[0.0], &[0.0]), None);
        // Its Where with nothing wired in is everywhere.
        assert_eq!(world.height_at(10.0, 10.0), 1.0);
    }
}
