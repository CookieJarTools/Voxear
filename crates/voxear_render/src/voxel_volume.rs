//! Voxel Volumes: boxes of voxels a few centimetres across, drawn with no
//! meshes by walking each pixel's ray through them on the GPU
//! (`shaders/voxels.slang`), lit as anything else is.
//!
//! A Voxel Volume is an Obj's box of voxels, its least corner at the Obj's
//! place, turned with the Obj about there: each ray is walked in the
//! volume's own frame, so a felled tree's piece falls and rolls as voxels.
//! An endless one is never turned. It is filled from its own ground (grass and flowers of voxels on
//! rolling ground, [`VoxelGround`]) and from box models stamped into it,
//! their cubes turned into the volume's voxels: a sculpted tree of 1/16 m
//! cubes becomes a tree of the volume's voxels. Its voxels are made on a
//! thread of their own whenever it changes, the last made drawn until then,
//! and kept on the GPU as sparse bricks ([`bricks`]).
//!
//! Its voxels shadow each other, and meshes, blocks, terrain and grass, by
//! a ray traced towards the sun from each pixel (**Voxel shadows**), and
//! take the shadows of everything else from the shadow maps. What it does
//! not do yet (`docs/research/small-voxels.md`): it is not scaled with its
//! Obj; and it is drawn whole, however far, its far voxels drawn coarser.

pub mod bricks;
mod bake;
pub use bake::VoxelBakeProgress;
mod beside;
mod changes;
mod collapse;
mod impact;
mod strain;
mod edit;
mod edit_index;
mod edits;
mod endless;
mod fell;
mod finds;
mod fixed;
mod finish;
mod growth;
mod horizon;
pub mod kept;
pub(crate) use endless::generated_at;
pub(crate) use light::LightView;
mod ground;
mod light;
pub mod print;
mod pour;
mod ray;
mod rivers;
mod rocks;
mod shared;
mod solid;
mod trees;
pub(crate) mod voxelize;

use std::{collections::HashMap, sync::Arc, thread::JoinHandle};

use anyhow::{Context, Result};
use voxear_core::math::{Mat4, Quat, Vec3};
use voxear_ecs::{Component, Entity, World};
use voxear_rhi::{Bindless, Buffer, Frames, Gpu, GpuBatch, KeptBatch, MemoryLocation, Retired, vk};
use voxear_scene::DimensionId;

pub use changes::{
    CutColumns as VoxelCutColumns, FULL as UNCUT, Felled as VoxelFelledTree, REGION_BRICKS as VOXEL_REGION_BRICKS, VoxelChanges,
    KeptJoin as VoxelKeptJoin, VoxelDelta, VoxelKind, VoxelSet,
};
pub use fell::{
    VoxelCut, VoxelCutDone, VoxelPiece, VoxelTreeWork, VoxelTreesLoose, cut as voxel_cut, cut_begun as voxel_cut_begun,
    stamp as voxel_stamp, tree_trunks as voxel_tree_trunks,
};
pub use collapse::{
    CRUMBS as VOXEL_CRUMBS, B as VOXEL_BRICK, built_colours as voxel_built_colours, VoxelAnchor, VoxelBlast, VoxelBlastDone, VoxelLoosened, VoxelSettled, VoxelStuff,
    blast as voxel_blast, blast_dig as voxel_blast_dig, dug_between as voxel_dug_between, loosen as voxel_loosen, settle as voxel_settle,
    settle_struck as voxel_settle_struck,
};
pub use strain::{
    JoinLoad as VoxelJoinLoad, VoxelHinge, VoxelRound, VoxelStrain, VoxelStrainDone, VoxelStrainMemory, VoxelStrike,
};
pub use impact::{VoxelCrush, VoxelImpactShape, VoxelImpacts, crush as voxel_crush, impact_patch as voxel_impact_patch, IMPACT_REACH};
pub use edits::VoxelEdits;
pub use edit::{PAVING_COLORS, VoxelEdit, VoxelHeld, VoxelMaterial, VoxelPrinted, VoxelShape};
pub use finish::VoxelFinish;
pub use fixed::VoxelFixedSolids;
pub use ground::{GROUND_COLORS, VoxelGround};
pub use growth::{MOST_COVER_KINDS, areas_allow as voxel_areas_allow};
pub use voxear_terrain::generate::structures::AreaRules as VoxelAreaRules;
pub use print::{VoxelPrint, VoxelPrintFill, VoxelPrintMaterial, VoxelPrintPicture, VoxelPrintSettings};
pub use rocks::{
    MOST_ROCKS, Rock as VoxelRock, VoxelRocks, collision_boxes as rock_collision_boxes, extent as rock_extent,
    near as rocks_near, pose as rock_pose,
};
pub use ray::{VoxelRayHit, VoxelRayMeets, raycast, raycast_meeting};
pub use pour::{
    MOST_POURED, REACH as POUR_REACH, VoxelPoured, after_dig as voxel_water_after_dig, after_edit as voxel_water_after_edit,
    fill as voxel_water_fill, placed_water_at as voxel_placed_water_at, pour as voxel_pour,
};
pub use rivers::{GpuVoxelWater, VoxelWaterPoint, water_at};
pub use solid::{VoxelSolids, ground_at as voxel_ground_at};
pub use voxelize::{Picture as VoxelPicture, print_model as voxel_print_model};

use crate::BoxModel;
use bricks::{Builder, Packed};

/// The most volumes a view draws, and its most voxels a metre.
pub const MAX_VOXEL_VOLUMES: usize = 64;
pub const MOST_VOXELS_A_METRE: u32 = 64;
/// The most voxels a volume measures along a side.
pub const LARGEST_VOLUME: u32 = 8192;

/// A box of small voxels on an Obj.
#[derive(Clone, Debug)]
pub struct VoxelVolume {
    /// How large it is, in metres along X, Y and Z, from the Obj's place.
    pub size: Vec3,
    /// How many voxels make a metre.
    pub voxels_per_metre: u32,
    /// How its kinds of ground and paving shine, where any does: every
    /// other voxel is matte, but for water and glass, which shine as
    /// themselves.
    pub finishes: Vec<VoxelFinish>,
    /// Its own ground, with grass and flowers, if it has one.
    pub ground: Option<VoxelGround>,
    /// The box models stamped into it.
    pub stamps: Vec<VoxelStamp>,
    /// Whether its ground goes on without end, made on the GPU round the
    /// camera as far as `reach` metres each way; its size's Y is how tall
    /// it is, and its stamps are left out.
    pub endless: bool,
    pub reach: f32,
    /// How far an endless volume's ground is seen, in metres each way: past
    /// its reach, in rings round it whose voxels are each twice the size of
    /// the ring's inside it, each reaching twice as far, the last as far as
    /// this. None at or under its reach.
    pub distance: f32,
    /// How many times its voxels are doubled past one a metre: a far ring's
    /// of an endless volume, whose voxels are 2 m, 4 m and larger. 0 for
    /// every volume made by hand.
    pub larger: u32,
    /// How many times as far each of an endless volume's rings reaches, from
    /// 1 to 4: each level of detail then covers that much more ground, at
    /// as many times the memory squared.
    pub ring_size: f32,
    /// How far from the camera an endless volume's ground is seen past its
    /// last ring, in metres, as heights and colours of its generator a few
    /// tens of metres apart: 0 for none, or nearer than its last ring.
    pub horizon: f32,
    /// The world generator an endless volume's ground is made by, in place
    /// of its own ground's hills: none for those.
    pub generator: Option<VoxelGenerator>,
    /// The trees scattered through an endless volume's ground, each kind as
    /// many to a hectare as it says, where the ground grows grass.
    pub trees: Vec<VoxelTrees>,
    /// The crops and ground cover grown on an endless volume's ground, each
    /// kind on the ground it says, the first that grows on a voxel column
    /// taking it, in place of the ground's own grass.
    pub cover: Vec<VoxelCover>,
    /// The World Areas its trees and cover keep within or out of, by their
    /// tags: those of its Obj's dimension, laid out from the volume's corner.
    pub areas: Arc<Vec<VoxelArea>>,
    /// The changes made to an endless volume, in the order they were made:
    /// shapes carved out of it or filled with a ground or a paving, and
    /// Voxel Prints printed into it, a later one over an earlier (see
    /// [`VoxelEdit`]). Each column is made with those that reach it.
    pub edits: VoxelEdits,
    /// The voxels of an endless volume dug out or placed one at a time, over
    /// everything its edits make.
    pub changes: Arc<VoxelChanges>,
    /// Whether an endless volume with a generator has its generator's sea:
    /// an Ocean at its sea level, filling the level, where the scene has no
    /// Ocean of its own (see [`crate::ocean::seas`]).
    pub sea: bool,
    /// How an endless volume's rivers and lakes are drawn: as smooth water
    /// over its voxels, or as voxels of water themselves.
    pub water: VoxelWaterLook,
    /// What a tree felled in an endless volume becomes once it has fallen
    /// and come to rest.
    pub felled: VoxelFelled,
    /// How many seconds an endless volume's cut grass, cover and crops take
    /// to grow back: none for never.
    pub regrow: f32,
    /// What holds up what is built in an endless volume, so that what is cut
    /// off from it comes loose.
    pub anchor: VoxelAnchor,
    /// What an endless volume's printed voxels are made of, and those
    /// stamped back from pieces: how heavy and how strong.
    pub built: VoxelStuff,
    /// How an endless volume finds where what is built gives way under its
    /// own weight.
    pub strain: VoxelStrain,
    /// The most pieces of what was built falling at once in an endless
    /// volume: past that the smallest falls to dust.
    pub most_pieces: u32,
    /// How what was built in an endless volume takes hits from bodies.
    pub impacts: VoxelImpacts,
    /// How its felled trees fall and rest, and what flies from cut grass.
    pub felling: VoxelFelling,
    /// The small pieces that fly where what was built in an endless volume
    /// breaks, crumbles or is crushed.
    pub debris: VoxelDebris,
    /// The rocks that hang in the air over an endless volume's ground, if
    /// it has any.
    pub rocks: Option<VoxelRocks>,
}

/// How an endless Voxel Volume's felled trees fall and come to rest, and
/// what flies up from its cut grass.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VoxelFelling {
    /// How fast a felled tree is set turning over the edge of its foot the
    /// way it was cut, in radians a second: a slight push, gravity doing the
    /// rest.
    pub push: f32,
    /// How long a felled piece must lie still to be at rest, in seconds.
    pub rest_after: f32,
    /// How far over the ground a resting crown's leaves are pressed down,
    /// in metres, and to what share of that height.
    pub press_depth: f32,
    pub press_to: f32,
    /// How heavy its wood is, in kilograms a cubic metre.
    pub wood_density: f32,
    /// Whether clippings fly up where grass is cut.
    pub clippings: bool,
    /// Whether its felled trees and fallen pieces of what was built are
    /// held to the XY plane through where each came loose, as a 2.5D
    /// game's play plane: never moving along Z, and only turning about it.
    pub in_plane: bool,
}

impl Default for VoxelFelling {
    fn default() -> Self {
        Self {
            push: 0.6,
            rest_after: 1.0,
            press_depth: 0.7,
            press_to: 0.45,
            wood_density: 650.0,
            clippings: true,
            in_plane: false,
        }
    }
}

impl VoxelFelling {
    /// These with every number kept to what makes sense.
    pub fn kept(self) -> Self {
        let keep = |value: f32, low: f32, high: f32, otherwise: f32| {
            if value.is_finite() { value.clamp(low, high) } else { otherwise }
        };
        let made = Self::default();
        Self {
            push: keep(self.push, 0.0, 20.0, made.push),
            rest_after: keep(self.rest_after, 0.0, 60.0, made.rest_after),
            press_depth: keep(self.press_depth, 0.0, 10.0, made.press_depth),
            press_to: keep(self.press_to, 0.0, 1.0, made.press_to),
            wood_density: keep(self.wood_density, 1.0, 20_000.0, made.wood_density),
            clippings: self.clippings,
            in_plane: self.in_plane,
        }
    }
}

/// The debris that flies where what was built in an endless Voxel Volume
/// breaks: small chunks in its colours, each a body of its own that
/// bounces, settles and shrinks away. They are kept in a pool as large as
/// `most`, the oldest thrown again once it is full, so a large collapse
/// never makes more bodies than that.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VoxelDebris {
    /// Whether any flies.
    pub on: bool,
    /// How much flies, against as it comes: 2 throws twice as many.
    pub amount: f32,
    /// The most there are at once.
    pub most: u32,
    /// How long each lasts, in seconds, the last of it shrinking away.
    pub lasts: f32,
}

impl Default for VoxelDebris {
    fn default() -> Self {
        Self { on: true, amount: 1.0, most: 96, lasts: 6.0 }
    }
}

impl VoxelDebris {
    /// The most a volume's pool may hold.
    pub const LARGEST: u32 = 1024;

    /// These with every number kept to what makes sense.
    pub fn kept(self) -> Self {
        let keep = |value: f32, low: f32, high: f32, otherwise: f32| {
            if value.is_finite() { value.clamp(low, high) } else { otherwise }
        };
        let made = Self::default();
        Self {
            on: self.on,
            amount: keep(self.amount, 0.0, 8.0, made.amount),
            most: self.most.min(Self::LARGEST),
            lasts: keep(self.lasts, 0.1, 120.0, made.lasts),
        }
    }
}

/// How many pieces of what was built fall at once in an endless volume
/// unless it says.
pub const MOST_PIECES: u32 = 24;

/// What a tree felled in an endless Voxel Volume becomes once it has
/// fallen and come to rest: a body of its own, which can be pushed and
/// rolled; or voxels of the volume again where it lies, solid as the ground.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoxelFelled {
    #[default]
    Body,
    Stamped,
}

impl VoxelFelled {
    pub const ALL: [Self; 2] = [Self::Body, Self::Stamped];

    pub fn name(self) -> &'static str {
        match self {
            Self::Body => "Body",
            Self::Stamped => "Stamped",
        }
    }
}

/// How an endless Voxel Volume's rivers and lakes are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoxelWaterLook {
    /// A smooth surface over the voxels, rippling and flowing, its
    /// waterfalls curving down from their lips.
    Smooth,
    /// Voxels of water, as small as the ground's, shaded by how deep they
    /// are; its waterfalls voxels of water thrown over their lips.
    #[default]
    Voxels,
}

impl VoxelWaterLook {
    pub const ALL: [Self; 2] = [Self::Smooth, Self::Voxels];

    pub fn name(self) -> &'static str {
        match self {
            Self::Smooth => "Smooth",
            Self::Voxels => "Voxels",
        }
    }
}

/// A kind of tree scattered through an endless Voxel Volume's ground: a
/// plant of blocks (a `.voxplant`), each block a metre of the volume's
/// voxels, grown from a few seeds and turned four ways, so no two trees
/// side by side are alike. Its logs are round, as thick as the plant grows
/// them; its leaves a thin shell of loose cubes over its crown.
#[derive(Clone, Debug, PartialEq)]
pub struct VoxelTrees {
    pub plant: Arc<voxear_terrain::blocks::plant::PlantDef>,
    /// How many to a hectare where the ground grows grass.
    pub per_hectare: f32,
    /// The colours of its wood and its leaves, as sRGB.
    pub wood: [u8; 3],
    pub leaves: [u8; 3],
    /// The World Areas it grows in, by their tags, and those it never grows
    /// in: anywhere where it names none.
    pub areas: VoxelAreaRules,
}

/// A World Area as an endless Voxel Volume's trees and cover keep to it:
/// its outline along X and Z, the lowest and highest ground it holds, in
/// metres from the volume's corner and floor (none for any), and its tags
/// by their assets' numbers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VoxelArea {
    pub outline: Vec<[f32; 2]>,
    pub low: Option<f32>,
    pub high: Option<f32>,
    pub tags: Vec<u128>,
}

/// A kind of crop or ground cover grown on an endless Voxel Volume's ground,
/// of its voxels: stalks a voxel across with heads of grain or flowers,
/// or round heads of leaves, in rows or scattered.
#[derive(Clone, Debug, PartialEq)]
pub struct VoxelCover {
    pub kind: VoxelCoverKind,
    /// The ground it grows on: grass where none.
    pub on: Vec<VoxelMaterial>,
    /// How much of the ground it takes grows a stalk or a head, from 0 to 1.
    pub density: f32,
    /// How tall it grows, in metres: for cabbages, how wide a head is.
    pub height: f32,
    /// How far apart its rows are, in metres, along X: 0 for none,
    /// scattered as grass is.
    pub rows: f32,
    /// What the ground it grows on is turned to, as a ploughed field's
    /// earth: none to leave the ground as it is.
    pub soil: Option<VoxelMaterial>,
    /// The World Areas it grows in, by their tags, and those it never grows
    /// in: anywhere where it names none.
    pub areas: VoxelAreaRules,
}

/// What a kind of cover is, each of its own voxels and colours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoxelCoverKind {
    /// Tall grass gone to seed, scattered.
    #[default]
    MeadowGrass,
    /// Straw stalks with golden ears, in rows.
    Wheat,
    /// Paler and shorter than wheat, with longer ears.
    Barley,
    /// Thin green stems with blue flowers.
    Flax,
    /// Round heads of leaves, in rows.
    Cabbage,
}

impl VoxelCoverKind {
    pub const ALL: [Self; 5] = [Self::MeadowGrass, Self::Wheat, Self::Barley, Self::Flax, Self::Cabbage];

    /// As the editor names it.
    pub fn name(self) -> &'static str {
        match self {
            Self::MeadowGrass => "Meadow Grass",
            Self::Wheat => "Wheat",
            Self::Barley => "Barley",
            Self::Flax => "Flax",
            Self::Cabbage => "Cabbage",
        }
    }

    /// The one named so.
    pub fn named(name: &str) -> Option<Self> {
        let flat = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
        Self::ALL.into_iter().find(|kind| flat(kind.name()) == flat(name))
    }

    /// How tall it grows, in metres, how far apart its rows are, and how
    /// much of its ground it takes, as a new kind is given them.
    pub fn defaults(self) -> (f32, f32, f32) {
        match self {
            Self::MeadowGrass => (0.55, 0.0, 0.45),
            Self::Wheat => (0.9, 0.25, 0.7),
            Self::Barley => (0.75, 0.25, 0.7),
            Self::Flax => (0.65, 0.2, 0.6),
            Self::Cabbage => (0.3, 0.55, 0.85),
        }
    }
}

