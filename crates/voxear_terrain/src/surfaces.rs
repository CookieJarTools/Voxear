//! What a terrain's ground is covered with: its surfaces, each a material
//! laid on the ground, bottom to top.
//!
//! The first surface is the ground under the rest, wherever the others
//! leave it bare. Each one above covers those below it as far as its cover
//! says at each sample: everywhere, nowhere until painted, or by the
//! ground's height and slope there and how warm and wet it is (its rules),
//! with what was painted added to that or taken from it. So rules can cover
//! a terrain in grass, with rock on its slopes and snow where it is cold,
//! sand where it is dry and hot, a brush can paint a path through the
//! grass, and a hill raised later is snowy without repainting. How warm and
//! wet it is comes from the world generator its ground was made by (see
//! [`ClimateSource`]), or from its height alone.
//!
//! Each sample's share of each surface is worked out from those covers
//! ([`weigh`]), and its four largest shares kept for drawing ([`Weights`]):
//! four surfaces' numbers and their shares out of 255, in two 32-bit words
//! a sample.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

use serde::{Deserialize, Serialize};

use crate::{
    brush::{Brush, add},
    composite::Dirty,
    file::TerrainFile,
    heights::{Heightmap, TILE_LEN, TILE_QUADS, TILE_SAMPLES},
    layers::{Area, Mask, smoothstep, stable_hash},
    noise::{self, NoiseStyle},
    raster::Rasters,
};

/// How many surfaces a terrain can have.
pub const MAX_SURFACES: usize = 32;

/// How many surfaces each sample keeps a share of.
pub const SHARES: usize = 4;

/// One surface: a material laid on the ground.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Surface {
    /// The material it is drawn with, by its GUID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// How many metres its pictures span before they repeat.
    #[serde(default = "four")]
    pub size: f32,
    /// How sharply it meets the surfaces beside it: blended evenly at 0,
    /// and towards 1 the higher of their height pictures standing through.
    #[serde(default = "half")]
    pub sharpness: f32,
    /// Drawn from the side as well as from above, where the ground is too
    /// steep for its pictures to lie on it unstretched.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub triplanar: bool,
    /// Where it covers the surfaces below it, before any painting.
    #[serde(default)]
    pub cover: Cover,
    /// With rules for its cover: between which heights and slopes.
    #[serde(default, skip_serializing_if = "Mask::is_none")]
    pub mask: Mask,
    /// How far the rules' edges wander, in metres for heights and degrees
    /// for slopes, so they do not run straight along the ground's lines.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub breakup: f32,
    /// How large the wanderings are, in metres.
    #[serde(default = "eight", skip_serializing_if = "is_eight")]
    pub breakup_size: f32,
    /// With rules for its cover: between which temperatures, in °C, and
    /// humidities, 0 to 1 (see [`Biome`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub humidity: Option<[f32; 2]>,
    /// The raster of its painting, which adds to its cover; 0 before it is
    /// painted.
    #[serde(default, skip_serializing_if = "is_nothing")]
    pub paint: u32,
    /// How far Track Makers press into it, as a share of their depth: 1
    /// for fresh snow, a half for mud, nothing for rock.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub tracks: f32,
    /// How many seconds its tracks take to fill in again, as snow falling
    /// does; 0 keeps them.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fills_in: f32,
    /// What lies on it or runs over it: nothing, water soaking it, water
    /// standing in its hollows and running down its slopes, or lava.
    #[serde(default, skip_serializing_if = "Liquid::is_none")]
    pub liquid: Liquid,
    /// Whether it sparkles in the sun, as snow and sand do.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub glitter: bool,
    /// How its pictures are laid so their repeats do not show: plainly, or
    /// in hexagons each moved and turned (see [`Tiling`]).
    #[serde(default, skip_serializing_if = "Tiling::is_plain")]
    pub tiling: Tiling,
    /// How much its colour wanders over the ground, 0 to 1, in patches
    /// some tens of metres across, lighter and darker, warmer and cooler.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub variation: f32,
    /// Far off, its pictures drawn again spanning this many metres and
    /// blended in from as many metres from the camera, so ground far off
    /// shows no small repeats; 0 for none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub far_size: f32,
    /// With rules for its cover: between which curvatures, in metres, the
    /// ground standing above (ridges, more than 0) or below (hollows, less)
    /// the ground `curvature_size` metres round it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curvature: Option<[f32; 2]>,
    #[serde(default = "eight", skip_serializing_if = "is_eight")]
    pub curvature_size: f32,
    /// With rules for its cover: between how many hectares of ground drain
    /// through the sample, uphill of it as far as [`FLOW_REACH`] samples,
    /// so it lies along gullies and streams.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<[f32; 2]>,
}

/// How a surface's pictures are laid on the ground.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tiling {
    /// Repeated as they are, every `size` metres.
    #[default]
    Plain,
    /// Laid in hexagons, each moved and turned by a hash of where it is and
    /// blended into its neighbours, so no repeat lines up with another:
    /// three samples in the place of one.
    Hex,
}

impl Tiling {
    pub const ALL: [Tiling; 2] = [Tiling::Plain, Tiling::Hex];

    pub fn name(self) -> &'static str {
        match self {
            Tiling::Plain => "Plain",
            Tiling::Hex => "Hex",
        }
    }

    fn is_plain(&self) -> bool {
        *self == Tiling::Plain
    }
}

/// What keeps a surface's pictures from showing their repeats, as the
/// renderer draws them: its tiling, colour variation and far span, and
/// past how many metres it is drawn as its average colour (the terrain's
/// basemap distance; 0 never).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Repeats {
    pub tiling: Tiling,
    pub variation: f32,
    pub far_size: f32,
    pub basemap: f32,
}

impl Surface {
    /// Its repeats as drawn on a terrain whose basemap starts `basemap`
    /// metres off.
    pub fn repeats(&self, basemap: f32) -> Repeats {
        Repeats { tiling: self.tiling, variation: self.variation, far_size: self.far_size, basemap }
    }
}

/// How many samples uphill a sample's flow is gathered from, each way: so a
/// tile is weighed alone, with its neighbours' samples as far as this.
pub const FLOW_REACH: u32 = 64;

/// Over how many metres a surface's curvature rule eases in.
const CURVATURE_FEATHER: f32 = 0.15;

