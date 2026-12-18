//! A world's biomes written into its generator as Biome nodes (see
//! `nodes::biome`): each where its ranges of climate, height and sunk
//! ground lie, by masks of them, laid one over another as the world
//! chooses among them. The widest lies at the bottom, everywhere, and
//! the narrower over it; one that keeps to a height or to sunk ground over
//! those that keep to neither, so peaks and chasm floors grow their own.
//! What covers the world's ground by climate and height is laid on top, in
//! the order the world lists it, each a biome of its own.

use super::{
    BiomeDef, Graph, NodeId, NodeKind,
    nodes::{BiomeLayer, ClimateMask, HeightMask, Math, Operation, Output},
};

/// How far a written biome's masks ease in outside its ranges: little, so
/// it lies where its ranges are.
const TEMPERATURE_FEATHER: f32 = 1.5;
const HUMIDITY_FEATHER: f32 = 0.04;
const HEIGHT_FEATHER: f32 = 6.0;

/// One biome to lay: its reference, and where it lies. Its height is in
/// metres over the sea.
#[derive(Clone, Debug, PartialEq)]
pub struct Laid {
    pub reference: String,
    pub temperature: Option<[f32; 2]>,
    pub humidity: Option<[f32; 2]>,
    pub height: Option<[f32; 2]>,
    pub sunk: Option<[f32; 2]>,
}

impl Laid {
    /// Where `biome`, at `reference`, lies.
    pub fn of(reference: &str, biome: &BiomeDef) -> Self {
        Self {
            reference: reference.to_string(),
            temperature: Some(biome.temperature),
            humidity: Some(biome.humidity),
            height: biome.height,
            sunk: biome.sunk,
        }
    }

    /// How much of a world's climate it takes in: the bottom of a stack
    /// is the one that takes in most.
    fn reach(&self) -> f32 {
        let span =
            |range: Option<[f32; 2]>, spread: f32| range.map_or(4.0, |[low, high]| (high - low).max(0.0) / spread);
        span(self.temperature, 15.0) + span(self.humidity, 0.3)
    }

    /// Whether it keeps to a height or to sunk ground, and so lies over
    /// those that keep to neither.
    fn keeps(&self) -> u8 {
        u8::from(self.height.is_some()) + u8::from(self.sunk.is_some())
    }
}