impl VoxelCover {
    /// A kind as it is first grown: on grass, its own height, rows and
    /// density, crops in ploughed earth, anywhere.
    pub fn of(kind: VoxelCoverKind) -> Self {
        let (height, rows, density) = kind.defaults();
        let soil = (kind != VoxelCoverKind::MeadowGrass).then_some(VoxelMaterial::Dirt);
        Self { kind, on: vec![VoxelMaterial::Grass], density, height, rows, soil, areas: VoxelAreaRules::default() }
    }
}

/// A world generator an endless Voxel Volume's ground is made by, run on
/// the GPU a voxel column at a time: the generator, how high its ground is
/// at the volume's floor, in metres of its world, and where the volume's
/// corner lies in its world, along X and Z.
///
/// Its height, climate and rock decide each column: grass where the ground
/// would grow it (with the volume's own ground's grass and flowers), rock
/// where it is steep or the generator says, sand along the shore and in hot
/// dry places, snow below freezing. Its overhangs and caves, and its rivers,
/// are left out (see `voxear_terrain::generate::GpuProgram`).
#[derive(Clone, Debug)]
pub struct VoxelGenerator {
    pub world: Arc<voxear_terrain::generate::WorldGen>,
    pub floor: f32,
    pub at: [f32; 2],
    /// A world of blocks' biomes, whose blocks its ground is made of: none
    /// for ground of grass, rock, sand, snow and gravel by its climate.
    pub biomes: Option<Arc<VoxelBiomes>>,
}

impl PartialEq for VoxelGenerator {
    fn eq(&self, other: &Self) -> bool {
        (Arc::ptr_eq(&self.world, &other.world) || self.world.hash() == other.world.hash())
            && self.floor == other.floor
            && self.at == other.at
            && match (&self.biomes, &other.biomes) {
                // The same biomes are the same, without their painted map compared word by word every frame.
                (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
                (a, b) => a.is_none() && b.is_none(),
            }
    }
}

/// A world of blocks' biomes as an endless volume lays their ground: which
/// is where, and what blocks each lays (see `voxear_terrain::generate::GpuBiomes`),
/// with each block's colour, as sRGB, in the order the words name them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VoxelBiomes {
    pub words: Vec<u32>,
    pub colours: Vec<[u8; 3]>,
}

impl VoxelBiomes {
    fn number(&self, at: usize) -> f32 {
        f32::from_bits(self.words[at])
    }

    /// The painted biome map's pixel `[px, pz]`, where it is painted
    /// (`paintedPixel` in `shaders/generator.slang`).
    fn painted(&self, map: usize, [px, pz]: [i32; 2]) -> Option<f32> {
        let w = &self.words[map..];
        let (tx, tz) = ((px >> 6) - w[1] as i32, (pz >> 6) - w[2] as i32);
        let (across, down) = (w[3], w[4]);
        if tx < 0 || tz < 0 || tx as u32 >= across || tz as u32 >= down {
            return None;
        }
        let place = w[5 + tx as usize + across as usize * tz as usize];
        if place == u32::MAX {
            return None;
        }
        let at = 5 + (across * down) as usize + place as usize * 4096 + ((pz & 63) * 64 + (px & 63)) as usize;
        Some(f32::from_bits(w[at])).filter(|value| !value.is_nan())
    }

    /// Which biome the place at `(x, z)` of the generator's world is, in
    /// metres, with its climate there, as the GPU picks it (`biomeOf` in
    /// `shaders/voxel_world.slang`): by its place in their list.
    pub fn biome_of(&self, x: f32, z: f32, warmth: f32, wetness: f32, above_sea: f32) -> Option<usize> {
        self.laid_or_biome_of(x, z, None, warmth, wetness, above_sea)
    }

    /// Which biome the place at `(x, z)` is where the generator's Biome
    /// nodes lay them, `laid` the one they lay there (none for none): the
    /// one painted there, where its biome map is painted, else the one
    /// laid; with no `laid`, as [`Self::biome_of`] picks it.
    pub fn laid_or_biome_of(
        &self,
        x: f32,
        z: f32,
        laid: Option<Option<usize>>,
        warmth: f32,
        wetness: f32,
        above_sea: f32,
    ) -> Option<usize> {
        use voxear_terrain::noise::gradient;
        let count = *self.words.first()? as usize;
        if count == 0 {
            return None;
        }
        if let Some(painted) = self.painted_biome(x, z, count) {
            return Some(painted);
        }
        if let Some(laid) = laid {
            return laid.filter(|&biome| biome < count);
        }
        let wander = self.number(1);
        let (mut temperature, mut humidity) = (warmth, wetness);
        if wander > 0.0 {
            let (u, v) = (x / self.number(2), z / self.number(2));
            let seed = self.words[3];
            let off = |part: u32| {
                (gradient(u, v, seed ^ part) + 0.4 * gradient(u * 3.7, v * 3.7, seed ^ part ^ 0x9E37_79B9)) * wander
            };
            temperature += off(1) * self.number(4);
            humidity += off(2) * self.number(5);
        }
        let outside =
            |low: f32, high: f32, value: f32, spread: f32| (low - value).max(value - high).max(0.0) / spread.max(1e-6);
        let mut best: Option<(usize, f32, f32)> = None;
        for i in 0..count {
            let r = self.words[8] as usize + i * voxear_terrain::generate::GPU_BIOME_WORDS;
            let t = outside(self.number(r), self.number(r + 1), temperature, self.number(4));
            let h = outside(self.number(r + 2), self.number(r + 3), humidity, self.number(5));
            let y = outside(self.number(r + 4), self.number(r + 5), above_sea, self.number(6));
            let (away, reach) = (t * t + h * h + y * y, self.number(r + 6));
            if best.is_none_or(|(_, least, narrowest)| away < least || (away == least && reach < narrowest)) {
                best = Some((i, away, reach));
            }
        }
        best.map(|(i, ..)| i)
    }

    /// The biome painted at `(x, z)` among `count`, where the biome map is
    /// painted there: the nearest pixel of a place moved a little by noise.
    fn painted_biome(&self, x: f32, z: f32, count: usize) -> Option<usize> {
        use voxear_terrain::noise::{NoiseStyle, fractal};
        if self.words[9] == u32::MAX {
            return None;
        }
        let map = self.words[9] as usize;
        let spacing = f32::from_bits(self.words[map]);
        let size = spacing * 3.0;
        let wx = (fractal(NoiseStyle::Fractal, x / size, z / size, 2, 0x51) * 2.0 - 1.0) * spacing * 1.5;
        let wz = (fractal(NoiseStyle::Fractal, x / size, z / size, 2, 0x7a) * 2.0 - 1.0) * spacing * 1.5;
        let pixel = [((x + wx) / spacing).floor() as i32, ((z + wz) / spacing).floor() as i32];
        if self.words[map + 3] == 0 {
            return None;
        }
        let index = self.painted(map, pixel)?.round();
        (index >= 0.0 && index < count as f32).then_some(index as usize)
    }

    /// Whether grass and trees grow on biome `biome`'s ground where it is
    /// rocky, rises `across` voxels over four and stands `above_sea` metres
    /// over the sea, as the GPU has it (`growsOn`): on its own ground, not
    /// its steep ground's or its shore's, where its top block is green.
    pub fn grows(&self, biome: usize, rock: bool, across: i32, above_sea: f32) -> bool {
        let r = self.words[8] as usize + biome * voxear_terrain::generate::GPU_BIOME_WORDS;
        let steep = self.words[r + 10] != u32::MAX && across as f32 / 4.0 >= self.number(r + 11);
        let shore = self.words[r + 12] != u32::MAX && above_sea.abs() <= self.number(r + 13);
        let top = self.words[r + 7];
        let green = self
            .colours
            .get(top as usize)
            .is_some_and(|&[red, g, b]| g > red.saturating_add(8) && g > b.saturating_add(8));
        !rock && !steep && !shore && top != u32::MAX && green
    }
}

impl Default for VoxelVolume {
    fn default() -> Self {
        Self {
            size: Vec3::new(16.0, 8.0, 16.0),
            voxels_per_metre: 16,
            finishes: Vec::new(),
            ground: Some(VoxelGround::default()),
            stamps: Vec::new(),
            endless: false,
            reach: 64.0,
            distance: 0.0,
            larger: 0,
            ring_size: 1.0,
            horizon: 0.0,
            generator: None,
            trees: Vec::new(),
            cover: Vec::new(),
            areas: Arc::default(),
            edits: VoxelEdits::default(),
            changes: Arc::default(),
            sea: true,
            water: VoxelWaterLook::Voxels,
            felled: VoxelFelled::Body,
            regrow: 0.0,
            anchor: VoxelAnchor::Earth,
            built: VoxelStuff::Stone,
            strain: VoxelStrain::Solved,
            most_pieces: MOST_PIECES,
            impacts: VoxelImpacts::default(),
            felling: VoxelFelling::default(),
            debris: VoxelDebris::default(),
            rocks: None,
        }
    }
}

impl Component for VoxelVolume {}

impl PartialEq for VoxelVolume {
    fn eq(&self, other: &Self) -> bool {
        self.size == other.size
            && self.voxels_per_metre == other.voxels_per_metre
            && self.finishes == other.finishes
            && self.ground == other.ground
            && self.stamps == other.stamps
            && self.endless == other.endless
            && self.reach == other.reach
            && self.distance == other.distance
            && self.generator == other.generator
            && self.trees == other.trees
            && self.cover == other.cover
            && (Arc::ptr_eq(&self.areas, &other.areas) || self.areas == other.areas)
            && self.edits == other.edits
            && self.water == other.water
            && self.felled == other.felled
            && self.regrow == other.regrow
            && self.felling == other.felling
            && self.rocks == other.rocks
            && (Arc::ptr_eq(&self.changes, &other.changes) || self.changes == other.changes)
    }
}

/// A box model stamped into a volume: its cubes made the volume's voxels,
/// its feet at `at` metres from the volume's corner, turned `turn` degrees
/// about Y and grown `scale` times.
#[derive(Clone, Debug)]
pub struct VoxelStamp {
    pub model: Arc<BoxModel>,
    pub at: Vec3,
    pub turn: f32,
    pub scale: f32,
}

impl PartialEq for VoxelStamp {
    fn eq(&self, other: &Self) -> bool {
        (Arc::ptr_eq(&self.model, &other.model) || self.model == other.model)
            && self.at == other.at
            && self.turn == other.turn
            && self.scale == other.scale
    }
}

impl VoxelVolume {
    /// How large each of its voxels is a side, in metres.
    pub fn voxel_metres(&self) -> f32 {
        (1u32 << self.larger.min(MOST_LARGER)) as f32 / self.voxels_per_metre.clamp(1, MOST_VOXELS_A_METRE) as f32
    }

    /// How high its generator's sea stands in the world, its corner at
    /// `corner`: none unless it is endless, has a generator and its Sea on,
    /// nor where the sea is under its floor.
    pub fn sea_height(&self, corner: Vec3) -> Option<f32> {
        let generator = self.generator.as_ref().filter(|_| self.endless && self.sea)?;
        let over_floor = generator.world.sea_level() - generator.floor;
        (over_floor > 0.0).then_some(corner.y + over_floor)
    }

    /// How many voxels it measures along each side.
    pub fn voxel_size(&self) -> [u32; 3] {
        let per = self.voxels_per_metre.clamp(1, MOST_VOXELS_A_METRE) as f32;
        self.size.to_array().map(|metres| ((metres.max(0.0) * per).round() as u32).clamp(1, LARGEST_VOLUME))
    }

    /// Its voxels, made from its ground and stamps, and the palette they
    /// take their colours from.
    pub fn build(&self) -> (Packed, Vec<[u8; 4]>) {
        let (builder, palette) = self.built();
        // The ground's blades, tips, flowers and stems, as grass.
        let packed = builder.pack_with_grass(self.voxel_size(), &palette, Some(2..=12));
        (packed, palette)
    }

    /// Its voxels before they are packed, and their palette: its ground,
    /// its stamps, and over them, where it is of a set size, its edits and
    /// the voxels dug and placed in it.
    fn built(&self) -> (Builder, Vec<[u8; 4]>) {
        let size = self.voxel_size();
        let per_metre = self.voxels_per_metre.clamp(1, MOST_VOXELS_A_METRE) as f32;
        let mut builder = Builder::default();
        let mut palette: Vec<[u8; 4]> = GROUND_COLORS.to_vec();
        if let Some(ground) = &self.ground {
            ground.build(&mut builder, size, per_metre);
        }
        let mut places: HashMap<[u8; 4], u8> = HashMap::new();
        for stamp in &self.stamps {
            stamp_into(&mut builder, &mut palette, &mut places, stamp, per_metre);
        }
        if !self.endless {
            fixed::edit_into(self, &mut builder, &mut palette, &mut places, size, per_metre);
        }
        (builder, palette)
    }
}

/// The palette place and one of `color`, added where there is room, else
/// the nearest the palette has.
fn place_of(palette: &mut Vec<[u8; 4]>, places: &mut HashMap<[u8; 4], u8>, color: [u8; 4]) -> u8 {
    if let Some(&place) = places.get(&color) {
        return place;
    }
    let place = if palette.len() < 255 {
        palette.push(color);
        palette.len() as u8
    } else {
        let distance = |c: &[u8; 4]| (0..3).map(|i| (i32::from(c[i]) - i32::from(color[i])).pow(2)).sum::<i32>();
        let nearest = palette.iter().enumerate().min_by_key(|(_, c)| distance(c)).map_or(0, |(i, _)| i);
        nearest as u8 + 1
    };
    places.insert(color, place);
    place
}

/// Sets a box model's cubes into `into`: each cube fills the voxels whose
/// middles fall inside it, as the model stands at rest.
fn stamp_into(
    into: &mut Builder,
    palette: &mut Vec<[u8; 4]>,
    places: &mut HashMap<[u8; 4], u8>,
    stamp: &VoxelStamp,
    per_metre: f32,
) {
    let model = &stamp.model;
    let placed = Mat4::from_scale_rotation_translation(
        Vec3::splat(stamp.scale.max(0.01)),
        Quat::from_rotation_y(stamp.turn.to_radians()),
        stamp.at,
    );
    let bones = model.rest_matrices();
    for (bone, matrix) in model.bones.iter().zip(&bones) {
        for model_box in &bone.boxes {
            let Some(voxels) = &model_box.voxels else { continue };
            let (place, reach) = model.box_place(matrix, model_box);
            let to_volume = placed * place;
            let size = model_box.size.map(|a| a.max(1));
            let each = reach * 2.0 / Vec3::new(size[0] as f32, size[1] as f32, size[2] as f32);
            // How far a cube reaches each way in the volume, turned however it is: its corners' reach.
            let half = {
                let x = to_volume.transform_vector3(Vec3::X * each.x * 0.5).abs();
                let y = to_volume.transform_vector3(Vec3::Y * each.y * 0.5).abs();
                let z = to_volume.transform_vector3(Vec3::Z * each.z * 0.5).abs();
                x + y + z
            };
            voxels.each(|cell, color| {
                let local = -reach + (Vec3::new(cell[0] as f32, cell[1] as f32, cell[2] as f32) + 0.5) * each;
                let middle = to_volume.transform_point3(local) * per_metre;
                let [r, g, b, alpha] = model.voxel_color(color);
                let place = place_of(palette, places, [r, g, b, kind_byte(alpha, 0)]);
                let low = (middle - half * per_metre).round();
                let high = (middle + half * per_metre).round();
                let (low, high) = (low.as_ivec3(), high.as_ivec3().max(low.as_ivec3() + 1));
                for z in low.z..high.z {
                    for y in low.y..high.y {
                        for x in low.x..high.x {
                            into.set([x, y, z], place);
                        }
                    }
                }
            });
        }
    }
}

/// Where a palette's kinds start, after its colours, on the GPU: a byte a
/// place, as many places as an endless volume's palette has
/// (`VOXEL_PALETTE_KINDS` in `shaders/voxels.slang`).
pub(crate) const PALETTE_KINDS: usize = 256 + 31 * 128;

/// Puts the kinds of `colours` after a palette's `words` (its colours as
/// the GPU reads them): each colour's [`kind_byte`] as the GPU reads it, a
/// byte a place, four to a word.
pub(crate) fn add_kinds(words: &mut Vec<u32>, colours: &[[u8; 4]]) {
    words.resize(PALETTE_KINDS, 0);
    for chunk in colours.chunks(4) {
        let kinds = chunk.iter().enumerate().map(|(i, c)| u32::from(255 - c[3]) << (i * 8));
        words.push(kinds.fold(0, |word, kind| word | kind));
    }
}

/// The fourth byte of a colour of a volume's palette, for a colour `alpha`
/// solid (255 solid, less see-through, as glass) that glows `glow` (0 for
/// none, up to 15, as a block's light): 255 for a plain solid voxel. On the
/// GPU, 255 less it is the colour's kind, kept after the palette's colours
/// ([`add_kinds`]), how see-through in its low four bits and how bright it
/// glows in its high four (`voxelPlaceKind` in `shaders/voxels.slang`).
pub fn kind_byte(alpha: u8, glow: u8) -> u8 {
    let see = (u32::from(255 - alpha) * 15 + 127) / 255;
    // A colour solid but a little is still see-through.
    let see = if alpha < 255 { see.max(1) } else { 0 };
    255 - (see | u32::from(glow.min(15)) << 4) as u8
}

/// A colour of a volume's palette as the GPU reads it: its red, green and
/// blue; its kind is kept after the palette's colours ([`add_kinds`]).
pub(crate) fn palette_word(colour: [u8; 4]) -> u32 {
    u32::from(colour[0]) | u32::from(colour[1]) << 8 | u32::from(colour[2]) << 16
}