/// What a rule reads of the ground round a sample, beyond its height and
/// slope, each worked out only when a surface asks: how far it stands
/// above the ground some metres round it, and how much ground drains
/// through it, in square metres.
pub struct Around<'a> {
    pub curvature: &'a dyn Fn(f32) -> f32,
    pub flow: &'a dyn Fn() -> f32,
}

impl Around<'_> {
    /// Flat ground nothing drains through.
    pub const FLAT: Around<'static> = Around { curvature: &|_| 0.0, flow: &|| 0.0 };
}

/// What lies on a surface or runs over it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Liquid {
    #[default]
    None,
    /// Soaked: darker and glossier, as rain leaves soil and stone.
    Wet,
    /// Soaked, with water standing in the ground's hollows (and tracks) and
    /// running down its slopes in rivulets.
    Puddles,
    /// Lava under a crust of the surface's own pictures, cracked into plates
    /// that ride downhill, glowing through the cracks.
    Lava,
}

impl Liquid {
    pub const ALL: [Liquid; 4] = [Liquid::None, Liquid::Wet, Liquid::Puddles, Liquid::Lava];

    pub fn name(self) -> &'static str {
        match self {
            Liquid::None => "None",
            Liquid::Wet => "Wet",
            Liquid::Puddles => "Puddles",
            Liquid::Lava => "Lava",
        }
    }

    fn is_none(&self) -> bool {
        *self == Liquid::None
    }
}

fn four() -> f32 {
    4.0
}

fn half() -> f32 {
    0.5
}

fn eight() -> f32 {
    8.0
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

fn is_eight(value: &f32) -> bool {
    *value == 8.0
}

fn is_nothing(value: &u32) -> bool {
    *value == 0
}

/// Where a surface covers those below it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cover {
    /// Only where it is painted.
    #[default]
    Painted,
    /// Everywhere, but where painting takes it away.
    Everywhere,
    /// Where the ground's height and slope are within its mask's ranges,
    /// and where it is painted.
    Rules,
}

impl Cover {
    pub const ALL: [Cover; 3] = [Cover::Painted, Cover::Everywhere, Cover::Rules];

    pub fn name(self) -> &'static str {
        match self {
            Cover::Painted => "Painted",
            Cover::Everywhere => "Everywhere",
            Cover::Rules => "Rules",
        }
    }
}

impl Surface {
    /// A surface of `material`, covering only where it is painted.
    pub fn new(material: Option<String>) -> Self {
        Self {
            material,
            size: four(),
            sharpness: half(),
            triplanar: false,
            cover: Cover::Painted,
            mask: Mask::default(),
            breakup: 0.0,
            breakup_size: eight(),
            temperature: None,
            humidity: None,
            paint: 0,
            tracks: 0.0,
            fills_in: 0.0,
            liquid: Liquid::None,
            glitter: false,
            tiling: Tiling::Plain,
            variation: 0.0,
            far_size: 0.0,
            curvature: None,
            curvature_size: eight(),
            flow: None,
        }
    }

    /// Whether its rules ask how much ground drains through a sample.
    pub fn reads_flow(&self) -> bool {
        self.cover == Cover::Rules && self.flow.is_some()
    }

    /// How much it covers the surfaces below it, by its cover alone, on
    /// ground `height` metres high rising `rise` metres a metre, at `(x, z)`
    /// metres from the corner; `index` is its place in the list, which
    /// seeds its wandering; `around` gives its curvature and flow there.
    pub fn rule(
        &self,
        index: usize,
        (height, rise): (f32, f32),
        [x, z]: [f32; 2],
        climate: &dyn Fn() -> (f32, f32),
        around: &Around,
    ) -> f32 {
        match self.cover {
            Cover::Painted => 0.0,
            Cover::Everywhere => 1.0,
            Cover::Rules => {
                let wander = if self.breakup > 0.0 {
                    let size = self.breakup_size.max(0.1);
                    let seed = 0x5EED_0000 ^ index as u32;
                    (noise::fractal(NoiseStyle::Fractal, x / size, z / size, 3, seed) * 2.0 - 1.0) * self.breakup
                } else {
                    0.0
                };
                let mut weight = self.mask.weight_by(height + wander, || rise.atan().to_degrees() + wander);
                if weight > 0.0 && (self.temperature.is_some() || self.humidity.is_some()) {
                    let (warmth, wet) = climate();
                    // Its edges wander as its height's do, a degree for every metre, a hundredth wetter for every 10.
                    let within = |range: Option<[f32; 2]>, value: f32, feather: f32| {
                        range.map_or(1.0, |[low, high]| {
                            smoothstep(low - feather, low, value) * (1.0 - smoothstep(high, high + feather, value))
                        })
                    };
                    weight *= within(self.temperature, warmth + wander * 0.5, CLIMATE_FEATHER.0);
                    weight *= within(self.humidity, wet + wander * 0.01, CLIMATE_FEATHER.1);
                }
                if weight > 0.0
                    && let Some([low, high]) = self.curvature
                {
                    // Its edges wander a tenth of a metre for every metre the heights' do.
                    let bulge = (around.curvature)(self.curvature_size.max(0.1)) + wander * 0.1;
                    let feather = CURVATURE_FEATHER;
                    weight *= smoothstep(low - feather, low, bulge) * (1.0 - smoothstep(high, high + feather, bulge));
                }
                if weight > 0.0
                    && let Some([low, high]) = self.flow
                {
                    // In hectares, eased in over a half and a double of its ends; its edges wander as its height's.
                    let log = |hectares: f32| hectares.max(1e-4).log2();
                    let area = log((around.flow)() / 10_000.0) + wander * 0.05;
                    let (low, high) = (log(low), log(high));
                    weight *= smoothstep(low - 1.0, low, area) * (1.0 - smoothstep(high, high + 1.0, area));
                }
                weight
            }
        }
    }

    /// The biome its climate's ranges are, if they are one's.
    pub fn biome(&self) -> Option<Biome> {
        Biome::ALL.into_iter().find(|biome| biome.ranges() == (self.temperature, self.humidity))
    }
}

/// Over how many °C and how much humidity a surface's climate rules ease in.
const CLIMATE_FEATHER: (f32, f32) = (3.0, 0.08);

/// A kind of country, by how warm and wet it is: what a surface's climate
/// rules can be set to at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Biome {
    Snow,
    Tundra,
    Taiga,
    Grassland,
    Forest,
    Desert,
    Savanna,
    Rainforest,
}