/// `graph` with `biomes`, then `covers`, written in as Biome nodes wired
/// into its Output's Biomes (see the module's notes), laid out under its
/// own nodes in a comment. None where it lays biomes already, or there are
/// none to lay.
pub fn write_biomes(graph: &Graph, sea_level: f32, biomes: &[Laid], covers: &[Laid]) -> Option<Graph> {
    if biomes.is_empty() && covers.is_empty() {
        return None;
    }
    let mut graph = graph.clone();
    let output = match graph.output() {
        Some(output) => output.id,
        None => graph.add(NodeKind::Output(Output::default()), [0.0, 0.0]),
    };
    if graph.link_into(output, Output::BIOMES).is_some() {
        return None;
    }
    let from = |graph: &Graph, input: usize| graph.link_into(output, input).map(|link| (link.from, link.output));
    let (warmth, wetness) = (from(&graph, Output::TEMPERATURE), from(&graph, Output::HUMIDITY));
    let (height, sunk) = (from(&graph, Output::HEIGHT), from(&graph, Output::SUNK));
    // The widest first, those that keep to a height or sunk ground after: an order that lays them as the world
    // chose among them.
    let mut order: Vec<&Laid> = biomes.iter().collect();
    order.sort_by(|a, b| a.keeps().cmp(&b.keeps()).then(b.reach().total_cmp(&a.reach())));
    order.extend(covers);
    let bottom = graph.nodes.iter().map(|node| node.at[1]).fold(0.0f32, f32::max) + 400.0;
    let left = graph.nodes.iter().map(|node| node.at[0]).fold(f32::MAX, f32::min).min(0.0);
    let mut lay = Lay { graph: &mut graph, at: [left, bottom], column: 0.0 };
    let mut under: Option<NodeId> = None;
    for (at, laid) in order.iter().enumerate() {
        lay.column = at as f32;
        let mut masks = Vec::new();
        // The bottom of the stack lies everywhere, so no place is left out.
        if at > 0 {
            let (temperature, humidity) = (laid.temperature, laid.humidity);
            if temperature.is_some() || humidity.is_some() {
                let mask = lay.add(
                    0,
                    NodeKind::ClimateMask(ClimateMask {
                        temperature: temperature.unwrap_or([-100.0, 100.0]),
                        humidity: humidity.unwrap_or([0.0, 1.0]),
                        temperature_feather: TEMPERATURE_FEATHER,
                        humidity_feather: HUMIDITY_FEATHER,
                        region: None,
                        world_biome: 0,
                    }),
                );
                lay.wire(warmth.filter(|_| temperature.is_some()), mask, ClimateMask::TEMPERATURE);
                lay.wire(wetness.filter(|_| humidity.is_some()), mask, ClimateMask::HUMIDITY);
                masks.push(mask);
            }
            if let (Some([low, high]), Some(ground)) = (laid.height, height) {
                let min = sea_level + low;
                let mask = lay
                    .add(1, NodeKind::HeightMask(HeightMask { min, max: sea_level + high, feather: HEIGHT_FEATHER }));
                lay.wire(Some(ground), mask, 0);
                masks.push(mask);
            }
            if let (Some([low, high]), Some(sunk)) = (laid.sunk, sunk) {
                let mask =
                    lay.add(2, NodeKind::HeightMask(HeightMask { min: low, max: high, feather: HEIGHT_FEATHER }));
                lay.wire(Some(sunk), mask, 0);
                masks.push(mask);
            }
        }
        let mask = masks.into_iter().reduce(|a, b| {
            let both = lay.add(3, NodeKind::Math(Math { operation: Operation::Multiply, a: 0.0, b: 0.0 }));
            lay.wire(Some((a, 0)), both, 0);
            lay.wire(Some((b, 0)), both, 1);
            both
        });
        let node = lay.add(4, NodeKind::Biome(BiomeLayer { biome: Some(laid.reference.clone()), ragged: 0.4 }));
        lay.wire(mask.map(|mask| (mask, 0)), node, BiomeLayer::WHERE);
        lay.wire(under.map(|under| (under, BiomeLayer::BIOMES)), node, BiomeLayer::UNDER);
        under = Some(node);
    }
    let top = under?;
    graph.connect(top, BiomeLayer::BIOMES, output, Output::BIOMES).then_some(())?;
    let size = [order.len() as f32 * COLUMN + 40.0, 5.0 * ROW + 60.0];
    let text = "Each biome where its masks lie, over those before it; the last over all.";
    graph.add_comment([left - 20.0, bottom - 60.0], size, "Biomes", text);
    Some(graph)
}

const COLUMN: f32 = 280.0;
const ROW: f32 = 190.0;

/// Lays nodes out a biome to a column, each kind of node in a row of its own.
struct Lay<'a> {
    graph: &'a mut Graph,
    at: [f32; 2],
    column: f32,
}