/// A volume as the shaders read it (`VoxelVolume` in shaders/common.slang).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuVoxelVolume {
    sectors: u64,
    bricks: u64,
    materials: u64,
    palette: u64,
    sector_count: [i32; 3],
    voxel: f32,
    corner: [f32; 3],
    /// 1 where any of its colours has a finish of its own, else 0.
    shines: f32,
    window_sector: [i32; 3],
    windowed: u32,
    empty_sector: u64,
    pages: u64,
    /// The first of the palette's shades of water and one, none for a volume
    /// of no water voxels, and how many shades from shallow to deep.
    water: u32,
    shades: u32,
    /// How many sectors of each of an endless volume's columns its window
    /// keeps entries for, by their height wrapped.
    layers: u32,
    /// For a ring, where the ring inside it is among the volumes drawn, and
    /// one: none for 0 (`voxelRingHeld` in `shaders/voxels.slang`).
    finer: u32,
    /// A ring's hole: the box the ring inside it draws, which the walk
    /// passes over, in its voxels from its corner along X and Z, least then
    /// most; none where the most is not past the least.
    hole: [f32; 4],
    /// A ring's outer box, a square round the camera within what it has
    /// made, past which it draws nothing: the hole of the ring round it. In
    /// the same voxels; none where the most is not past the least.
    outer: [f32; 4],
    /// How it is turned about its corner with its Obj, as a quaternion: all
    /// 0 for not turned, as an endless volume never is.
    turn: [f32; 4],
    /// Where its corner was and how it was turned the frame before, where it
    /// has moved since and was drawn then (`moved` 1), so its voxels' motion
    /// is their own as well as the camera's; 0 where it hasn't.
    was_corner: [f32; 3],
    moved: u32,
    was_turn: [f32; 4],
    /// For a ring, which column each slot of its window holds placed, two
    /// words a slot: what the ring round it passes over. And the ring inside
    /// it's, which `finer` is found by as the volumes are put in order.
    held: u64,
    finer_held: u64,
}

/// A view's volumes (`VoxelVolumes` in shaders/common.slang).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuVoxelVolumes {
    count: u32,
    coarse_step: u32,
    coarse_size: [u32; 2],
    coarse: u64,
    lod_scale: f32,
    seen_on: u32,
    seen: u64,
    seen_width: u32,
    shadow_mask: u32,
    light: u64,
    light_cells: u64,
    light_corner: [f32; 3],
    light_cell: f32,
    light_size: [i32; 3],
    glass_on: u32,
    glass: u64,
    lamp_mask: u32,
    sun_map_on: u32,
    sun_map: u64,
    behind: u64,
    horizon: u64,
    volumes: [GpuVoxelVolume; MAX_VOXEL_VOLUMES],
}

/// The voxels' shadows pass's targets: the sun's, lit and the colour of the
/// glass it came through, and which lamps of each pixel's cluster the
/// voxels stand in the way of, a bit each, as a whole number, which came
/// through their glass, and that glass's colour.
pub(crate) const SUN_SHADOW_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;
pub(crate) const LAMP_SHADOW_FORMAT: vk::Format = vk::Format::R32G32B32A32_SFLOAT;
/// The sun map's texels a side (`VOXEL_SUN_MAP` in `shaders/common.slang`),
/// and its bytes, kept after what the depth pass met.
const SUN_MAP: u32 = 256;
const SUN_MAP_BYTES: u64 = (SUN_MAP * SUN_MAP * 4) as u64;

/// The size of a view's frame buffer of volumes.
pub(crate) const FRAME_SIZE: u64 = size_of::<GpuVoxelVolumes>() as u64;

/// One coarse ray every this many pixels each way.
pub(crate) const COARSE_STEP: u32 = 4;
/// The coarse rays a view keeps room for: enough for a picture 7680 pixels
/// across and 4320 tall; a larger one walks every ray from the camera.
pub(crate) const COARSE_ROOM: u64 = (7680 / COARSE_STEP as u64 + 2) * (4320 / COARSE_STEP as u64 + 2);

/// How many voxels to a pixel the walk stops at coarser levels from, as a
/// share of the plain footprint: groups once a group is under 3/4 of a
/// pixel, so the walk never draws blocks a player can pick out (from half
/// a pixel's voxels, groups of two pixels, they could).
const LOD_SCALE: f32 = 0.75;

/// A volume's voxels as the GPU has them.
struct Resident {
    buffer: Buffer,
    record: GpuVoxelVolume,
    bytes: u64,
    bricks: usize,
}

/// A volume's voxels being made, and what they are made from.
struct Making {
    from: VoxelVolume,
    job: JoinHandle<(Packed, Vec<[u8; 4]>)>,
}

/// Each volume's voxels on the GPU, made again on a thread of their own as
/// a volume changes.
#[derive(Default)]
pub(crate) struct VoxelVolumes {
    resident: HashMap<Entity, (VoxelVolume, Resident)>,
    making: HashMap<Entity, Making>,
    /// Endless volumes, made on the GPU round the camera: each one's rings,
    /// the finest first, itself.
    endless: HashMap<Entity, Vec<endless::Endless>>,
    /// Each volume drawn this frame and its corner, and the dimension each
    /// is in, in the same order.
    drawn: Vec<(GpuVoxelVolume, Vec3)>,
    drawn_in: Vec<DimensionId>,
    /// Where each endless volume was last made round: the camera where it is
    /// in the camera's dimension, else where the Portal into its own that the
    /// camera is nearest would take the camera.
    followed: HashMap<Entity, Vec3>,
    /// How each endless volume's rings are made: as large and as far as it
    /// asks, or smaller and fewer where those were found not to fit in the
    /// GPU's memory.
    ring_fits: HashMap<Entity, RingFit>,
    /// What its rings were cut to as they were made, to fit the GPU's
    /// memory, for the renderer to gather.
    pub(crate) memory_cuts: Vec<String>,
    /// The ground past the last ring of the first endless volume that asks
    /// for it, and where it is laid this frame: its volume, its place, the
    /// camera it is laid round and the dimension it is in.
    horizon: Option<(Entity, horizon::Horizon)>,
    horizon_place: Option<(Entity, horizon::HorizonPlace, Vec3, DimensionId)>,
    /// The dimension the camera sees, whose volumes light the cells round it.
    seen_dimension: DimensionId,
    /// The floating rocks hung over endless volumes round where each is
    /// made, by their volume and their place in its grid, and the settings
    /// each volume's were made by.
    rocks: HashMap<(Entity, [i32; 2]), RockMade>,
    rocks_of: HashMap<Entity, VoxelRocks>,
    /// The copies that bring up the volumes and rocks made this frame, done
    /// by the frame's own commands ahead of what draws them rather than each
    /// submitted and waited for, which waits on every frame still being
    /// drawn; and the staging they used, let go once that frame is done.
    uploads: Vec<KeptBatch>,
    uploaded: Vec<Buffer>,
    /// Where each volume of a fixed size and each floating rock was drawn
    /// last frame and this, its corner and turn, by its Obj and a rock's
    /// place ([`NOT_A_ROCK`] for a volume's own): what its voxels' motion is
    /// worked out from.
    poses: HashMap<(Entity, [i32; 2]), (Vec3, [f32; 4])>,
    posed: HashMap<(Entity, [i32; 2]), (Vec3, [f32; 4])>,
    /// The water over endless volumes' rivers: how many times each one's
    /// changed as last seen, a count of the changes to all of it, and for
    /// each frame slot its buffer, which change it holds and how many squares.
    water_seen: Vec<(Entity, u64)>,
    water_version: u64,
    water: Vec<(Option<Buffer>, u64, [u32; 3])>,
    /// Whether they are being made outside the frames, as a game loads, so
    /// rings make as many columns at a time as the finest.
    pub loading: bool,
    /// Whether the endless volumes' columns wait, as the pipelines that make
    /// them are still being made (see `Pipelines::voxel_world_made`).
    pub held: bool,
    /// The light kept round the camera, where the camera is, and how many
    /// times a volume has been made over, which lights it afresh.
    light: Option<light::LightGrid>,
    camera: Option<Vec3>,
    made_over: u64,
    /// How many times a volume had been made over when all was last made.
    settled: u64,
    /// The endless volumes' columns made beside the frames, on the GPU's
    /// compute queue, where it has one.
    beside: Option<beside::Beside>,
    /// How many times as many columns a frame the finest rings make in play,
    /// as they fall behind and the GPU makes them beside the frames with
    /// time to spare (`MOST_MORE`); how many batches in a row have asked for
    /// more, or for fewer, since it last changed; how many frames have been
    /// recorded, when the last was, and how long they take on average, in
    /// milliseconds.
    more: usize,
    asking: isize,
    frames: u64,
    recorded: Option<std::time::Instant>,
    frame_ms: f32,
    /// Whether making columns beside the frames pays, and this frame's are;
    /// how long making them in the frames takes, in milliseconds on
    /// average, and how many of the batches made beside them come in late;
    /// and since which frame they have been made the one way or the other.
    beside_pays: bool,
    beside_now: bool,
    /// Whether columns are made beside the frames as told
    /// (`Renderer::make_voxel_columns_beside`), else as
    /// `VOXEAR_ASYNC_COMPUTE` says: `always`, `auto` where it pays, or by
    /// default in the frames.
    pub beside_told: Option<bool>,
    beside_auto: bool,
    in_frames_ms: f32,
    late: f32,
    switched: u64,
    /// A ring of every endless volume to make again from nothing in the next
    /// frame, as when its room runs short (`Renderer::make_voxel_ring_again`).
    pub make_again: Option<usize>,
    /// What making columns costs, fitted to the making pass's times
    /// (`MakingCost`); the columns and prints picked this frame, and those
    /// each frame slot made, put by until its time comes back.
    making_cost: MakingCost,
    making_now: MadeNow,
    made_in_slot: Vec<Option<MadeNow>>,
    /// How many milliseconds the making pass has taken past what the frames
    /// allowed it: a column that takes longer than a frame's budget is paid
    /// for by the frames after it, which make none until it is.
    owed: f32,
    /// An endless volume's bake under way, or the last finished, which says
    /// how far it got.
    bake: Option<bake::Bake>,
    /// Where this renderer's endless volumes keep their columns in place of
    /// where every volume does, as a test keeps its own.
    pub kept_in: Option<std::path::PathBuf>,
    /// Whether endless volumes' rings made from now on hold on the GPU only
    /// the edits their columns made from edits need, where they are baked,
    /// as a game's do (`Renderer::hold_voxel_edits_where_made`).
    pub hold_near: bool,
}

/// How far out the horizon starts, as a share of how far the last ring
/// reaches: a little inside it, so no sky shows between them.
const HORIZON_OVERLAP: f32 = 0.97;

/// How much smaller an endless volume's ring size is made each time its
/// rings are found not to fit in the GPU's memory.
const RING_SIZE_STEP: f32 = 0.5;

/// How an endless volume's rings are made: the ring size and distance it
/// asked for, the size and distance they are made at, and how far each of
/// those rings reaches.
#[derive(Clone, Debug, PartialEq)]
struct RingFit {
    asked: (f32, f32),
    size: f32,
    distance: f32,
    reaches: Vec<f32>,
}

impl RingFit {
    /// The next smaller way to make them, to fit in less of the GPU's
    /// memory: half a ring size smaller down to 1, then a ring fewer down
    /// to the one. None at the least.
    fn smaller(&self) -> Option<Self> {
        let size = self.size.clamp(1.0, 4.0);
        if size > 1.0 {
            return Some(Self { size: (size - RING_SIZE_STEP).max(1.0), ..self.clone() });
        }
        let rings = self.reaches.len();
        (rings > 1).then(|| Self {
            size,
            distance: self.reaches[rings - 2],
            reaches: self.reaches[..rings - 1].to_vec(),
            ..self.clone()
        })
    }

    /// What making them `smaller` cuts, for the Console.
    fn cut_to(&self, smaller: &Self) -> String {
        match smaller.size < self.size {
            true => format!(
                "an endless Voxel Volume's rings of size {} do not fit in the GPU's memory: made at {}",
                self.size, smaller.size
            ),
            false => format!(
                "an endless Voxel Volume's {} rings do not fit in the GPU's memory: made {} rings, to {:.0} m",
                self.reaches.len(),
                smaller.reaches.len(),
                smaller.distance
            ),
        }
    }
}

/// How many rings' columns the making cost tells apart, the rings of each
/// endless volume a frame makes for after those before it: a ring further
/// out is taken as the last.
const COST_RINGS: usize = 8;
/// What a frame's making is weighed by: that it made any, how many columns
/// of each ring, and how many prints reach them.
const COST_TERMS: usize = COST_RINGS + 2;

/// What making columns takes on the GPU, in milliseconds: so much a frame
/// that makes any, so much a column of each ring (the finest ring's, with
/// its grass and flowers, take many times a coarse ring's), and so much for
/// each Voxel Print reaching a column. Fitted by least squares to the making
/// pass's times against what each frame made, the older frames counting less
/// and less (`FIT_KEEPS` a frame), and drawn a little towards what is first
/// taken (`FIRST_COLUMN_MS`, `FIRST_PRINT_MS`), by `FIT_PRIOR` of a frame of
/// one and a thousandth of what was measured, so a ring never made still has
/// a cost.
#[derive(Clone, Copy, Debug, Default)]
struct MakingCost {
    /// The sums over frames of each term times each, and of each times the
    /// milliseconds, each times the kept share a frame.
    sums: [[f64; COST_TERMS]; COST_TERMS],
    times: [f64; COST_TERMS],
}

const FIT_KEEPS: f64 = 0.97;
const FIT_PRIOR: f64 = 0.5;

impl MakingCost {
    /// What is first taken, before any frame is measured.
    fn first() -> [f64; COST_TERMS] {
        let mut first = [f64::from(FIRST_COLUMN_MS); COST_TERMS];
        first[0] = 0.0;
        first[COST_TERMS - 1] = f64::from(FIRST_PRINT_MS);
        first
    }

    /// A frame's terms: that it made any, its columns of each ring and its prints.
    fn terms(made: &MadeNow) -> [f64; COST_TERMS] {
        let mut terms = [0.0; COST_TERMS];
        terms[0] = 1.0;
        for (ring, &columns) in made.columns.iter().enumerate() {
            terms[1 + ring] = f64::from(columns);
        }
        terms[COST_TERMS - 1] = f64::from(made.prints);
        terms
    }

    /// Adds a frame that made `made` in `ms` milliseconds.
    fn add(&mut self, made: &MadeNow, ms: f32) {
        let terms = Self::terms(made);
        for (i, row) in self.sums.iter_mut().enumerate() {
            for (j, sum) in row.iter_mut().enumerate() {
                *sum = *sum * FIT_KEEPS + terms[i] * terms[j];
            }
            self.times[i] = self.times[i] * FIT_KEEPS + terms[i] * f64::from(ms);
        }
    }

    /// The milliseconds a frame making any takes, a column of each ring, and
    /// a print.
    fn per(&self) -> (f32, [f32; COST_RINGS], f32) {
        let first = Self::first();
        // The normal equations, drawn towards what is first taken, solved by elimination.
        let mut a = self.sums;
        let mut b = self.times;
        for i in 0..COST_TERMS {
            // A frame's own cost is drawn towards none, as weakly as a column's: else a frame that makes one costly
            // column at a time takes that column's cost as its own, and every other frame is taken to cost it too.
            let pull = FIT_PRIOR * (0.001 * a[i][i] + 1.0);
            a[i][i] += pull;
            b[i] += pull * first[i];
        }
        for k in 0..COST_TERMS {
            let pivot = (k..COST_TERMS).max_by(|&x, &y| a[x][k].abs().total_cmp(&a[y][k].abs())).unwrap_or(k);
            a.swap(k, pivot);
            b.swap(k, pivot);
            if a[k][k].abs() < 1e-12 {
                return (0.0, [FIRST_COLUMN_MS; COST_RINGS], FIRST_PRINT_MS);
            }
            for i in k + 1..COST_TERMS {
                let factor = a[i][k] / a[k][k];
                for j in k..COST_TERMS {
                    a[i][j] -= factor * a[k][j];
                }
                b[i] -= factor * b[k];
            }
        }
        let mut x = [0.0; COST_TERMS];
        for k in (0..COST_TERMS).rev() {
            let known: f64 = (k + 1..COST_TERMS).map(|j| a[k][j] * x[j]).sum();
            x[k] = (b[k] - known) / a[k][k];
        }
        let rings = std::array::from_fn(|ring| (x[1 + ring].max(0.005)) as f32);
        (x[0].max(0.0) as f32, rings, x[COST_TERMS - 1].max(0.0) as f32)
    }
}

/// What a frame picked to make: how many columns of each ring and how many
/// prints reach them, what they were taken to cost, and the most the frame
/// allowed its making, in milliseconds.
#[derive(Clone, Copy, Debug, Default)]
struct MadeNow {
    columns: [f32; COST_RINGS],
    prints: f32,
    spent: f32,
    allowed: f32,
    /// How many rings of the frame's endless volumes were weighed before.
    rings: usize,
}

/// How long the GPU may spend making columns a frame, in milliseconds: while
/// any column in front of the camera shows nothing, as after a jump; while a
/// ring is over two rows of its window behind, as it fills after one; and
/// else, as columns come into the rings' windows. And what a column and a
/// print reaching it are taken to cost before any is measured.
const MAKING_BARE_MS: f32 = 8.0;
const MAKING_BEHIND_MS: f32 = 5.0;
const MAKING_MS: f32 = 2.5;
const FIRST_COLUMN_MS: f32 = 0.25;
const FIRST_PRINT_MS: f32 = 0.1;
/// What a column kept on disk is taken to cost the GPU to put back and
/// place.
const KEPT_COLUMN_MS: f32 = 0.01;

/// When making columns beside the frames pays, where they are made so only
/// where it does (`VOXEAR_ASYNC_COMPUTE=auto`): while making them in the
/// frames takes over `BESIDE_OVER` of a frame on average, measured over
/// `SETTLING` frames or more. Beside the frames, they are made in them again
/// once more than `LATE_OVER` of the batches come in late, and every
/// `MEASURE_AGAIN` frames to measure again. Measured flying at 10 m/s on an
/// RTX 3070, it paid nowhere once a Volume's columns were made cheaper: the
/// Realm's frames were as long beside the frames as in them, with three
/// times the frames over 25 ms, as batches came in late; Greywater Basin's
/// were 3.5 ms longer, as each frame's placing waits on the other queue.
/// So by default they are made in the frames.
const BESIDE_OVER: f32 = 0.15;
const LATE_OVER: f32 = 0.3;
const SETTLING: u64 = 60;
const MEASURE_AGAIN: u64 = 1200;