impl Biome {
    pub const ALL: [Biome; 8] = [
        Biome::Snow,
        Biome::Tundra,
        Biome::Taiga,
        Biome::Grassland,
        Biome::Forest,
        Biome::Desert,
        Biome::Savanna,
        Biome::Rainforest,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Biome::Snow => "Snow",
            Biome::Tundra => "Tundra",
            Biome::Taiga => "Taiga",
            Biome::Grassland => "Grassland",
            Biome::Forest => "Forest",
            Biome::Desert => "Desert",
            Biome::Savanna => "Savanna",
            Biome::Rainforest => "Rainforest",
        }
    }

    /// Its temperatures, in °C, and humidities, 0 to 1, each none for any.
    pub fn ranges(self) -> (Option<[f32; 2]>, Option<[f32; 2]>) {
        match self {
            Biome::Snow => (Some([-60.0, -2.0]), None),
            Biome::Tundra => (Some([-60.0, 4.0]), Some([0.0, 0.6])),
            Biome::Taiga => (Some([-2.0, 10.0]), Some([0.45, 1.0])),
            Biome::Grassland => (Some([4.0, 22.0]), Some([0.25, 0.55])),
            Biome::Forest => (Some([6.0, 22.0]), Some([0.5, 1.0])),
            Biome::Desert => (Some([18.0, 60.0]), Some([0.0, 0.25])),
            Biome::Savanna => (Some([20.0, 60.0]), Some([0.25, 0.55])),
            Biome::Rainforest => (Some([20.0, 60.0]), Some([0.6, 1.0])),
        }
    }
}

/// Where a terrain's climate comes from: the world generator its ground was
/// made by, and where its corner is in that world. With none, it is 15 °C
/// at nothing high, cooling 6.5 °C for every 1000 m up, and half wet.
#[derive(Clone, Copy, Default)]
pub struct ClimateSource<'a> {
    pub world: Option<&'a crate::generate::WorldGen>,
    pub position: [f32; 2],
}

impl ClimateSource<'_> {
    /// How warm and wet it is at `(x, z)`, in metres from the terrain's
    /// corner, on ground `height` metres high.
    pub fn at(&self, x: f32, z: f32, height: f32) -> (f32, f32) {
        match self.world {
            Some(world) => world.climate(x + self.position[0], z + self.position[1], height),
            None => (15.0 - 6.5 * height / 1000.0, 0.5),
        }
    }
}

/// A hash of everything about these surfaces that decides where each
/// covers, for knowing when the shares kept were worked out from others.
/// What they look like (material, size, sharpness) is left out.
pub fn hash_surfaces(surfaces: &[Surface]) -> u64 {
    let mut text = format!("{}", surfaces.len());
    for surface in surfaces {
        let toml = toml::to_string(&surface.mask).unwrap_or_default();
        text.push_str(&format!(
            "\n{:?} {} {} {} {toml} {:?} {:?}",
            surface.cover, surface.breakup, surface.breakup_size, surface.paint, surface.temperature, surface.humidity
        ));
        if surface.curvature.is_some() || surface.flow.is_some() {
            text.push_str(&format!(" {:?} {} {:?}", surface.curvature, surface.curvature_size, surface.flow));
        }
    }
    // Never 0, which a file writes for none kept.
    stable_hash(text.as_bytes()).max(1)
}

/// One tile's shares: for each sample, row after row, the numbers of its
/// four surfaces with the largest shares, a byte each, then their shares,
/// out of 255, a byte each.
#[derive(Clone, Debug, PartialEq)]
pub struct WeightTile {
    samples: Box<[[u32; 2]]>,
}

impl WeightTile {
    /// A tile all of surface `surface`.
    pub fn all(surface: u8) -> Self {
        Self::from_samples(vec![[u32::from(surface), 255]; TILE_LEN])
    }

    pub fn from_samples(samples: Vec<[u32; 2]>) -> Self {
        assert_eq!(samples.len(), TILE_LEN, "a tile has {TILE_LEN} samples");
        Self { samples: samples.into_boxed_slice() }
    }

    pub fn samples(&self) -> &[[u32; 2]] {
        &self.samples
    }

    /// Sample `(x, z)`'s surfaces and their shares out of 255, largest
    /// first.
    pub fn shares(&self, x: u32, z: u32) -> [(u8, u8); SHARES] {
        let [surfaces, shares] = self.samples[(z * TILE_SAMPLES + x) as usize];
        std::array::from_fn(|i| ((surfaces >> (8 * i)) as u8, (shares >> (8 * i)) as u8))
    }
}

/// Every tile's shares, laid out as the terrain's heights are.
#[derive(Clone, Debug)]
pub struct Weights {
    tiles_x: u32,
    tiles_z: u32,
    tiles: Vec<Arc<WeightTile>>,
}

impl PartialEq for Weights {
    fn eq(&self, other: &Self) -> bool {
        (self.tiles_x, self.tiles_z) == (other.tiles_x, other.tiles_z)
            && self.tiles.iter().zip(&other.tiles).all(|(a, b)| Arc::ptr_eq(a, b) || a == b)
    }
}

impl Weights {
    pub fn from_tiles(tiles_x: u32, tiles_z: u32, tiles: Vec<Arc<WeightTile>>) -> Self {
        assert_eq!(tiles.len(), (tiles_x * tiles_z) as usize, "shares for every tile");
        Self { tiles_x, tiles_z, tiles }
    }

    pub fn tiles_x(&self) -> u32 {
        self.tiles_x
    }

    pub fn tiles_z(&self) -> u32 {
        self.tiles_z
    }

    /// Every tile, row after row along z.
    pub fn tiles(&self) -> &[Arc<WeightTile>] {
        &self.tiles
    }

    pub fn tile(&self, x: u32, z: u32) -> &Arc<WeightTile> {
        &self.tiles[(z * self.tiles_x + x) as usize]
    }

    /// Whether they are laid out as `heights` are.
    pub fn fits(&self, heights: &Heightmap) -> bool {
        (self.tiles_x, self.tiles_z) == (heights.tiles_x(), heights.tiles_z())
    }

    /// The shares at sample `(x, z)` of the whole terrain, each clamped to
    /// its edges, largest first.
    pub fn shares_at(&self, x: i64, z: i64) -> [(u8, u8); SHARES] {
        let (qx, qz) = (i64::from(self.tiles_x * TILE_QUADS), i64::from(self.tiles_z * TILE_QUADS));
        let (x, z) = (x.clamp(0, qx) as u32, z.clamp(0, qz) as u32);
        let tx = (x / TILE_QUADS).min(self.tiles_x - 1);
        let tz = (z / TILE_QUADS).min(self.tiles_z - 1);
        self.tile(tx, tz).shares(x - tx * TILE_QUADS, z - tz * TILE_QUADS)
    }