impl Lay<'_> {
    fn add(&mut self, row: usize, kind: NodeKind) -> NodeId {
        let at = [self.at[0] + self.column * COLUMN, self.at[1] + row as f32 * ROW];
        self.graph.add(kind, at)
    }

    fn wire(&mut self, from: Option<(NodeId, usize)>, to: NodeId, input: usize) {
        if let Some((node, output)) = from {
            let wired = self.graph.connect(node, output, to, input);
            debug_assert!(wired, "a written biome wires from {node:?} into {to:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::{Biomes, WorldGen, biomes::Place, starters};

    fn biome(temperature: [f32; 2], humidity: [f32; 2], height: Option<[f32; 2]>) -> BiomeDef {
        BiomeDef { temperature, humidity, height, ..BiomeDef::default() }
    }

    #[test]
    fn written_biomes_lie_where_the_climate_put_them_and_the_widest_lies_everywhere_else() {
        let world = starters()[1].world(7, 1.0);
        let defs = vec![
            biome([-50.0, 0.0], [0.0, 1.0], None),
            biome([0.0, 50.0], [0.0, 1.0], None),
            biome([-50.0, 50.0], [0.0, 1.0], Some([60.0, 2000.0])),
        ];
        let laid: Vec<Laid> = defs.iter().enumerate().map(|(at, def)| Laid::of(&format!("b{at}"), def)).collect();
        let graph = write_biomes(world.graph(), world.sea_level(), &laid, &[]).expect("written");
        let written = WorldGen::new(world.seed(), world.scale(), world.sea_level(), graph);
        assert!(written.faults().is_empty(), "{:?}", written.faults());
        assert!(written.has_biomes());
        // Every node of it runs on the GPU, the biomes riding in the rock's row.
        let program = written.gpu_program().unwrap_or_else(|left_out| panic!("not on the GPU: {left_out:?}"));
        assert_ne!(program.rock & crate::generate::BIOMES_IN_ROCK, 0);
        assert_eq!(written.graph().comments.len(), world.graph().comments.len() + 1);
        // The ground is the generator's own: Biome nodes choose biomes and lay no land of their own here.
        assert_eq!(written.height_at(130.0, -40.0).to_bits(), world.height_at(130.0, -40.0).to_bits());
        // The layers' references, by the nodes' numbers.
        let layers: Vec<Option<&str>> = written.biome_layers();
        let numbered = |reference: &str| layers.iter().position(|layer| *layer == Some(reference)).unwrap();
        let by_climate = Biomes::new(defs.clone(), 15.0, 0.3, 1).wandering(0.0, 1.0);
        let (mut agree, mut asked) = (0, 0);
        for i in 0..900 {
            let (x, z) = ((i % 30) as f32 * 211.0 - 3000.0, (i / 30) as f32 * 197.0 - 3000.0);
            let height = written.height_at(x, z);
            let (temperature, humidity) = written.climate(x, z, height);
            let above_sea = height - written.sea_level();
            let place = Place { temperature, humidity, above_sea, sunk: 0.0 };
            let Some(expected) = by_climate.at(x, z, place) else { continue };
            let laid = written.biomes(&[x], &[z]).unwrap()[0] as usize;
            assert!(laid > 0, "every place has one");
            asked += 1;
            agree += usize::from(laid - 1 == numbered(&format!("b{expected}")));
        }
        // Ragged borders and eased masks move a few places from one to the next.
        assert!(agree * 10 >= asked * 9, "{agree} of {asked}");
        // Nothing is written twice.
        assert!(write_biomes(written.graph(), written.sea_level(), &laid, &[]).is_none());
    }

    #[test]
    fn covers_lie_over_every_biome_in_the_order_they_are_listed() {
        let world = starters()[1].world(7, 1.0);
        let laid = [Laid::of("base", &biome([-50.0, 50.0], [0.0, 1.0], None))];
        let cover = |reference: &str| Laid {
            reference: reference.into(),
            temperature: None,
            humidity: None,
            height: Some([-1000.0, 3000.0]),
            sunk: None,
        };
        let graph = write_biomes(world.graph(), world.sea_level(), &laid, &[cover("first"), cover("second")]).unwrap();
        let written = WorldGen::new(world.seed(), world.scale(), world.sea_level(), graph);
        let layers = written.biome_layers();
        let top = written.biomes(&[10.0, -500.0], &[20.0, 800.0]).unwrap();
        assert!(
            top.iter().all(|&number| layers[number as usize - 1] == Some("second")),
            "the last cover lies over all"
        );
    }
}