/// How many times as many columns a frame the finest rings may make beside
/// the frames. While one is over a row of its window's columns behind, as
/// many batches in a row as `CHANGE_AFTER` made in time, in under `SPARE`
/// of a frame, let them make more; caught up to under half a row, as many
/// make them make fewer; and one not made in time, which held up the next
/// frame's walk, makes them make fewer at once. On the Realm a batch takes
/// about a frame beside the frames, so it makes no more: more came in late
/// now and then, and the frames that waited for them were hitches.
const MOST_MORE: usize = 4;
const CHANGE_AFTER: isize = 6;
const SPARE: f32 = 0.5;

/// A floating rock being made on a thread, or made: its volume's voxels,
/// how large its volume is, and how high the ground under it stands over
/// its endless volume's floor.
enum RockMade {
    Making(rocks::Rock, JoinHandle<(VoxelVolume, Packed, Vec<[u8; 4]>, f32)>),
    Made(rocks::Rock, Resident, Vec3, f32),
}

/// The most floating rocks made on threads at once.
const ROCKS_MAKING: usize = 3;

/// The place among a volume's floating rocks a volume's own pose is kept by.
const NOT_A_ROCK: [i32; 2] = [i32::MIN; 2];

/// How many volumes are drawn, and their bricks and bytes on the GPU.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VoxelCounts {
    pub volumes: u32,
    pub bricks: u64,
    pub bytes: u64,
    /// How many squares of water lie over endless volumes' rivers and lakes.
    pub water_squares: u32,
    /// How many columns of endless volumes are made this frame.
    pub columns_made: u32,
    /// How many edits endless volumes' rings hold on the GPU, of how many
    /// they have, over every ring: a game reading a bake holds only those
    /// the columns it made from edits need.
    pub edits_held: u64,
    pub edits: u64,
}

impl VoxelVolumes {
    /// Starts making the voxels of volumes that changed, brings up those
    /// made, and lets go of those gone.
    /// `looking` is the Obj the first view looks through where it is told
    /// one, as `vox render --camera` and the editor's Scene view tell it:
    /// endless volumes are made round it.
    /// `time` is the game's, in seconds, which floating rocks drift by.
    /// Makes every endless volume's rings the next smaller way, to free the
    /// GPU's memory something else ran out of: what was cut, for the
    /// Console, or none where every volume's rings are at their least.
    pub fn cut_memory(
        &mut self,
        gpu: &Gpu,
        made: (&Pipelines, &Bindless),
        frames: &mut Frames,
    ) -> Result<Option<String>> {
        // A batch made beside the frames and not placed yet writes into the rings when it is: placed now, before
        // the rings it writes into go.
        if self.ring_fits.values().any(|fit| fit.smaller().is_some())
            && let Some(beside) = &mut self.beside
        {
            beside.finish(gpu, made)?;
        }
        let mut entities: Vec<Entity> = self.ring_fits.keys().copied().collect();
        entities.sort_by_key(|entity| entity.to_bits());
        let mut cuts = Vec::new();
        for entity in entities {
            let fit = &self.ring_fits[&entity];
            let Some(smaller) = fit.smaller() else { continue };
            cuts.push(fit.cut_to(&smaller));
            // Smaller rings are made again from nothing; fewer let the last go.
            let made = self.endless.entry(entity).or_default();
            let keep = if smaller.size != fit.size { 0 } else { smaller.reaches.len() };
            for old in made.drain(keep.min(made.len())..) {
                old.into_buffers().into_iter().for_each(|buffer| frames.retire(Retired::Buffer(buffer)));
            }
            self.ring_fits.insert(entity, smaller);
            self.made_over += 1;
        }
        Ok((!cuts.is_empty()).then(|| cuts.join("; ")))
    }

    pub fn prepare(&mut self, gpu: &Arc<Gpu>, frames: &mut Frames, world: &World, looking: Option<Entity>, time: f32) -> Result<()> {
        voxear_core::profile_scope!("Voxel Volumes");
        for buffer in self.uploaded.drain(..) {
            frames.retire(Retired::Buffer(buffer));
        }
        self.drawn.clear();
        self.drawn_in.clear();
        self.horizon_place = None;
        self.poses = std::mem::take(&mut self.posed);
        let mut seen = Vec::new();
        let found: Vec<(Entity, VoxelVolume, Vec3, Quat)> = world
            .query_ref::<(Entity, &VoxelVolume, &voxear_scene::Transform, Option<&voxear_scene::WorldTransform>)>()
            .without::<voxear_scene::Destroying>()
            .without::<voxear_scene::Hidden>()
            .into_iter()
            .map(|(entity, volume, local, placed)| {
                let (corner, turn) = match placed {
                    Some(placed) => {
                        let (_, turn, at) = placed.0.to_scale_rotation_translation();
                        (at, turn)
                    }
                    None => (local.position, local.rotation),
                };
                (entity, volume.clone(), corner, turn)
            })
            .collect();
        let camera = camera_of(world, looking);
        // The way the camera looks, which the columns in front of it are made first along.
        let look = camera.and_then(|(entity, _)| entity).and_then(|entity| {
            let placed = world
                .get::<voxear_scene::WorldTransform>(entity)
                .map(|placed| placed.0.to_scale_rotation_translation().1);
            placed
                .or_else(|| world.get::<voxear_scene::Transform>(entity).map(|local| local.rotation))
                .map(|turn| turn * Vec3::Z)
        });
        let (seen_dimension, camera) = match camera {
            Some((Some(entity), at)) => {
                let (carried, _) = crate::portals::ViewCarry::of(world, entity, at, Quat::IDENTITY);
                (crate::portals::ViewCarry::dimension(world, entity), Some(carried))
            }
            Some((None, at)) => (DimensionId::LEVEL, Some(at)),
            None => (DimensionId::LEVEL, None),
        };
        self.camera = camera;
        self.seen_dimension = seen_dimension;
        // This frame's columns are made beside it where that pays (`record_making`), never while a game loads.
        let chosen = std::env::var("VOXEAR_ASYNC_COMPUTE");
        let chosen = match chosen.as_deref() {
            Ok("always") => Some(true),
            Ok("auto") => None,
            _ => Some(false),
        };
        let told = self.beside_told.or(chosen);
        self.beside_auto = told.is_none();
        let pays = told.unwrap_or(self.beside_pays);
        self.beside_now = pays && gpu.beside_queue.is_some() && !self.loading;
        for (entity, volume, corner, turn) in found {
            seen.push(entity);
            let dimension = voxear_scene::dimension_of(world, entity);
            if volume.endless {
                // Made round the camera in its own dimension, else round where a Portal into it would take the camera.
                let follow = camera.and_then(|camera| follow_in(world, (camera, seen_dimension), dimension));
                let before = self.followed.get(&entity).copied();
                let follow = match follow {
                    Some(at) => *self.followed.entry(entity).insert_entry(at).get(),
                    None => *self.followed.entry(entity).or_insert(camera.unwrap_or(corner)),
                };
                if before.is_none_or(|before| before.distance(follow) > 50.0) {
                    tracing::debug!("endless volume {entity:?} in {dimension:?} made round {follow}, the camera seeing {seen_dimension:?} at {camera:?}");
                }
                // As large and as many rings as it asks for, or as were found to fit in the GPU's memory.
                let asked = (volume.ring_size, volume.distance);
                let ring_fit = match self.ring_fits.get(&entity) {
                    Some(fit) if fit.asked == asked => fit.clone(),
                    _ => RingFit { asked, size: volume.ring_size, distance: volume.distance, reaches: Vec::new() },
                };
                let volume = VoxelVolume { ring_size: ring_fit.size, distance: ring_fit.distance, ..volume };
                let size = volume.ring_size;
                let rings = rings_of(&volume);
                let ring_fit = RingFit { reaches: rings.iter().map(|ring| ring.reach).collect(), ..ring_fit };
                self.ring_fits.insert(entity, ring_fit.clone());
                let budgets = [false, true].map(|bare| [false, true].map(|behind| self.making_budget((bare, behind))));
                let made = self.endless.entry(entity).or_default();
                // Rings no longer wanted are let go.
                for old in made.drain(rings.len().min(made.len())..) {
                    old.into_buffers().into_iter().for_each(|buffer| frames.retire(Retired::Buffer(buffer)));
                }
                let ringed = rings.len() > 1;
                let fitting = voxear_core::profile_marker!("Rings").scope();
                let mut failed = None;
                let mut fewer = None;
                for (k, ring) in rings.iter().enumerate() {
                    // A ring takes about as much as the one inside it did when made: one that would leave too little of
                    // the GPU's memory is not made, and the rings end with the one inside it.
                    if made.len() == k && k > 0 {
                        let needs = made[k - 1].made_bytes + endless::MEMORY_KEPT_FREE;
                        if let Some(left) = gpu.memory_left().filter(|&left| left < needs) {
                            fewer = Some((k, left));
                            break;
                        }
                    }
                    let fitted = (|| -> Result<u64> {
                        let mut over = 0;
                        if made.len() <= k {
                            let held = gpu.memory_budget().held;
                            made.push(match self.hold_near {
                                true => endless::Endless::new_near(gpu, ring, volume.voxels_per_metre)?,
                                false => endless::Endless::new(gpu, ring, volume.voxels_per_metre)?,
                            });
                            made[k].made_bytes = gpu.memory_budget().held.saturating_sub(held);
                            over += 1;
                        }
                        made[k].keep_free = true;
                        made[k].last_resort = k + 1 == rings.len() && ring_fit.smaller().is_none();
                        made[k].kept_in.clone_from(&self.kept_in);
                        if fit(gpu, frames, &mut made[k], ring, (volume.voxels_per_metre, self.beside.as_ref()))? {
                            over += 1;
                        }
                        if self.make_again == Some(k) {
                            if let Some(beside) = self.beside.as_ref() {
                                beside.idle(gpu)?;
                            }
                            let near = made[k].near;
                            let mut again = endless::Endless::grown(gpu, ring, 1.0, volume.voxels_per_metre, near)?;
                            again.made_bytes = made[k].made_bytes;
                            let old = std::mem::replace(&mut made[k], again);
                            old.into_buffers().into_iter().for_each(|buffer| frames.retire(Retired::Buffer(buffer)));
                            over += 1;
                        }
                        Ok(over)
                    })();
                    match fitted {
                        Ok(over) => self.made_over += over,
                        Err(error) => {
                            failed = Some(error);
                            break;
                        }
                    }
                    if !self.held {
                        made[k].move_to(corner, follow);
                    }
                }
                drop(fitting);
                // Too many rings for what is left of the GPU's memory, they end where those made end.
                if let Some((k, left)) = fewer {
                    let distance = rings[k - 1].reach;
                    let cut = format!(
                        "an endless Voxel Volume's rings do not fit in the GPU's memory ({} MB left): {k} of {} rings made, to {distance:.0} m",
                        left >> 20,
                        rings.len()
                    );
                    tracing::warn!("{cut}");
                    self.memory_cuts.push(cut);
                    self.ring_fits.insert(entity, RingFit { distance, ..ring_fit });
                    continue;
                }
                // Out of the GPU's memory, its rings are made again smaller, then fewer, down to the one; past that it
                // fails.
                if let Some(error) = failed {
                    let smaller = ring_fit.smaller().filter(|_| voxear_rhi::out_of_memory(&error));
                    let Some(smaller) = smaller else { return Err(error) };
                    let cut = ring_fit.cut_to(&smaller);
                    tracing::warn!("{cut} ({error:#})");
                    self.memory_cuts.push(cut);
                    if smaller.size != size {
                        for old in made.drain(..) {
                            old.into_buffers().into_iter().for_each(|buffer| frames.retire(Retired::Buffer(buffer)));
                        }
                    }
                    self.ring_fits.insert(entity, smaller);
                    self.made_over += 1;
                    continue;
                }
                // The columns every ring wants, weighed together: as many made this frame as the GPU has time for.
                // Made round a Portal's far side, it is seen only through an opening, whose mist covers it until its
                // ground is made: its columns are made at the pace of the camera's own as it walks, never at the
                // pace of a jump, which would take as much of each frame again as the camera's own world.
                let round_camera = camera == Some(follow);
                let look = look.filter(|_| round_camera);
                let wanting = voxear_core::profile_marker!("Wants").scope();
                let wants: Vec<(Vec<endless::Want>, usize)> = match self.held {
                    true => Vec::new(),
                    false => {
                        (0..made.len())
                            .map(|k| {
                                let finer = k.checked_sub(1).map(|finer| &made[finer]);
                                made[k].wanted(follow, look, (finer, &made[k + 1..]), self.loading)
                            })
                            .collect()
                    }
                };
                let bare = round_camera && wants.iter().any(|(wants, _)| wants.iter().any(|want| want.bare));
                let behind = round_camera && (0..wants.len()).any(|k| wants[k].1 > 2 * made[k].window_side());
                let first_ring = self.making_now.rings;
                let (picks, picked) = schedule(&wants, budgets[usize::from(bare)][usize::from(behind)], first_ring);
                drop(wanting);
                let following = voxear_core::profile_marker!("Follow").scope();
                let mut inner = None;
                let mut finer_held = 0;
                for k in 0..made.len() {
                    if let (Some(picked), Some((_, total))) = (picks.get(k), wants.get(k)) {
                        let _columns = voxear_core::profile_marker!("Columns").scope();
                        // Made beside the frames, a frame's columns are drawn from the next frame on.
                        made[k].follow(follow, inner, (picked, *total), (self.loading, self.beside_now));
                    }
                    // The edits the columns made from edits need, where the ring holds only those.
                    let beside = self.beside.as_ref();
                    let idle = || beside.map_or(Ok(()), |beside| beside.idle(gpu));
                    let readying = voxear_core::profile_marker!("Edits").scope();
                    if !self.loading && !self.beside_now {
                        // Open only while they are copied in, as another thread's upload would be kept with them.
                        let batch = made[k].prints_made().then(|| gpu.batch());
                        let gone = made[k].prints_ahead(gpu)?;
                        if let Some(kept) = batch.map(GpuBatch::keep).transpose()?.flatten() {
                            self.uploads.push(kept);
                        }
                        // Columns made beside the frames may still read the prints let go.
                        if !gone.is_empty() {
                            let _idling = voxear_core::profile_marker!("Idle").scope();
                            idle()?;
                        }
                        for buffer in gone {
                            frames.retire(Retired::Buffer(buffer));
                        }
                    }
                    for buffer in made[k].ready_edits(gpu, idle)? {
                        frames.retire(Retired::Buffer(buffer));
                    }
                    drop(readying);
                    // Alone, with no ring round it, it draws all it has made.
                    if !ringed {
                        made[k].unbounded();
                    }
                    inner = made[k].placed_all();
                    let (record, at) = made[k].drawn();
                    // Each ring draws where the rings inside it have placed no column.
                    let record = GpuVoxelVolume { finer_held: if ringed { finer_held } else { 0 }, ..record };
                    finer_held = record.held;
                    self.drawn.push((record, at));
                    self.drawn_in.push(dimension);
                }
                for (now, more) in self.making_now.columns.iter_mut().zip(picked.columns) {
                    *now += more;
                }
                self.making_now.prints += picked.prints;
                self.making_now.spent += picked.spent;
                self.making_now.rings += wants.len();
                self.making_now.allowed = self.making_now.allowed.max(self.making_allowed((bare, behind)));
                drop(following);
                let _rocks = voxear_core::profile_marker!("Rocks").scope();
                self.hang_rocks(gpu, frames, (entity, &volume, dimension), (corner, follow), time)?;
                // Its ground past the last ring, as far as it asks for: none where it has no ground.
                if self.horizon_place.is_none()
                    && volume.horizon > volume.distance
                    && volume.distance > 0.0
                    && solid::has_floor(&volume)
                {
                    let (at, floor) = volume.generator.as_ref().map_or(([0.0; 2], 0.0), |made| (made.at, made.floor));
                    let ground = match &volume.generator {
                        Some(made) => {
                            let biomes = made.biomes.as_ref().map_or(0, |biomes| Arc::as_ptr(biomes) as u64);
                            made.world.hash() ^ biomes.rotate_left(17)
                        }
                        None => {
                            use std::hash::{Hash, Hasher};
                            let mut hasher = std::collections::hash_map::DefaultHasher::new();
                            format!("{:?}", volume.ground).hash(&mut hasher);
                            hasher.finish()
                        }
                    };
                    let place = horizon::HorizonPlace {
                        middle: [follow.x, follow.z],
                        inside: volume.distance * HORIZON_OVERLAP,
                        reach: volume.horizon,
                        to_generator: [at[0] - corner.x, at[1] - corner.z],
                        to_world_y: corner.y - floor,
                        ground,
                        water: volume.generator.as_ref().map(|made| made.world.clone()),
                    };
                    self.horizon_place = Some((entity, place, follow, dimension));
                }
                continue;
            }
            let current = self.resident.get(&entity).is_some_and(|(made, _)| *made == volume);
            let pending = self.making.get(&entity).is_some_and(|making| making.from == volume);
            if !current && !pending {
                let from = volume.clone();
                let job = std::thread::Builder::new().name("Voxel Volume".into()).spawn(move || from.build())?;
                self.making.insert(entity, Making { from: volume.clone(), job });
            }
            if self.making.get(&entity).is_some_and(|making| making.job.is_finished()) {
                let making = self.making.remove(&entity).expect("found above");
                let (packed, palette) =
                    making.job.join().map_err(|_| anyhow::anyhow!("making a Voxel Volume failed"))?;
                let resident = self.upload_in_frame(gpu, &making.from, &packed, &palette)?;
                self.made_over += 1;
                if let Some((_, old)) = self.resident.insert(entity, (making.from, resident)) {
                    frames.retire(Retired::Buffer(old.buffer));
                }
            }
            if let Some(resident) = self.resident.get(&entity).map(|(_, resident)| resident.record) {
                // Turned with its Obj about its corner; unturned, it keeps the walk it had.
                let turned = turn.angle_between(Quat::IDENTITY) > 1e-5;
                let turn = if turned { turn.normalize().to_array() } else { [0.0; 4] };
                let record = self.posed((entity, NOT_A_ROCK), GpuVoxelVolume { turn, ..resident }, corner);
                self.drawn.push((record, corner));
                self.drawn_in.push(dimension);
            }
        }
        self.make_again = None;
        let gone: Vec<Entity> = self.endless.keys().filter(|entity| !seen.contains(entity)).copied().collect();
        for entity in gone {
            self.ring_fits.remove(&entity);
            for made in self.endless.remove(&entity).into_iter().flatten() {
                made.into_buffers().into_iter().for_each(|buffer| frames.retire(Retired::Buffer(buffer)));
            }
        }
        // The horizon's buffers kept for the volume that asks for one, and let go when none does.
        let asked = self.horizon_place.as_ref().map(|(entity, ..)| *entity);
        if self.horizon.as_ref().map(|(entity, _)| *entity) != asked {
            if let Some((_, old)) = self.horizon.take() {
                old.into_buffers().into_iter().for_each(|buffer| frames.retire(Retired::Buffer(buffer)));
            }
            if let Some(entity) = asked {
                self.horizon = Some((entity, horizon::Horizon::new(gpu)?));
            }
        }
        // An endless volume keeps no voxels of its own: what it made before it became one is let go.
        let endless: Vec<Entity> = self.endless.keys().copied().collect();
        for entity in endless {
            if let Some((_, resident)) = self.resident.remove(&entity) {
                frames.retire(Retired::Buffer(resident.buffer));
            }
        }
        let gone: Vec<Entity> = self.resident.keys().filter(|entity| !seen.contains(entity)).copied().collect();
        for entity in gone {
            if let Some((_, resident)) = self.resident.remove(&entity) {
                frames.retire(Retired::Buffer(resident.buffer));
            }
        }
        self.making.retain(|entity, _| seen.contains(entity));
        self.followed.retain(|entity, _| seen.contains(entity));
        let gone: Vec<(Entity, [i32; 2])> = self.rocks.keys().filter(|(entity, _)| !seen.contains(entity)).copied().collect();
        for key in gone {
            if let Some(RockMade::Made(_, resident, ..)) = self.rocks.remove(&key) {
                frames.retire(Retired::Buffer(resident.buffer));
            }
        }
        Ok(())
    }