    /// The surface with the largest share at the sample nearest `(x, z)`,
    /// in metres from the corner of ground `spacing` metres between samples:
    /// for which sound a footstep makes.
    pub fn surface_at(&self, spacing: f32, x: f32, z: f32) -> usize {
        let at = |v: f32| (v / spacing).round() as i64;
        usize::from(self.shares_at(at(x), at(z))[0].0)
    }
}

/// The ground's height there and how steeply it rises, in metres a metre.
pub(crate) fn slope_at(heights: &Heightmap, x: i64, z: i64) -> (f32, f32) {
    slope_of(&|x, z| heights.sample(x, z), heights.spacing(), x, z)
}

/// The height at sample `(x, z)` of ground whose samples `sample` gives,
/// `spacing` metres apart, and how steeply it rises there.
pub(crate) fn slope_of(sample: &impl Fn(i64, i64) -> f32, spacing: f32, x: i64, z: i64) -> (f32, f32) {
    let dx = sample(x + 1, z) - sample(x - 1, z);
    let dz = sample(x, z + 1) - sample(x, z - 1);
    (sample(x, z), (dx * dx + dz * dz).sqrt() / (2.0 * spacing))
}

/// How much surface `index` covers those below it at sample `(x, z)`: its
/// rule's cover with its painting added.
fn cover_at(
    file: &TerrainFile,
    rasters: &Rasters,
    index: usize,
    x: i64,
    z: i64,
    ground: (f32, f32),
    climate: &dyn Fn() -> (f32, f32),
    around: &Around,
) -> f32 {
    let surface = &file.surfaces[index];
    let spacing = file.spacing();
    let rule = surface.rule(index, ground, [x as f32 * spacing, z as f32 * spacing], climate, around);
    let painted = if surface.paint == 0 { 0.0 } else { rasters.sample(surface.paint, x, z) };
    (rule + painted).clamp(0.0, 1.0)
}

/// How far sample `(x, z)` stands above the ground `size` metres round
/// it, the mean of eight samples about that far off: more than 0 on a
/// ridge, less in a hollow.
pub fn curvature_of(sample: &impl Fn(i64, i64) -> f32, spacing: f32, size: f32, x: i64, z: i64) -> f32 {
    let r = (size / spacing).round().max(1.0) as i64;
    // The diagonals as far off as the sides, near enough.
    let d = ((size / spacing) * std::f32::consts::FRAC_1_SQRT_2).round().max(1.0) as i64;
    let ring = [(r, 0), (-r, 0), (0, r), (0, -r), (d, d), (d, -d), (-d, d), (-d, -d)];
    let mean = ring.iter().map(|&(dx, dz)| sample(x + dx, z + dz)).sum::<f32>() / 8.0;
    sample(x, z) - mean
}

/// How much ground drains through each sample of a tile, in square metres:
/// water from each sample shared among those below it round it by how
/// steeply each is lower, gathered from as far as [`FLOW_REACH`] samples
/// past the tile, so a tile is worked out alone and the same beside any
/// neighbours.
pub struct FlowTile {
    first: [i64; 2],
    side: usize,
    area: Vec<f32>,
}

impl FlowTile {
    /// The flow over tile samples from `first`, `TILE_SAMPLES` each way,
    /// of ground whose samples `sample` gives `spacing` metres apart.
    pub fn of(sample: &impl Fn(i64, i64) -> f32, spacing: f32, first: [i64; 2]) -> Self {
        let reach = i64::from(FLOW_REACH);
        let side = (TILE_SAMPLES + 2 * FLOW_REACH) as usize;
        let start = [first[0] - reach, first[1] - reach];
        let heights: Vec<f32> =
            (0..side * side).map(|i| sample(start[0] + (i % side) as i64, start[1] + (i / side) as i64)).collect();
        let mut order: Vec<u32> = (0..(side * side) as u32).collect();
        order.sort_unstable_by(|&a, &b| heights[b as usize].total_cmp(&heights[a as usize]));
        let mut area = vec![spacing * spacing; side * side];
        const NEAR: [(i32, i32, f32); 8] = [
            (1, 0, 1.0),
            (-1, 0, 1.0),
            (0, 1, 1.0),
            (0, -1, 1.0),
            (1, 1, std::f32::consts::FRAC_1_SQRT_2),
            (1, -1, std::f32::consts::FRAC_1_SQRT_2),
            (-1, 1, std::f32::consts::FRAC_1_SQRT_2),
            (-1, -1, std::f32::consts::FRAC_1_SQRT_2),
        ];
        // From the highest down, each sample's water handed on before any it was handed reaches it.
        for &at in &order {
            let at = at as usize;
            let (x, z) = ((at % side) as i32, (at / side) as i32);
            let here = heights[at];
            let mut drops = [0.0f32; 8];
            let mut total = 0.0;
            for (k, &(dx, dz, near)) in NEAR.iter().enumerate() {
                let (nx, nz) = (x + dx, z + dz);
                if nx < 0 || nz < 0 || nx >= side as i32 || nz >= side as i32 {
                    continue;
                }
                let drop = (here - heights[nz as usize * side + nx as usize]) * near;
                if drop > 0.0 {
                    drops[k] = drop.powf(1.1);
                    total += drops[k];
                }
            }
            if total <= 0.0 {
                continue;
            }
            let water = area[at];
            for (k, &(dx, dz, _)) in NEAR.iter().enumerate() {
                if drops[k] > 0.0 {
                    area[(z + dz) as usize * side + (x + dx) as usize] += water * drops[k] / total;
                }
            }
        }
        Self { first: start, side, area }
    }

    /// The flow at sample `(x, z)` of the whole terrain; nothing off it.
    pub fn at(&self, x: i64, z: i64) -> f32 {
        let (x, z) = (x - self.first[0], z - self.first[1]);
        if x < 0 || z < 0 || x >= self.side as i64 || z >= self.side as i64 {
            return 0.0;
        }
        self.area[z as usize * self.side + x as usize]
    }
}

/// The shares of sample `(x, z)` of the whole terrain, packed, its ground
/// from `sample`, its climate from `climate` and its flow from `flow`.
fn shares_of(
    file: &TerrainFile,
    sample: &impl Fn(i64, i64) -> f32,
    rasters: &Rasters,
    (climate, flow): (ClimateSource, Option<&FlowTile>),
    x: i64,
    z: i64,
) -> [u32; 2] {
    let ground = slope_of(sample, file.spacing(), x, z);
    let curvature = |size: f32| curvature_of(sample, file.spacing(), size, x, z);
    let flow_here = || flow.map_or(0.0, |flow| flow.at(x, z));
    let around = Around { curvature: &curvature, flow: &flow_here };
    // Worked out once a sample, and only for a surface that asks.
    let known = std::cell::Cell::new(None);
    let spacing = file.spacing();
    let climate_here = || {
        let found = known.get().unwrap_or_else(|| climate.at(x as f32 * spacing, z as f32 * spacing, ground.0));
        known.set(Some(found));
        found
    };
    let count = file.surfaces.len().min(MAX_SURFACES);
    // From the top down: each surface takes its cover of what those above left, the first all that is left.
    let mut best = [(0u32, 0.0f32); SHARES];
    let mut left = 1.0f32;
    for index in (0..count).rev() {
        let cover = if index == 0 { 1.0 } else { cover_at(file, rasters, index, x, z, ground, &climate_here, &around) };
        let share = left * cover;
        left -= share;
        if share > best[SHARES - 1].1 {
            best[SHARES - 1] = (index as u32, share);
            best.sort_by(|a, b| b.1.total_cmp(&a.1));
        }
        if left <= 0.0 {
            break;
        }
    }
    pack(&best)
}

/// Four surfaces' shares, largest first, as out of 255 together.
pub(crate) fn pack(best: &[(u32, f32); SHARES]) -> [u32; 2] {
    let total: f32 = best.iter().map(|(_, share)| share).sum();
    if total <= 0.0 {
        return [best[0].0, 255];
    }
    let mut bytes = best.map(|(_, share)| (share / total * 255.0).round() as i32);
    // Rounded to make exactly 255, the largest taking up what rounding left.
    bytes[0] += 255 - bytes.iter().sum::<i32>();
    let mut surfaces = 0u32;
    let mut shares = 0u32;
    for (i, ((surface, _), byte)) in best.iter().zip(bytes).enumerate() {
        surfaces |= (surface & 0xFF) << (8 * i);
        shares |= (byte.clamp(0, 255) as u32) << (8 * i);
    }
    [surfaces, shares]
}

/// The samples of tile `(tx, tz)` (from 0 to `TILE_QUADS` each way, `[x0,
/// z0, x1, z1]`) any of `areas` reach, one more each way for the slope, or
/// `None` where none do.
pub(crate) fn samples_under(areas: &[Area], spacing: f32, tx: u32, tz: u32) -> Option<[u32; 4]> {
    let (ox, oz) = (i64::from(tx * TILE_QUADS), i64::from(tz * TILE_QUADS));
    let quads = i64::from(TILE_QUADS);
    let mut found: Option<[i64; 4]> = None;
    for &[x0, z0, x1, z1] in areas {
        let first = |v: f32, o: i64| ((v / spacing).floor() as i64 - 1 - o).max(0);
        let last = |v: f32, o: i64| ((v / spacing).ceil() as i64 + 1 - o).min(quads);
        let rect = [first(x0, ox), first(z0, oz), last(x1, ox), last(z1, oz)];
        if rect[0] > rect[2] || rect[1] > rect[3] {
            continue;
        }
        found =
            Some(found.map_or(rect, |[a, b, c, d]| [a.min(rect[0]), b.min(rect[1]), c.max(rect[2]), d.max(rect[3])]));
    }
    found.map(|rect| rect.map(|v| v as u32))
}

/// The shares of `file`'s surfaces over `heights`: the `dirty` samples
/// worked out again, the rest kept from `previous` when it is laid out as
/// the heights are. `None` for a terrain with no surfaces.
pub fn weigh(
    file: &TerrainFile,
    heights: &Heightmap,
    rasters: &Rasters,
    climate: ClimateSource,
    previous: Option<&Weights>,
    dirty: &Dirty,
) -> Option<Weights> {
    if file.surfaces.is_empty() {
        return None;
    }
    let (tiles_x, tiles_z) = (heights.tiles_x(), heights.tiles_z());
    let fits = previous.filter(|previous| previous.fits(heights));
    // A change reaches the flow of ground as far downhill as flow is gathered from.
    let reads_flow = file.surfaces.iter().any(Surface::reads_flow);
    let widened;
    let dirty = match dirty {
        Dirty::Areas(areas) if reads_flow => {
            let by = FLOW_REACH as f32 * heights.spacing();
            widened =
                Dirty::Areas(areas.iter().map(|&[x0, z0, x1, z1]| [x0 - by, z0 - by, x1 + by, z1 + by]).collect());
            &widened
        }
        _ => dirty,
    };
    let whole = [0, 0, TILE_QUADS, TILE_QUADS];
    let every = || (0..tiles_x * tiles_z).map(|i| (i % tiles_x, i / tiles_x, whole)).collect();
    let wanted: Vec<(u32, u32, [u32; 4])> = match (dirty, fits) {
        (Dirty::All, _) | (_, None) => every(),
        (Dirty::Tiles(list), Some(_)) => {
            list.iter().filter(|&&(x, z)| x < tiles_x && z < tiles_z).map(|&(x, z)| (x, z, whole)).collect()
        }
        (Dirty::Areas(areas), Some(_)) => (0..tiles_x * tiles_z)
            .filter_map(|i| {
                let (tx, tz) = (i % tiles_x, i / tiles_x);
                samples_under(areas, heights.spacing(), tx, tz).map(|rect| (tx, tz, rect))
            })
            .collect(),
    };
    let made = Mutex::new(Vec::with_capacity(wanted.len()));
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(wanted.len().max(1));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(tx, tz, [x0, z0, x1, z1])) = wanted.get(at) else { break };
                    let mut samples = match fits {
                        Some(previous) => previous.tile(tx, tz).samples().to_vec(),
                        None => vec![[0, 255]; TILE_LEN],
                    };
                    let (ox, oz) = (i64::from(tx * TILE_QUADS), i64::from(tz * TILE_QUADS));
                    let sample = |x, z| heights.sample(x, z);
                    let flow = reads_flow.then(|| FlowTile::of(&sample, heights.spacing(), [ox, oz]));
                    for z in z0..=z1 {
                        for x in x0..=x1 {
                            let (at_x, at_z) = (ox + i64::from(x), oz + i64::from(z));
                            samples[(z * TILE_SAMPLES + x) as usize] =
                                shares_of(file, &sample, rasters, (climate, flow.as_ref()), at_x, at_z);
                        }
                    }
                    made.lock().expect("never poisoned").push((tx, tz, WeightTile::from_samples(samples)));
                }
            });
        }
    });
    let mut tiles: Vec<Option<Arc<WeightTile>>> = match fits {
        Some(previous) => previous.tiles.iter().cloned().map(Some).collect(),
        None => vec![None; (tiles_x * tiles_z) as usize],
    };
    for (tx, tz, tile) in made.into_inner().expect("never poisoned") {
        tiles[(tz * tiles_x + tx) as usize] = Some(Arc::new(tile));
    }
    let tiles = tiles.into_iter().map(|tile| tile.expect("every tile made or kept")).collect();
    Some(Weights { tiles_x, tiles_z, tiles })
}