    /// Hangs an endless volume's floating rocks round where it is made
    /// (`follow`), its corner at `corner`: those that matter most made on
    /// threads, a few at a time, those no longer wanted let go, and each
    /// made drawn where it has drifted to at `time`.
    fn hang_rocks(
        &mut self,
        gpu: &Gpu,
        frames: &mut Frames,
        (entity, volume, dimension): (Entity, &VoxelVolume, DimensionId),
        (corner, follow): (Vec3, Vec3),
        time: f32,
    ) -> Result<()> {
        let wanted_settings = volume.rocks.filter(|rocks| rocks.most > 0 && rocks.how_often > 0.0);
        // Other settings make other rocks: those made are let go.
        if self.rocks_of.get(&entity).copied() != wanted_settings {
            let old: Vec<(Entity, [i32; 2])> = self.rocks.keys().filter(|(owner, _)| *owner == entity).copied().collect();
            for key in old {
                if let Some(RockMade::Made(_, resident, ..)) = self.rocks.remove(&key) {
                    frames.retire(Retired::Buffer(resident.buffer));
                }
            }
            match wanted_settings {
                Some(settings) => drop(self.rocks_of.insert(entity, settings)),
                None => drop(self.rocks_of.remove(&entity)),
            }
        }
        let Some(settings) = wanted_settings else { return Ok(()) };
        let reach = volume.distance.max(volume.reach).clamp(256.0, 2048.0);
        let camera = follow - corner;
        let kept: Vec<[i32; 2]> = self.rocks.keys().filter(|(owner, _)| *owner == entity).map(|(_, cell)| *cell).collect();
        // Room among the volumes a view draws, after everything else.
        let room = MAX_VOXEL_VOLUMES.saturating_sub(self.drawn.len() + 8).min(settings.most as usize);
        let wanted = rocks::round(&settings, [camera.x, camera.z], reach, room, &kept);
        let unwanted = kept.iter().filter(|cell| !wanted.iter().any(|rock| rock.cell == **cell));
        for cell in unwanted.copied().collect::<Vec<_>>() {
            if let Some(RockMade::Made(_, resident, ..)) = self.rocks.remove(&(entity, cell)) {
                frames.retire(Retired::Buffer(resident.buffer));
            }
        }
        let finished: Vec<(Entity, [i32; 2])> = self
            .rocks
            .iter()
            .filter(|(key, made)| key.0 == entity && matches!(made, RockMade::Making(_, job) if job.is_finished()))
            .map(|(key, _)| *key)
            .collect();
        for key in finished {
            let Some(RockMade::Making(rock, job)) = self.rocks.remove(&key) else { continue };
            let (made, packed, palette, ground) = job.join().map_err(|_| anyhow::anyhow!("making a floating rock failed"))?;
            let resident = self.upload_in_frame(gpu, &made, &packed, &palette)?;
            tracing::debug!("floating rock {:?}, {:.0} m across, made: {} bricks", key.1, rock.size, resident.bricks);
            self.rocks.insert(key, RockMade::Made(rock, resident, made.size, ground));
        }
        // Those still to make started after those made are brought up, so a wait for every volume to be made
        // never finds none being made between one batch and the next.
        let mut making = self.rocks.values().filter(|made| matches!(made, RockMade::Making(..))).count();
        for rock in &wanted {
            if making >= ROCKS_MAKING || self.rocks.contains_key(&(entity, rock.cell)) {
                continue;
            }
            let (rock, from) = (*rock, volume.clone());
            let job = std::thread::Builder::new().name("Floating rock".into()).spawn(move || {
                let (made, packed, palette) = rocks::build(&settings, &rock);
                let ground = solid::ground_at(&from, rock.at[0], rock.at[1]).map_or(0.0, |(height, _)| height);
                (made, packed, palette, ground)
            })?;
            self.rocks.insert((entity, rock.cell), RockMade::Making(rock, job));
            making += 1;
        }
        for rock in &wanted {
            if let Some(RockMade::Made(rock, resident, extent, ground)) = self.rocks.get(&(entity, rock.cell)) {
                let (at, turn) = rocks::pose(&settings, rock, *extent, *ground, time);
                let (rock, record) = (*rock, GpuVoxelVolume { turn: turn.normalize().to_array(), ..resident.record });
                let record = self.posed((entity, rock.cell), record, corner + at);
                self.drawn.push((record, corner + at));
                self.drawn_in.push(dimension);
            }
        }
        Ok(())
    }

    /// A volume's voxels brought up by this frame's own commands, ahead of
    /// what draws them (see `uploads`); at once while a game loads, which
    /// draws no frames.
    fn upload_in_frame(
        &mut self,
        gpu: &Gpu,
        volume: &VoxelVolume,
        packed: &Packed,
        palette: &[[u8; 4]],
    ) -> Result<Resident> {
        if self.loading {
            return upload(gpu, volume, packed, palette);
        }
        let batch = gpu.batch();
        let resident = upload(gpu, volume, packed, palette)?;
        if let Some(kept) = batch.keep()? {
            self.uploads.push(kept);
        }
        Ok(resident)
    }

    /// `record` drawn at `corner` this frame, with where it was last frame
    /// where it has moved since: kept by `key` for the next.
    fn posed(&mut self, key: (Entity, [i32; 2]), record: GpuVoxelVolume, corner: Vec3) -> GpuVoxelVolume {
        self.posed.insert(key, (corner, record.turn));
        match self.poses.get(&key) {
            Some(&(was, was_turn)) if was != corner || was_turn != record.turn => {
                GpuVoxelVolume { was_corner: was.to_array(), moved: 1, was_turn, ..record }
            }
            _ => record,
        }
    }

    /// Whether every floating rock wanted round the camera is made.
    fn rocks_making(&self) -> bool {
        self.rocks.values().any(|made| matches!(made, RockMade::Making(..)))
    }

    /// For each endless ring whose columns left sectors out for want of
    /// room within a column's caps: its voxels' size in metres, how many in
    /// all, for want of a job's room, of the slot's pages and under the band
    /// kept, and the last column that did, in metres from its corner along X
    /// and Z.
    pub fn sectors_dropped(&self) -> Vec<(f32, [u32; 4], [f32; 2])> {
        let rings = self.endless.values().flatten();
        let dropped = rings.map(|made| (made.voxel_metres(), made.dropped()));
        dropped
            .filter(|(_, (counts, _))| counts[0] > 0)
            .map(|(voxel, (counts, [x, z]))| (voxel, counts, [x as f32 * 64.0 * voxel, z as f32 * 64.0 * voxel]))
            .collect()
    }

    /// How long making columns this frame may take, in milliseconds
    /// (`MAKING_MS`; `MAKING_BEHIND_MS` while `behind`, a ring over two rows
    /// of its window behind; `MAKING_BARE_MS` while `bare`, a column in front
    /// of the camera showing nothing), with what a column and a print take
    /// of late; none while a level loads, which makes as many as there is
    /// room for.
    ///
    /// Shared by every endless volume a frame makes columns for: what those
    /// before it took comes off it. Below nothing while the making pass owes
    /// the frames before it time, or the volumes before it took it all: then
    /// none but columns kept on disk are made.
    fn making_budget(&self, (bare, behind): (bool, bool)) -> Option<(f32, ([f32; COST_RINGS], f32))> {
        // What any frame making columns takes comes off the budget first.
        let (base, rings, print) = self.making_cost.per();
        let taken = self.making_now.spent > 0.0;
        let left = (self.making_allowed((bare, behind)) - base - self.making_now.spent).max(0.0);
        let ms = if self.owed > 0.0 || (taken && left <= 0.0) { -1.0 } else { left };
        (!self.loading).then_some((ms, (rings, print)))
    }

    /// The most the making pass may take in a frame, before what it owes.
    fn making_allowed(&self, (bare, behind): (bool, bool)) -> f32 {
        // Made beside the frames with time to spare, the more.
        let more = if self.beside_now { self.more.max(1) as f32 } else { 1.0 };
        let ms = match (bare, behind) {
            (true, _) => MAKING_BARE_MS,
            (false, true) => MAKING_BEHIND_MS,
            (false, false) => MAKING_MS,
        };
        ms * more
    }

    /// Whether any volume is still being made, or an endless one has columns
    /// round the camera still to make.
    /// How many rings every endless volume has made between them.
    pub fn ring_count(&self) -> usize {
        self.endless.values().map(Vec::len).sum()
    }

    pub fn making(&self) -> bool {
        !self.making.is_empty()
            || self.beside.as_ref().is_some_and(beside::Beside::unplaced)
            || self.rocks_making()
            || self.endless.values().flatten().any(|made| made.unfinished() || made.short().is_some())
            || self.horizon.as_ref().is_some_and(|(_, horizon)| horizon.making())
    }

    /// Records the passes that make this frame's columns of endless volumes,
    /// for frame slot `slot`, and that light the cells round the camera
    /// after them; gives the buffers the making writes, which the voxel
    /// passes read, and the light the views read.
    pub fn record(
        &mut self,
        gpu: &Gpu,
        fg: &mut FrameGraph<'_>,
        (pipelines, bindless): (Pipelines, &Bindless),
        slot: usize,
    ) -> Result<(Vec<BufferId>, Option<light::LightView>)> {
        if !self.uploads.is_empty() {
            let mut uploads = std::mem::take(&mut self.uploads);
            for kept in &mut uploads {
                self.uploaded.extend(kept.take_buffers());
            }
            fg.add_pass("Voxel volume uploads", &[], &[], move |ctx| {
                for kept in &uploads {
                    ctx.gpu.record_kept(ctx.cmd, kept);
                }
            });
        }
        let pools = self.record_making(gpu, fg, (pipelines, bindless), slot)?;
        let Some(camera) = self.camera.filter(|_| !self.drawn.is_empty()) else {
            return Ok((pools, None));
        };
        if self.light.is_none() {
            self.light = Some(light::LightGrid::new(gpu)?);
        }
        // Lit afresh each frame from a volume's being made over until its window is made, as light kept from
        // columns half made would linger.
        if self.made_over != self.settled {
            self.settled = if self.making() { self.settled } else { self.made_over };
        }
        let fresh = self.made_over != self.settled;
        let lit = self.drawn_in_dimension(self.seen_dimension);
        let grid = self.light.as_mut().expect("made above");
        let view = grid.record(gpu, fg, pipelines, (slot, &pools), (&lit, self.made_over, fresh), camera)?;
        Ok((pools, view))
    }

    fn record_making(
        &mut self,
        gpu: &Gpu,
        fg: &mut FrameGraph<'_>,
        (pipelines, bindless): (Pipelines, &Bindless),
        slot: usize,
    ) -> Result<Vec<BufferId>> {
        if self.beside.is_none() && gpu.beside_queue.is_some() {
            self.beside = beside::Beside::new(gpu)?;
        }
        let mut pools = Vec::new();
        let (mut writes, mut rings) = (Vec::new(), Vec::new());
        // Made beside the frames, each batch has a record of its own until it is placed.
        let record = match (&self.beside, self.beside_now) {
            (Some(beside), true) => beside.next_record(gpu)?,
            _ => slot,
        };
        // Their columns wait while a window's renderer still makes the pipelines that make them.
        let ready = pipelines.voxel_world_made;
        let horizon_of = self.horizon_place.as_ref().map(|(entity, ..)| *entity);
        let mut horizon_make = None;
        for (entity, made_rings) in &mut self.endless {
            let last = made_rings.len();
            for (k, made) in made_rings.iter_mut().enumerate() {
                made.ready_keeping(gpu, record, false)?;
                let ids: Vec<BufferId> = made.pools().iter().map(|buffer| fg.import_buffer(buffer)).collect();
                let written = made.write(record).filter(|_| ready);
                if let Some(make) = written {
                    writes.extend(ids.iter().map(|&id| (id, BufferAccess::ComputeWrite)));
                    rings.push((made.recording(record), make));
                }
                // The horizon's passes read the last ring's generator and palette from its record.
                if ready && horizon_of == Some(*entity) && k + 1 == last {
                    horizon_make = Some(written.unwrap_or_else(|| made.write_any(slot)));
                }
                pools.extend(ids);
            }
        }
        if let (Some(make), Some((_, place, camera, _)), Some((_, horizon))) =
            (horizon_make, self.horizon_place.as_ref(), self.horizon.as_mut())
        {
            let ids: Vec<BufferId> = horizon.buffers().iter().map(|buffer| fg.import_buffer(buffer)).collect();
            let work = horizon.plan(place, *camera, self.loading);
            let access: Vec<_> = ids.iter().map(|&id| (id, BufferAccess::ComputeWrite)).collect();
            fg.add_pass("Voxel horizon", &[], &access, move |ctx| {
                horizon::record_horizon(ctx.gpu, ctx.cmd, (&pipelines, ctx.bindless), make, &work);
            });
            pools.extend(ids);
        }
        self.frames += 1;
        // What making a column and a print take, from the making pass's time as this slot last made it, which comes
        // back now: the scheduler's budget goes by it. While loading, made outside the frames, nothing is put by.
        if self.made_in_slot.len() <= slot {
            self.made_in_slot.resize(slot + 1, None);
        }
        let made_now = std::mem::take(&mut self.making_now);
        let any = made_now.columns.iter().any(|&columns| columns > 0.0);
        let last = std::mem::replace(
            &mut self.made_in_slot[slot],
            (any && !rings.is_empty() && !self.beside_now).then_some(made_now),
        );
        // What this frame allows pays off what is owed; what the making pass took a frame or two before is owed.
        self.owed = if self.loading { 0.0 } else { (self.owed - made_now.allowed).max(0.0) };
        if let (Some(made), Some(ms)) = (last, fg.timing("Voxel world making")) {
            self.making_cost.add(&made, ms);
            if !self.loading {
                self.owed += ms;
            }
        }
        // A frame's time as the frames come, not its passes' on the GPU, which runs beside the making.
        let now = std::time::Instant::now();
        if let Some(last) = self.recorded.replace(now) {
            let ms = (now - last).as_secs_f32() * 1000.0;
            self.frame_ms = if self.frame_ms > 0.0 { self.frame_ms * 0.9 + ms.min(250.0) * 0.1 } else { ms };
        }
        if let Some(beside) = &mut self.beside {
            // The last frame's columns made beside it placed before this frame, which the walk then reads.
            beside.place(gpu, (&pipelines, bindless))?;
            for ms in beside.take_times(gpu)? {
                fg.add_timing("Voxel world making", ms);
            }
            let judged = beside.kept_up(gpu, self.frames)?;
            for &(in_time, _) in &judged {
                self.late = self.late * 0.9 + if in_time { 0.0 } else { 0.1 };
            }
            self.more_or_fewer(&judged);
        }
        if self.beside_now {
            // This frame's made beside it while it draws.
            let beside = self.beside.as_mut().expect("made above where the GPU has its queue");
            beside.make(gpu, (&pipelines, bindless), rings, self.frames)?;
        } else if !rings.is_empty() {
            // Every ring's columns in one pass, a stage of each at a time.
            fg.add_pass("Voxel world making", &[], &writes, move |ctx| {
                endless::record_rings(ctx.gpu, ctx.cmd, (&pipelines, ctx.bindless), &rings);
            });
        }
        self.beside_or_not(fg);
        Ok(pools)
    }

    /// Whether the next frames make their columns beside them or in them:
    /// beside them where making them takes much of a frame, and back in
    /// them where the batches come in late, or to measure again.
    fn beside_or_not(&mut self, fg: &FrameGraph<'_>) {
        if self.beside.is_none() || !self.beside_auto || self.frames < self.switched + SETTLING {
            return;
        }
        let pays = match self.beside_pays {
            false => {
                // The making pass's time, a frame or two late, and nothing for a frame that made no columns.
                let ms = fg.timing("Voxel world making").unwrap_or(0.0);
                self.in_frames_ms = self.in_frames_ms * 0.95 + ms * 0.05;
                self.frame_ms > 0.0 && self.in_frames_ms > BESIDE_OVER * self.frame_ms
            }
            true => self.late <= LATE_OVER && self.frames < self.switched + MEASURE_AGAIN,
        };
        if pays != self.beside_pays {
            tracing::debug!(
                "endless voxel columns made {} the frames: {:.2} ms a frame in them, {:.0}% of batches late beside",
                if pays { "beside" } else { "in" },
                self.in_frames_ms,
                self.late * 100.0
            );
            (self.beside_pays, self.switched, self.in_frames_ms, self.late) = (pays, self.frames, 0.0, 0.0);
        }
    }