/// One tile's shares, its first sample `first` samples from the terrain's
/// corner each way, over ground whose samples `sample` gives, as far as a
/// sample past the tile: for a tile of a terrain without end, made alone.
pub fn weigh_tile(
    file: &TerrainFile,
    sample: &impl Fn(i64, i64) -> f32,
    rasters: &Rasters,
    climate: ClimateSource,
    first: [i64; 2],
) -> WeightTile {
    let mut samples = Vec::with_capacity(TILE_LEN);
    let flow = file.surfaces.iter().any(Surface::reads_flow).then(|| FlowTile::of(sample, file.spacing(), first));
    for z in 0..i64::from(TILE_SAMPLES) {
        for x in 0..i64::from(TILE_SAMPLES) {
            let climate = (climate, flow.as_ref());
            samples.push(shares_of(file, sample, rasters, climate, first[0] + x, first[1] + z));
        }
    }
    WeightTile::from_samples(samples)
}

/// Gives surface `surface` and every surface above it a raster to paint
/// into, those that have none; true if any was given one.
pub fn ready_to_paint(file: &mut TerrainFile, rasters: &Rasters, surface: usize) -> bool {
    let mut changed = false;
    // The first surface is the ground under the rest, never painted into.
    for index in surface.max(1)..file.surfaces.len() {
        if file.surfaces[index].paint == 0 {
            file.surfaces[index].paint = rasters.next_raster(file.rasters_in_use());
            changed = true;
        }
    }
    changed
}

/// How fast painting brings the cover to where it is going at full
/// strength: the share of the way it goes in a second.
const PAINT_PULL: f32 = 8.0;