    /// How many columns a frame the finest rings make, from the batches
    /// judged this frame ([`beside::Beside::kept_up`]) and how far behind
    /// the finest rings are.
    fn more_or_fewer(&mut self, judged: &[(bool, Option<f32>)]) {
        let behind = self.endless.values().filter_map(|rings| rings.first()).map(endless::Endless::rows_behind);
        let behind = behind.fold(0.0, f32::max);
        for &(in_time, took) in judged {
            let spare = took.is_some_and(|ms| self.frame_ms > 0.0 && ms < SPARE * self.frame_ms);
            let asking = match (in_time, behind) {
                (false, _) => -CHANGE_AFTER,
                (true, behind) if behind > 1.0 && spare => self.asking.max(0) + 1,
                (true, behind) if behind < 0.5 => self.asking.min(0) - 1,
                (true, _) => 0,
            };
            (self.more, self.asking) = match asking {
                asking if asking >= CHANGE_AFTER => ((self.more + 1).min(MOST_MORE), 0),
                asking if asking <= -CHANGE_AFTER => (self.more.saturating_sub(1).max(1), 0),
                asking => (self.more.max(1), asking),
            };
        }
    }

    /// Makes what is left to make of the endless volumes round the camera
    /// now, outside the frames, as a game's loading does: every ring's
    /// columns in one submission. Gives whether any were made.
    pub fn make_endless_now(&mut self, gpu: &Gpu, (pipelines, bindless): (&Pipelines, &Bindless)) -> Result<bool> {
        if !pipelines.voxel_world_made {
            return Ok(false);
        }
        // What was made beside the frames placed first: these use the same room.
        if let Some(beside) = &mut self.beside {
            beside.finish(gpu, (pipelines, bindless))?;
        }
        let mut rings = Vec::new();
        for made in self.endless.values_mut().flatten() {
            made.ready_keeping(gpu, endless::LOADING_RECORD, true)?;
            if let Some(make) = made.write(endless::LOADING_RECORD) {
                rings.push((made.recording(endless::LOADING_RECORD), make));
            }
        }
        let any = rings.iter().any(|(recording, _)| recording.job_count() > 0);
        if !rings.is_empty() {
            gpu.immediate(|cmd| endless::record_rings(gpu, cmd, (pipelines, bindless), &rings))?;
        }
        // Finished: what the passes kept goes to disk.
        for made in self.endless.values().flatten() {
            made.take_kept(endless::LOADING_RECORD);
        }
        Ok(any)
    }

    /// Starts baking `entity`'s endless Voxel Volume in `world`: its rings
    /// from `first` out, over `area` (metres from its corner, least X and Z
    /// then most) or its edits' area. Its columns are kept in the folder
    /// columns are kept in, which there must be.
    pub fn start_bake(&mut self, world: &World, entity: Entity, first: usize, area: Option<[f32; 4]>) -> Result<()> {
        anyhow::ensure!(
            self.bake.as_ref().is_none_or(|bake| bake.progress.finished),
            "a Voxel Volume is baking already"
        );
        anyhow::ensure!(
            kept::columns_folder().is_some() || self.kept_in.is_some(),
            "there is nowhere to keep the columns: open a project"
        );
        let volume = world.get::<VoxelVolume>(entity).context("that Obj has no Voxel Volume")?;
        let mut bake = bake::Bake::new(entity, &volume, first, area)?;
        bake.kept_in.clone_from(&self.kept_in);
        self.bake = Some(bake);
        Ok(())
    }

    /// Bakes again the first endless volume baked before and edited since,
    /// from the finest ring baked: only the areas its edits changed since,
    /// as the edits it was baked from say (with a margin for the trees
    /// standing there), or its whole area where those are not known. Whether
    /// it started one.
    pub fn bake_again(&mut self, world: &World) -> Result<bool> {
        if self.bake.as_ref().is_some_and(|bake| !bake.progress.finished) {
            return Ok(false);
        }
        let mut again = None;
        for (entity, rings) in &self.endless {
            let baked = rings.iter().enumerate().find_map(|(k, ring)| {
                let (folder, level) = ring.kept_in()?;
                let ([x0, z0, x1, z1], edits) = kept::baked(&folder, level)?;
                let metres = 64.0 * ring.voxel_metres();
                Some((k, ring, folder, edits, [x0, z0, x1, z1].map(|edge| edge as f32 * metres)))
            });
            let Some((first, ring, folder, edits, area)) = baked else { continue };
            if edits == ring.edits_hash() {
                continue;
            }
            // The widest border of any ring baked: the finest's trees reach as far as any.
            let border = rings[first..].iter().map(endless::Endless::edit_border).fold(0.0, f32::max) + 8.0;
            let areas = kept::read_baked_edits(&folder)
                .map(|was| kept::changed_areas(&was, &ring.edits_reached(), border))
                .filter(|areas| !areas.is_empty());
            again = Some((*entity, first, areas, area));
            break;
        }
        let Some((entity, first, areas, area)) = again else { return Ok(false) };
        anyhow::ensure!(
            kept::columns_folder().is_some() || self.kept_in.is_some(),
            "there is nowhere to keep the columns: open a project"
        );
        let volume = world.get::<VoxelVolume>(entity).context("that Obj has no Voxel Volume")?;
        let mut bake = match areas {
            Some(areas) => bake::Bake::of_areas(entity, &volume, first, (areas, false))?,
            None => bake::Bake::new(entity, &volume, first, Some(area))?,
        };
        bake.kept_in.clone_from(&self.kept_in);
        self.bake = Some(bake);
        Ok(true)
    }

    /// Whether `entity`'s endless volume is baked, and every ring baked was
    /// made from the edits it has now: none where none of its rings is.
    pub fn baked_now(&self, entity: Entity) -> Option<bool> {
        let baked: Vec<bool> = self.endless.get(&entity)?.iter().filter_map(endless::Endless::baked_now).collect();
        (!baked.is_empty()).then(|| baked.iter().all(|&now| now))
    }

    /// How many columns its endless volumes have put back as kept on disk.
    pub fn columns_put_back(&self) -> u64 {
        self.endless.values().flatten().map(endless::Endless::put_back_total).sum()
    }

    /// How far the bake under way, or the last, has got.
    pub fn bake_progress(&self) -> Option<bake::VoxelBakeProgress> {
        self.bake.as_ref().map(|bake| bake.progress.clone())
    }

    /// Stops the bake under way once the columns it is making are kept.
    pub fn stop_bake(&mut self) {
        if let Some(bake) = &mut self.bake {
            bake.stop = true;
        }
    }

    /// Bakes for about `budget` seconds, where a bake is under way.
    pub fn bake_step(
        &mut self,
        gpu: &Gpu,
        frames: &mut Frames,
        world: &World,
        made: (&Pipelines, &Bindless),
        budget: f32,
    ) {
        let Some(bake) = self.bake.as_mut().filter(|bake| !bake.progress.finished) else { return };
        if !made.0.voxel_world_made {
            return;
        }
        let entity = bake.progress.obj;
        let (Some(volume), Some(local)) =
            (world.get::<VoxelVolume>(entity), world.get::<voxear_scene::Transform>(entity))
        else {
            bake.fail(frames, &anyhow::anyhow!("its Voxel Volume is gone"));
            return;
        };
        let corner = match world.get::<voxear_scene::WorldTransform>(entity) {
            Some(placed) => placed.0.to_scale_rotation_translation().2,
            None => local.position,
        };
        if let Err(error) = bake.step(gpu, frames, made, (&volume, corner), budget) {
            tracing::warn!("baking a Voxel Volume failed: {error:#}");
            bake.fail(frames, &error);
        }
    }

    /// What `entity`'s endless volume holds on the GPU at each of `cells`
    /// (see [`endless::Endless::probe`]): none where it has none.
    pub fn probe(
        &self,
        gpu: &Gpu,
        made: (&Pipelines, &Bindless),
        entity: Entity,
        cells: &[[i32; 3]],
    ) -> Result<Option<(Vec<u32>, Vec<[u8; 4]>)>> {
        // Every batch made beside the frames placed first.
        if let Some(beside) = &self.beside {
            beside.placed_all(gpu)?;
        }
        self.endless.get(&entity).and_then(|rings| rings.first()).map(|endless| endless.probe(gpu, made, cells)).transpose()
    }

    pub fn counts(&self) -> VoxelCounts {
        let mut counts = VoxelCounts { volumes: self.drawn.len() as u32, ..Default::default() };
        for (_, resident) in self.resident.values() {
            counts.bricks += resident.bricks as u64;
            counts.bytes += resident.bytes;
        }
        counts.bytes += self.endless.values().flatten().map(endless::Endless::bytes).sum::<u64>();
        // The prints' voxels each ring shares with the others where they print the same, counted once.
        let shared: std::collections::HashMap<u64, u64> =
            self.endless.values().flatten().filter_map(endless::Endless::shared_bytes).collect();
        counts.bytes += shared.values().sum::<u64>();
        for (held, all) in self.endless.values().flatten().map(endless::Endless::edits_held) {
            counts.edits_held += held as u64;
            counts.edits += all as u64;
        }
        for made in self.rocks.values() {
            if let RockMade::Made(_, resident, ..) = made {
                counts.bricks += resident.bricks as u64;
                counts.bytes += resident.bytes;
            }
        }
        counts.water_squares = self.endless.values().flatten().map(|made| made.water_squares().count() as u32).sum();
        counts.columns_made = self.endless.values().flatten().map(endless::Endless::making_now).sum();
        counts
    }

    /// Each volume drawn this frame, its corner and its dimension, for every
    /// view to draw those of the dimension it sees.
    pub fn drawn(&self) -> std::sync::Arc<[(GpuVoxelVolume, Vec3, DimensionId)]> {
        self.drawn.iter().zip(&self.drawn_in).map(|(&(record, corner), &dimension)| (record, corner, dimension)).collect()
    }

    /// The dimension the cells' light round the camera is of: the one it sees.
    pub fn lit_dimension(&self) -> DimensionId {
        self.seen_dimension
    }

    /// The horizon the views of its dimension draw past the rings, once one
    /// is made: its address, and the dimension it is in.
    pub fn horizon(&self) -> Option<(u64, DimensionId)> {
        let (_, horizon) = self.horizon.as_ref()?;
        let (.., dimension) = self.horizon_place.as_ref()?;
        Some((horizon.address()?, *dimension))
    }

    fn drawn_in_dimension(&self, dimension: DimensionId) -> Vec<(GpuVoxelVolume, Vec3)> {
        let pairs = self.drawn.iter().zip(&self.drawn_in);
        pairs.filter(|(_, in_it)| **in_it == dimension).map(|(drawn, _)| *drawn).collect()
    }

    /// The water over endless volumes' rivers and lakes for frame slot
    /// `slot`, as every view draws it: its buffer's address, how many
    /// squares it holds, then how many of waterfalls and of their lips,
    /// written again where it changed.
    pub fn water(&mut self, gpu: &Gpu, slot: usize) -> Result<(u64, [u32; 3])> {
        let mut seen: Vec<(Entity, u64)> =
            self.endless.iter().filter_map(|(entity, rings)| Some((*entity, rings.first()?.water_changes()))).collect();
        seen.sort_unstable_by_key(|(entity, _)| entity.to_bits());
        if seen != self.water_seen {
            self.water_seen = seen;
            self.water_version += 1;
        }
        if self.water.len() <= slot {
            self.water.resize_with(slot + 1, || (None, 0, [0; 3]));
        }
        let version = self.water_version;
        if self.water[slot].1 != version {
            let mut squares: Vec<GpuVoxelWater> =
                self.endless.values().flatten().flat_map(|made| made.water_squares().copied()).collect();
            let still = squares.len() as u32;
            squares.extend(self.endless.values().flatten().flat_map(|made| made.water_falls().copied()));
            let falls = squares.len() as u32 - still;
            // Waterfalls' lips after those, as many words each.
            squares.extend(
                self.endless
                    .values()
                    .flatten()
                    .flat_map(|made| made.water_lips().map(|lip| bytemuck::cast::<_, GpuVoxelWater>(*lip))),
            );
            let bytes = (squares.len() * size_of::<GpuVoxelWater>()).max(16) as u64;
            let (buffer, _, _) = &mut self.water[slot];
            if buffer.as_ref().is_none_or(|buffer| buffer.size < bytes) {
                let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
                let name = format!("voxel water {slot}");
                // This slot's last frame is done with it.
                if let Some(old) =
                    buffer.replace(gpu.create_buffer(&name, bytes * 3 / 2, usage, MemoryLocation::CpuToGpu)?)
                {
                    gpu.destroy_buffer(old);
                }
            }
            if let Some(buffer) = buffer.as_ref().filter(|_| !squares.is_empty()) {
                buffer.write(0, &squares);
            }
            let lips = squares.len() as u32 - still - falls;
            self.water[slot] = (self.water[slot].0.take(), version, [still, falls, lips]);
        }
        let (buffer, _, counts) = &self.water[slot];
        Ok((buffer.as_ref().map_or(0, |buffer| buffer.address), *counts))
    }
}

/// Which of the columns every ring of an endless volume wants (`wants`, a
/// ring's and how many it wants in all) to make this frame: the most wanted
/// first, as many as take `budget` milliseconds, by what a column of each
/// ring and a print take, the first whatever it takes, and as many as a ring's jobs
/// have room for; none but those kept on disk with a budget below nothing;
/// with no budget, as a level loads, as many as there is room for. Gives how
/// many columns and prints are picked too, and what they are taken to cost.
/// Its rings are weighed after the `first_ring` of the volumes before it.
fn schedule(
    wants: &[(Vec<endless::Want>, usize)],
    budget: Option<(f32, ([f32; COST_RINGS], f32))>,
    first_ring: usize,
) -> (Vec<Vec<[i32; 2]>>, MadeNow) {
    let more = |a: &(usize, usize), b: &(usize, usize)| wants[b.0].0[b.1].score.total_cmp(&wants[a.0].0[a.1].score);
    let mut order: Vec<(usize, usize)> =
        wants.iter().enumerate().flat_map(|(k, (wants, _))| (0..wants.len()).map(move |i| (k, i))).collect();
    order.sort_unstable_by(more);
    let mut picks = vec![Vec::new(); wants.len()];
    let (mut spent, mut picked) = (0.0, MadeNow::default());
    for (k, i) in order {
        let want = &wants[k].0[i];
        if picks[k].len() >= endless::MAX_JOBS {
            continue;
        }
        let ring = (first_ring + k).min(COST_RINGS - 1);
        // A column kept on disk is read back and placed, which costs next to nothing beside making one.
        if want.kept {
            spent += KEPT_COLUMN_MS;
            picks[k].push(want.column);
            continue;
        }
        if let Some((ms, (rings, print))) = budget {
            let takes = rings[ring] + print * want.prints as f32;
            if (spent > 0.0 || ms < 0.0) && spent + takes > ms {
                break;
            }
            spent += takes;
        }
        picked.columns[ring] += 1.0;
        picked.prints += want.prints as f32;
        picks[k].push(want.column);
    }
    picked.spent = spent;
    (picks, picked)
}

/// Volumes `drawn` as the shaders read them, their corners `offset` from
/// where they are, with nothing else set: the coarsest first, so the coarse
/// rays' margin is a brick of the coarsest that is nearest the camera.
pub(crate) fn volumes_record(drawn: &[(GpuVoxelVolume, Vec3)], offset: Vec3) -> GpuVoxelVolumes {
    let mut volumes = GpuVoxelVolumes {
        count: drawn.len().min(MAX_VOXEL_VOLUMES) as u32,
        coarse_step: 0,
        coarse_size: [0; 2],
        coarse: 0,
        lod_scale: LOD_SCALE,
        seen_on: 0,
        seen: 0,
        seen_width: 0,
        shadow_mask: crate::NO_TEXTURE,
        light: 0,
        light_cells: 0,
        light_corner: [0.0; 3],
        light_cell: 0.0,
        light_size: [0; 3],
        glass_on: 0,
        glass: 0,
        lamp_mask: crate::NO_TEXTURE,
        sun_map_on: 0,
        sun_map: 0,
        behind: 0,
        horizon: 0,
        volumes: [GpuVoxelVolume::default(); MAX_VOXEL_VOLUMES],
    };
    let mut drawn: Vec<_> = drawn.iter().take(MAX_VOXEL_VOLUMES).collect();
    drawn.sort_by(|a, b| b.0.voxel.total_cmp(&a.0.voxel));
    for (slot, (record, corner)) in drawn.iter().enumerate() {
        let was_corner = (Vec3::from(record.was_corner) - offset).to_array();
        // A ring finds the ring inside it by where it is now among them.
        let finer = match record.finer_held {
            0 => 0,
            held => drawn.iter().position(|(other, _)| other.held == held).map_or(0, |at| at as u32 + 1),
        };
        volumes.volumes[slot] = GpuVoxelVolume { corner: (*corner - offset).to_array(), was_corner, finer, ..*record };
    }
    volumes
}

/// Writes a view's volumes, `drawn`, into `buffer`, their corners `offset`
/// from where they are (a view through a Portal's), with its coarse rays in
/// `coarse` for a picture `size` pixels and the light kept round the camera:
/// what the view's voxel passes draw, or `None` with none.
pub(crate) fn gather(
    drawn: &[(GpuVoxelVolume, Vec3)],
    (buffer, coarse, seen): (&Buffer, &Buffer, Option<&Buffer>),
    size: [u32; 2],
    offset: Vec3,
    light: Option<light::LightView>,
    (clip, horizon): (Option<[f32; 4]>, Option<u64>),
) -> Option<ViewVoxels> {
    if drawn.is_empty() {
        return None;
    }
    let coarse_size = [size[0] / COARSE_STEP + 2, size[1] / COARSE_STEP + 2];
    let fits = u64::from(coarse_size[0]) * u64::from(coarse_size[1]) <= COARSE_ROOM;
    let ringed = drawn.iter().any(|(record, _)| record.outer[2] > record.outer[0] || record.hole[2] > record.hole[0]);
    let mut volumes = volumes_record(drawn, offset);
    volumes.coarse_step = if fits { COARSE_STEP } else { 0 };
    volumes.coarse_size = coarse_size;
    volumes.coarse = coarse.address;
    volumes.seen_on = u32::from(seen.is_some());
    volumes.seen = seen.map_or(0, |seen| seen.address);
    volumes.seen_width = size[0];
    // The glass each pixel's ray passed through is kept after what it met.
    let pixels = u64::from(size[0]) * u64::from(size[1]);
    volumes.glass_on = u32::from(seen.is_some());
    volumes.glass = seen.map_or(0, |seen| seen.address + pixels * 16);
    // The sun map after them.
    // Through a Portal there is no sun map (see `record_shadows`).
    volumes.sun_map_on = u32::from(seen.is_some() && clip.is_none());
    volumes.sun_map = seen.map_or(0, |seen| seen.address + pixels * 32);
    // How far off what is opaque behind each pixel's glass is, after the sun map.
    volumes.behind = seen.map_or(0, |seen| seen.address + pixels * 32 + SUN_MAP_BYTES);
    // The horizon's places are the world's, so not through a Portal.
    volumes.horizon = horizon.filter(|_| offset == Vec3::ZERO && clip.is_none()).unwrap_or(0);
    if let Some(light) = light {
        volumes.light = light.light_address;
        volumes.light_cells = light.cells_address;
        volumes.light_corner = (light.corner - offset).to_array();
        volumes.light_cell = light.cell;
        volumes.light_size = light::LIGHT_CELLS;
    }
    buffer.write(0, std::slice::from_ref(&volumes));
    let light = light.map(|light| vec![light.light, light.cells]).unwrap_or_default();
    Some(ViewVoxels {
        coarse_size,
        coarse_on: fits,
        ringed,
        coarse: None,
        seen: None,
        pools: Vec::new(),
        clip,
        shadow: None,
        light,
    })
}

/// Keeps a full-screen pass to `clip`, a rectangle of the view from -1 to 1
/// each way, and a little round it: a view through a Portal walks its
/// voxels only where its opening shows.
fn scissor_to(ctx: &crate::graph::PassContext, clip: Option<[f32; 4]>, target: ImageId) {
    let Some([x0, y0, x1, y1]) = clip else { return };
    let extent = ctx.extent(target);
    let (wide, high) = (extent.width as f32, extent.height as f32);
    let margin = 0.02;
    let pixel = |v: f32, size: f32| ((v * 0.5 + 0.5).clamp(0.0, 1.0) * size) as i32;
    let (left, top) = (pixel(x0 - margin, wide), pixel(y0 - margin, high));
    let (right, bottom) = (pixel(x1 + margin, wide) + 1, pixel(y1 + margin, high) + 1);
    let scissor = vk::Rect2D {
        offset: vk::Offset2D { x: left, y: top },
        extent: vk::Extent2D {
            width: (right - left).clamp(1, (extent.width as i32 - left).max(1)) as u32,
            height: (bottom - top).clamp(1, (extent.height as i32 - top).max(1)) as u32,
        },
    };
    unsafe { ctx.gpu.device.cmd_set_scissor(ctx.cmd, 0, &[scissor]) };
}

/// Names `texture` as the voxels' shadows on everything in a view's volumes
/// written to `buffer` by [`gather`].
pub(crate) fn set_shadow_mask(buffer: &Buffer, sun: u32, lamps: u32) {
    buffer.write(std::mem::offset_of!(GpuVoxelVolumes, shadow_mask) as u64, &[sun]);
    buffer.write(std::mem::offset_of!(GpuVoxelVolumes, lamp_mask) as u64, &[lamps]);
}

impl VoxelVolumes {
    /// Lets go of every volume's voxels.
    pub fn destroy(&mut self, gpu: &Gpu) {
        for (_, (_, resident)) in self.resident.drain() {
            gpu.destroy_buffer(resident.buffer);
        }
        for (_, making) in self.making.drain() {
            let _ = making.job.join();
        }
        for (_, made) in self.rocks.drain() {
            match made {
                RockMade::Making(_, job) => drop(job.join()),
                RockMade::Made(_, resident, ..) => gpu.destroy_buffer(resident.buffer),
            }
        }
        if let Some(beside) = self.beside.take() {
            beside.destroy(gpu);
        }
        for made in self.endless.drain().flat_map(|(_, rings)| rings) {
            made.destroy(gpu);
        }
        for buffer in self.horizon.take().map(|(_, horizon)| horizon.into_buffers()).into_iter().flatten() {
            gpu.destroy_buffer(buffer);
        }
        for (buffer, _, _) in self.water.drain(..) {
            buffer.into_iter().for_each(|buffer| gpu.destroy_buffer(buffer));
        }
        for buffer in self.light.take().map(light::LightGrid::into_buffers).unwrap_or_default() {
            gpu.destroy_buffer(buffer);
        }
    }
}

/// The most rings an endless volume is seen in, itself the first: from 1/16
/// m voxels and a reach of 64 m, the last of 64 m voxels reaching 131 km.
const MOST_RINGS: usize = 12;
/// How large on screen, in pixels, a ring's voxels are at most where it
/// begins, and how many metres a pixel is across a metre off at 1080p with
/// a view 60° tall: the first ring begins 117 m off at 16 voxels a metre.
/// At half a pixel each ring held four times the columns, and the GPU's
/// memory ran out a ring or two past a kilometre; at a pixel the same memory
/// holds rings out past 10 km, and the walk took them as coarse anyway.
const RING_START_PIXELS: f32 = 1.0;
const PIXEL_AT_A_METRE: f32 = 0.001_069;
/// The most times a ring's voxels are doubled past a metre.
const MOST_LARGER: u32 = 10;

/// The volumes an endless volume is seen as, the finest first: itself, then
/// past its reach as far as its distance, rings each with voxels twice the
/// size of the one inside it and reaching twice as far, past one voxel a
/// metre to voxels of 2 m, 4 m and on, the last reaching as far as the
/// distance, each reaching `ring_size` times as far again. Each ring's
/// voxels are then about a pixel across where it begins, however far, or
/// that many times smaller. Flowers are left out of rings of voxels four times
/// the size or more, where a flower is under a pixel.
pub(crate) fn rings_of(volume: &VoxelVolume) -> Vec<VoxelVolume> {
    let fine = volume.voxels_per_metre.clamp(1, MOST_VOXELS_A_METRE);
    // The full detail reaches at least as far as the first ring's voxels are under a pixel: nearer, a player standing
    // on the ground picks them out as coarser.
    let first = (2.0 / fine as f32) / (RING_START_PIXELS * PIXEL_AT_A_METRE);
    let full = match volume.distance > volume.reach {
        true => volume.reach.max(first.min(volume.distance)),
        false => volume.reach,
    };
    let mut rings = vec![VoxelVolume { reach: full, ..volume.clone() }];
    let (mut voxels, mut larger, mut doubled) = (fine, 0, full);
    let size = volume.ring_size.clamp(1.0, 4.0);
    let mut reach = full;
    while volume.distance > reach && rings.len() < MOST_RINGS && larger < MOST_LARGER {
        match voxels > 1 {
            true => voxels /= 2,
            false => larger += 1,
        }
        doubled *= 2.0;
        reach = doubled * size;
        if reach >= volume.distance || rings.len() + 1 == MOST_RINGS || larger == MOST_LARGER {
            reach = volume.distance;
        }
        let mut ring = VoxelVolume { voxels_per_metre: voxels, larger, reach, distance: 0.0, ..volume.clone() };
        // Its trees' plants are made in voxels of a metre at most: past that, a tree is a few pixels, left out.
        if larger > 0 {
            ring.trees.clear();
        }
        if voxels * 4 <= fine
            && let Some(ground) = ring.ground.as_mut()
        {
            ground.flowers = 0.0;
        }
        rings.push(ring);
    }
    rings
}

/// Fits an endless volume's ring `made` to `volume`: its ground made again
/// in its buffers, or in new ones where it needs others, as when its room
/// ran short; then its edits. `fine` is the finest ring's voxels a metre.
/// Gives whether it was made over, from its ground up.
/// `beside` is the making beside the frames, which must be done before what
/// it reads is written over.
fn fit(
    gpu: &Gpu,
    frames: &mut Frames,
    made: &mut endless::Endless,
    volume: &VoxelVolume,
    (fine, beside): (u32, Option<&beside::Beside>),
) -> Result<bool> {
    let retire = |frames: &mut Frames, buffers: Vec<Buffer>| {
        buffers.into_iter().for_each(|buffer| frames.retire(Retired::Buffer(buffer)))
    };
    let idle = || beside.map_or(Ok(()), |beside| beside.idle(gpu));
    let mut made_over = false;
    if !endless::same_ground(&made.from, volume) || made.fine != fine {
        idle()?;
        made_over = true;
        match made.refit(gpu, volume)? {
            Some(gone) => retire(frames, gone),
            None => {
                let old = std::mem::replace(made, endless::Endless::grown(gpu, volume, 1.0, fine, made.near)?);
                retire(frames, old.into_buffers());
            }
        }
        made.fine = fine;
    } else {
        // The same ground, perhaps in copies of their own, as the editor's played world brings: the ring keeps these,
        // so that next frame it knows them by where they are rather than comparing a biome map word by word.
        made.from.generator.clone_from(&volume.generator);
        made.from.areas = volume.areas.clone();
    }
    // A room filling up takes more memory, and the columns that ran short of it are made again; one that ran short and
    // can take no more is made again half as large again: the window is made over.
    if let Some(grow) = made.grow_room(gpu)? {
        tracing::info!("an endless Voxel Volume's room ran short: made again with half as much again");
        let old = std::mem::replace(made, endless::Endless::grown(gpu, volume, grow * 1.5, fine, made.near)?);
        retire(frames, old.into_buffers());
        made_over = true;
    }
    // How its voxels shine is in its palette alone.
    if made.from.finishes != volume.finishes {
        let gone = made.set_finishes(gpu, &volume.finishes)?;
        retire(frames, gone);
    }
    // New edits make the columns they reach again.
    if made.edits_differ(&volume.edits, &volume.changes) {
        idle()?;
    }
    let gone = made.set_edits(gpu, &volume.edits, &volume.changes)?;
    retire(frames, gone);
    Ok(made_over)
}

/// Where the camera endless volumes are made round is in `world`: the Obj
/// `looking` names where it is one, else the game's camera the player sees
/// ([`crate::seen_camera`]), else the first camera there is.
fn camera_of(world: &World, looking: Option<Entity>) -> Option<(Option<Entity>, Vec3)> {
    let place = |entity: Entity| {
        let placed = world.get::<voxear_scene::WorldTransform>(entity).map(|placed| placed.0.w_axis.truncate());
        placed.or_else(|| world.get::<voxear_scene::Transform>(entity).map(|local| local.position)).map(|at| (Some(entity), at))
    };
    if let Some(at) = looking.and_then(place) {
        return Some(at);
    }
    let drawn = crate::seen_camera(world).and_then(place);
    drawn.or_else(|| {
        world
            .query_ref::<(Entity, &crate::Camera, &voxear_scene::Transform, Option<&voxear_scene::WorldTransform>)>()
            .without::<voxear_scene::Destroying>()
            .into_iter()
            .next()
            .map(|(entity, _, local, placed)| (Some(entity), placed.map_or(local.position, |placed| placed.0.w_axis.truncate())))
    })
}

/// Where an endless volume in `dimension` is made round, for a camera at
/// `camera` seeing `seen`: the camera itself in its own dimension; in
/// another, where the nearest Portal of the camera's dimension that leads
/// into it would take the camera, which is where its far side is seen from.
/// None where no Portal leads there: it stays where it was made.
fn follow_in(world: &World, (camera, seen): (Vec3, DimensionId), dimension: DimensionId) -> Option<Vec3> {
    if dimension == seen {
        return Some(camera);
    }
    let switched = voxear_scene::Switched::in_dimension(world, seen);
    let portals = world.query_ref::<(Entity, &crate::portals::Portal)>().without::<voxear_scene::Destroying>();
    let mut nearest: Option<(f32, Vec3)> = None;
    for (entity, portal) in portals {
        let Some(to) = portal.to.filter(|to| *to != entity && world.has::<crate::portals::Portal>(*to)) else { continue };
        if !switched.is_active(entity) || voxear_scene::dimension_of(world, to) != dimension {
            continue;
        }
        let (Some(near), Some(far)) = (crate::portals::PortalPose::of_obj(world, entity), crate::portals::PortalPose::of_obj(world, to))
        else {
            continue;
        };
        let away = crate::portals::away(&near, portal.size, camera);
        if nearest.is_none_or(|(best, _)| away < best) {
            nearest = Some((away, crate::portals::Carry::between(&near, &far).point(camera)));
        }
    }
    nearest.map(|(_, at)| at)
}

/// What a view's voxel passes draw: its coarse rays, if the picture is not
/// too large for them.
#[derive(Clone, Debug)]
pub(crate) struct ViewVoxels {
    pub coarse_size: [u32; 2],
    pub coarse_on: bool,
    /// Whether any volume is seen in rings, which only the depth pass's walk
    /// draws: the view then draws its depth first.
    pub ringed: bool,
    /// The coarse rays' buffer in the view's frame graph, and what the
    /// depth pass met in each pixel, where it is drawn.
    pub coarse: Option<crate::graph::BufferId>,
    pub seen: Option<crate::graph::BufferId>,
    /// What endless volumes' making writes this frame, which the voxel
    /// passes read.
    pub pools: Vec<crate::graph::BufferId>,
    /// For a view through a Portal, the opening's rectangle in the view, its
    /// lowest and highest x and y from -1 to 1: the voxels are walked only
    /// there, as nothing else of the far side shows.
    pub clip: Option<[f32; 4]>,
    /// Whether the sun reaches each pixel past the voxels, traced from
    /// whatever the depth passes drew there, and which of its lamps do.
    pub shadow: Option<(ImageId, ImageId)>,
    /// The light kept round the camera, which whatever is lit by it reads.
    pub light: Vec<BufferId>,
}

/// The bytes a view keeps of what its depth pass met, and the glass it
/// passed through on the way, for a picture `size` pixels; its sun map; and
/// how far off what is opaque behind each pixel's glass is.
pub(crate) fn seen_bytes(size: [u32; 2]) -> u64 {
    let pixels = u64::from(size[0]) * u64::from(size[1]);
    pixels * 16 * 2 + SUN_MAP_BYTES + pixels * 4
}