/// One dab of paint for surface `surface`, of `brush`'s size and strength,
/// at `at` (metres from the corner), held for `amount` seconds: laying the
/// surface over the others there, or with `erase` (Shift) taking it away.
/// Surface `surface` and those above must be ready to paint
/// ([`ready_to_paint`]). Returns the area it changed.
#[allow(clippy::too_many_arguments)]
#[allow(clippy::too_many_arguments)]
pub fn paint(
    file: &TerrainFile,
    (heights, climate): (&Heightmap, ClimateSource),
    rasters: &mut Rasters,
    surface: usize,
    brush: &Brush,
    at: [f32; 2],
    amount: f32,
    erase: bool,
) -> Area {
    let spacing = file.spacing();
    let radius = brush.radius.max(spacing);
    let quads = i64::from(file.tiles() * TILE_QUADS);
    let first = |v: f32| (((v - radius) / spacing).floor() as i64).clamp(0, quads);
    let last = |v: f32| (((v + radius) / spacing).ceil() as i64).clamp(0, quads);
    let (x0, x1, z0, z1) = (first(at[0]), last(at[0]), first(at[1]), last(at[1]));
    let area = [x0 as f32 * spacing, z0 as f32 * spacing, x1 as f32 * spacing, z1 as f32 * spacing];
    let count = file.surfaces.len();
    if surface >= count || (erase && surface == 0) {
        return area;
    }
    let strength = brush.strength.clamp(0.0, 1.0);
    let sample = |x, z| heights.sample(x, z);
    // The flow of the tile under the brush's middle, which reaches past it further than a brush does.
    let tile_first = |v: f32| ((v / spacing) as i64).div_euclid(i64::from(TILE_QUADS)) * i64::from(TILE_QUADS);
    let flow = (file.surfaces.iter().any(Surface::reads_flow))
        .then(|| FlowTile::of(&sample, spacing, [tile_first(at[0]), tile_first(at[1])]));
    for z in z0..=z1 {
        for x in x0..=x1 {
            let distance = ((x as f32 * spacing - at[0]).powi(2) + (z as f32 * spacing - at[1]).powi(2)).sqrt();
            let falloff = 1.0 - smoothstep(0.0, 1.0, distance / radius);
            if falloff <= 0.0 {
                continue;
            }
            let pull = (strength * falloff * amount * PAINT_PULL).min(1.0);
            let ground = slope_at(heights, x, z);
            let here = || climate.at(x as f32 * spacing, z as f32 * spacing, ground.0);
            let curvature = |size: f32| curvature_of(&sample, spacing, size, x, z);
            let flow_here = || flow.as_ref().map_or(0.0, |flow| flow.at(x, z));
            let around = Around { curvature: &curvature, flow: &flow_here };
            // The surface brought towards covering all, or nothing; those above it towards nothing, so it shows.
            let towards = |rasters: &mut Rasters, index: usize, goal: f32| {
                let raster = file.surfaces[index].paint;
                if raster == 0 {
                    return;
                }
                let change = (goal - cover_at(file, rasters, index, x, z, ground, &here, &around)) * pull;
                if change != 0.0 {
                    add(rasters, raster, x, z, change);
                }
            };
            if erase {
                towards(rasters, surface, 0.0);
                continue;
            }
            if surface > 0 {
                towards(rasters, surface, 1.0);
            }
            for above in surface + 1..count {
                towards(rasters, above, 0.0);
            }
        }
    }
    area
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A terrain 256 m across rising 1 m every 10 m along x, with
    /// `surfaces`.
    fn sloped(surfaces: Vec<Surface>) -> (TerrainFile, Heightmap) {
        let file = TerrainFile { size: 256.0, resolution: 257, surfaces, ..TerrainFile::default() };
        let heights = Heightmap::from_fn(1, 1, 1.0, |x, _| x * 0.1);
        (file, heights)
    }

    fn total(shares: [(u8, u8); SHARES]) -> u32 {
        shares.iter().map(|(_, share)| u32::from(*share)).sum()
    }

    #[test]
    fn surfaces_cover_by_climate_snow_where_cold_and_desert_where_hot_and_dry() {
        // Ground rising from nothing to 3 km along x, with no generator: 0 °C at about 2300 m.
        let mut snow = Surface::new(None);
        snow.cover = Cover::Rules;
        (snow.temperature, snow.humidity) = Biome::Snow.ranges();
        assert_eq!(snow.biome(), Some(Biome::Snow));
        let file = TerrainFile {
            size: 1024.0,
            resolution: 257,
            surfaces: vec![Surface::new(None), snow],
            ..TerrainFile::default()
        };
        let heights = Heightmap::from_fn(1, 1, 4.0, |x, _| x * 3.0);
        let none = ClimateSource::default();
        let weights = weigh(&file, &heights, &Rasters::default(), none, None, &Dirty::All).expect("surfaces");
        assert_eq!(weights.surface_at(4.0, 100.0, 5.0), 0, "300 m up: no snow");
        assert_eq!(weights.surface_at(4.0, 950.0, 5.0), 1, "2850 m up: snow");
        // With a generator, a Desert surface where its world is hot and dry, and none where it is wet.
        let world = crate::generate::WorldGen::from(crate::generate::Landmass {
            climate: crate::generate::Climate {
                temperature: 25.0,
                humidity: 0.25,
                humidity_range: 0.3,
                ..Default::default()
            },
            ..crate::generate::Preset::BattlefieldPlains.landmass()
        });
        let mut desert = Surface::new(None);
        desert.cover = Cover::Rules;
        (desert.temperature, desert.humidity) = Biome::Desert.ranges();
        let file = TerrainFile {
            size: 1024.0,
            resolution: 257,
            surfaces: vec![Surface::new(None), desert],
            ..TerrainFile::default()
        };
        let flat = Heightmap::flat(1, 1, 4.0, 10.0);
        let mut checked = (0, 0);
        for position in [[0.0, 0.0], [4000.0, 0.0], [0.0, 9000.0], [12000.0, 5000.0], [20000.0, 20000.0]] {
            let source = ClimateSource { world: Some(&world), position };
            let weights = weigh(&file, &flat, &Rasters::default(), source, None, &Dirty::All).expect("surfaces");
            for i in 0..25 {
                let (x, z) = (40.0 + (i % 5) as f32 * 220.0, 40.0 + (i / 5) as f32 * 220.0);
                let (warmth, wet) = source.at(x, z, 10.0);
                let surface = weights.surface_at(4.0, x, z);
                // All desert inside its ranges, none past their feathers.
                if wet < 0.25 && warmth > 18.0 {
                    assert_eq!(surface, 1, "desert where it is {warmth} °C and {wet} wet");
                    checked.0 += 1;
                } else if wet > 0.34 {
                    assert_eq!(surface, 0, "none where it is {wet} wet");
                    checked.1 += 1;
                }
            }
        }
        assert!(checked.0 > 0 && checked.1 > 0, "dry and wet places both seen: {checked:?}");
    }

    #[test]
    fn the_first_surface_covers_what_the_rest_leave_and_shares_make_255() {
        let mut high = Surface::new(None);
        high.cover = Cover::Rules;
        high.mask = Mask { height: Some([10.0, 100.0]), slope: None, feather: 4.0 };
        let (file, heights) = sloped(vec![Surface::new(None), high]);
        let weights =
            weigh(&file, &heights, &Rasters::default(), ClimateSource::default(), None, &Dirty::All).expect("surfaces");
        let tile = weights.tile(0, 0);
        assert_eq!(tile.shares(20, 5)[0], (0, 255), "2 m up: the ground's surface alone");
        assert_eq!(tile.shares(200, 5)[0], (1, 255), "20 m up: the high one");
        // Eased in over the feather, from 6 m to 10 m up: halfway at 8 m.
        let between = tile.shares(80, 5);
        assert_eq!(total(between), 255);
        let high_share = between.iter().find(|(s, _)| *s == 1).map(|(_, w)| *w).unwrap();
        assert!((126..=129).contains(&high_share), "{between:?}");
        for x in (0..=256).step_by(7) {
            assert_eq!(total(tile.shares(x, 100)), 255);
        }
        assert_eq!(weights.surface_at(1.0, 200.0, 5.0), 1);
    }

    #[test]
    fn painting_lays_a_surface_over_those_above_it_and_erasing_takes_it_away() {
        let mut snow = Surface::new(None);
        snow.cover = Cover::Everywhere;
        let (mut file, heights) = sloped(vec![Surface::new(None), Surface::new(None), snow]);
        let mut rasters = Rasters::default();
        assert!(ready_to_paint(&mut file, &rasters, 1));
        assert!(file.surfaces[1].paint != 0 && file.surfaces[2].paint != file.surfaces[1].paint);
        assert_eq!(file.surfaces[0].paint, 0, "the first surface is never painted into");
        assert!(!ready_to_paint(&mut file, &rasters, 1), "ready already");
        let brush = Brush { radius: 6.0, strength: 1.0, ..Brush::default() };
        for _ in 0..10 {
            paint(&file, (&heights, ClimateSource::default()), &mut rasters, 1, &brush, [100.0, 100.0], 0.2, false);
        }
        let weights = weigh(&file, &heights, &rasters, ClimateSource::default(), None, &Dirty::All).unwrap();
        assert_eq!(weights.shares_at(100, 100)[0].0, 1, "painted over the snow");
        assert_eq!(weights.shares_at(130, 100)[0], (2, 255), "the snow beyond the brush");
        // The ground's own surface painted back over both, then the snow taken away there.
        let before = weights.clone();
        ready_to_paint(&mut file, &rasters, 0);
        for _ in 0..10 {
            paint(&file, (&heights, ClimateSource::default()), &mut rasters, 0, &brush, [100.0, 100.0], 0.2, false);
        }
        let weights = weigh(
            &file,
            &heights,
            &rasters,
            ClimateSource::default(),
            Some(&before),
            &Dirty::Areas(vec![[90.0, 90.0, 110.0, 110.0]]),
        );
        let weights = weights.unwrap();
        assert_eq!(weights.shares_at(100, 100)[0].0, 0);
        assert!(!Arc::ptr_eq(weights.tile(0, 0), before.tile(0, 0)));
        for _ in 0..10 {
            paint(&file, (&heights, ClimateSource::default()), &mut rasters, 2, &brush, [40.0, 40.0], 0.2, true);
        }
        let weights = weigh(&file, &heights, &rasters, ClimateSource::default(), None, &Dirty::All).unwrap();
        assert_eq!(weights.shares_at(40, 40)[0].0, 0, "snow erased to the ground below");
    }

    #[test]
    fn worked_out_again_over_an_area_matches_worked_out_whole() {
        let mut steep = Surface::new(None);
        steep.cover = Cover::Rules;
        steep.mask = Mask { height: None, slope: Some([3.0, 90.0]), feather: 1.0 };
        steep.breakup = 2.0;
        let (file, heights) = sloped(vec![Surface::new(None), steep]);
        let whole = weigh(&file, &heights, &Rasters::default(), ClimateSource::default(), None, &Dirty::All).unwrap();
        // Steeper ground in one place, and only there worked out again.
        let steeper =
            Heightmap::from_fn(1, 1, 1.0, |x, z| x * 0.1 + if (60.0..70.0).contains(&z) { x * 0.2 } else { 0.0 });
        let area = Dirty::Areas(vec![[0.0, 59.0, 256.0, 71.0]]);
        let part = weigh(&file, &steeper, &Rasters::default(), ClimateSource::default(), Some(&whole), &area).unwrap();
        let fresh = weigh(&file, &steeper, &Rasters::default(), ClimateSource::default(), None, &Dirty::All).unwrap();
        assert_eq!(part.tile(0, 0).samples(), fresh.tile(0, 0).samples());
        assert_ne!(part.tile(0, 0).samples(), whole.tile(0, 0).samples());
    }

    /// A surface by rules alone, on top of the ground.
    fn ruled(how: impl FnOnce(&mut Surface)) -> Vec<Surface> {
        let mut surface = Surface::new(None);
        surface.cover = Cover::Rules;
        how(&mut surface);
        vec![Surface::new(None), surface]
    }

    #[test]
    fn curvature_rules_cover_ridges_and_hollows_and_not_the_slopes_between() {
        // Ridges along z every 64 m, hollows between them, 6 m apart in height.
        let heights = Heightmap::from_fn(1, 1, 1.0, |x, _| 3.0 * (x * std::f32::consts::TAU / 64.0).cos());
        let sample = |x, z| heights.sample(x, z);
        assert!(curvature_of(&sample, 1.0, 8.0, 64, 100) > 0.4, "a ridge stands over the ground round it");
        assert!(curvature_of(&sample, 1.0, 8.0, 96, 100) < -0.4, "a hollow lies under it");
        assert!(curvature_of(&sample, 1.0, 8.0, 80, 100).abs() < 0.05, "a slope between, neither");
        let tops = ruled(|surface| surface.curvature = Some([0.4, 100.0]));
        let file = TerrainFile { size: 256.0, resolution: 257, surfaces: tops, ..TerrainFile::default() };
        let weights = weigh(&file, &heights, &Rasters::default(), ClimateSource::default(), None, &Dirty::All).unwrap();
        let top = |x| weights.shares_at(x, 100)[0];
        assert_eq!(top(64), (1, 255), "the ridge's top covered");
        assert_eq!(top(80), (0, 255), "the slope bare");
        assert_eq!(top(96), (0, 255), "the hollow bare");
    }

    #[test]
    fn flow_gathers_down_a_valley_and_a_flow_rule_covers_its_floor() {
        // A valley along z, falling 1 m in 10 towards +z, its sides rising 1 m in 2 each way from x = 128.
        let valley = |x: f32, z: f32| (x - 128.0).abs() * 0.5 - z * 0.1;
        let heights = Heightmap::from_fn(1, 1, 1.0, valley);
        let sample = |x, z| heights.sample(x, z);
        let flow = FlowTile::of(&sample, 1.0, [0, 0]);
        // Its floor near the bottom has all of the valley's sides above it running in: thousands of square metres.
        assert!(flow.at(128, 240) > 10_000.0, "its floor: {}", flow.at(128, 240));
        assert!(flow.at(128, 240) > flow.at(128, 40) * 4.0, "more the further down");
        // Its side only what runs across it from the side above.
        assert!(flow.at(100, 240) < flow.at(128, 240) / 50.0, "its side: {}", flow.at(100, 240));
        let wet = ruled(|surface| surface.flow = Some([0.5, 1_000_000.0]));
        let file = TerrainFile { size: 256.0, resolution: 257, surfaces: wet, ..TerrainFile::default() };
        let weights = weigh(&file, &heights, &Rasters::default(), ClimateSource::default(), None, &Dirty::All).unwrap();
        assert_eq!(weights.shares_at(128, 240)[0], (1, 255), "the floor covered where a hectare drains through");
        assert_eq!(weights.shares_at(100, 240)[0], (0, 255), "the side bare");
    }

    #[test]
    fn a_tile_weighed_alone_matches_it_weighed_in_the_whole_terrain_flow_and_all() {
        let hills = |x: f32, z: f32| 20.0 * ((x / 37.0).sin() * (z / 53.0).cos()) + (x * 0.13 + z * 0.07).sin() * 3.0;
        let heights = Heightmap::from_fn(2, 2, 1.0, hills);
        let mut surfaces = ruled(|surface| surface.flow = Some([0.05, 1_000_000.0]));
        surfaces.extend(ruled(|surface| surface.curvature = Some([0.5, 100.0])).pop());
        let file = TerrainFile { size: 512.0, resolution: 513, surfaces, ..TerrainFile::default() };
        let rasters = Rasters::default();
        let climate = ClimateSource::default();
        let whole = weigh(&file, &heights, &rasters, climate, None, &Dirty::All).unwrap();
        let sample = |x, z| heights.sample(x, z);
        let alone = weigh_tile(&file, &sample, &rasters, climate, [256, 256]);
        assert_eq!(alone.samples(), whole.tile(1, 1).samples());
        let covered = |surface: u8| alone.samples().iter().filter(|[ids, _]| *ids & 0xFF == u32::from(surface)).count();
        assert!(covered(1) > 100 && covered(2) > 100, "gullies and ridges both found: {} {}", covered(1), covered(2));
    }
}