/// A volume's sectors, bricks, materials and palette in one buffer on the GPU.
fn upload(gpu: &Gpu, volume: &VoxelVolume, packed: &Packed, palette: &[[u8; 4]]) -> Result<Resident> {
    let align = |n: usize| n.div_ceil(16) * 16;
    let sectors = bytemuck::cast_slice::<u32, u8>(&packed.sectors);
    let bricks = bytemuck::cast_slice::<u32, u8>(&packed.bricks);
    let mut colours: Vec<u32> = palette.iter().copied().map(palette_word).collect();
    add_kinds(&mut colours, palette);
    finish::add_finishes(&mut colours, &finish::finish_bytes(palette.len(), &volume.finishes, false));
    let colours = bytemuck::cast_slice::<u32, u8>(&colours);
    let at = [0, align(sectors.len()), align(sectors.len()) + align(bricks.len())];
    let palette_at = at[2] + align(packed.materials.len());
    let total = (palette_at + align(colours.len())).max(16);
    let buffer = gpu.create_buffer(
        "voxel volume",
        total as u64,
        vk::BufferUsageFlags::STORAGE_BUFFER
            | vk::BufferUsageFlags::TRANSFER_DST
            | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        MemoryLocation::GpuOnly,
    )?;
    for (offset, bytes) in [(at[0], sectors), (at[1], bricks), (at[2], &packed.materials[..]), (palette_at, colours)] {
        for (i, piece) in bytes.chunks(64 << 20).enumerate() {
            gpu.upload_buffer(&buffer, (offset + i * (64 << 20)) as u64, piece)?;
        }
    }
    let base = buffer.address;
    let record = GpuVoxelVolume {
        sectors: base + at[0] as u64,
        bricks: base + at[1] as u64,
        materials: base + at[2] as u64,
        palette: base + palette_at as u64,
        sector_count: packed.sector_count,
        voxel: 1.0 / volume.voxels_per_metre.clamp(1, MOST_VOXELS_A_METRE) as f32,
        corner: [0.0; 3],
        shines: if volume.finishes.is_empty() { 0.0 } else { 1.0 },
        window_sector: [0; 3],
        windowed: 0,
        empty_sector: 0,
        pages: 0,
        water: 0,
        shades: 0,
        layers: 1,
        finer: 0,
        hole: [0.0; 4],
        outer: [0.0; 4],
        turn: [0.0; 4],
        was_corner: [0.0; 3],
        moved: 0,
        was_turn: [0.0; 4],
        held: 0,
        finer_held: 0,
    };
    Ok(Resident { buffer, record, bytes: total as u64, bricks: packed.brick_count() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use voxear_core::math::IVec3;

    #[test]
    fn a_view_through_a_portal_walks_the_coarse_rays_of_its_opening_and_one_round_it() {
        let size = [1920 / COARSE_STEP + 2, 1080 / COARSE_STEP + 2];
        assert_eq!(coarse_cells(size, None), ([0, 0], size));
        // The middle quarter of the picture each way.
        let (low, high) = coarse_cells(size, Some([-0.25, -0.25, 0.25, 0.25]));
        assert_eq!((low, high), ([179, 100], [302, 171]));
        // An opening off the picture's edge keeps within it.
        let (low, high) = coarse_cells(size, Some([0.9, -1.0, 1.0, 1.0]));
        assert_eq!((low, high), ([455, 0], size));
    }

    #[test]
    fn rings_go_on_past_a_voxel_a_metre_to_voxels_of_metres_each_reaching_twice_as_far() {
        let volume = VoxelVolume { endless: true, reach: 64.0, distance: 24576.0, ..VoxelVolume::default() };
        let rings = rings_of(&volume);
        let sizes: Vec<f32> = rings.iter().map(VoxelVolume::voxel_metres).collect();
        assert_eq!(sizes, [0.0625, 0.125, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0]);
        // The full detail reaches as far as the first ring's voxels are a pixel at 1080p, past its reach of 64 m.
        let first = rings[0].reach;
        assert!((first - 116.9).abs() < 0.5, "the first ring begins {first} m off");
        for (k, ring) in rings.iter().enumerate().take(rings.len() - 1) {
            assert!((ring.reach - first * (1 << k) as f32).abs() < 0.01, "ring {k} reaches {}", ring.reach);
        }
        assert_eq!(rings.last().map(|ring| ring.reach), Some(24576.0));
        // The default 3 km: rings of voxels up to 2 m, the last reaching 3 km.
        let three = rings_of(&VoxelVolume { distance: 3072.0, ..volume.clone() });
        assert_eq!(three.last().map(|ring| (ring.voxel_metres(), ring.reach)), Some((2.0, 3072.0)));
        // No rings: the reach as set.
        let none = rings_of(&VoxelVolume { distance: 0.0, ..volume.clone() });
        assert_eq!(none.iter().map(|ring| ring.reach).collect::<Vec<_>>(), [64.0]);
        // A reach past where the first ring would begin is kept.
        assert_eq!(rings_of(&VoxelVolume { reach: 250.0, ..volume.clone() })[0].reach, 250.0);
        // Rings twice the size: each level of detail reaches twice as far, and fewer reach the distance.
        let wide = rings_of(&VoxelVolume { distance: 3072.0, ring_size: 2.0, ..volume });
        assert_eq!(wide.len(), 5);
        assert!((wide[1].reach - first * 4.0).abs() < 0.01);
    }

    #[test]
    fn generators_with_the_same_biomes_are_the_same_and_with_others_or_none_are_not() {
        let graph = voxear_terrain::generate::Graph::default();
        let world = Arc::new(voxear_terrain::generate::WorldGen::new(1, 1.0, 0.0, graph));
        let biomes = Arc::new(VoxelBiomes { words: vec![1, 2, 3], colours: vec![[10, 20, 30]] });
        let of = |biomes: Option<Arc<VoxelBiomes>>| VoxelGenerator { world: world.clone(), floor: 0.0, at: [0.0; 2], biomes };
        assert_eq!(of(Some(biomes.clone())), of(Some(biomes.clone())));
        assert_eq!(of(Some(biomes.clone())), of(Some(Arc::new((*biomes).clone()))));
        assert_ne!(of(Some(biomes.clone())), of(Some(Arc::new(VoxelBiomes { words: vec![1, 2, 4], ..(*biomes).clone() }))));
        assert_ne!(of(Some(biomes)), of(None));
        assert_eq!(of(None), of(None));
    }

    #[test]
    fn what_making_columns_costs_is_found_for_each_ring_from_frames_that_make_several() {
        // A finest column takes 0.3 ms, the next ring's 0.1, the rest 0.04; a print 0.02 ms more; a frame 0.5 ms.
        let truth = |made: &MadeNow| {
            0.5 + made
                .columns
                .iter()
                .enumerate()
                .map(|(ring, c)| c * [0.3, 0.1, 0.04, 0.04, 0.04, 0.04, 0.04, 0.04][ring])
                .sum::<f32>()
                + made.prints * 0.02
        };
        let mut cost = MakingCost::default();
        for frame in 0..300u32 {
            let mut made = MadeNow::default();
            for ring in 0..5 {
                made.columns[ring] = ((frame * (ring as u32 + 3) + ring as u32 * 7) % 17) as f32;
            }
            made.prints = (frame * 13 % 41) as f32;
            cost.add(&made, truth(&made));
        }
        let (base, rings, print) = cost.per();
        eprintln!("base {base}, rings {rings:?}, print {print}");
        assert!((base - 0.5).abs() < 0.15, "a frame's own: {base}");
        assert!(
            (rings[0] - 0.3).abs() < 0.03 && (rings[1] - 0.1).abs() < 0.03 && (rings[3] - 0.04).abs() < 0.03,
            "{rings:?}"
        );
        assert!((print - 0.02).abs() < 0.01, "a print's: {print}");
        // Never measured, the rings past the fifth keep what is first taken.
        assert!((rings[6] - FIRST_COLUMN_MS).abs() < 1e-3, "{rings:?}");
    }

    #[test]
    fn the_gpu_records_are_laid_out_as_the_shaders_read_them() {
        assert_eq!(size_of::<GpuVoxelVolume>(), 208);
        assert_eq!(size_of::<GpuVoxelVolumes>(), 136 + 208 * MAX_VOXEL_VOLUMES);
    }

    #[test]
    fn a_print_turned_off_the_quarter_turns_leaves_no_gap_in_a_wall_a_voxel_thick() {
        // A wall a voxel thick, 4 m long along Z, its origin at its foot's middle.
        let wall = VoxelPrint::from_voxels(
            [1, 8, 64],
            16,
            Vec3::new(0.5, 0.0, 32.0),
            vec![[200; 4]],
            Default::default(),
            |_| 1,
        );
        let wall = Arc::new(wall);
        let voxel = 1.0 / 16.0;
        for degrees in [0.0f32, 90.0, 20.0, 30.0, 45.0, 60.0] {
            let at = Vec3::new(4.03, 0.0, 4.01);
            let edit = VoxelEdit::printed(wall.clone(), at, Quat::from_rotation_y(degrees.to_radians()));
            assert_eq!(edit.widened(voxel), degrees % 90.0 != 0.0, "{degrees}°");
            // A row of voxels a voxel up, every one the wall holds.
            let held: std::collections::HashSet<(i32, i32)> = (0..128)
                .flat_map(|z| (0..128).map(move |x| (x, z)))
                .filter(|&(x, z)| edit.held(IVec3::new(x, 1, z), voxel, 0).solid())
                .collect();
            // Seen from the side the wall is whole: its voxels all meet face to face, one run end to end.
            let first = *held.iter().next().expect("the wall");
            let mut reached = std::collections::HashSet::from([first]);
            let mut next = vec![first];
            while let Some((x, z)) = next.pop() {
                for step in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let near = (x + step.0, z + step.1);
                    if held.contains(&near) && reached.insert(near) {
                        next.push(near);
                    }
                }
            }
            assert_eq!(reached.len(), held.len(), "{degrees}°: the wall's voxels meet face to face");
            // And it keeps its length, thicker by no more than a voxel or so where turned.
            let most = if degrees % 90.0 == 0.0 { 64 } else { 64 * 3 };
            assert!(held.len() >= 60 && held.len() <= most, "{degrees}°: {} voxels", held.len());
        }
    }

    #[test]
    fn a_volumes_own_ground_has_grass_on_it_and_nothing_under_its_lowest_neighbour() {
        let volume = VoxelVolume {
            size: Vec3::new(4.0, 4.0, 4.0),
            ground: Some(VoxelGround { grass: 1.0, flowers: 0.0, hills: 0.0, ..VoxelGround::default() }),
            ..VoxelVolume::default()
        };
        let (packed, palette) = volume.build();
        assert_eq!(palette.len(), GROUND_COLORS.len());
        // Flat ground two metres up: its top at voxel 32, a blade over it everywhere.
        assert_eq!(packed.get([10, 32, 10]), 1, "the ground's top");
        assert!(packed.get([10, 33, 10]) >= 3, "a blade on it");
        assert_eq!(packed.get([10, 20, 10]), 0, "nothing deep under the ground is kept");
    }

    #[test]
    fn a_stamped_model_fills_the_volumes_voxels_its_cubes_cover() {
        let mut model = BoxModel { pixels_per_block: 8.0, ..BoxModel::default() };
        let mut bone = crate::BoxBone::new("root", None, Vec3::ZERO);
        let mut voxels = crate::Voxels::filled([2, 2, 2], 1);
        voxels.set([2, 2, 2], [1, 1, 1], 0);
        bone.boxes
            .push(crate::ModelBox { voxels: Some(voxels), ..crate::ModelBox::new(Vec3::ZERO, [2, 2, 2], [0, 0]) });
        model.bones.push(bone);
        model.palette.push([10, 20, 30, 255]);
        let volume = VoxelVolume {
            size: Vec3::splat(2.0),
            ground: None,
            stamps: vec![VoxelStamp { model: Arc::new(model), at: Vec3::splat(1.0), turn: 0.0, scale: 1.0 }],
            ..VoxelVolume::default()
        };
        let (packed, palette) = volume.build();
        // A cube of 1/8 m is two by two by two voxels of 1/16 m, from the stamp's place at voxel 16.
        let colour = palette.iter().position(|c| *c == [10, 20, 30, 255]).unwrap() as u8 + 1;
        assert_eq!(packed.get([16, 16, 16]), colour);
        assert_eq!(packed.get([17, 17, 17]), colour);
        assert_eq!(packed.get([19, 19, 19]), 0, "the cube left out stays empty");
        assert_eq!(packed.solid, 7 * 8);
    }
}

use crate::{
    gpu::Push,
    graph::{BufferAccess, BufferId, FrameGraph, ImageAccess, ImageId},
    passes::{attachment, begin_rendering, bind},
    pipelines::Pipelines,
};

/// **Voxel coarse rays**: one ray every few pixels walked against whole
/// bricks, which the voxel passes start their own rays from.
pub(crate) fn record_coarse(fg: &mut FrameGraph<'_>, (pipelines, push): (Pipelines, Push), view: &ViewVoxels) {
    let Some(coarse) = view.coarse.filter(|_| view.coarse_on) else { return };
    // Through a Portal, only the coarse rays of its opening and a ray round it: nothing else of the view is walked.
    let (low, high) = coarse_cells(view.coarse_size, view.clip);
    let count = [high[0] - low[0], high[1] - low[1]];
    if count.contains(&0) {
        return;
    }
    let push = Push { size: low, ..push };
    let mut access = vec![(coarse, BufferAccess::ComputeWrite)];
    access.extend(view.pools.iter().map(|&pool| (pool, BufferAccess::ShaderRead)));
    fg.add_pass("Voxel coarse rays", &[], &access, move |ctx| {
        bind(ctx, pipelines.voxel_coarse, vk::PipelineBindPoint::COMPUTE, &push);
        unsafe { ctx.gpu.device.cmd_dispatch(ctx.cmd, count[0].div_ceil(8), count[1].div_ceil(8), 1) };
    });
}

/// The coarse rays a view walks, from the least to past the most, of the
/// `size` it keeps: all of them, or those over `clip` (from -1 to 1 each way)
/// and one more round it.
fn coarse_cells(size: [u32; 2], clip: Option<[f32; 4]>) -> ([u32; 2], [u32; 2]) {
    let Some([x0, y0, x1, y1]) = clip else { return ([0, 0], size) };
    // The rays are COARSE_STEP pixels apart over a picture of (size - 2) of them.
    let cell = |v: f32, n: u32| (v * 0.5 + 0.5).clamp(0.0, 1.0) * (n.saturating_sub(2)) as f32;
    let low = [cell(x0, size[0]).floor() as u32, cell(y0, size[1]).floor() as u32].map(|c| c.saturating_sub(1));
    let high = [(cell(x1, size[0]).ceil() as u32 + 2).min(size[0]), (cell(y1, size[1]).ceil() as u32 + 2).min(size[1])];
    (low, [high[0].max(low[0]), high[1].max(low[1])])
}

fn coarse_reads(view: &ViewVoxels, buffers: &[(BufferId, BufferAccess)]) -> Vec<(BufferId, BufferAccess)> {
    let mut reads = buffers.to_vec();
    reads.extend(view.pools.iter().map(|&pool| (pool, BufferAccess::ShaderRead)));
    reads.extend(view.coarse.filter(|_| view.coarse_on).map(|coarse| (coarse, BufferAccess::ShaderRead)));
    reads
}

/// **Depth (voxels)**: the voxels in view as depth alone, with each pixel's
/// normal and roughness, over what the depth passes drew.
pub(crate) fn record_depth(
    fg: &mut FrameGraph<'_>,
    (pipelines, push): (Pipelines, Push),
    view: &ViewVoxels,
    targets: crate::passes::DepthTargets,
) {
    let mut reads = coarse_reads(view, &[]);
    reads.extend(view.seen.map(|seen| (seen, BufferAccess::FragmentWrite)));
    let clip = view.clip;
    fg.add_pass("Depth (voxels)", &targets.images(), &reads, move |ctx| {
        targets.begin(ctx);
        bind(ctx, pipelines.voxel_depth, vk::PipelineBindPoint::GRAPHICS, &push);
        scissor_to(ctx, clip, targets.depth);
        unsafe { ctx.gpu.device.cmd_draw(ctx.cmd, 3, 1, 0, 0) };
        unsafe { ctx.gpu.device.cmd_end_rendering(ctx.cmd) };
    });
}

/// **Voxel shadows**: whether the sun reaches each pixel past the voxels,
/// traced towards it from whatever the depth passes drew there, `depth` and
/// its `surface`: voxels, models, blocks, terrain and grass alike, which
/// read it with the contact shadows.
pub(crate) fn record_shadows(
    fg: &mut FrameGraph<'_>,
    (pipelines, push): (Pipelines, Push),
    view: &ViewVoxels,
    (depth, surface): (ImageId, ImageId),
) {
    let Some((sun, lamps)) = view.shadow else { return };
    let push = Push { textures: [fg.texture(depth).0, fg.texture(surface).0, 0, 0], ..push };
    let reads: Vec<_> = view.pools.iter().map(|&pool| (pool, BufferAccess::ShaderRead)).collect();
    // The sun's, then the lamps': apart, so the sun's pass carries nothing of the lamps' walks where there are none.
    // The sun's keeps how far off what is opaque behind each pixel's glass is, after what the depth pass met.
    for (name, pipeline, target, seen) in [
        ("Voxel shadows", pipelines.voxel_shadows, sun, BufferAccess::FragmentWrite),
        ("Voxel lamp shadows", pipelines.voxel_lamp_shadows, lamps, BufferAccess::ShaderRead),
    ] {
        let images = [(depth, ImageAccess::Sampled), (surface, ImageAccess::Sampled), (target, ImageAccess::ColorAttachment)];
        let mut reads = reads.clone();
        reads.extend(view.seen.map(|buffer| (buffer, seen)));
        fg.add_pass(name, &images, &reads, move |ctx| {
            let layout = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;
            let color = [attachment(ctx.view(target), layout, None)];
            begin_rendering(ctx, ctx.extent(target), &color, None);
            bind(ctx, pipeline, vk::PipelineBindPoint::GRAPHICS, &push);
            unsafe { ctx.gpu.device.cmd_draw(ctx.cmd, 3, 1, 0, 0) };
            unsafe { ctx.gpu.device.cmd_end_rendering(ctx.cmd) };
        });
    }
    // The sun's shadows of the voxels round the camera from above, for fog, particles and water, kept after what
    // the depth pass met. A view through a Portal has none: it draws no lit fog, and its water and particles are
    // lit as in the open.
    let Some(seen) = view.seen.filter(|_| view.clip.is_none()) else { return };
    let mut access: Vec<_> = view.pools.iter().map(|&pool| (pool, BufferAccess::ShaderRead)).collect();
    access.push((seen, BufferAccess::ComputeWrite));
    let groups = SUN_MAP.div_ceil(8);
    fg.add_pass("Voxel sun map", &[], &access, move |ctx| {
        bind(ctx, pipelines.voxel_sun_map, vk::PipelineBindPoint::COMPUTE, &push);
        unsafe { ctx.gpu.device.cmd_dispatch(ctx.cmd, groups, groups, 1) };
    });
}

/// **Glass (voxels)**: the see-through voxels in view, the first each
/// pixel's ray passed through, lit and blended over everything opaque
/// drawn behind them, nearer than it.
pub(crate) fn record_glass(
    fg: &mut FrameGraph<'_>,
    (pipelines, push): (Pipelines, Push),
    view: &ViewVoxels,
    images: Vec<(ImageId, ImageAccess)>,
    (hdr, depth): (ImageId, ImageId),
    buffers: &[(BufferId, BufferAccess)],
) {
    let mut reads = coarse_reads(view, buffers);
    reads.extend(view.seen.map(|seen| (seen, BufferAccess::ShaderRead)));
    fg.add_pass("Glass (voxels)", &images, &reads, move |ctx| {
        let color = [attachment(ctx.view(hdr), vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL, None)];
        let target = attachment(ctx.view(depth), vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL, None);
        begin_rendering(ctx, ctx.extent(hdr), &color, Some(&target));
        // What gets through it, then what it sends to the eye.
        for pipeline in [pipelines.voxel_glass_through, pipelines.voxel_glass] {
            bind(ctx, pipeline, vk::PipelineBindPoint::GRAPHICS, &push);
            unsafe { ctx.gpu.device.cmd_draw(ctx.cmd, 3, 1, 0, 0) };
        }
        unsafe { ctx.gpu.device.cmd_end_rendering(ctx.cmd) };
    });
}

/// **Opaque (voxels)**: the voxels in view lit, over what the opaque passes
/// drew, nearer than it.
pub(crate) fn record_opaque(
    fg: &mut FrameGraph<'_>,
    (pipelines, push): (Pipelines, Push),
    view: &ViewVoxels,
    images: Vec<(ImageId, ImageAccess)>,
    (hdr, velocity, depth): (ImageId, ImageId, ImageId),
    buffers: &[(BufferId, BufferAccess)],
) {
    let mut reads = coarse_reads(view, buffers);
    reads.extend(view.seen.map(|seen| (seen, BufferAccess::ShaderRead)));
    let clip = view.clip;
    fg.add_pass("Opaque (voxels)", &images, &reads, move |ctx| {
        let layout = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;
        let color = [attachment(ctx.view(hdr), layout, None), attachment(ctx.view(velocity), layout, None)];
        let target = attachment(ctx.view(depth), vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL, None);
        begin_rendering(ctx, ctx.extent(hdr), &color, Some(&target));
        bind(ctx, pipelines.voxel_forward, vk::PipelineBindPoint::GRAPHICS, &push);
        scissor_to(ctx, clip, hdr);
        unsafe { ctx.gpu.device.cmd_draw(ctx.cmd, 3, 1, 0, 0) };
        unsafe { ctx.gpu.device.cmd_end_rendering(ctx.cmd) };
    });
}
