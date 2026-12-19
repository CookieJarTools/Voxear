//! An endless Voxel Volume: ground of small voxels without end, made on the
//! GPU round the camera (`shaders/voxel_world.slang`).
//!
//! Its world is a window of sector columns round the camera, each a sector
//! (64 voxels) a side and as tall as the volume, kept in a slot of the
//! window by where it is in the world, wrapping. Each slot has room for so
//! many bricks and material bytes of its own, so a column made over another
//! needs nothing freed. As the camera moves, the columns that come into the
//! window are made, those that matter most on screen first, every ring's
//! weighed together ([`Endless::wanted`], `schedule` in the parent module),
//! as many a frame as the GPU has time for and at most [`MAX_JOBS`] a ring;
//! until then the walk finds its slot's entry names another column and
//! takes it as empty.
//!
//! Past its reach it is seen in rings ([`super::rings_of`]): each ring an
//! endless volume of its own whose voxels are twice the size of the ring's
//! inside it and whose reach is twice as far, made by the same passes from
//! the same ground, grass, trees and edits. Each ring draws only inside its
//! outer box, a square round the camera, and there only the columns it has
//! placed; the ring round it draws the rest, passing over each column the
//! ring inside has placed (as the GPU notes it in `held`), and over the box
//! it has placed all of (its hole) whole. So where both are made only the
//! finer is seen, and where the finer is not made yet, or is made again, the
//! coarser is; along the outer box's edge, a band a column of the coarser
//! ring wide, each pixel takes the one or the other, more of them the coarser
//! further out, so the two blend into each other. A ring makes the columns
//! under the ring inside it too, after all its others. Past one voxel a
//! metre, rings go on in voxels of 2 m, 4 m and on
//! ([`VoxelVolume::larger`]).
//!
//! Its ground is its own (rolling hills with grass and flowers), or a world
//! generator's ([`VoxelGenerator`]): the generator's graph compiled to a
//! program the GPU runs a voxel column at a time (`shaders/generator.slang`).
//! A graph with a node the GPU cannot run makes the volume's own ground,
//! with a warning naming the node.

use std::sync::Arc;

use anyhow::Result;
use voxear_core::math::{IVec3, Vec3};
use voxear_rhi::{Bindless, Buffer, Gpu, MemoryLocation, vk};
use voxear_terrain::generate::{BETWEEN_ROW, GpuProgram, GpuVolume, WorldGen};

use super::VoxelEdits;
use super::{
    GROUND_COLORS, GpuVoxelVolume, MOST_VOXELS_A_METRE, PAVING_COLORS, VoxelBiomes, VoxelChanges, VoxelEdit,
    VoxelGenerator, VoxelGround, VoxelMaterial, VoxelPrint, VoxelShape, VoxelTrees, VoxelVolume, edit, edit_index,
    growth::{self, Growth},
    VoxelWaterLook,
    finds::{self, LaidFinds},
    kept,
    rivers::{self, ColumnWater, GpuVoxelWater, LaidRivers},
    shared::{Shared, key_of, shared},
    trees,
};
use crate::pipelines::Pipelines;

mod held_prints;

/// How many columns a ring makes a frame at most: the room its jobs have.
pub(crate) const MAX_JOBS: usize = 32;
/// How a column still to make is weighed (`Want::score`): by the size of its voxels over its distance from the
/// camera, along the ground, no nearer than `WANT_NEAREST` metres; times `WANT_BARE_WEIGHT` where no ring round it
/// has made the ground round it either, so nothing shows there, and `WANT_SEEN_WEIGHT` more where that is within the
/// cone the camera looks along (its middle at a cosine over `WANT_SEEN`) or under it; else times `WANT_ROW_WEIGHT`
/// in the row round the box it has placed all of; a column made again after an edit comes before all of them
/// (`WANT_EDITED`); and over `WANT_UNDER_WEIGHT`
/// where the ring inside it has placed all round it, so it shows only once that ring is made again or moves on.
const WANT_NEAREST: f32 = 2.0;
const WANT_SEEN: f32 = 0.35;
const WANT_SEEN_WEIGHT: f32 = 4.0;
const WANT_ROW_WEIGHT: f32 = 4.0;
const WANT_BARE_WEIGHT: f32 = 64.0;
const WANT_UNDER_WEIGHT: f32 = 1024.0;
/// What a column made again after an edit is weighed, over the size of its voxels: before every other.
const WANT_EDITED: f32 = 1.0e9;

/// A column a ring wants made ([`Endless::wanted`]): which, how much making
/// it matters, how many Voxel Prints reach it, which its cost goes by, and
/// whether nothing shows there in front of the camera until it is.
pub(crate) struct Want {
    pub column: [i32; 2],
    pub score: f32,
    pub prints: u32,
    pub bare: bool,
    /// Whether it is kept on disk as made from what it is now, so read back
    /// in place of being made, which costs next to nothing.
    pub kept: bool,
}
/// How many bricks a job keeps while its column is made, and how many
/// material bytes: a column of a wood keeps up to 1,700 bricks of about 110
/// bytes each, one with caves up to 800 of 40.
const JOB_BRICKS: u64 = 4096;
const JOB_MATERIALS: u64 = 512 * 1024;
/// The shared room every column's bricks and materials are kept in: pages
/// of 64 bricks, at most 68 a slot, and pages of 4,096 material bytes, at
/// most 128 a slot (`shaders/voxel_world.slang`, `VOXEL_SLOT_PAGES` in
/// `shaders/voxels.slang`). A slot has room for as many bricks as a job
/// keeps, with its sectors' entries and its trees' bricks' names after them:
/// the great trees of Greywater Basin fill a column's job.
const PAGE_BRICKS: u64 = 64;
const SLOT_PAGES: u64 = 68;
const MATERIAL_PAGE: u64 = 4096;
const SLOT_MATERIAL_PAGES: u64 = 128;
/// What a column keeps on average, which its shared room is sized by, with
/// a quarter more: measured over a thousand columns of each, grass and
/// flowers on hills keep 170 bricks and 20 KB of materials; overhangs and
/// caves 100 and 4.5 KB. A tree's bricks are its plant's, a word each in
/// the column, but where trees cross or stand in the grass the column keeps
/// bricks of its own: a wood keeps 0.6 more bricks and 44 more bytes for
/// each tree to a hectare. Where the room runs short it is made again half
/// as large again.
const AVERAGE_BRICKS: f64 = 200.0;
const AVERAGE_VOLUME_BRICKS: f64 = 150.0;
const AVERAGE_BRICKS_A_TREE: f64 = 0.7;
const AVERAGE_MATERIALS: f64 = 24_000.0;
const AVERAGE_VOLUME_MATERIALS: f64 = 8_000.0;
const AVERAGE_MATERIALS_A_TREE: f64 = 50.0;
const ROOM_SPARE: f64 = 1.25;
/// What a column's sectors' entries take of its bricks' room on average:
/// 53 words each, kept after its bricks for each sector that holds any, a
/// few of a column of the finest ring and up to ten of a ring's.
const ENTRY_BRICKS: f64 = 12.0;
/// Where the GPU binds a room's memory as it fills ([`Gpu::sparse`]): how
/// much of the room [`room_of`] gives it starts with, how many times that
/// room it may grow to, and how many pages of bricks and of materials it
/// keeps free at least, binding more where it has fewer, so a frame's
/// columns, as many as a level makes a round while it loads, find their
/// room before the CPU sees it filling. It grows by an eighth or twice the
/// free pages, the more.
const START_SHARE: f64 = 0.4;
const MOST_GROWN: f64 = 2.0;
const FREE_BRICK_PAGES: u32 = 1024;

/// How much of the GPU's memory a ring's room growing leaves free at the
/// least, for the rest of what is drawn, in bytes.
pub(crate) const MEMORY_KEPT_FREE: u64 = 512 << 20;
const FREE_MATERIAL_PAGES: u32 = 2048;
/// The most pages of bricks and of materials a room may have: a brick's
/// words and a material's byte are found by 32-bit numbers.
const MOST_BRICK_PAGES: u64 = (u32::MAX as u64 / 4) / (PAGE_BRICKS * BRICK_BYTES);
const MOST_MATERIAL_PAGES: u64 = u32::MAX as u64 / MATERIAL_PAGE;
/// Where in the pool the columns that ran short of room are noted: how many
/// ever, then the slots of the last [`MOST_SHORTS`] (`POOL_SHORTS` and
/// `MOST_SHORTS` in `shaders/voxel_world.slang`).
const POOL_SHORTS: usize = 4;
const MOST_SHORTS: usize = 64;
/// Where in the pool the sectors left out of their columns by a column's
/// caps are counted ([`JOB_BRICKS`], [`JOB_MATERIALS`], [`SLOT_PAGES`],
/// [`SLOT_MATERIAL_PAGES`], [`BAND`]): how many, the last column that left
/// one out, then how many for want of a job's room for its bricks and
/// materials, of the slot's pages, and under the band of sectors kept
/// (`POOL_DROPPED` in `shaders/voxel_world.slang`).
const POOL_DROPPED: usize = POOL_SHORTS + 1 + MOST_SHORTS;
/// Where in the pool the times the room has grown are counted, as the GPU
/// put each growth's pages on the free ones (`POOL_GROWN` in
/// `shaders/voxel_world.slang`).
const POOL_GROWN: usize = POOL_DROPPED + 6;
const POOL_WORDS: usize = POOL_GROWN + 1;
/// What a slot of the held buffer holds before any column is placed in it:
/// no column's place.
const HELD_NONE: i32 = i32::MIN;
/// The most numbers a Volume carries up a column, and the most spans.
const MOST_CARRIED: usize = 24;
const MOST_SPANS: usize = 12;
/// How many numbers the spread program may make (`MOST_SPREAD`).
const MOST_SPREAD: usize = 12;
const BRICK_BYTES: u64 = 80;
/// How many voxel columns a column's heights and its tops are kept for a
/// side: a border of four, and of two.
const SIDE: u64 = 72;
/// How many of the columns four apart that a Volume's spread program runs
/// at a job's columns and their border reach, a side (`SPREAD_SIDE`).
const SPREAD_SIDE: u64 = (SIDE - 1) / 4 + 2;
/// How many of the columns two apart that a ring's ground program runs at a
/// job's columns and their border reach, a side (`RING_SIDE`).
const RING_SIDE: u64 = SIDE / 2 + 1;
const TOPS: u64 = 68;
const COUNTERS: u64 = 4;
/// The most trees placed round a column, and the numbers each takes: a
/// ring's column of one voxel a metre is 64 m a side, with a hundred and
/// more of them in a wood.
const MAX_TREES: u64 = 256;
const TREE_WORDS: u64 = 8;
/// The most edits that reach a column being made and the trees round it
/// (`MOST_COLUMN_EDITS` in `shaders/voxel_world.slang`).
const MOST_COLUMN_EDITS: u64 = 4096;
/// The most sectors tall a column is: 1,024 m at 16 voxels a metre.
pub(crate) const MOST_TALL: u32 = 256;
/// The most sectors of a column the window keeps entries for: a band of
/// them round its ground, from the lowest that holds anything, or down
/// from the highest where it holds more. Measured over the Realm's steepest
/// ground, a column's ground and grass span at most 14 sectors; trees take
/// a few more over them.
const BAND: u32 = 24;
/// The most voxel columns a window is across: 256 sector columns.
const LARGEST_WINDOW: u32 = 256;
/// How many times a ring's voxels are doubled past a metre from which it
/// is not made while a level loads, but in play: voxels of 4 m.
const LOADED_LARGER: u32 = 2;
/// The words an edit takes as the GPU reads it (`EDIT_WORDS` in
/// `shaders/voxel_world.slang`), its kinds, and its marks.
const EDIT_WORDS: usize = 32;
const EDIT_BALL: u32 = 0;
const EDIT_BOX: u32 = 1;
const EDIT_RAMP: u32 = 2;
const EDIT_AREA: u32 = 3;
const EDIT_COVER: u32 = 4;
const EDIT_PRINT: u32 = 5;
const EDIT_VOXELS: u32 = 6;
const EDIT_FIT: u32 = 1 << 16;
const EDIT_WIDENED: u32 = 1 << 17;
/// Where the prints' records start in their words, and the words each takes.
const PRINTS_AT: usize = 4;
const PRINT_WORDS: usize = 13;
/// The most colours a volume's palette holds. A material is a byte: below
/// [`SHARED_COLOURS`] a place every brick shares (the ground's, the pavings'
/// and the trees'), above it a place in the brick's own bank of 128, the
/// first bank the palette's places 128 to 255, the next 256 to 383, and so on
/// (`voxelColour` in `shaders/voxels.slang`).
pub(crate) const MOST_COLOURS: usize = 256 + 31 * BANK;
const SHARED_COLOURS: usize = 128;
const BANK: usize = 128;

/// The colours of the ground a generator makes, as sRGB, in the palette
/// after the volume's own ground's: rock in three shades, sand, snow and
/// gravel in two.
pub(crate) const GENERATED_COLORS: [[u8; 4]; 9] = [
    [118, 117, 112, 255], // 13 rock
    [132, 130, 125, 255],
    [100, 99, 96, 255],
    [214, 196, 148, 255], // 16 sand
    [198, 178, 128, 255],
    [236, 240, 246, 255], // 18 snow
    [218, 226, 236, 255],
    [128, 120, 108, 255], // 20 gravel
    [104, 98, 90, 255],
];

/// The colours of its rivers' water as voxels, as sRGB, in the palette after
/// the pavings': from as shallow as the sand under it shows through to deep,
/// in eight shades, then churned white where a waterfall lands, in two.
pub(crate) const WATER_COLORS: [[u8; 4]; 10] = [
    [150, 160, 118, 255], // shallow
    [118, 146, 112, 255],
    [88, 130, 106, 255],
    [64, 114, 102, 255],
    [46, 98, 96, 255],
    [34, 84, 88, 255],
    [26, 70, 78, 255],
    [20, 58, 68, 255], // deep
    [214, 228, 228, 255], // churned
    [168, 200, 200, 255],
];

/// Where the water's shades are in the palette, after the pavings', and how
/// many with the churned ones (`WATER_VOXEL`, and `WATER_SHADES` and two,
/// in `shaders/voxel_world.slang`, as materials, one more).
const WATER_COLOUR: u32 = (GROUND_COLORS.len() + GENERATED_COLORS.len() + PAVING_COLORS.len()) as u32;
const WATER_SHADES: u32 = WATER_COLORS.len() as u32;

/// How many colours the ground, a generator's ground, the pavings and the
/// water of voxels take at the start of the palette, which tinted fills are
/// tinted from.
const BASE_COLOURS: usize = GROUND_COLORS.len() + GENERATED_COLORS.len() + PAVING_COLORS.len() + WATER_COLORS.len();

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuWorldJob {
    column: [i32; 2],
    slot: u32,
    /// Whether the column is kept once made ([`JOB_KEEP`]) or not
    /// ([`JOB_MADE`]), or else where among the record's columns put back
    /// the column it is put back as starts (`voxelWorldUnkeep`).
    from: u32,
}

/// A job's column made and not kept, and made and kept (`JOB_MADE` and
/// `JOB_KEEP` in `shaders/voxel_world.slang`).
const JOB_MADE: u32 = u32::MAX;
const JOB_KEEP: u32 = u32::MAX - 1;
/// How many groups put back each job's column (`UNKEEP_GROUPS`).
const UNKEEP_GROUPS: u32 = 8;

/// The records of the passes making columns a volume keeps: one for each
/// frame in flight, one for each batch made beside the frames that may still
/// be read (`BATCH_RECORDS`, from `FIRST_BATCH_RECORD`), as a batch is placed
/// in the frame after, and the last for making columns before the frames
/// start.
pub(crate) const BATCH_RECORDS: usize = voxear_rhi::FRAMES_IN_FLIGHT + 1;
pub(crate) const FIRST_BATCH_RECORD: usize = voxear_rhi::FRAMES_IN_FLIGHT;
pub(crate) const LOADING_RECORD: usize = FIRST_BATCH_RECORD + BATCH_RECORDS;
const RECORDS: usize = LOADING_RECORD + 1;

/// What the passes making columns read (`WorldMake` in voxel_world.slang).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuWorldMake {
    table: u64,
    bricks: u64,
    materials: u64,
    palette: u64,
    heights: u64,
    columns: u64,
    slots: u64,
    loose: u64,
    counters: u64,
    candidates: u64,
    program: u64,
    grounds: u64,
    laid: u64,
    volume: u64,
    carried: u64,
    forest: u64,
    trees: u64,
    tree_carried: u64,
    pages: u64,
    material_pages: u64,
    slot_counts: u64,
    free_pages: u64,
    pool: u64,
    staging: u64,
    placed: u64,
    models: u64,
    edits: u64,
    job_edits: u64,
    prints: u64,
    biomes: u64,
    column_grounds: u64,
    rivers: u64,
    growth: u64,
    finds: u64,
    spread: u64,
    spread_grid: u64,
    ring_ground: u64,
    ring_carried: u64,
    ring_grid: u64,
    held: u64,
    /// Where the columns made are kept for the CPU, and those put back are
    /// read from (`voxelWorldKeep`, `voxelWorldUnkeep`): none where the
    /// volume keeps none.
    kept: u64,
    unkept: u64,
    height: f32,
    hills: f32,
    hill_spacing: f32,
    grass: f32,
    grass_height: f32,
    flowers: f32,
    seed: u32,
    voxel: f32,
    window: u32,
    tall: u32,
    layers: u32,
    /// How many of the jobs are made: those after them are put back.
    made_count: u32,
    brick_room: u32,
    material_room: u32,
    job_count: u32,
    candidate_room: u32,
    program_words: u32,
    outs: [u32; 4],
    floor: f32,
    at: [f32; 2],
    sea_level: f32,
    volume_words: u32,
    density_slot: u32,
    carried_count: u32,
    span_count: u32,
    carried_slots: [u32; MOST_CARRIED],
    spans: [u32; MOST_SPANS],
    reach: f32,
    depth: f32,
    tree_kinds: u32,
    tree_reach: f32,
    brick_pages: u32,
    edit_count: u32,
    /// The finest ring's voxel, in metres: its own voxel for the finest.
    fine: f32,
    river_window: u32,
    water_voxels: u32,
    /// Where among the edits' words the trees felled and the cut grass are
    /// kept (`felledAt`, `cutLeft`): none past the last word.
    felled_at: u32,
    cuts_at: u32,
    /// How many words the spread program has, how many numbers it makes and
    /// the slots it leaves them in (`spreadWords` and on).
    spread_words: u32,
    spread_count: u32,
    spread_slots: [u32; MOST_SPREAD],
    /// A ring's programs' words (none for a ring that works its ground out
    /// at every column), the slots of its height, warmth, wetness and rock,
    /// and the slot of each carried number (`ringWords` and on).
    ring_words: u32,
    ring_carried_words: u32,
    ring_outs: [u32; 4],
    ring_carried_slots: [u32; MOST_CARRIED],
    /// The pages of bricks and of materials the room last grew by, the first
    /// and how many of each, and how many times it has grown, which the free
    /// pass puts on the free pages (`growBricks` and on).
    grow: [u32; 4],
    grown: u32,
    /// How many words `kept` has room for.
    keep_room: u32,
    jobs: [GpuWorldJob; MAX_JOBS],
}

/// How the passes making columns are pushed.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct WorldPush {
    make: u64,
}

/// An endless volume's buffers and which column each slot holds.
pub(crate) struct Endless {
    /// What it was made for: its voxels, height, reach and ground.
    pub from: VoxelVolume,
    window: u32,
    tall: u32,
    table: Buffer,
    bricks: Buffer,
    materials: Buffer,
    palette: Buffer,
    empty: Buffer,
    heights: Buffer,
    columns: Buffer,
    /// What each column of a job is made of where it is a biome's ground,
    /// beside its word in `columns` (`columnGrounds`).
    column_grounds: Buffer,
    slots: Buffer,
    loose: Buffer,
    counters: Buffer,
    candidates: Buffer,
    /// What each column's climate is, as the columns pass found it.
    grounds: Buffer,
    /// The biome laid at each column, where the generator's Biome nodes
    /// lay its biomes: its place among them, -1 for none, -2 where its
    /// climate chooses it.
    laid: Buffer,
    /// Its generator's program, where it has one the GPU can run, and its
    /// Volume's cells' program and what each column carries up, where it
    /// has one.
    program: Option<(Shared, GpuProgram)>,
    volume: Option<(Shared, Buffer)>,
    /// What its Volume's spread program makes at every fourth column of
    /// each job's, where it has one (`spreadGrid`): the program is in
    /// `program`'s buffer.
    spread: Option<Buffer>,
    /// What a ring's ground program makes at every second column of each
    /// job's (`ringGrid`), where the ring works its ground out so.
    ring_grid: Option<Buffer>,
    /// Its trees' kinds and plants, where it has trees, with how many kinds
    /// and how far the furthest reaches across from its trunk, in metres;
    /// the trees placed round each column being made, and room for what the
    /// column under each one's foot carries up.
    forest: Option<(Buffer, u32, f32)>,
    /// Its generator's biomes as the GPU reads them, where it has any.
    biomes: Option<Shared>,
    /// What grows where: the areas its trees and cover keep to, and its
    /// cover's kinds.
    growth: Buffer,
    trees: Buffer,
    tree_carried: Buffer,
    /// Its trees' plants as voxels in each of their turns, where it has
    /// trees: their records and sectors, their bricks and materials being
    /// kept at the start of the volume's own, in pages no column is given.
    models: Option<Buffer>,
    /// The edits its columns are made with, as the GPU reads them, with room
    /// for more; and the edits that reach each column being made.
    edits: VoxelEdits,
    changes: Arc<VoxelChanges>,
    /// Which of its edits the GPU holds: all, or only those the columns it
    /// made from edits needed, as a game reading a bake needs no more.
    hold: Hold,
    /// Whether it was made to hold only the edits its columns need, as a
    /// game's rings are, which its like made again holds too.
    pub near: bool,
    edit_total: u32,
    /// Where among the edits' words its felled trees' and cut grass's
    /// tables start: [`NO_TABLE`] for none.
    felled_at: u32,
    cuts_at: u32,
    edit_buffer: Option<Buffer>,
    /// The edits' words as last written, for edits added after them.
    written: Written,
    job_edits: Buffer,
    /// How many of its edits are prints reaching each column, by the column, where any are.
    prints_in: std::collections::HashMap<[i32; 2], u32>,
    /// Every print its edits have printed, in the order first printed, as
    /// many voxels a metre as its own ([`VoxelPrint::coarser`]); the
    /// places in the palette of each print's colours in each tint it is
    /// printed in, and of each paving's or ground's tinted; and the
    /// palette's colours before theirs. Prints and colours are only ever
    /// added, so the edits' words and the columns made keep theirs.
    prints: Vec<Arc<VoxelPrint>>,
    tables: std::collections::HashMap<Tinted, Vec<u32>>,
    /// The prints as the GPU reads them: a record for each, but voxels only
    /// for those whose edits reach the sectors of `print_area`, by their
    /// numbers, with the words' key. A city of prints takes gigabytes; a
    /// ring makes columns only round its window, which holds a few of
    /// them. None held until it knows where its window is.
    print_buffer: Option<Shared>,
    held_prints: std::collections::HashSet<u64>,
    print_key: Option<(u64, u64)>,
    print_area: Option<[i32; 4]>,
    /// Its prints halved for it, kept from one area's prints to the next.
    halved: held_prints::Halved,
    /// The prints for where its window is going, being made off the frame.
    ahead: Option<held_prints::Ahead>,
    colours: Vec<[u8; 4]>,
    /// Each colour's sway byte: [`FOLIAGE`](super::print::FOLIAGE) over the
    /// step it moves at for a print's foliage, else 0.
    sways: Vec<u8>,
    base_colours: usize,
    /// The shared room: how many pages of bricks and of materials it has,
    /// each slot's pages of each and how many, the pages free, how many are
    /// free and whether any ran short (read on the CPU), and each job's
    /// materials and where they are placed while its column is made.
    room: Room,
    asked: Room,
    grow: f64,
    /// How many pages of bricks and of materials the room has memory for
    /// now, after the trees' plants' (`reserved`): all of the room where the
    /// GPU does not bind it as it fills (`sparse`). And how many of the
    /// columns that ran short it has made again.
    bound: [u32; 2],
    reserved: [u32; 2],
    sparse: bool,
    shorts_seen: u32,
    /// How many times its room has grown, and the pages of bricks and of
    /// materials it last grew by, the first and how many of each, for the
    /// GPU to put on the free ones.
    grows: u32,
    /// Whether its room grows only while it leaves [`MEMORY_KEPT_FREE`] of
    /// the GPU's memory, as every ring's does: past that it
    /// fails as if the memory had run out.
    pub keep_free: bool,
    /// Whether nothing smaller is left to make it again as when its room
    /// cannot grow for want of the GPU's memory: the last ring of the
    /// smallest size. It then goes on in the room it has, its columns that
    /// ran short of it left short, and grows once the memory is there.
    pub last_resort: bool,
    /// Whether it has said it could not grow, so it says so once.
    starved: bool,
    /// The bytes of the GPU's memory it took when made, which a ring made
    /// beside it is reckoned to take too.
    pub made_bytes: u64,
    grow_pages: [u32; 4],
    pages: Buffer,
    material_pages: Buffer,
    slot_counts: Buffer,
    free_pages: Buffer,
    pool: Buffer,
    staging: Buffer,
    placed: Buffer,
    /// Which column each slot holds placed, as the GPU placed it, two words
    /// a slot: the walk draws a ring's column only where its finer ring has
    /// not placed its own (`voxelRingHeld` in `shaders/voxels.slang`).
    held: Buffer,
    /// The passes' records: one a frame in flight, or a batch made beside
    /// the frames, and one for making columns before the frames start.
    makes: Vec<Buffer>,
    /// Which column each slot holds, made or asked for; and which it has
    /// placed for the walk, which it keeps drawing while made again after an
    /// edit, as the GPU's `held` says.
    made: Vec<Option<[i32; 2]>>,
    placed_columns: Vec<Option<[i32; 2]>>,
    /// The columns made this frame, and their slots.
    jobs: Vec<([i32; 2], u32)>,
    /// The window's least sector, this frame.
    window_sector: [i32; 3],
    /// Its corner in the world, which its sectors count from.
    corner: Vec3,
    /// Its generator's rivers, where it runs any; whether columns are
    /// waiting on their points; and the water over each slot's column, with
    /// a count of its changes.
    rivers: Option<LaidRivers>,
    /// What its generator's nodes find on the CPU, its spires and bridges,
    /// where its Volume reads any.
    finds: Option<LaidFinds>,
    waiting: bool,
    /// How many columns of its window are left to make after this frame's.
    left: usize,
    water: Vec<ColumnWater>,
    water_changes: u64,
    /// The finest ring's voxels a metre: its own for the finest.
    pub fine: u32,
    /// The box of sector columns, least and past the most, it has placed all
    /// of, in its world's sectors. Its outer box: a square round the camera,
    /// past which it draws nothing, and within which it draws the columns it
    /// has placed. Its hole: the box the ring inside it has placed all of
    /// within that ring's outer box, which it passes over whole, as it passes
    /// over each column the ring inside it has placed; both in metres from
    /// its corner along X and Z, least then most.
    settled: Option<[i32; 4]>,
    outer: Option<[f32; 4]>,
    placed_all: Option<[f32; 4]>,
    hole: Option<[f32; 4]>,
    /// What it keeps of its columns on disk and reads back, where it keeps
    /// any: made once its corner is known. Of this frame's jobs, the stamp
    /// of each made that is kept once made, and the columns of those after
    /// them put back.
    keeping: Option<kept::Keeping>,
    keep_jobs: Vec<Option<u64>>,
    put_back: Vec<kept::KeptColumn>,
    /// The corner its keeping was last worked out for, and what it kept
    /// before, let go with it.
    keeping_corner: Option<Vec3>,
    retired_keeping: Vec<kept::Keeping>,
    /// The columns it most likely makes next, after this frame's.
    next: std::sync::Mutex<Vec<[i32; 2]>>,
    /// Where it keeps its columns in place of where every volume does
    /// (`kept::keep_columns_in`), as a test's renderer keeps its own.
    pub kept_in: Option<std::path::PathBuf>,
    /// How many columns it has put back as kept.
    put_back_total: u64,
    /// Whether it makes columns for a bake, which keeps every column it
    /// makes, made again or not, with room for the largest.
    baking: bool,
}

/// Where a table among the edits' words is not.
const NO_TABLE: u32 = u32::MAX;

/// Which of a ring's edits, and the prints they print, the GPU holds.
#[derive(Clone, Debug, PartialEq)]
enum Hold {
    /// Every edit, as the editor holds them: an edit added shows at once
    /// wherever it reaches.
    All,
    /// None yet: a game's ring decides once it knows where its columns are
    /// kept, before it makes any.
    Undecided,
    /// Only the edits that reach the columns it made from edits, by their
    /// place among the edits, in order: a game reading a bake reads every
    /// other column, so it needs the edits only where players change the
    /// ground or the bake has no column.
    Near(Vec<usize>),
}

/// The share of its edits past which a ring holding only some holds them
/// all: one that makes most of its columns from edits, as where nothing was
/// baked, would otherwise write its edits and prints again and again.
const MOST_HELD_SHARE: usize = 2;

/// How many edits' room is left after the edits at least, for edits added
/// later (`Endless::add_edits`), and what each holds until then: a ball of
/// nothing far out of every column (`editReaches` in
/// `shaders/voxel_world.slang`).
const EDIT_SPARE: usize = 64;
const NO_EDIT: [u32; EDIT_WORDS] = {
    let mut words = [0u32; EDIT_WORDS];
    words[0] = (-1.0e30f32).to_bits();
    words[1] = (-1.0e30f32).to_bits();
    words[2] = (-1.0e30f32).to_bits();
    words
};

/// The edits' words as last written: all of them, the room for edits in
/// them, how many edits they hold, and where each colour table is.
#[derive(Default)]
struct Written {
    words: Vec<u32>,
    room: usize,
    edits: usize,
    placed: std::collections::HashMap<Tinted, u32>,
}

/// The slot a foot's or a sector column's place hashes to, in a table of
/// `mask` and one slots (`tableSlot` in `shaders/voxel_world.slang`).
fn table_slot(x: i32, z: i32, mask: u32) -> u32 {
    let h = (x as u32).wrapping_mul(0x8DA6_B343) ^ (z as u32).wrapping_mul(0xD816_3841);
    (h ^ (h >> 15)) & mask
}

/// The trees felled as the trees pass looks them up (`felledCut`): how many
/// slots less one, a power of two, then three words a slot, a foot's voxel
/// column and how high its stump stands and one, 0 in an empty slot.
/// The smooth water over the water placed in column `column` of a volume
/// whose corner is at `corner` and whose voxels are `voxel` across: a
/// square over each eight by eight voxel columns with water, at its top,
/// a quarter of a voxel under the ground beside it so the banks hide what
/// reaches past it, as the rivers' squares reach into their banks.
fn placed_water_squares(changes: &VoxelChanges, column: [i32; 2], corner: Vec3, voxel: f32) -> Vec<GpuVoxelWater> {
    let low = IVec3::new(column[0] * 64, i32::MIN / 2, column[1] * 64);
    let high = IVec3::new(column[0] * 64 + 63, i32::MAX / 2, column[1] * 64 + 63);
    let mut tops: std::collections::HashMap<[i32; 2], i32> = std::collections::HashMap::new();
    for cell in changes.water_in(low, high) {
        let top = tops.entry([cell.x.div_euclid(8), cell.z.div_euclid(8)]).or_insert(cell.y);
        *top = (*top).max(cell.y);
    }
    tops.into_iter()
        .map(|([x, z], top)| {
            let height = corner.y + (top as f32 + 0.75) * voxel;
            GpuVoxelWater {
                corner: [corner.x + (x * 8) as f32 * voxel, corner.z + (z * 8) as f32 * voxel],
                size: 8.0 * voxel,
                wet: 15,
                heights: [height; 4],
                flow: [0.0, 0.0],
                churn: 0,
                along: 0,
            }
        })
        .collect()
}

fn felled_table(changes: &VoxelChanges) -> Vec<u32> {
    let felled: Vec<_> = changes.all_felled().collect();
    let slots = (felled.len() * 2).next_power_of_two().max(2) as u32;
    let mut words = vec![0u32; 1 + slots as usize * 3];
    words[0] = slots - 1;
    for (foot, felled) in felled {
        let mut at = table_slot(foot[0], foot[1], slots - 1);
        while words[1 + at as usize * 3 + 2] != 0 {
            at = (at + 1) & (slots - 1);
        }
        let record = &mut words[1 + at as usize * 3..][..3];
        record.copy_from_slice(&[foot[0] as u32, foot[1] as u32, (felled.cut.max(0) as u32).saturating_add(1)]);
    }
    words
}

/// The cut grass as the tops pass looks it up (`cutLeft`): how many slots
/// less one, a power of two, then three words a slot, a sector column of
/// the finest voxels and where its bytes start among these words and one,
/// 0 in an empty slot; then for each sector column with any cut, a byte a
/// voxel column of how many voxels of its blades are left, 255 for all.
fn cuts_table(changes: &VoxelChanges) -> Vec<u32> {
    let mut sectors: std::collections::BTreeMap<[i32; 2], Vec<u8>> = std::collections::BTreeMap::new();
    for (brick, cut) in changes.cuts() {
        let sector = brick.map(|a| a.div_euclid(8));
        let bytes = sectors.entry(sector).or_insert_with(|| vec![super::changes::FULL; 64 * 64]);
        let within = brick.map(|a| a.rem_euclid(8) * 8);
        for index in 0..64 {
            if cut.set >> index & 1 != 0 {
                let (x, z) = (within[0] + index as i32 % 8, within[1] + index as i32 / 8);
                bytes[(x + 64 * z) as usize] = cut.left[index];
            }
        }
    }
    let slots = (sectors.len() * 2).next_power_of_two().max(2) as u32;
    let head = 1 + slots as usize * 3;
    let mut words = vec![0u32; head];
    words[0] = slots - 1;
    for (sector, bytes) in sectors {
        let mut at = table_slot(sector[0], sector[1], slots - 1);
        while words[1 + at as usize * 3 + 2] != 0 {
            at = (at + 1) & (slots - 1);
        }
        let start = words.len() as u32;
        words[1 + at as usize * 3..][..3].copy_from_slice(&[sector[0] as u32, sector[1] as u32, start + 1]);
        words.extend(bytes.chunks(4).map(|four| u32::from_le_bytes([four[0], four[1], four[2], four[3]])));
    }
    words
}

/// How many voxel metres a sector column is a side.
fn sector_metres(volume: &VoxelVolume) -> f32 {
    64.0 * volume.voxel_metres()
}

/// How many times the size of the finest ring's voxels, `fine` a metre,
/// a ring's are a side: 1 for the finest.
fn coarser_than(volume: &VoxelVolume, fine: u32) -> u32 {
    (fine.max(1) << volume.larger) / volume.voxels_per_metre.clamp(1, MOST_VOXELS_A_METRE)
}

/// How many sectors tall an endless volume's columns are: as tall as the
/// volume, at most [`MOST_TALL`] (`MOST_TALL` in `shaders/voxel_world.slang`).
pub(crate) fn sectors_tall(volume: &VoxelVolume) -> u32 {
    let metres = sector_metres(volume);
    ((volume.size.y.max(metres) / metres).ceil() as u32).clamp(1, MOST_TALL)
}

/// Whether two volumes make the same endless ground: everything but where
/// it is drawn from and how its voxels shine.
pub(crate) fn same_ground(a: &VoxelVolume, b: &VoxelVolume) -> bool {
    a.voxels_per_metre == b.voxels_per_metre
        && a.larger == b.larger
        && a.reach == b.reach
        && a.size.y == b.size.y
        && a.ground == b.ground
        && a.generator == b.generator
        && a.trees == b.trees
        && a.water == b.water
        && a.cover == b.cover
        && (Arc::ptr_eq(&a.areas, &b.areas) || a.areas == b.areas)
}

/// The program `generator` runs on the GPU, if its graph can run there:
/// else a warning naming the nodes that cannot.
fn program_of(generator: &VoxelGenerator) -> Option<GpuProgram> {
    match generator.world.gpu_program() {
        Ok(program) => {
            if !program.left_out.is_empty() {
                tracing::info!(
                    "a Voxel Volume's generator runs on the GPU without its {}",
                    program.left_out.join(" or ")
                );
            }
            Some(program)
        }
        Err(names) => {
            tracing::warn!(
                "a Voxel Volume's generator cannot run on the GPU ({}): it makes its own ground",
                names.join(", ")
            );
            None
        }
    }
}

/// Fills a record's Volume fields from `cells`, at `voxel` metres a voxel:
/// for a ring, seen only from afar, its cells' program without its caves.
fn volume_fields(make: &mut GpuWorldMake, cells: &GpuVolume, voxel: f32, ring: bool) {
    let (words, density) = cells_of(cells, ring);
    make.volume_words = words.len() as u32;
    make.density_slot = density;
    make.carried_count = cells.carried.len() as u32;
    make.span_count = cells.spans.len().min(MOST_SPANS) as u32;
    for (slot, &carried) in make.carried_slots.iter_mut().zip(&cells.carried) {
        *slot = carried;
    }
    for (place, [foot, top]) in make.spans.iter_mut().zip(&cells.spans) {
        *place = foot | (top << 8);
    }
    // In voxels, held well within what a whole number holds: without end is as far as there is.
    let voxels = |metres: f32| if metres.is_finite() { (metres / voxel).clamp(0.0, 1.0e6) } else { 1.0e6 };
    make.reach = voxels(cells.reach);
    make.depth = voxels(cells.depth);
    if let Some(spread) = &cells.spread {
        make.spread_words = spread.words.len() as u32;
        make.spread_count = spread.slots.len().min(MOST_SPREAD) as u32;
        for (slot, &made) in make.spread_slots.iter_mut().zip(&spread.slots) {
            *slot = made;
        }
    }
}

/// A Volume's cells' program and the slot it leaves a cell's number in: for
/// a ring, seen only from afar, the one without its caves, as a world of
/// blocks' far levels leave them out.
fn cells_of(cells: &GpuVolume, ring: bool) -> (&[u32], u32) {
    match (&cells.coarse, ring) {
        (Some((words, density)), true) => (words, *density),
        _ => (&cells.words, cells.density),
    }
}

/// A program's words in a buffer the GPU reads, what its steps read beside
/// their own numbers (painted maps, numbers named where read) after them,
/// which every one of its programs reads; then its Volume's spread
/// program's words and its ring's programs', where it has them, at the
/// places [`program_places`] gives.
fn program_buffer(gpu: &Gpu, program: &GpuProgram) -> Result<Buffer> {
    let spread =
        program.volume.as_ref().and_then(|cells| cells.spread.as_ref()).map_or(&[][..], |spread| &spread.words);
    let ring = program.ring.as_ref().map_or(&[][..], |ring| &ring.words);
    let ring_carried = program.ring.as_ref().and_then(|ring| ring.carried.as_ref()).map_or(&[][..], |(words, _)| words);
    let words = [program.words.as_slice(), program.data.as_slice(), spread, ring, ring_carried].concat();
    let buffer = gpu.create_buffer(
        "voxel world program",
        (words.len() as u64 * 4).max(16),
        vk::BufferUsageFlags::STORAGE_BUFFER
            | vk::BufferUsageFlags::TRANSFER_DST
            | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        MemoryLocation::GpuOnly,
    )?;
    for (i, piece) in bytemuck::cast_slice::<u32, u8>(&words).chunks(64 << 20).enumerate() {
        gpu.upload_buffer(&buffer, (i * (64 << 20)) as u64, piece)?;
    }
    Ok(buffer)
}

/// A program's buffer as [`program_buffer`] makes it, shared by every ring
/// whose program is the same.
fn program_shared(gpu: &Gpu, program: &GpuProgram) -> Result<Shared> {
    let spread =
        program.volume.as_ref().and_then(|cells| cells.spread.as_ref()).map_or(&[][..], |spread| &spread.words);
    let ring = program.ring.as_ref().map_or(&[][..], |ring| &ring.words);
    let ring_carried = program.ring.as_ref().and_then(|ring| ring.carried.as_ref()).map_or(&[][..], |(words, _)| words);
    let key = key_of(&[program.words.as_slice(), program.data.as_slice(), spread, ring, ring_carried].concat());
    shared(gpu, key, || program_buffer(gpu, program))
}

/// Where in a program's buffer its Volume's spread program starts, its
/// ring's ground program and its ring's carried program, in bytes.
fn program_places(program: &GpuProgram) -> [u64; 3] {
    let spread = program.volume.as_ref().and_then(|cells| cells.spread.as_ref()).map_or(0, |spread| spread.words.len());
    let ring = program.ring.as_ref().map_or(0, |ring| ring.words.len());
    let at = program.words.len() + program.data.len();
    [at, at + spread, at + spread + ring].map(|words| words as u64 * 4)
}

/// How many rows of bricks of a column of bricks may be candidates at
/// most: a column keeps the band of sectors under its highest
/// (`voxelWorldCandidates`), and a row more where it starts part way down
/// one.
fn candidate_rows(tall: u32) -> u64 {
    u64::from(layers_of(tall) * 8 + 1)
}

/// How many sectors of each column a window keeps entries for.
fn layers_of(tall: u32) -> u32 {
    tall.min(BAND)
}

/// How many sector columns an endless volume's window is a side, and how
/// many sectors tall each column is.
fn window_of(volume: &VoxelVolume) -> (u32, u32) {
    let metres = sector_metres(volume);
    let window = (((volume.reach.max(metres) * 2.0) / metres).ceil() as u32 + 1).clamp(2, LARGEST_WINDOW);
    (window, sectors_tall(volume))
}

/// The program a volume's generator runs on the GPU, if it has one the GPU
/// can run, its Volume left out where it carries up more than there is
/// room for.
fn gpu_program_of(volume: &VoxelVolume) -> Option<GpuProgram> {
    let mut program = volume.generator.as_ref().and_then(program_of);
    if let Some(made) = program.as_mut().filter(|made| {
        made.volume.as_ref().is_some_and(|v| v.carried.len() > MOST_CARRIED || v.spans.len() > MOST_SPANS)
    }) {
        tracing::warn!("a Voxel Volume's generator carries up too much for the GPU: its Volume is left out");
        made.volume = None;
        made.finds.clear();
    }
    program
}

/// Whether the GPU runs `world`'s Volume, its overhangs and caves: not where
/// it has none, where it is the height made solid, where a node of it
/// cannot run there or where it carries up more than there is room for.
/// The CPU's ground leaves it out where the GPU does, so collision and rays
/// meet the ground drawn. Kept for each generator, as working it out
/// compiles the graph.
pub(super) fn gpu_runs_volume(world: &WorldGen) -> bool {
    static RUNS: std::sync::Mutex<Vec<(u64, bool)>> = std::sync::Mutex::new(Vec::new());
    let mut runs = RUNS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(&(_, kept)) = runs.iter().find(|(hash, _)| *hash == world.hash()) {
        return kept;
    }
    let made = world
        .gpu_program()
        .ok()
        .and_then(|program| program.volume)
        .is_some_and(|volume| volume.carried.len() <= MOST_CARRIED && volume.spans.len() <= MOST_SPANS);
    runs.push((world.hash(), made));
    made
}

/// How many pages of bricks and of materials the shared room has.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Room {
    brick_pages: u32,
    material_pages: u32,
}

/// What a ring's column keeps on average, for rings of voxels 2, 4, 8 and
/// 16 times the finest's: bricks and material bytes of its ground, and more
/// of each for each tree to a hectare. Its trees keep no plants' bricks, as
/// they stand off its bricks' grid, so a wood keeps more than the finest's.
/// Measured over the windows of rings round a wood of 100 oaks and pines a
/// hectare on rolling hills.
const RING_AVERAGES: [(f64, f64, f64, f64); 4] = [
    (150.0, 17_000.0, 3.0, 210.0),
    (125.0, 13_000.0, 2.0, 190.0),
    (125.0, 13_000.0, 1.4, 90.0),
    (125.0, 13_000.0, 0.7, 45.0),
];

/// What a column of a generator's ground with no Volume keeps on average,
/// the finest ring's and then a ring's: grass only where the generator
/// grows it and no flowers, under half of what its own ground keeps.
/// Measured over the windows of a world of low hills and many Voxel Prints
/// in three places, the most of each and a quarter more.
const GENERATED_AVERAGES: [(f64, f64); 2] = [(130.0, 12_000.0), (150.0, 14_000.0)];
/// How much of what a Volume's finest column keeps in its full band a
/// ring's column keeps, bricks then materials, for rings of voxels 2, 4, 8
/// and 16 or more times the finest's: a ring's voxels are larger, so its
/// caves' and overhangs' walls hold fewer of them. Measured over the
/// windows of a world of spires and mountains in four places, its finest
/// keeping at most 290 bricks and 21 KB a column, the most of each and a
/// quarter more.
const VOLUME_RING_SHARES: [(f64, f64); 4] = [(0.5, 0.6), (0.4, 0.45), (0.35, 0.35), (0.3, 0.3)];

/// The shared room of a volume of `slots` columns, with a Volume or
/// without and with `trees`, `grow` times what columns keep on average.
/// For a ring of voxels `coarser` times the finest's (1 for the finest),
/// what it keeps on average as a ring, for every column of its window: those
/// under the ring inside it too, which it makes last.
fn room_of(program: Option<&GpuProgram>, trees: &[VoxelTrees], slots: u32, grow: f64, coarser: u32, layers: u32) -> Room {
    let volume = program.is_some_and(|program| program.volume.is_some());
    let per_hectare: f64 = trees.iter().map(|kind| f64::from(kind.per_hectare.max(0.0))).sum();
    let ring = RING_AVERAGES.get((coarser.max(1).ilog2() as usize).wrapping_sub(1)).copied();
    // A Volume's averages were measured in volumes 48 m tall: a column keeping a deeper band keeps its caves that much
    // deeper, three times as much at the full band, as the Realm's columns grew their room to.
    let deep = (f64::from(layers) / 8.0).max(1.0);
    let generated = program.is_some() && !volume;
    // A ring's trees keep bricks of their own, off its grid.
    let ring = (coarser > 1).then(|| ring.unwrap_or(RING_AVERAGES[RING_AVERAGES.len() - 1]));
    let trees_of = |ring: Option<(f64, f64, f64, f64)>| {
        ring.map_or((AVERAGE_BRICKS_A_TREE, AVERAGE_MATERIALS_A_TREE), |ring| (ring.2, ring.3))
    };
    let (bricks, materials, (tree_bricks, tree_materials)) = match ring {
        Some(_) if volume => {
            let (bricks, materials) =
                VOLUME_RING_SHARES[(coarser.ilog2() as usize - 1).min(VOLUME_RING_SHARES.len() - 1)];
            // Of the full band's: a ring keeps fewer layers, but each of its larger voxels reaches as deep.
            let full = f64::from(BAND) / 8.0;
            (AVERAGE_VOLUME_BRICKS * full * bricks, AVERAGE_VOLUME_MATERIALS * full * materials, trees_of(ring))
        }
        None if volume => (AVERAGE_VOLUME_BRICKS * deep, AVERAGE_VOLUME_MATERIALS * deep, trees_of(ring)),
        _ if generated => {
            let (bricks, materials) = GENERATED_AVERAGES[usize::from(ring.is_some())];
            (bricks, materials, trees_of(ring))
        }
        Some(ring) => (ring.0, ring.1, trees_of(Some(ring))),
        None => (AVERAGE_BRICKS, AVERAGE_MATERIALS, trees_of(None)),
    };
    let bricks = bricks + per_hectare * tree_bricks + ENTRY_BRICKS;
    // Half a page of each a column on top, the part of its last page it leaves.
    let materials = materials + per_hectare * tree_materials + MATERIAL_PAGE as f64 / 2.0;
    let columns = f64::from(slots) * ROOM_SPARE * grow;
    let jobs = MAX_JOBS as f64;
    let brick_pages = columns * (bricks / PAGE_BRICKS as f64 + 0.5) + jobs * SLOT_PAGES as f64;
    let material_pages = columns * materials / MATERIAL_PAGE as f64 + jobs * SLOT_MATERIAL_PAGES as f64;
    Room { brick_pages: brick_pages.ceil() as u32, material_pages: material_pages.ceil() as u32 }
}

/// A palette's colours in a buffer the GPU reads: each colour's sRGB, and
/// over it, for a colour of a bank, the shared place nearest it, which a
/// voxel of it takes in a brick of another bank.
fn palette_buffer(gpu: &Gpu, colours: &[[u8; 4]], sways: &[u8], finishes: &[super::VoxelFinish]) -> Result<Buffer> {
    let mut words = palette_words(colours);
    super::add_kinds(&mut words, colours);
    super::finish::add_finishes(&mut words, &super::finish::finish_bytes(colours.len(), finishes, true));
    add_sways(&mut words, sways);
    let usage = vk::BufferUsageFlags::STORAGE_BUFFER
        | vk::BufferUsageFlags::TRANSFER_DST
        | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
    let palette =
        gpu.create_buffer("voxel world palette", (words.len() as u64 * 4).max(16), usage, MemoryLocation::GpuOnly)?;
    gpu.upload_buffer(&palette, 0, bytemuck::cast_slice(&words))?;
    Ok(palette)
}

fn palette_words(colours: &[[u8; 4]]) -> Vec<u32> {
    let shared = &colours[..colours.len().min(SHARED_COLOURS)];
    colours
        .iter()
        .enumerate()
        .map(|(at, c)| {
            let rgb = u32::from(c[0]) | u32::from(c[1]) << 8 | u32::from(c[2]) << 16;
            let nearest = if at < SHARED_COLOURS { 0 } else { nearest_of(shared, *c) as u32 };
            rgb | nearest << 24
        })
        .collect()
}

/// Where a palette's sway bytes start, in its words: after its finishes, the
/// most steps any place of it sways at, then a byte for each of the most
/// colours a palette has, four to a word (`VOXEL_PALETTE_SWAYS` in
/// `shaders/voxels.slang`).
pub(crate) const PALETTE_SWAYS: usize = super::finish::PALETTE_FINISHES + super::PALETTE_KINDS / 4;

/// Puts `sways` after a palette's finishes in `words`: the most steps any
/// sways at, then their bytes, four to a word, 0 for every place past them.
fn add_sways(words: &mut Vec<u32>, sways: &[u8]) {
    debug_assert!(words.len() <= PALETTE_SWAYS, "the finishes run into the sways");
    words.resize(PALETTE_SWAYS, 0);
    words.push(sways.iter().map(|&sway| u32::from(sway & !super::print::FOLIAGE)).max().unwrap_or(0));
    words.extend(sways.chunks(4).map(|four| four.iter().rev().fold(0, |word, &byte| word << 8 | u32::from(byte))));
    words.resize(PALETTE_SWAYS + 1 + super::PALETTE_KINDS / 4, 0);
}

/// The place in `colours` of the one nearest `colour`.
fn nearest_of(colours: &[[u8; 4]], colour: [u8; 4]) -> usize {
    let distance = |c: &[u8; 4]| (0..3).map(|i| (i32::from(c[i]) - i32::from(colour[i])).pow(2)).sum::<i32>();
    colours.iter().enumerate().min_by_key(|(_, c)| distance(c)).map_or(0, |(i, _)| i)
}

/// The place of `colour` among the palette's first colours, which every
/// brick shares unless there are more than a bank's worth (a biome's
/// blocks'), added where it is new, else the nearest there is: for the
/// colours the ground is made of, before any print's.
fn place_in(palette: &mut Vec<[u8; 4]>, colour: [u8; 4]) -> u8 {
    if let Some(at) = palette.iter().take(256).position(|c| c[..3] == colour[..3]) {
        return at as u8;
    }
    if palette.len() < 256 {
        palette.push(colour);
        return (palette.len() - 1) as u8;
    }
    nearest_of(&palette[..256], colour) as u8
}

/// The bank a palette place is in: none for a shared one.
fn bank_of(place: usize) -> Option<usize> {
    match place {
        p if p < SHARED_COLOURS => None,
        p if p < SHARED_COLOURS + BANK => Some(0),
        p => Some((p - SHARED_COLOURS - BANK) / BANK + 1),
    }
}

/// Where bank `bank`'s places start in the palette.
fn bank_start(bank: usize) -> usize {
    if bank == 0 { SHARED_COLOURS } else { SHARED_COLOURS + BANK * bank }
}

/// The places in `palette` of a table's colours `wanted` (a print's in a
/// tint, or a fill's tinted): each shared place a colour is, else all in one
/// bank where they fit, the palette's last or a new one, so a brick of one
/// building has every colour of it. With every bank full, the nearest. Each
/// colour has its sway byte beside it, in `sways` for the palette's and
/// `swaying` for those wanted (none for none): foliage keeps a place of its
/// own for each step it moves at beside a still colour like it.
fn place_table(colours: &mut Vec<[u8; 4]>, sways: &mut Vec<u8>, wanted: &[[u8; 4]], swaying: &[u8]) -> Vec<u32> {
    sways.resize(colours.len(), 0);
    let mut palette: Vec<([u8; 4], u8)> = colours.iter().copied().zip(sways.iter().copied()).collect();
    let wanted: Vec<([u8; 4], u8)> =
        wanted.iter().enumerate().map(|(at, &c)| (c, swaying.get(at).copied().unwrap_or(0))).collect();
    let places = place_entries(&mut palette, &wanted);
    (*colours, *sways) = palette.into_iter().unzip();
    places
}

/// [`place_table`] of colours with their sway bytes.
fn place_entries(palette: &mut Vec<([u8; 4], u8)>, wanted: &[([u8; 4], u8)]) -> Vec<u32> {
    // The same colour, kind and sway: glass, a light or foliage keeps a place of its own beside a solid colour like it.
    let same = |a: &([u8; 4], u8), b: &([u8; 4], u8)| a == b;
    let shared = palette.len().min(SHARED_COLOURS);
    let mut places: Vec<Option<usize>> =
        wanted.iter().map(|colour| palette[..shared].iter().position(|c| same(c, colour))).collect();
    // The colours of it not shared, once each, in as few banks as they take.
    let mut left: Vec<([u8; 4], u8)> = Vec::new();
    for (colour, place) in wanted.iter().zip(&places) {
        if place.is_none() && !left.iter().any(|c| same(c, colour)) {
            left.push(*colour);
        }
    }
    for chunk in left.chunks(BANK) {
        // The palette's last bank, if it has them all already or room for those it hasn't; else the next.
        let last = bank_of(palette.len().saturating_sub(1).max(SHARED_COLOURS)).unwrap_or(0);
        let within = |palette: &Vec<([u8; 4], u8)>, bank: usize| {
            let start = bank_start(bank).min(palette.len());
            let end = (bank_start(bank) + BANK).min(palette.len());
            (start, end)
        };
        let (start, end) = within(palette, last);
        let missing = chunk.iter().filter(|colour| !palette[start..end].iter().any(|c| same(c, colour))).count();
        let room = (bank_start(last) + BANK).saturating_sub(palette.len().max(bank_start(last)));
        let bank = if missing <= room {
            Some(last)
        } else if last + 1 < (MOST_COLOURS - SHARED_COLOURS) / BANK {
            Some(last + 1)
        } else {
            None
        };
        let Some(bank) = bank else {
            // Every bank full: the nearest the palette has.
            for (colour, place) in wanted.iter().zip(places.iter_mut()) {
                if place.is_none() && chunk.iter().any(|c| same(c, colour)) {
                    *place = Some(nearest_entry(palette, *colour));
                }
            }
            continue;
        };
        // The palette filled out to the bank's start, with the colour before.
        while palette.len() < bank_start(bank) {
            let filler = palette.last().copied().unwrap_or(([0, 0, 0, 255], 0));
            palette.push(filler);
        }
        for colour in chunk {
            let (start, end) = within(palette, bank);
            let at = match palette[start..end].iter().position(|c| same(c, colour)) {
                Some(at) => start + at,
                None => {
                    palette.push(*colour);
                    palette.len() - 1
                }
            };
            for (wanted, place) in wanted.iter().zip(places.iter_mut()) {
                if place.is_none() && same(wanted, colour) {
                    *place = Some(at);
                }
            }
        }
    }
    places.into_iter().map(|place| place.unwrap_or(0) as u32).collect()
}

/// The place in `palette` of the colour nearest `entry`'s of those that sway
/// as it does, else of any.
fn nearest_entry(palette: &[([u8; 4], u8)], entry: ([u8; 4], u8)) -> usize {
    let alike: Vec<usize> = (0..palette.len()).filter(|&at| palette[at].1 == entry.1).collect();
    let colours: Vec<[u8; 4]> = palette.iter().map(|e| e.0).collect();
    if alike.is_empty() {
        return nearest_of(&colours, entry.0);
    }
    let picked: Vec<[u8; 4]> = alike.iter().map(|&at| colours[at]).collect();
    alike[nearest_of(&picked, entry.0)]
}

/// An endless volume's palette's colours, its own ground's, a generator's,
/// its trees' and its biomes' blocks', and its trees as the GPU reads them,
/// where it has any; with their plants' voxels too, with `models`; and its
/// generator's biomes as the GPU reads them, where it has any.
#[allow(clippy::type_complexity)]
fn forest_buffers(
    gpu: &Gpu,
    volume: &VoxelVolume,
    models: bool,
) -> Result<(Vec<[u8; 4]>, Option<(Buffer, u32, f32)>, Option<trees::Models>, Option<Shared>)> {
    // The pavings' colours after the ground's, where the shaders look for them, then the crops', then the trees'.
    let cover_colors = growth::cover_colors(&volume.cover);
    let first = (BASE_COLOURS + cover_colors.len()) as u32;
    let forest = trees::forest(&volume.trees, first);
    let tree_colors = forest.as_ref().map(|forest| forest.colors.clone()).unwrap_or_default();
    let mut all: Vec<[u8; 4]> = GROUND_COLORS
        .iter()
        .chain(&GENERATED_COLORS)
        .chain(&PAVING_COLORS)
        .chain(&WATER_COLORS)
        .chain(&cover_colors)
        .chain(&tree_colors)
        .copied()
        .collect();
    let biomes = volume.generator.as_ref().and_then(|generator| generator.biomes.as_deref());
    let biomes = match biomes.map(|biomes| biome_words(biomes, &mut all)) {
        Some(words) => Some(shared(gpu, key_of(&words), || {
            let usage = vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
            let buffer =
                gpu.create_buffer("voxel world biomes", words.len() as u64 * 4, usage, MemoryLocation::GpuOnly)?;
            for (i, piece) in bytemuck::cast_slice::<u32, u8>(&words).chunks(64 << 20).enumerate() {
                gpu.upload_buffer(&buffer, (i * (64 << 20)) as u64, piece)?;
            }
            Ok(buffer)
        })?),
        None => None,
    };
    let usage = vk::BufferUsageFlags::STORAGE_BUFFER
        | vk::BufferUsageFlags::TRANSFER_DST
        | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
    let block = volume.voxels_per_metre.clamp(1, MOST_VOXELS_A_METRE);
    let made = forest.as_ref().filter(|_| models).map(|forest| trees::models(forest, block, &all));
    let forest = match forest {
        Some(forest) => {
            let size = forest.words.len() as u64 * 4;
            let buffer = gpu.create_buffer("voxel world forest", size, usage, MemoryLocation::GpuOnly)?;
            gpu.upload_buffer(&buffer, 0, bytemuck::cast_slice(&forest.words))?;
            Some((buffer, forest.words[0], forest.reach))
        }
        None => None,
    };
    Ok((all, forest, made, biomes))
}

/// A generator's biomes as the GPU reads them (`biomeOf` in
/// `shaders/voxel_world.slang`), each of their blocks' colours added to
/// `palette` in two shades, its own and a darker: their words, and after
/// them a word for each block, its colour's place in the palette, with a
/// bit over it where grass grows on it, as on a green block. Where the
/// palette is full, its nearest colours.
fn biome_words(biomes: &VoxelBiomes, palette: &mut Vec<[u8; 4]>) -> Vec<u32> {
    let mut words = biomes.words.clone();
    // Where the blocks' places start, after the words.
    if words.len() > 10 {
        words[10] = words.len() as u32;
    }
    for &[r, g, b] in &biomes.colours {
        let place = place_in(palette, [r, g, b, 255]);
        let dark = |c: u8| (f32::from(c) * 0.86).round() as u8;
        let shade = place_in(palette, [dark(r), dark(g), dark(b), 255]);
        let green = g > r.saturating_add(8) && g > b.saturating_add(8);
        words.push(u32::from(place) | u32::from(shade) << 8 | u32::from(green) << 16);
    }
    words
}

/// The words of what grows where on `volume` (see [`growth`]), as the GPU
/// reads them.
fn growth_buffer(gpu: &Gpu, volume: &VoxelVolume) -> Result<Buffer> {
    let voxel = volume.voxel_metres();
    let first = BASE_COLOURS as u32;
    let words = Growth::new(&volume.areas, &volume.trees, &volume.cover, voxel).words(&volume.cover, voxel, first);
    let usage = vk::BufferUsageFlags::STORAGE_BUFFER
        | vk::BufferUsageFlags::TRANSFER_DST
        | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
    let buffer = gpu.create_buffer("voxel world growth", words.len() as u64 * 4, usage, MemoryLocation::GpuOnly)?;
    gpu.upload_buffer(&buffer, 0, bytemuck::cast_slice(&words))?;
    Ok(buffer)
}

/// What a volume's trees' plants' voxels are made from: its kinds that grow,
/// whatever how many, and how many voxels a metre.
fn plants_of(volume: &VoxelVolume) -> (Vec<VoxelTrees>, u32) {
    let kinds = volume.trees.iter().filter(|kind| kind.per_hectare > 0.0).take(trees::MOST_KINDS);
    (kinds.map(|kind| VoxelTrees { per_hectare: 1.0, ..kind.clone() }).collect(), volume.voxels_per_metre)
}

/// How far the trees' feet a column's trees may stand on reach round it,
/// in columns: a tree's crown reaches as far as its kinds' furthest and a
/// block and a half, from a foot anywhere in its cell.
fn tree_ring(volume: &VoxelVolume, forest: Option<&(Buffer, u32, f32)>) -> u32 {
    forest.map_or(0, |(_, _, reach)| ((reach + 1.5 + trees::CELL) / sector_metres(volume)).ceil() as u32)
}

/// The rivers `volume`'s generator lays into its columns, where its program
/// runs on the GPU (`runs`) and its graph runs any, for a window `window`
/// columns a side: its table reaching a column further round, for the
/// heights' border, and as far again as its trees may stand.
fn laid_rivers(
    gpu: &Gpu,
    volume: &VoxelVolume,
    runs: bool,
    window: u32,
    forest: Option<&(Buffer, u32, f32)>,
) -> Result<Option<LaidRivers>> {
    let layer = volume.generator.as_ref().filter(|_| runs).and_then(|g| rivers::layer_of(g, volume.voxel_metres()));
    let Some(layer) = layer else { return Ok(None) };
    Ok(Some(LaidRivers::new(gpu, layer, window, 1 + tree_ring(volume, forest))?))
}

/// The table of what `volume`'s generator's nodes find on the CPU, where
/// its program runs any on the GPU, for a window `window` columns a side:
/// reaching a column further round, for the heights' border, and as far
/// again as its trees may stand.
fn laid_finds(
    gpu: &Gpu,
    volume: &VoxelVolume,
    program: Option<&(Shared, GpuProgram)>,
    window: u32,
    forest: Option<&(Buffer, u32, f32)>,
) -> Result<Option<LaidFinds>> {
    let (Some((_, program)), Some(generator)) = (program, volume.generator.as_ref()) else { return Ok(None) };
    if program.finds.is_empty() {
        return Ok(None);
    }
    let metres = sector_metres(volume);
    let ring = 1 + tree_ring(volume, forest);
    Ok(Some(LaidFinds::new(gpu, &program.finds, window, metres, generator.at, ring)?))
}

/// A program's buffer, and its Volume's cells' program and what each column
/// carries up to them, where it has a Volume.
#[allow(clippy::type_complexity)]
fn program_buffers(
    gpu: &Gpu,
    program: Option<GpuProgram>,
    ring: bool,
) -> Result<(Option<(Shared, GpuProgram)>, Option<(Shared, Buffer)>, Option<Buffer>, Option<Buffer>)> {
    let caves = match program.as_ref().and_then(|made| made.volume.as_ref()) {
        Some(cells) => {
            let words = cells_of(cells, ring).0.to_vec();
            let words = program_shared(gpu, &GpuProgram { words, ..GpuProgram::default() })?;
            let count = (cells.carried.len() as u64).max(1);
            let carried = gpu.create_buffer(
                "voxel world carried",
                MAX_JOBS as u64 * SIDE * SIDE * count * 4,
                vk::BufferUsageFlags::STORAGE_BUFFER
                    | vk::BufferUsageFlags::TRANSFER_DST
                    | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
                MemoryLocation::GpuOnly,
            )?;
            Some((words, carried))
        }
        None => None,
    };
    let spread = match program.as_ref().and_then(|made| made.volume.as_ref()).and_then(|cells| cells.spread.as_ref()) {
        Some(spread) if caves.is_some() => {
            let count = (spread.slots.len() as u64).max(1);
            let grid = gpu.create_buffer(
                "voxel world spread",
                MAX_JOBS as u64 * (SPREAD_SIDE * SPREAD_SIDE) as u64 * count * 4,
                vk::BufferUsageFlags::STORAGE_BUFFER
                    | vk::BufferUsageFlags::TRANSFER_DST
                    | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
                MemoryLocation::GpuOnly,
            )?;
            Some(grid)
        }
        _ => None,
    };
    // What a ring's ground program makes at every second column of each job's, where it works its ground out so.
    let ring_grid = match program.as_ref().and_then(|made| made.ring.as_ref()) {
        Some(_) if ring => Some(gpu.create_buffer(
            "voxel world ring ground",
            MAX_JOBS as u64 * (RING_SIDE * RING_SIDE) * 16,
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
            MemoryLocation::GpuOnly,
        )?),
        _ => None,
    };
    let program = match program {
        Some(program) => Some((program_shared(gpu, &program)?, program)),
        None => None,
    };
    Ok((program, caves, spread, ring_grid))
}

impl Endless {
    /// The buffers of an endless volume, every slot holding no column yet.
    pub fn new(gpu: &Gpu, volume: &VoxelVolume, fine: u32) -> Result<Self> {
        Self::grown(gpu, volume, 1.0, fine, false)
    }

    /// The buffers of an endless volume, every slot holding no column yet,
    /// that holds on the GPU only the edits the columns it makes from edits
    /// need where its rings are baked ([`Endless::ready_edits`]), as a game
    /// does.
    pub fn new_near(gpu: &Gpu, volume: &VoxelVolume, fine: u32) -> Result<Self> {
        Self::grown(gpu, volume, 1.0, fine, true)
    }

    /// The buffers of an endless volume whose shared room is `grow` times
    /// what its columns keep on average, holding only the edits its columns
    /// need where `near`.
    pub fn grown(gpu: &Gpu, volume: &VoxelVolume, grow: f64, fine: u32, near: bool) -> Result<Self> {
        let (window, tall) = window_of(volume);
        let slots_in = u64::from(window * window);
        let rows = u64::from(tall * 8);
        let storage = vk::BufferUsageFlags::STORAGE_BUFFER
            | vk::BufferUsageFlags::TRANSFER_DST
            | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        let make = |name: &str, size: u64, extra: vk::BufferUsageFlags| {
            gpu.create_buffer(&format!("voxel world {name}"), size.max(16), storage | extra, MemoryLocation::GpuOnly)
        };
        let none = vk::BufferUsageFlags::empty();
        let jobs = MAX_JOBS as u64;
        // A word for each layer of each slot, where its sector's entry is among the bricks' words.
        let table = make("table", slots_in * u64::from(layers_of(tall)) * 4, none)?;
        let (colours, forest, made, biomes) = forest_buffers(gpu, volume, true)?;
        let palette = palette_buffer(gpu, &colours, &[], &volume.finishes)?;
        let growth = growth_buffer(gpu, volume)?;
        let trees = make("trees", jobs * MAX_TREES * TREE_WORDS * 4, none)?;
        let tree_carried = make("tree carried", jobs * 64 * MOST_CARRIED as u64 * 4, none)?;
        let empty = make("empty sector", 25 * 4, none)?;
        let mut nothing = [0u32; 25];
        nothing[24] = u32::MAX;
        gpu.upload_buffer(&empty, 0, bytemuck::cast_slice(&nothing))?;
        let heights = make("heights", jobs * SIDE * SIDE * 4, none)?;
        let columns = make("columns", jobs * TOPS * TOPS * 4, none)?;
        let column_grounds = make("column grounds", jobs * TOPS * TOPS * 4, none)?;
        let grounds = make("grounds", jobs * SIDE * SIDE * 4, none)?;
        let laid = make("laid biomes", jobs * SIDE * SIDE * 4, none)?;
        let program = gpu_program_of(volume);
        let coarser = coarser_than(volume, fine);
        let (program, caves, spread, ring_grid) = program_buffers(gpu, program, coarser > 1)?;
        let room = room_of(
            program.as_ref().map(|(_, program)| program),
            &volume.trees,
            window * window,
            grow,
            coarser,
            layers_of(tall),
        );
        // The trees' plants' bricks and materials first, in pages no column is given.
        let (model_bricks, model_materials) =
            made.as_ref().map_or((&[][..], &[][..]), |made| (&made.bricks[..], &made.materials[..]));
        let reserved = [
            (model_bricks.len() as u64 * 4 / BRICK_BYTES).div_ceil(PAGE_BRICKS) as u32,
            (model_materials.len() as u64).div_ceil(MATERIAL_PAGE) as u32,
        ];
        let asked = room;
        // Where the GPU binds memory as the room fills, the room as large again as it may grow, with memory for a share
        // of it to start with; else all of it.
        let sparse = gpu.sparse;
        let room = match sparse {
            true => {
                let most = room_of(
                    program.as_ref().map(|(_, program)| program),
                    &volume.trees,
                    window * window,
                    grow * MOST_GROWN,
                    coarser,
                    layers_of(tall),
                );
                Room {
                    brick_pages: most.brick_pages.min((MOST_BRICK_PAGES as u32).saturating_sub(reserved[0])),
                    material_pages: most.material_pages.min((MOST_MATERIAL_PAGES as u32).saturating_sub(reserved[1])),
                }
            }
            false => room,
        };
        let bound = match sparse {
            true => [
                ((f64::from(room.brick_pages) / MOST_GROWN * START_SHARE) as u32).min(room.brick_pages),
                ((f64::from(room.material_pages) / MOST_GROWN * START_SHARE) as u32).min(room.material_pages),
            ],
            false => [room.brick_pages, room.material_pages],
        };
        let brick_bytes = |pages: u32| u64::from(reserved[0] + pages) * PAGE_BRICKS * BRICK_BYTES;
        let material_bytes = |pages: u32| u64::from(reserved[1] + pages) * MATERIAL_PAGE;
        let (bricks, materials) = match sparse {
            true => {
                let mut bricks =
                    gpu.create_sparse_buffer("voxel world bricks", brick_bytes(room.brick_pages), storage)?;
                let mut materials =
                    gpu.create_sparse_buffer("voxel world materials", material_bytes(room.material_pages), storage)?;
                gpu.bind_sparse(&mut bricks, "voxel world bricks", brick_bytes(bound[0]))?;
                gpu.bind_sparse(&mut materials, "voxel world materials", material_bytes(bound[1]))?;
                (bricks, materials)
            }
            false => (
                make("bricks", brick_bytes(room.brick_pages), none)?,
                make("materials", material_bytes(room.material_pages), none)?,
            ),
        };
        for (buffer, bytes) in [(&bricks, bytemuck::cast_slice(model_bricks)), (&materials, model_materials)] {
            for (i, piece) in bytes.chunks(64 << 20).enumerate() {
                gpu.upload_buffer(buffer, (i * (64 << 20)) as u64, piece)?;
            }
        }
        let models = match &made {
            Some(made) => {
                let usage = storage;
                let buffer = gpu.create_buffer(
                    "voxel world tree models",
                    made.words.len() as u64 * 4,
                    usage,
                    MemoryLocation::GpuOnly,
                )?;
                gpu.upload_buffer(&buffer, 0, bytemuck::cast_slice(&made.words))?;
                Some(buffer)
            }
            None => None,
        };
        let pages = make("pages", slots_in * SLOT_PAGES * 4, none)?;
        let material_pages = make("material pages", slots_in * SLOT_MATERIAL_PAGES * 4, none)?;
        let slot_counts = make("slot counts", slots_in * 4, none)?;
        // Every page with memory free at first: the bricks' pages, then, after room for all the bricks' pages, the
        // materials'.
        let free_pages = make("free pages", u64::from(room.brick_pages + room.material_pages) * 4, none)?;
        let free_bricks: Vec<u32> = (reserved[0]..reserved[0] + bound[0]).collect();
        let free_materials: Vec<u32> = (reserved[1]..reserved[1] + bound[1]).collect();
        gpu.upload_buffer(&free_pages, 0, bytemuck::cast_slice(&free_bricks))?;
        gpu.upload_buffer(&free_pages, u64::from(room.brick_pages) * 4, bytemuck::cast_slice(&free_materials))?;
        let pool = gpu.create_buffer("voxel world pool", POOL_WORDS as u64 * 4, storage, MemoryLocation::GpuToCpu)?;
        let mut words = [0u32; POOL_WORDS];
        words[..2].copy_from_slice(&bound);
        pool.write(0, &words);
        let staging = make("staging", jobs * JOB_MATERIALS, none)?;
        let placed = make("placed", jobs * JOB_BRICKS * 4, none)?;
        let held = make("held", slots_in * 8, none)?;
        let slots = make("slots", jobs * 64 * rows * 4, none)?;
        let loose = make("loose bricks", jobs * JOB_BRICKS * BRICK_BYTES, none)?;
        let counters = make(
            "counters",
            (jobs * COUNTERS + 8 + jobs + jobs * (2 * u64::from(MOST_TALL) + 1)) * 4,
            vk::BufferUsageFlags::INDIRECT_BUFFER,
        )?;
        let job_edits = make("job edits", jobs * MOST_COLUMN_EDITS * 4, none)?;
        // The candidate bricks, and after them those the coarse pass leaves.
        let candidates = make("candidates", 2 * jobs * 64 * candidate_rows(tall) * 4, none)?;
        let mut makes = Vec::new();
        for slot in 0..RECORDS {
            makes.push(gpu.create_buffer(
                &format!("voxel world make {slot}"),
                size_of::<GpuWorldMake>() as u64,
                vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
                MemoryLocation::CpuToGpu,
            )?);
        }
        // No slot holds a column yet: every layer of every slot holds nothing, and every slot holds no pages.
        gpu.immediate(|cmd| unsafe {
            gpu.device.cmd_fill_buffer(cmd, table.handle, 0, vk::WHOLE_SIZE, u32::MAX);
            gpu.device.cmd_fill_buffer(cmd, slot_counts.handle, 0, vk::WHOLE_SIZE, 0);
            gpu.device.cmd_fill_buffer(cmd, held.handle, 0, vk::WHOLE_SIZE, HELD_NONE as u32);
        })?;
        let mut endless = Self {
            from: volume.clone(),
            window,
            tall,
            table,
            bricks,
            materials,
            palette,
            empty,
            heights,
            columns,
            column_grounds,
            slots,
            loose,
            counters,
            candidates,
            grounds,
            laid,
            program,
            volume: caves,
            spread,
            ring_grid,
            forest,
            biomes,
            growth,
            trees,
            tree_carried,
            models,
            edits: VoxelEdits::default(),
            hold: if near { Hold::Undecided } else { Hold::All },
            near,
            prints_in: std::collections::HashMap::new(),
            changes: Arc::default(),
            edit_total: 0,
            felled_at: NO_TABLE,
            cuts_at: NO_TABLE,
            edit_buffer: None,
            written: Written::default(),
            job_edits,
            prints: Vec::new(),
            tables: std::collections::HashMap::new(),
            print_buffer: None,
            held_prints: std::collections::HashSet::new(),
            print_key: None,
            print_area: None,
            halved: held_prints::Halved::default(),
            ahead: None,
            base_colours: colours.len(),
            sways: vec![0; colours.len()],
            colours,
            room,
            asked,
            grow,
            bound,
            reserved,
            sparse,
            shorts_seen: 0,
            grows: 0,
            keep_free: false,
            last_resort: false,
            starved: false,
            made_bytes: 0,
            grow_pages: [0; 4],
            pages,
            material_pages,
            slot_counts,
            free_pages,
            pool,
            staging,
            placed,
            held,
            makes,
            made: vec![None; (window * window) as usize],
            placed_columns: vec![None; (window * window) as usize],
            jobs: Vec::new(),
            window_sector: [0; 3],
            corner: Vec3::ZERO,
            rivers: None,
            finds: None,
            waiting: false,
            left: 0,
            water: vec![ColumnWater::default(); (window * window) as usize],
            water_changes: 0,
            fine,
            settled: None,
            outer: None,
            placed_all: None,
            hole: None,
            keeping: None,
            keep_jobs: Vec::new(),
            put_back: Vec::new(),
            keeping_corner: None,
            retired_keeping: Vec::new(),
            next: Default::default(),
            kept_in: None,
            put_back_total: 0,
            baking: false,
        };
        endless.rivers = laid_rivers(gpu, volume, endless.program.is_some(), window, endless.forest.as_ref())?;
        endless.finds = laid_finds(gpu, volume, endless.program.as_ref(), window, endless.forest.as_ref())?;
        // No column is made yet, and no frame reads what the edits' buffers took the place of.
        for buffer in endless.set_edits(gpu, &volume.edits, &volume.changes)? {
            gpu.destroy_buffer(buffer);
        }
        Ok(endless)
    }

    /// Takes `edits` as what its columns are made with: those that differ
    /// from the edits it had, from the first that does, have the columns
    /// they reach made again. Gives back the buffers let go, where the
    /// edits outgrew theirs or printed prints it had none of.
    pub fn set_edits(
        &mut self,
        gpu: &Gpu,
        edits: &VoxelEdits,
        changes: &Arc<VoxelChanges>,
    ) -> Result<Vec<Buffer>> {
        // The stamps of the columns the edits reach change with them, so those are made again and kept afresh.
        let fine_voxel = 1.0 / self.fine.clamp(1, MOST_VOXELS_A_METRE) as f32;
        if let Some(keeping) = &mut self.keeping {
            keeping.stamps.set(edits, changes, fine_voxel);
        }
        let same_edits = self.edits == *edits;
        let same_changes = Arc::ptr_eq(&self.changes, changes) || self.changes == *changes;
        if same_edits && same_changes {
            (self.edits, self.changes) = (edits.clone(), changes.clone());
            return Ok(Vec::new());
        }
        let same = self.edits.alike(edits);
        let voxel = self.voxel();
        // The changes are in the finest ring's voxels: a coarser ring's are larger.
        let mut reached: Vec<(Vec3, Vec3)> =
            self.edits[same..].iter().chain(&edits[same..]).map(VoxelEdit::reach).collect();
        // The bricks whose voxels were set or let go.
        reached.extend(changes.changed_from(&self.changes).into_iter().map(|(low, high)| {
            (Vec3::from(low.map(|a| a as f32)) * fine_voxel, Vec3::from(high.map(|a| (a + 1) as f32)) * fine_voxel)
        }));
        // Columns whose grass was cut, or grew: only those columns, as nothing else changed in them.
        for (low, high) in changes.cuts_changed_from(&self.changes) {
            let sector = |a: i32| a as f32 * fine_voxel / (64.0 * voxel);
            let (low, high) = (low.map(sector), high.map(|a| sector(a + 1)));
            for z in low[1].floor() as i32..=high[1].floor() as i32 {
                for x in low[0].floor() as i32..=high[0].floor() as i32 {
                    let slot = self.slot_of([x, z]) as usize;
                    if self.made[slot] == Some([x, z]) {
                        self.made[slot] = None;
                    }
                }
            }
        }
        for (low, high) in reached {
            // The columns the edit reaches, with a voxel's border, are made again; and those the trees standing in it
            // reach, as they may grow no more, or grow again.
            let trees = self.forest.as_ref().map_or(0.0, |(_, _, reach)| reach + 1.5 + trees::CELL);
            let low = ((low - trees) / voxel - 1.0) / 64.0;
            let high = ((high + trees) / voxel + 1.0) / 64.0;
            for z in low.z.floor() as i32..=high.z.floor() as i32 {
                for x in low.x.floor() as i32..=high.x.floor() as i32 {
                    let slot = self.slot_of([x, z]) as usize;
                    if self.made[slot] == Some([x, z]) {
                        self.made[slot] = None;
                    }
                }
            }
        }
        self.changes = changes.clone();
        if self.hold != Hold::All {
            return self.set_held_edits(gpu, edits, same, same_changes);
        }
        // Edits only added after the last, as a brush adds them, are written alone where there is room for them.
        if same == self.edits.len() && same_changes {
            if let Some(gone) = self.add_edits(gpu, &edits[same..])? {
                self.edits = edits.clone();
                return Ok(gone);
            }
        }
        let gone = self.write_edits(gpu, edits)?;
        self.edits = edits.clone();
        self.count_prints();
        Ok(gone)
    }

    /// [`Endless::set_edits`] for a ring that holds only some of its edits:
    /// the colours of every edit placed in the palette all the same, in
    /// order, as a bake read back finds its colours where the editor placed
    /// them; the edits held from the first that differs (`same`) on let go,
    /// as the columns they reach are made again and ask for them anew; and
    /// what the GPU holds written again only where it changed.
    fn set_held_edits(
        &mut self,
        gpu: &Gpu,
        edits: &VoxelEdits,
        same: usize,
        same_changes: bool,
    ) -> Result<Vec<Buffer>> {
        let colours_before = self.colours.len();
        self.place_tables(&edits[same..]);
        let added = same == self.edits.len();
        let mut let_go = false;
        if let Hold::Near(held) = &mut self.hold {
            let before = held.len();
            held.retain(|&e| e < same);
            let_go = held.len() != before;
        }
        self.edits = edits.clone();
        match added {
            true => self.count_prints_of(&edits[same..]),
            false => self.count_prints(),
        }
        let mut gone = Vec::new();
        if !same_changes || let_go {
            gone = self.write_held(gpu)?;
        } else if self.colours.len() != colours_before {
            gone.push(std::mem::replace(
                &mut self.palette,
                palette_buffer(gpu, &self.colours, &self.sways, &self.from.finishes)?,
            ));
        }
        Ok(gone)
    }

    /// Places the colours of `edits`' prints and tinted fills in the
    /// palette, in order, where they are not yet, as writing them would.
    fn place_tables(&mut self, edits: &[VoxelEdit]) {
        for edit in edits {
            if let Some(tinted) = tinted_of(edit)
                && !self.tables.contains_key(&tinted)
            {
                self.table(&tinted, edit.print().map(|printed| &*printed.print));
            }
        }
    }

    /// Writes the edits the GPU holds: all of them, or those its columns
    /// made from edits needed. Gives back the buffers let go.
    fn write_held(&mut self, gpu: &Gpu) -> Result<Vec<Buffer>> {
        let held: Vec<VoxelEdit> = match &self.hold {
            Hold::All => {
                let edits = self.edits.clone();
                return self.write_edits(gpu, &edits);
            }
            Hold::Undecided => Vec::new(),
            Hold::Near(held) => held.iter().map(|&e| self.edits[e].clone()).collect(),
        };
        self.write_edits(gpu, &held)
    }

    /// Readies the edits the GPU holds for this frame's columns, before they
    /// are recorded: a ring that holds only some decides first, once it
    /// knows where its columns are kept, to hold only those its columns
    /// need where its ring was baked, else all; then takes in the edits
    /// that reach each column it makes from edits this frame, which a game
    /// reading a bake does only where players changed the ground or the
    /// bake has no column; and holds the prints those columns need
    /// ([`Endless::ready_prints`]). `idle` is waited for before anything the
    /// GPU may still read is written. Gives back the buffers let go.
    pub fn ready_edits(&mut self, gpu: &Gpu, idle: impl FnOnce() -> Result<()>) -> Result<Vec<Buffer>> {
        let mut idle = Some(idle);
        let mut wait = || idle.take().map_or(Ok(()), |idle| idle());
        let mut gone = self.ready_held_edits(gpu, &mut wait)?;
        // After the edits, whose prints are then among those it has.
        let _prints = voxear_core::profile_marker!("Prints").scope();
        gone.extend(self.ready_prints(gpu, &mut wait)?);
        Ok(gone)
    }

    fn ready_held_edits(&mut self, gpu: &Gpu, idle: impl FnOnce() -> Result<()>) -> Result<Vec<Buffer>> {
        let made = self.jobs.len() - self.put_back.len();
        if self.hold == Hold::Undecided {
            if self.keeping_corner.is_none() && made == 0 {
                return Ok(Vec::new());
            }
            let baked = self.keeping.as_ref().is_some_and(kept::Keeping::baked);
            self.hold = if baked { Hold::Near(Vec::new()) } else { Hold::All };
            if self.hold == Hold::All {
                idle()?;
                return self.write_held(gpu);
            }
        }
        let Hold::Near(held) = &self.hold else { return Ok(Vec::new()) };
        if made == 0 || self.edits.is_empty() {
            return Ok(Vec::new());
        }
        // As far round each column as the GPU looks for the edits that reach it (`voxelWorldEdits`): the reach of the
        // trees standing round it, and a voxel or two.
        let index = edit_index::index_of(&self.edits);
        let metres = sector_metres(&self.from);
        let trees = self.forest.as_ref().map_or(0.0, |(_, _, reach)| reach + 1.5 + trees::CELL);
        let border = trees + 2.0 * self.voxel();
        let mut wanted = Vec::new();
        for &(column, _) in &self.jobs[..made] {
            let low = Vec3::new(column[0] as f32 * metres - border, f32::MIN, column[1] as f32 * metres - border);
            let high = Vec3::new(low.x + metres + 2.0 * border, f32::MAX, low.z + metres + 2.0 * border);
            wanted.extend(index.near(low, high).into_iter().filter(|e| held.binary_search(e).is_err()));
        }
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let mut held = held.clone();
        held.extend(wanted);
        held.sort_unstable();
        held.dedup();
        tracing::debug!("endless ring of {} m voxels holds {} of {} edits", self.voxel(), held.len(), self.edits.len());
        self.hold = match held.len() * MOST_HELD_SHARE > self.edits.len() {
            true => Hold::All,
            false => Hold::Near(held),
        };
        idle()?;
        self.write_held(gpu)
    }

    fn voxel(&self) -> f32 {
        self.from.voxel_metres()
    }

    /// Whether `edits` and `changes` differ from those its columns are made
    /// with, which [`Endless::set_edits`] would then write.
    pub fn edits_differ(&self, edits: &VoxelEdits, changes: &Arc<VoxelChanges>) -> bool {
        let same_edits = self.edits == *edits;
        let same_changes = Arc::ptr_eq(&self.changes, changes) || self.changes == *changes;
        !(same_edits && same_changes)
    }

    /// Counts the prints among its edits that reach each column.
    fn count_prints(&mut self) {
        self.prints_in.clear();
        let edits = self.edits.clone();
        self.count_prints_of(&edits);
    }

    /// Adds the prints among `edits` to those that reach each column.
    fn count_prints_of(&mut self, edits: &[VoxelEdit]) {
        let metres = sector_metres(&self.from);
        for edit in edits.iter().filter(|edit| edit.print().is_some()) {
            let (low, high) = edit.reach();
            let (low, high) = ((low / metres).floor(), (high / metres).floor());
            for z in low.z as i32..=high.z as i32 {
                for x in low.x as i32..=high.x as i32 {
                    *self.prints_in.entry([x, z]).or_default() += 1;
                }
            }
        }
    }

    /// What column `column` costs to make in play, in plain columns, where
    /// a frame makes `more` times as many: its prints take no more of the
    /// frame for that.
    /// Whether it is a ring round the finest, of larger voxels.
    fn ring(&self) -> bool {
        coarser_than(&self.from, self.fine) > 1
    }

    /// Writes `edits` for the GPU: the prints they print that it has none of
    /// yet taken in, the colours they are printed or tinted in added to the
    /// palette, and their words, outlines and colour tables. Gives back the
    /// buffers let go.
    fn write_edits(&mut self, gpu: &Gpu, edits: &[VoxelEdit]) -> Result<Vec<Buffer>> {
        let mut gone = self.add_prints(gpu, edits, true)?;
        let voxel = self.voxel();
        let colours_before = self.colours.len();
        let changes = self.changes.clone();
        // The voxels set one at a time are in the finest ring's voxels: a coarser ring leaves them out, as too small
        // to see from as far as it draws.
        let coarser = self.ring();
        let bricks = if coarser { 0 } else { changes.bricks().count() };
        // Room for more edits after these, which edits only added fill without the rest moving (`add_edits`): none
        // reaches anything until then.
        let room = edits.len() + (edits.len() / 16).max(EDIT_SPARE);
        let mut words = vec![0u32; (room + bricks) * EDIT_WORDS];
        for spare in edits.len()..room {
            words[spare * EDIT_WORDS..][..EDIT_WORDS].copy_from_slice(&NO_EDIT);
        }
        // Each colour table once, however many edits share it.
        let mut placed: std::collections::HashMap<Tinted, u32> = std::collections::HashMap::new();
        for (i, edit) in edits.iter().enumerate() {
            let (mut edit_words, points) = self.edit_words(edit, voxel);
            if matches!(edit.shape, VoxelShape::Area { .. } | VoxelShape::Cover { .. }) {
                edit_words[29] = words.len() as u32;
                edit_words[30] = (points.len() / 2) as u32;
                words.extend(points);
            }
            if let Some(tinted) = tinted_of(edit) {
                let at = match placed.get(&tinted) {
                    Some(&at) => at,
                    None => {
                        let table = self.table(&tinted, edit.print().map(|printed| &*printed.print));
                        let at = words.len() as u32;
                        words.extend_from_slice(&table);
                        placed.insert(tinted, at);
                        at
                    }
                };
                edit_words[21] = at;
            }
            words[i * EDIT_WORDS..][..EDIT_WORDS].copy_from_slice(&edit_words);
        }
        // The voxels set one at a time over them all, an edit a brick: their kinds first, each its fill and its colour
        // table where it is tinted.
        let kinds_at = words.len() as u32;
        let kinds: Vec<(u32, Option<Tinted>)> = changes
            .kinds()
            .iter()
            .map(|kind| match kind.water_shade() {
                // Water: how deep it lies as a shade, over its fill, and no colour table.
                Some(shade) => (kind.material as u32 + 1 | u32::from(shade) << 8, None),
                None => (kind.material as u32 + 1, kind.tint.map(|tint| Tinted::Fill(kind.material, tint))),
            })
            .collect();
        words.extend(std::iter::repeat_n(0, kinds.len() * 2));
        for (k, (fill, tinted)) in kinds.into_iter().enumerate() {
            words[kinds_at as usize + k * 2] = fill;
            if let Some(tinted) = tinted {
                let at = match placed.get(&tinted) {
                    Some(&at) => at,
                    None => {
                        let table = self.table(&tinted, None);
                        let at = words.len() as u32;
                        words.extend_from_slice(&table);
                        placed.insert(tinted, at);
                        at
                    }
                };
                words[kinds_at as usize + k * 2 + 1] = at;
            }
        }
        for (i, (brick, changed)) in changes.bricks().take(bricks).enumerate() {
            let low = Vec3::from(brick.map(|a| (a * 8) as f32));
            let mut edit_words = [0u32; EDIT_WORDS];
            let middle = low + 4.0;
            edit_words[..4].copy_from_slice(&[middle.x.to_bits(), middle.y.to_bits(), middle.z.to_bits(), 8f32.to_bits()]);
            edit_words[4] = EDIT_VOXELS;
            for (k, v) in [low.x, low.y, low.z, low.x + 8.0, low.y + 8.0, low.z + 8.0].into_iter().enumerate() {
                edit_words[6 + k] = v.to_bits();
            }
            edit_words[21] = kinds_at;
            for (k, a) in brick.iter().enumerate() {
                edit_words[22 + k] = (a * 8) as u32;
            }
            edit_words[29] = words.len() as u32;
            words.extend(changed.set.iter().flat_map(|&word| [word as u32, (word >> 32) as u32]));
            words.extend(changed.codes.chunks(4).map(|four| u32::from_le_bytes([four[0], four[1], four[2], four[3]])));
            words[(room + i) * EDIT_WORDS..][..EDIT_WORDS].copy_from_slice(&edit_words);
        }
        self.edit_total = (room + bricks) as u32;
        (self.felled_at, self.cuts_at) = (NO_TABLE, NO_TABLE);
        if changes.all_felled().next().is_some() {
            self.felled_at = words.len() as u32;
            words.extend(felled_table(&changes));
        }
        if changes.cuts().next().is_some() {
            self.cuts_at = words.len() as u32;
            words.extend(cuts_table(&changes));
        }
        if self.colours.len() != colours_before {
            gone.push(std::mem::replace(
                &mut self.palette,
                palette_buffer(gpu, &self.colours, &self.sways, &self.from.finishes)?,
            ));
        }
        let bytes = (words.len() as u64 * 4).max(16);
        if self.edit_buffer.as_ref().is_none_or(|buffer| buffer.size < bytes) {
            // Room for half as many again, so a script carving a tunnel grows it seldom.
            let room = bytes + bytes / 2;
            let usage = vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
            let buffer = gpu.create_buffer("voxel world edits", room, usage, MemoryLocation::GpuOnly)?;
            gone.extend(self.edit_buffer.replace(buffer));
        }
        if let Some(buffer) = &self.edit_buffer {
            for (i, piece) in bytemuck::cast_slice::<u32, u8>(&words).chunks(64 << 20).enumerate() {
                gpu.upload_buffer(buffer, (i * (64 << 20)) as u64, piece)?;
            }
        }
        self.written = Written { words, room, edits: edits.len(), placed };
        Ok(gone)
    }

    /// Writes `added`, edits added after those it has, into the room left
    /// after them, their outlines and new colour tables after all the
    /// words, and uploads only those words: gives back the buffers let go,
    /// or `None` where there is no room for them, so all are written again.
    fn add_edits(&mut self, gpu: &Gpu, added: &[VoxelEdit]) -> Result<Option<Vec<Buffer>>> {
        let first = self.written.edits;
        if first != self.edits.len() || first + added.len() > self.written.room || self.edit_buffer.is_none() {
            return Ok(None);
        }
        let mut gone = self.add_prints(gpu, added, false)?;
        let voxel = self.voxel();
        let colours_before = self.colours.len();
        let tail = self.written.words.len();
        for (k, edit) in added.iter().enumerate() {
            let (mut edit_words, points) = self.edit_words(edit, voxel);
            if matches!(edit.shape, VoxelShape::Area { .. } | VoxelShape::Cover { .. }) {
                edit_words[29] = self.written.words.len() as u32;
                edit_words[30] = (points.len() / 2) as u32;
                self.written.words.extend(points);
            }
            if let Some(tinted) = tinted_of(edit) {
                let at = match self.written.placed.get(&tinted) {
                    Some(&at) => at,
                    None => {
                        let table = self.table(&tinted, edit.print().map(|printed| &*printed.print));
                        let at = self.written.words.len() as u32;
                        self.written.words.extend_from_slice(&table);
                        self.written.placed.insert(tinted, at);
                        at
                    }
                };
                edit_words[21] = at;
            }
            self.written.words[(first + k) * EDIT_WORDS..][..EDIT_WORDS].copy_from_slice(&edit_words);
        }
        let buffer = self.edit_buffer.as_ref().expect("looked at above");
        if self.written.words.len() as u64 * 4 > buffer.size {
            // No room for the outlines and tables: all written again into a larger buffer.
            self.written.words.truncate(tail);
            self.written.edits = usize::MAX;
            gone.extend(self.write_edits(gpu, &self.edits.iter().chain(added).cloned().collect::<Vec<_>>())?);
            self.count_prints_of(added);
            return Ok(Some(gone));
        }
        let words: &[u8] = bytemuck::cast_slice(&self.written.words);
        gpu.upload_buffer(
            buffer,
            (first * EDIT_WORDS * 4) as u64,
            &words[first * EDIT_WORDS * 4..(first + added.len()) * EDIT_WORDS * 4],
        )?;
        if self.written.words.len() > tail {
            gpu.upload_buffer(buffer, tail as u64 * 4, &words[tail * 4..])?;
        }
        if self.colours.len() != colours_before {
            gone.push(std::mem::replace(
                &mut self.palette,
                palette_buffer(gpu, &self.colours, &self.sways, &self.from.finishes)?,
            ));
        }
        self.written.edits = first + added.len();
        self.count_prints_of(added);
        Ok(Some(gone))
    }

    /// The places in the palette a print's colours or a tinted fill's take
    /// (`editColour` and `editTinted` in `shaders/voxel_world.slang`): for a
    /// print, its palette's colours in their tint; for a fill, every colour
    /// of the ground and the pavings, those of its own ground or paving in
    /// its tint. Added to the palette where they are new, the nearest it has
    /// where it is full. `print` is the print a print's table is of, where
    /// it is not among those the GPU holds.
    fn table(&mut self, tinted: &Tinted, print: Option<&VoxelPrint>) -> Vec<u32> {
        if let Some(table) = self.tables.get(tinted) {
            return table.clone();
        }
        let table: Vec<u32> = match *tinted {
            Tinted::Print(id, tint) => {
                let print = print
                    .filter(|print| print.id == id)
                    .or_else(|| self.prints.iter().find(|print| print.id == id).map(|print| &**print));
                // Its colours with their kinds, glass, lights and foliage as its settings say, a place for each step
                // its foliage sways at.
                let (palette, swaying): (Vec<[u8; 4]>, Vec<u8>) =
                    print.map(|print| (0..print.places()).map(|i| print.volume_place(i)).unzip()).unwrap_or_default();
                let shades: Vec<[u8; 4]> = match tint {
                    Some(tint) => tinted_colours(&palette, tint),
                    None => palette,
                };
                place_table(&mut self.colours, &mut self.sways, &shades, &swaying)
            }
            Tinted::Fill(material, tint) => {
                let own = places_of(material);
                let base: Vec<[u8; 4]> = self.colours[..BASE_COLOURS].to_vec();
                let shades = tinted_colours(&own.iter().map(|&at| base[at]).collect::<Vec<_>>(), tint);
                let placed = place_table(&mut self.colours, &mut self.sways, &shades, &[]);
                (0..BASE_COLOURS)
                    .map(|at| match own.iter().position(|&o| o == at) {
                        Some(k) => placed[k],
                        None => at as u32,
                    })
                    .collect()
            }
        };
        self.tables.insert(tinted.clone(), table.clone());
        table
    }

    /// An edit as the GPU reads it (`EDIT_WORDS` in `shaders/voxel_world.slang`),
    /// but for where its outline and colour table are: where it is and how
    /// far a ball round there reaches, its kind, fill and marks, and the box
    /// it reaches, in the world's voxels; then its shape in whole numbers,
    /// as the CPU works it out ([`edit::Fixed`]).
    fn edit_words(&self, edit: &VoxelEdit, voxel: f32) -> ([u32; EDIT_WORDS], Vec<u32>) {
        let mut words = [0u32; EDIT_WORDS];
        let (low, high) = edit.reach();
        let (low, high) = (low / voxel, high / voxel);
        let at = edit.at() / voxel;
        let fill = edit.fill.map_or(0, |material| material as u32 + 1);
        let corner = |i: usize| Vec3::new([low.x, high.x][i & 1], [low.y, high.y][i >> 1 & 1], [low.z, high.z][i >> 2]);
        let mut radius = (0..8).map(|i| corner(i).distance(at)).fold(0.0, f32::max) + 1.0;
        // A print in the ring's own voxels: its print as many voxels a metre as the ring's.
        let fixed = edit::Fixed::of_halved(edit, voxel, self.halvings());
        let whole = |v: i64| v as i32 as u32;
        let mut put = |at: usize, values: &[i64]| {
            for (k, &v) in values.iter().enumerate() {
                words[at + k] = whole(v);
            }
        };
        for (i, row) in fixed.back.iter().enumerate() {
            put(12 + i * 3, row);
        }
        put(22, &fixed.at);
        let kind = match &edit.shape {
            VoxelShape::Ball { radius: r, .. } => {
                radius = r / voxel + 1.0;
                put(25, &[fixed.size[0]]);
                EDIT_BALL
            }
            VoxelShape::Box { .. } | VoxelShape::Ramp { .. } => {
                put(25, &fixed.size);
                put(28, &[fixed.clear]);
                if matches!(edit.shape, VoxelShape::Ramp { .. }) { EDIT_RAMP } else { EDIT_BOX }
            }
            VoxelShape::Area { .. } => {
                put(25, &[fixed.low, fixed.high]);
                put(28, &[fixed.clear]);
                EDIT_AREA
            }
            VoxelShape::Cover { .. } => {
                words[18] = fixed.cover[0] as u32;
                words[19] = fixed.cover[1] as u32;
                // Reaching all the way up and down: the box alone says where.
                radius = 1.0e30;
                EDIT_COVER
            }
            VoxelShape::Print(printed) => {
                let index = self.prints.iter().position(|print| print.id == printed.print.id).unwrap_or(0);
                put(25, &[index as i64, fixed.per_metre[0], fixed.per_metre[1]]);
                put(29, &fixed.origin);
                EDIT_PRINT
            }
        };
        let marks = match edit.print() {
            Some(printed) => {
                (if printed.fit { EDIT_FIT } else { 0 }) | (if fixed.widened { EDIT_WIDENED } else { 0 })
            }
            None => 0,
        };
        words[..4].copy_from_slice(&[at.x.to_bits(), at.y.to_bits(), at.z.to_bits(), radius.to_bits()]);
        words[4] = kind | fill << 8 | marks;
        for (i, v) in [low.x, low.y, low.z, high.x, high.y, high.z].into_iter().enumerate() {
            words[6 + i] = v.to_bits();
        }
        let points = fixed.points.iter().flat_map(|p| [whole(p[0]), whole(p[1])]).collect();
        (words, points)
    }

    /// Takes in the prints `edits` print that it has none of yet, and holds
    /// the voxels of those whose edits reach its print area: those of
    /// `edits` alone where `all` of its edits are `edits`, else those it
    /// held already too. Gives back the buffer let go.
    fn add_prints(&mut self, gpu: &Gpu, edits: &[VoxelEdit], all: bool) -> Result<Vec<Buffer>> {
        for printed in edits.iter().filter_map(VoxelEdit::print) {
            if self.prints.iter().any(|print| print.id == printed.print.id) {
                continue;
            }
            self.prints.push(printed.print.clone());
        }
        let mut held = self.prints_near(self.print_area, edits);
        if !all {
            held.extend(self.held_prints.iter().copied());
        }
        self.hold_prints(gpu, held)
    }

    /// How many times this ring halves its prints ([`VoxelPrint::coarser`]):
    /// once for each time its voxels are twice the size of the finest ring's.
    fn halvings(&self) -> u32 {
        coarser_than(&self.from, self.fine).trailing_zeros()
    }

    /// The prints whose edits among `edits` reach `area`, with the border
    /// round each column the GPU looks for edits in.
    fn prints_near(&self, area: Option<[i32; 4]>, edits: &[VoxelEdit]) -> std::collections::HashSet<u64> {
        area.map_or_else(Default::default, |area| held_prints::prints_within(self.print_bounds(area), edits))
    }

    /// Where edits reach `area` in metres, with the border round each
    /// column the GPU looks for edits in.
    fn print_bounds(&self, [x0, z0, x1, z1]: [i32; 4]) -> held_prints::Bounds {
        let metres = sector_metres(&self.from);
        let trees = self.forest.as_ref().map_or(0.0, |(_, _, reach)| reach + 1.5 + trees::CELL);
        let border = trees + 2.0 * self.voxel();
        ([x0, z0].map(|a| a as f32 * metres - border), [x1, z1].map(|a| a as f32 * metres + border))
    }

    /// Writes its prints for the GPU again where `held`, the prints whose
    /// voxels it holds, or the prints, changed. Every ring of a volume that
    /// holds the same prints in the same order shares one buffer of them.
    /// Gives back the buffer let go.
    fn hold_prints(&mut self, gpu: &Gpu, mut held: std::collections::HashSet<u64>) -> Result<Vec<Buffer>> {
        if self.prints.is_empty() {
            return Ok(Vec::new());
        }
        held_prints::known(&self.prints, &mut held);
        let key = held_prints::prints_key(self.halvings(), &self.prints, &held);
        if self.print_key == Some(key) {
            return Ok(Vec::new());
        }
        let (prints, halvings, halved) = (&self.prints, self.halvings(), &self.halved);
        let buffer = shared(gpu, key, || {
            let halving = voxear_core::profile_marker!("Halve").scope();
            let ring = held_prints::ring_prints(prints, &held, halvings, halved);
            drop(halving);
            let wording = voxear_core::profile_marker!("Words").scope();
            let words = held_prints::prints_words(&ring);
            drop(wording);
            let _uploading = voxear_core::profile_marker!("Upload").scope();
            let usage = vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
            let buffer =
                gpu.create_buffer("voxel world prints", words.len() as u64 * 4, usage, MemoryLocation::GpuOnly)?;
            for (i, piece) in bytemuck::cast_slice::<u32, u8>(&words).chunks(64 << 20).enumerate() {
                gpu.upload_buffer(&buffer, (i * (64 << 20)) as u64, piece)?;
            }
            Ok(buffer)
        })?;
        tracing::debug!(
            "endless ring of {} m voxels holds {} of {} prints, {} MB",
            self.voxel(),
            held.len(),
            self.prints.len(),
            buffer.size >> 20
        );
        self.held_prints = held;
        self.print_key = Some(key);
        Ok(self.print_buffer.replace(buffer).and_then(Shared::release).into_iter().collect())
    }

    /// Its print area round its window, half a window further each way.
    fn area_round_window(&self) -> [i32; 4] {
        let (w, margin) = (self.window as i32, (self.window / 2) as i32);
        let [x, _, z] = self.window_sector;
        [x - margin, z - margin, x + w + margin, z + w + margin]
    }

    /// Makes the prints it will hold once its window has moved on before it
    /// needs them, off the frame: once its window, a quarter window further
    /// each way, is no longer inside its print area, those for an area round
    /// where the window is now are found, made and written on a thread of
    /// their own, and taken in (copied by this frame's commands, while a
    /// batch is open) once written, where its edits and prints are as they
    /// were and its window is still inside that area. Gives back the
    /// buffers let go.
    pub fn prints_ahead(&mut self, gpu: &Arc<Gpu>) -> Result<Vec<Buffer>> {
        let Some(area) = self.print_area.filter(|_| !self.prints.is_empty()) else { return Ok(Vec::new()) };
        let inside = |area: [i32; 4], by: i32| {
            let [x, _, z] = self.window_sector;
            let w = self.window as i32;
            x - by >= area[0] && z - by >= area[1] && x + w + by <= area[2] && z + w + by <= area[3]
        };
        let Some(ahead) = &self.ahead else {
            if inside(area, (self.window / 4) as i32) {
                return Ok(Vec::new());
            }
            let _starting = voxear_core::profile_marker!("Ahead").scope();
            let next = self.area_round_window();
            let job = held_prints::Job {
                bounds: self.print_bounds(next),
                edits: self.edits.clone(),
                prints: self.prints.clone(),
                halvings: self.halvings(),
                halved: self.halved.clone(),
                key_now: self.print_key,
            };
            self.ahead = Some(held_prints::Ahead::start(gpu.clone(), next, job)?);
            return Ok(Vec::new());
        };
        if !ahead.done() {
            return Ok(Vec::new());
        }
        let _taking = voxear_core::profile_marker!("Take In").scope();
        let ahead = self.ahead.take().expect("looked at above");
        let (next, edits, prints) = (ahead.area, ahead.edits, ahead.prints);
        let made = ahead.made()?;
        // Made from edits or prints since changed, or for where the window no longer is, it is let go.
        if edits != self.edits.mark() || prints != self.prints.len() || !inside(next, 0) {
            return Ok(made.staged.map(|(staged, _)| staged).into_iter().collect());
        }
        self.print_area = Some(next);
        let Some((staged, bytes)) = made.staged else {
            self.held_prints = made.held;
            return Ok(Vec::new());
        };
        let mut staged = Some(staged);
        let buffer = shared(gpu, made.key, || held_prints::copied_in(gpu, staged.take().expect("made once"), bytes))?;
        tracing::debug!(
            "endless ring of {} m voxels holds {} of {} prints, {} MB, made ahead",
            self.voxel(),
            made.held.len(),
            self.prints.len(),
            buffer.size >> 20
        );
        self.held_prints = made.held;
        self.print_key = Some(made.key);
        let mut gone: Vec<Buffer> = staged.into_iter().collect();
        gone.extend(self.print_buffer.replace(buffer).and_then(Shared::release));
        Ok(gone)
    }

    /// Whether prints made ahead are ready to be taken in
    /// ([`Endless::prints_ahead`]), which copies them with a frame's
    /// commands.
    pub fn prints_made(&self) -> bool {
        self.ahead.as_ref().is_some_and(held_prints::Ahead::done)
    }

    /// Holds the voxels of the prints this frame's columns need, before they
    /// are recorded: where a column made is outside its print area, the
    /// area is moved round its window, half a window further each way, and
    /// the prints whose edits reach it are held in place of the others.
    /// `idle` is waited for before the prints the GPU may still read are
    /// let go. Gives back the buffers let go.
    pub fn ready_prints(&mut self, gpu: &Gpu, idle: impl FnOnce() -> Result<()>) -> Result<Vec<Buffer>> {
        let made = &self.jobs[..self.jobs.len() - self.put_back.len()];
        let inside =
            |area: [i32; 4], c: [i32; 2]| c[0] >= area[0] && c[1] >= area[1] && c[0] < area[2] && c[1] < area[3];
        if made.iter().all(|&(column, _)| self.print_area.is_some_and(|area| inside(area, column))) {
            return Ok(Vec::new());
        }
        let mut area = self.area_round_window();
        for &(c, _) in made {
            area = [area[0].min(c[0]), area[1].min(c[1]), area[2].max(c[0] + 1), area[3].max(c[1] + 1)];
        }
        self.print_area = Some(area);
        // What was being made ahead is for another area.
        let mut gone: Vec<Buffer> = self.ahead.take().into_iter().flat_map(held_prints::Ahead::into_buffers).collect();
        let held = self.prints_near(self.print_area, &self.edits);
        if self.prints.is_empty() {
            return Ok(gone);
        }
        let _idling = voxear_core::profile_marker!("Idle").scope();
        idle()?;
        drop(_idling);
        gone.extend(self.hold_prints(gpu, held)?);
        Ok(gone)
    }

    /// Its palette made again with `finishes`, its voxels as they are:
    /// gives back the palette let go.
    pub fn set_finishes(&mut self, gpu: &Gpu, finishes: &[super::VoxelFinish]) -> Result<Vec<Buffer>> {
        self.from.finishes = finishes.to_vec();
        Ok(vec![std::mem::replace(&mut self.palette, palette_buffer(gpu, &self.colours, &self.sways, finishes)?)])
    }

    /// Makes `volume`'s ground in the buffers it has, where they fit it: its
    /// generator's program's buffers made again and every column made over,
    /// each slot showing what it held until then. Gives back the buffers let
    /// go, or `None` where `volume` needs buffers of other sizes, as a
    /// further reach does. Dragging a field of the volume in the Inspector
    /// makes its ground again each frame, without its hundreds of megabytes
    /// made again too.
    pub fn refit(&mut self, gpu: &Gpu, volume: &VoxelVolume) -> Result<Option<Vec<Buffer>>> {
        if window_of(volume) != (self.window, self.tall) {
            return Ok(None);
        }
        let program = gpu_program_of(volume);
        let coarser = coarser_than(volume, self.fine);
        let layers = layers_of(self.tall);
        let asked = room_of(program.as_ref(), &volume.trees, self.window * self.window, self.grow, coarser, layers);
        if asked != self.asked {
            return Ok(None);
        }
        // Other plants make other voxels at the start of the room.
        if plants_of(volume) != plants_of(&self.from) {
            return Ok(None);
        }
        let (program, caves, spread, ring_grid) = program_buffers(gpu, program, coarser > 1)?;
        let (colours, forest, _, biomes) = forest_buffers(gpu, volume, false)?;
        // The prints' and tints' colours placed again after the ground's and the trees', with every column made over.
        self.base_colours = colours.len();
        self.sways = vec![0; colours.len()];
        self.colours = colours;
        self.tables.clear();
        if self.hold != Hold::All {
            let edits = self.edits.clone();
            self.place_tables(&edits);
        }
        let mut gone_edits = self.write_held(gpu)?;
        let palette = palette_buffer(gpu, &self.colours, &self.sways, &volume.finishes)?;
        let mut gone: Vec<Buffer> = std::mem::replace(&mut self.program, program)
            .and_then(|(buffer, _)| buffer.release())
            .into_iter()
            .collect();
        gone.append(&mut gone_edits);
        gone.extend(
            std::mem::replace(&mut self.volume, caves)
                .into_iter()
                .flat_map(|(words, carried)| words.release().into_iter().chain([carried])),
        );
        gone.extend(std::mem::replace(&mut self.spread, spread));
        gone.extend(std::mem::replace(&mut self.ring_grid, ring_grid));
        gone.push(std::mem::replace(&mut self.palette, palette));
        gone.push(std::mem::replace(&mut self.growth, growth_buffer(gpu, volume)?));
        gone.extend(std::mem::replace(&mut self.forest, forest).map(|(buffer, _, _)| buffer));
        gone.extend(std::mem::replace(&mut self.biomes, biomes).and_then(Shared::release));
        let laid = laid_rivers(gpu, volume, self.program.is_some(), self.window, self.forest.as_ref())?;
        gone.extend(std::mem::replace(&mut self.rivers, laid).map(|rivers| rivers.table));
        let laid = laid_finds(gpu, volume, self.program.as_ref(), self.window, self.forest.as_ref())?;
        gone.extend(std::mem::replace(&mut self.finds, laid).map(|finds| finds.table));
        self.from = volume.clone();
        // Its ground is another: its columns are kept by another hash.
        if let Some(corner) = self.keeping_corner {
            self.keep_from(corner);
        }
        self.made.iter_mut().for_each(|made| *made = None);
        self.water.iter_mut().for_each(|water| *water = ColumnWater::default());
        self.water_changes += 1;
        Ok(Some(gone))
    }

    /// Its size on the GPU, in bytes, but for what it shares with its
    /// volume's other rings ([`Endless::shared_bytes`]).
    pub fn bytes(&self) -> u64 {
        [
            &self.table,
            &self.bricks,
            &self.materials,
            &self.heights,
            &self.columns,
            &self.column_grounds,
            &self.slots,
            &self.loose,
            &self.grounds,
            &self.laid,
            &self.pages,
            &self.material_pages,
            &self.staging,
            &self.placed,
            &self.held,
        ]
        .iter()
        .map(|buffer| buffer.held())
        .sum::<u64>()
            + self.models.as_ref().map_or(0, |models| models.size)
    }

    /// What it may share with the other rings of its volume, its prints'
    /// voxels: where they are on the GPU and their size in bytes. Rings
    /// that hold only the prints their columns need hold others.
    pub fn shared_bytes(&self) -> Option<(u64, u64)> {
        self.print_buffer.as_ref().map(|prints| (prints.address, prints.size))
    }

    /// How many of its edits the GPU holds, of how many: all of them, or
    /// only those the columns it made from edits needed.
    pub fn edits_held(&self) -> (usize, usize) {
        let held = match &self.hold {
            Hold::All => self.edits.len(),
            Hold::Undecided => 0,
            Hold::Near(held) => held.len(),
        };
        (held, self.edits.len())
    }

    /// Moves the window round `camera`, the volume's corner at `corner`: its
    /// rivers' and finds' windows with it, and its water laid again where the
    /// volume moved.
    pub fn move_to(&mut self, corner: Vec3, camera: Vec3) {
        let moved = self.corner != corner;
        self.corner = corner;
        let metres = sector_metres(&self.from);
        let at = ((camera - corner) / metres).floor();
        let half = (self.window / 2) as i32;
        self.window_sector = [at.x as i32 - half, 0, at.z as i32 - half];
        if let Some(rivers) = &mut self.rivers {
            let least = [self.window_sector[0], self.window_sector[2]];
            rivers.follow(least, self.window, [at.x as i32, at.z as i32]);
        }
        if let Some(finds) = &mut self.finds {
            let least = [self.window_sector[0], self.window_sector[2]];
            finds.follow(least, self.window, [at.x as i32, at.z as i32]);
        }
        if moved {
            self.lay_water_again();
        }
        if self.keeping_corner.is_none() {
            self.keep_from(corner);
        }
    }

    /// Column `column`'s stamp, where it keeps its columns: a hash of the
    /// edits that reach it.
    fn stamp_of(&self, column: [i32; 2]) -> Option<u64> {
        self.keeping.as_ref().and_then(|keeping| keeping.stamps.stamp(column))
    }

    /// Column `column`'s stamp, where it is kept as made from what it is now.
    fn kept_stamp(&self, column: [i32; 2]) -> Option<u64> {
        let keeping = self.keeping.as_ref()?;
        keeping.stamps.stamp(column).filter(|&stamp| keeping.has(column, stamp))
    }

    /// Columns `columns`, with stamps `stamps`, as kept: read on threads of
    /// their own, as a level loads many at a time.
    fn read_kept(&self, columns: &[[i32; 2]], stamps: &[Option<u64>]) -> Vec<Option<kept::KeptColumn>> {
        match &self.keeping {
            Some(keeping) => keeping.read_all(columns, stamps, self.kept_palette()),
            None => vec![None; columns.len()],
        }
    }

    /// Picks and makes the next of `columns` for a bake, round `camera`, as
    /// many as a frame makes at most: those not kept yet as made from what
    /// they are now, once the rivers' points and what the generator finds
    /// round them are in. Gives how many it makes now, and how many of them
    /// are left to make after these, or wait. A column that changes made in
    /// play reach is not kept, so it is passed over, and so is one in `made`,
    /// made by this bake already, kept or not.
    pub fn bake_round(
        &mut self,
        camera: Vec3,
        columns: &[[i32; 2]],
        made: &std::collections::HashSet<[i32; 2]>,
    ) -> (usize, usize) {
        self.baking = true;
        let mut picks = Vec::new();
        let mut left = 0;
        for &column in columns {
            // Made once by this bake, a column is done, kept or not: one that could not be kept (nowhere to write, or
            // more bricks than a job has room for) would otherwise be made again every round, the bake standing still.
            if made.contains(&column) || self.stamp_of(column).is_none() || self.kept_stamp(column).is_some() {
                continue;
            }
            let ready = self.rivers.as_ref().is_none_or(|rivers| rivers.ready_for(column))
                && self.finds.as_ref().is_none_or(|finds| finds.ready_for(column));
            match ready && picks.len() < MAX_JOBS && !picks.contains(&column) {
                true => picks.push(column),
                false => left += 1,
            }
        }
        self.follow(camera, None, (&picks, picks.len()), (true, false));
        (self.jobs.len(), left)
    }

    /// Whether a bake kept its ring's columns, and was made from the edits
    /// it has now: none where none was baked.
    pub fn baked_now(&self) -> Option<bool> {
        let keeping = self.keeping.as_ref()?;
        let (_, edits) = kept::baked(&keeping.write_folder()?, keeping.level)?;
        Some(edits == keeping.stamps.edits_hash())
    }

    /// Each of its edits' hash and the area it reaches, as a bake notes what
    /// it was made from.
    pub fn edits_reached(&self) -> Vec<(u64, [f32; 4])> {
        self.keeping.as_ref().map_or_else(Vec::new, |keeping| keeping.stamps.reached())
    }

    /// How far round a column an edit still changes it, in metres: the reach
    /// of the trees standing in it, and a voxel.
    pub fn edit_border(&self) -> f32 {
        let trees = self.forest.as_ref().map_or(0.0, |(_, _, reach)| reach + 1.5 + trees::CELL);
        trees + self.voxel()
    }

    /// A hash of its edits, as a bake notes what it was made from.
    pub fn edits_hash(&self) -> u64 {
        self.keeping.as_ref().map_or(0, |keeping| keeping.stamps.edits_hash())
    }

    /// How many columns it has put back as kept, in place of making them.
    pub fn put_back_total(&self) -> u64 {
        self.put_back_total
    }

    /// Where it keeps its columns, where it keeps any, and the level its
    /// ring's are kept at.
    pub fn kept_in(&self) -> Option<(std::path::PathBuf, u32)> {
        self.keeping.as_ref().and_then(|keeping| Some((keeping.write_folder()?, keeping.level)))
    }

    /// Works out what it keeps of its columns on disk and reads back, its
    /// corner being at `corner`: where columns are kept, by what makes its
    /// ground.
    fn keep_from(&mut self, corner: Vec3) {
        self.keeping_corner = Some(corner);
        let old = self.keeping.take();
        let ground = kept::ground_hash(&self.from, self.fine);
        let trees = self.forest.as_ref().map_or(0.0, |(_, _, reach)| reach + 1.5 + trees::CELL);
        let reach = (sector_metres(&self.from), trees + self.voxel());
        self.keeping = kept::Keeping::new(ground, self.voxel(), reach, RECORDS, self.kept_in.as_deref());
        // The rooms the GPU keeps and puts back columns in go on as they were; with nowhere to keep columns now, they
        // go once no frame reads them, when it goes.
        match (&mut self.keeping, old) {
            (Some(keeping), Some(old)) => keeping.take_rooms(old),
            (None, Some(old)) => self.retired_keeping.push(old),
            _ => {}
        }
        if let Some(keeping) = &mut self.keeping {
            let fine_voxel = 1.0 / self.fine.clamp(1, MOST_VOXELS_A_METRE) as f32;
            keeping.stamps.set(&self.edits, &self.changes, fine_voxel);
        }
    }

    /// Whether it holds column `column` made, or asked for this frame.
    fn holds(&self, column: [i32; 2]) -> bool {
        self.made[self.slot_of(column) as usize] == Some(column)
    }

    /// Whether it draws column `column`: placed, if only as it was before an
    /// edit made it again.
    fn shows(&self, column: [i32; 2]) -> bool {
        self.placed_columns[self.slot_of(column) as usize] == Some(column)
    }

    /// The columns of its window still to make that can be made now, as many
    /// as a frame makes of it at most, the most wanted, each with how much
    /// making it matters and what it costs (`Want`), and how many columns are
    /// still to make in all. `camera` is where it is made
    /// round, `look` the way the camera looks where it is that camera, and
    /// `coarser` the rings round it, outwards, the first of which that has
    /// made the ground round a column shows it until it is made.
    /// While `loading`, a ring of voxels 4 m and larger wants nothing: it is
    /// made in play, so a view tens of kilometres long loads as soon as one
    /// of a few. Nor does a ring want, while loading, the columns wholly
    /// under the outer box of the ring inside it, `finer`, which makes all
    /// its window as the level loads and draws there: they are made in play,
    /// after all others.
    pub fn wanted(
        &self,
        camera: Vec3,
        look: Option<Vec3>,
        (finer, coarser): (Option<&Endless>, &[Endless]),
        loading: bool,
    ) -> (Vec<Want>, usize) {
        let metres = sector_metres(&self.from);
        let voxel = self.voxel();
        let from = camera - self.corner;
        // The columns wholly inside the box the ring inside it has placed all of, a column short of its edges each way,
        // are seen only once the ring inside it is made again or has moved on: made last.
        let skipped = self.hole.map(|[x0, z0, x1, z1]| {
            let first = |edge: f32| (edge / metres).ceil() as i32 + 1;
            let past = |edge: f32| (edge / metres).floor() as i32 - 1;
            [first(x0), first(z0), past(x1), past(z1)]
        });
        let inside = |column: [i32; 2]| {
            skipped
                .is_some_and(|[x0, z0, x1, z1]| column[0] >= x0 && column[0] < x1 && column[1] >= z0 && column[1] < z1)
        };
        let under = finer.and_then(|finer| finer.outer).filter(|_| loading).map(|[x0, z0, x1, z1]| {
            let first = |edge: f32| (edge / metres).ceil() as i32 + 1;
            let past = |edge: f32| (edge / metres).floor() as i32 - 1;
            [first(x0), first(z0), past(x1), past(z1)]
        });
        let under_finer = |column: [i32; 2]| {
            under.is_some_and(|[x0, z0, x1, z1]| column[0] >= x0 && column[0] < x1 && column[1] >= z0 && column[1] < z1)
        };
        let look = look.map(|look| Vec3::new(look.x, 0.0, look.z).normalize_or_zero());
        let at = [(from.x / metres).floor() as i32, (from.z / metres).floor() as i32];
        let held = loading && self.from.larger >= LOADED_LARGER;
        let w = self.window as i32;
        let mut wants = Vec::new();
        let mut total = 0;
        for dz in 0..w {
            for dx in 0..w {
                let column = [self.window_sector[0] + dx, self.window_sector[2] + dz];
                if self.holds(column) {
                    continue;
                }
                if under_finer(column) {
                    continue;
                }
                total += 1;
                if held {
                    continue;
                }
                // While loading, nothing is drawn and as many are made as there is room for: the nearest first, with
                // nothing more weighed, as hundreds of rounds do it.
                if loading {
                    let (dx, dz) = (column[0] - at[0], column[1] - at[1]);
                    let score = -((dx * dx + dz * dz) as f32);
                    wants.push(Want { column, score, prints: 0, bare: false, kept: false });
                    continue;
                }
                // How far the camera is from the column, along the ground, and so how many pixels each voxel left
                // coarser would be off by.
                let low = Vec3::new(column[0] as f32, 0.0, column[1] as f32) * metres;
                let near = Vec3::new(from.x.clamp(low.x, low.x + metres), 0.0, from.z.clamp(low.z, low.z + metres));
                let away = Vec3::new(from.x, 0.0, from.z) - near;
                let error = voxel / away.length().max(WANT_NEAREST);
                // In front of the camera, or under it, more; nothing showing there at all, far more.
                let middle = low + Vec3::new(0.5, 0.0, 0.5) * metres - Vec3::new(from.x, 0.0, from.z);
                let seen =
                    look.is_none_or(|look| away.length() < metres || middle.normalize_or_zero().dot(look) > WANT_SEEN);
                // Drawn as it was before an edit made it again, it is made first, the finest ring's first and the
                // nearest: the edit shows as soon as it can.
                if self.shows(column) {
                    let score = WANT_EDITED / (voxel * away.length().max(WANT_NEAREST));
                    wants.push(Want { column, score, prints: 0, bare: false, kept: false });
                    continue;
                }
                let bare =
                    !coarser.iter().enumerate().any(|(k, ring)| ring.shows(column.map(|a| a.div_euclid(2 << k))));
                // Where something already shows, columns are made round the camera alike, and the row round the box it
                // has placed all of first: the box grows whole, which the ring round it passes over whole.
                let mut score = error;
                if bare {
                    score *= WANT_BARE_WEIGHT;
                    if seen {
                        score *= WANT_SEEN_WEIGHT;
                    }
                } else if self.settled.is_some_and(|[x0, z0, x1, z1]| {
                    (x0 - 1..=x1).contains(&column[0]) && (z0 - 1..=z1).contains(&column[1])
                }) {
                    score *= WANT_ROW_WEIGHT;
                }
                if inside(column) {
                    score /= WANT_UNDER_WEIGHT;
                }
                wants.push(Want { column, score, prints: 0, bare: bare && seen, kept: false });
            }
        }
        // A frame makes no more of a ring's columns than its jobs have room for: only the most wanted are kept, of
        // those that can be made now. A column is made once the rivers' points round it are laid in, and what the
        // generator's nodes find there.
        let more = |a: &Want, b: &Want| b.score.total_cmp(&a.score);
        let kept = MAX_JOBS * 4;
        if wants.len() > kept {
            wants.select_nth_unstable_by(kept, more);
            wants.truncate(kept);
        }
        wants.sort_unstable_by(more);
        wants.retain(|want| {
            self.rivers.as_ref().is_none_or(|rivers| rivers.ready_for(want.column))
                && self.finds.as_ref().is_none_or(|finds| finds.ready_for(want.column))
        });
        // Those after the most wanted are likely made next: where they are kept, they are read on threads of their own
        // while the GPU makes this frame's (`follow`).
        if self.keeping.is_some() {
            let next = wants.iter().skip(MAX_JOBS).take(MAX_JOBS).map(|want| want.column).collect();
            *self.next.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = next;
        }
        wants.truncate(MAX_JOBS);
        for want in &mut wants {
            want.prints = self.prints_in.get(&want.column).copied().unwrap_or(0);
            // While loading there is no budget to weigh what it costs by.
            want.kept = !loading && self.kept_stamp(want.column).is_some();
        }
        (wants, total)
    }

    /// Takes `picked`, of the columns [`Endless::wanted`] gave, as this
    /// frame's to make, `total` having been wanted, and works out its boxes,
    /// round `camera`. For a ring, `inner` is the box the ring inside it has
    /// placed all of within its outer box (in metres from the corner along X
    /// and Z, least then most), which the walk passes over. While `loading`,
    /// a ring of voxels 4 m and larger waits for play. Where its columns are
    /// made beside the frames, `later`, those picked this frame are drawn
    /// from the next on: its outer box keeps off them until then.
    pub fn follow(
        &mut self,
        camera: Vec3,
        inner: Option<[f32; 4]>,
        (picked, total): (&[[i32; 2]], usize),
        (loading, later): (bool, bool),
    ) {
        let corner = self.corner;
        let metres = sector_metres(&self.from);
        let at = ((camera - corner) / metres).floor();
        let w = self.window as i32;
        self.hole = inner;
        self.jobs.clear();
        let held = loading && self.from.larger >= LOADED_LARGER;
        let left = total - picked.len();
        self.left = left;
        if loading && total > 0 {
            tracing::debug!(
                "endless ring of {} m voxels loading: {total} columns wanted, {} made this round",
                self.voxel(),
                picked.len()
            );
        }
        // Columns kept on disk as made from what they are now are read back in place of being made, as many as the
        // record has room for, and put after those made, which the making passes take alone. A column made again
        // after an edit is not kept: a stroke would keep each column it passes over many times.
        let stamps: Vec<Option<u64>> = picked.iter().map(|&column| self.stamp_of(column)).collect();
        let reading = voxear_core::profile_marker!("Read Kept").scope();
        let mut read = self.read_kept(picked, &stamps);
        drop(reading);
        if let Some(keeping) = &self.keeping {
            let next = std::mem::take(&mut *self.next.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
            keeping.read_ahead(next.into_iter().filter_map(|column| Some((column, self.stamp_of(column)?))));
        }
        let mut room = self.keeping.as_ref().map_or(0, kept::Keeping::unkept_room);
        self.keep_jobs.clear();
        self.put_back.clear();
        let mut back = Vec::new();
        for (k, &column) in picked.iter().enumerate() {
            let slot = self.slot_of(column);
            let edited = self.placed_columns[slot as usize] == Some(column);
            self.made[slot as usize] = Some(column);
            self.placed_columns[slot as usize] = Some(column);
            self.lay_water(column, slot);
            match read[k].take().filter(|kept| kept.to_words_len() <= room) {
                Some(kept) => {
                    room -= kept.to_words_len();
                    back.push((column, slot, kept));
                }
                None => {
                    self.jobs.push((column, slot));
                    self.keep_jobs.push(stamps[k].filter(|_| !edited || self.baking));
                }
            }
        }
        for (column, slot, kept) in back {
            self.jobs.push((column, slot));
            self.put_back.push(kept);
        }
        self.put_back_total += self.put_back.len() as u64;
        self.waiting = total > 0 && self.jobs.is_empty() && !held;
        // Made all of once this frame's columns are: else what it had made all of that is still in the window.
        let window =
            [self.window_sector[0], self.window_sector[2], self.window_sector[0] + w, self.window_sector[2] + w];
        // What it had made all of that is still in the window, grown on each side by every row of columns made since:
        // moving on, the box goes on with what was made of it, the rest of the window still to come, rather than
        // staying where it last made all of it while the ring round it draws the ground made since.
        // Columns made beside the frames are not drawn until the frame after they are picked, before which they are placed.
        let picked = |column: [i32; 2]| later && self.jobs.iter().any(|(job, _)| *job == column);
        // A column the ring inside it has placed all round, a column short of that box's edges each way, is drawn
        // whole by that ring, made or not: the box grows over it, so the ring round this one passes over it whole too.
        let under = inner.map(|[x0, z0, x1, z1]| {
            let first = |edge: f32| (edge / metres).ceil() as i32 + 1;
            let past = |edge: f32| (edge / metres).floor() as i32 - 1;
            [first(x0), first(z0), past(x1), past(z1)]
        });
        let made = |column: [i32; 2]| {
            (self.made[self.slot_of(column) as usize] == Some(column) && !picked(column))
                || under.is_some_and(|[x0, z0, x1, z1]| {
                    column[0] >= x0 && column[0] < x1 && column[1] >= z0 && column[1] < z1
                })
        };
        let whole = left == 0 && (!later || self.jobs.is_empty());
        // Where the ring inside it no longer draws what its box holds, as when that ring is made again or moves on,
        // the box starts again.
        let holds_all = |[x0, z0, x1, z1]: [i32; 4]| {
            (z0.max(window[1])..z1.min(window[3])).all(|z| (x0.max(window[0])..x1.min(window[2])).all(|x| made([x, z])))
        };
        let kept = self.settled.filter(|settled| holds_all(*settled));
        // With none, it starts from the column the camera is in once that is placed, as after a jump.
        let here = [at.x as i32, at.z as i32];
        let start = || made(here).then_some([here[0], here[1], here[0] + 1, here[1] + 1]);
        let settled = match (whole, kept.or_else(start)) {
            (true, _) => Some(window),
            (_, Some([x0, z0, x1, z1])) => {
                let kept = [x0.max(window[0]), z0.max(window[1]), x1.min(window[2]), z1.min(window[3])];
                let grown = grown_box(kept, window, &made);
                (grown[0] < grown[2] && grown[1] < grown[3]).then_some(grown)
            }
            (_, None) => None,
        };
        self.settled = settled;
        // Its outer box goes with the camera, so where it meets the ring round it moves on smoothly rather than a
        // sector at a time: a square as far each way as the window surely reaches, its edges on the grid of the ring
        // round it's voxels. Within it, it draws the columns it has placed and the ring round it the rest
        // (`voxelRingHeld`), so a column not made yet, or made again, shows the coarser ring's meanwhile.
        let half = (self.window / 2) as f32 * metres;
        let snap = 2.0 * self.voxel();
        let from = camera - corner;
        let boxed = |made: [i32; 4]| {
            let made = made.map(|edge| edge as f32 * metres);
            let low = |a: f32, b: f32| (a.max(b) / snap).ceil() * snap;
            let high = |a: f32, b: f32| (a.min(b) / snap).floor() * snap;
            let outer = [
                low(from.x - half, made[0]),
                low(from.z - half, made[1]),
                high(from.x + half, made[2]),
                high(from.z + half, made[3]),
            ];
            (outer[0] < outer[2] && outer[1] < outer[3]).then_some(outer)
        };
        self.outer = boxed(window);
        // What the ring round it passes over whole: its outer box within what it has placed all of.
        self.placed_all = self.settled.and_then(boxed);
    }

    /// The box it has placed all of within its outer box, in metres from its
    /// corner along X and Z, least then most: the ring round it's hole.
    pub fn placed_all(&self) -> Option<[f32; 4]> {
        self.placed_all
    }

    /// How many sector columns its window is a side.
    pub fn window_side(&self) -> usize {
        self.window as usize
    }

    /// How many rows of its window's columns it is behind: those left to make
    /// after this frame's, in rows a window wide.
    pub fn rows_behind(&self) -> f32 {
        self.left as f32 / self.window as f32
    }

    /// Takes away its outer box, so it draws all its window holds.
    pub fn unbounded(&mut self) {
        self.outer = None;
        self.placed_all = None;
    }

    /// Lays the water of the rivers over column `column` in slot `slot`, as
    /// it is made.
    fn lay_water(&mut self, column: [i32; 2], slot: u32) {
        // A ring's rivers cut their beds, and with water of voxels fill them, as the finest's do; their squares and
        // their waterfalls' lips are the finest's alone, which are laid over the whole window.
        let ring = self.ring();
        let quads = match &self.rivers {
            Some(rivers) if !ring => {
                let grid = rivers.layer.grid(column);
                let voxel = self.voxel();
                let floor = self.from.generator.as_ref().map_or(0.0, |generator| generator.floor);
                let made = rivers::water_quads(&grid, column, (self.corner, floor, voxel));
                // Water of voxels is the columns' own, its waterfalls voxels thrown over their lips; smooth water is
                // its squares, its waterfalls sheets.
                match self.from.water {
                    VoxelWaterLook::Voxels => ColumnWater { lips: made.lips, ..ColumnWater::default() },
                    VoxelWaterLook::Smooth => ColumnWater { lips: Vec::new(), ..made },
                }
            }
            _ => ColumnWater::default(),
        };
        let mut quads = quads;
        if !ring && self.from.water == VoxelWaterLook::Smooth && self.changes.any_water() {
            let voxel = 1.0 / self.from.voxels_per_metre.clamp(1, MOST_VOXELS_A_METRE) as f32;
            quads.squares.extend(placed_water_squares(&self.changes, column, self.corner, voxel));
        }
        let kept = &mut self.water[slot as usize];
        if !(kept.is_empty() && quads.is_empty()) {
            *kept = quads;
            self.water_changes += 1;
        }
    }

    /// Lays the water over every column made again, as the volume moved.
    fn lay_water_again(&mut self) {
        for slot in 0..self.made.len() {
            if let Some(column) = self.made[slot].filter(|_| !self.water[slot].is_empty()) {
                self.lay_water(column, slot as u32);
            }
        }
    }

    /// The water over its rivers and lakes, each square in the world; the
    /// squares its waterfalls pour over; its waterfalls' lips; and how many
    /// times they have changed.
    pub fn water_squares(&self) -> impl Iterator<Item = &GpuVoxelWater> {
        self.water.iter().flat_map(|water| &water.squares)
    }

    pub fn water_falls(&self) -> impl Iterator<Item = &GpuVoxelWater> {
        self.water.iter().flat_map(|water| &water.falls)
    }

    pub fn water_lips(&self) -> impl Iterator<Item = &rivers::GpuVoxelLip> {
        self.water.iter().flat_map(|water| &water.lips)
    }

    pub fn water_changes(&self) -> u64 {
        self.water_changes
    }

    fn slot_of(&self, column: [i32; 2]) -> u32 {
        let w = self.window as i32;
        (column[1].rem_euclid(w) * w + column[0].rem_euclid(w)) as u32
    }

    /// Whether its shared room ran short of pages for a column, as the GPU
    /// noted it a frame or two ago, and how many times what its columns keep
    /// on average it has room for.
    pub fn short(&self) -> Option<f64> {
        let words: &[u32] = bytemuck::cast_slice(&self.pool.read()[..16]);
        (words[2] != 0).then_some(self.grow)
    }

    /// The pool's words as the GPU left them: how many pages of bricks and of
    /// materials are free, whether any ran short, the top, and the columns
    /// that ran short.
    fn pool_words(&self) -> [u32; POOL_WORDS] {
        bytemuck::pod_read_unaligned(&self.pool.read()[..POOL_WORDS * 4])
    }

    /// Binds more memory to its room where it is filling, with the GPU
    /// going on meanwhile: the frames after wait until it is bound, and the
    /// first that makes columns puts its pages on the free ones. Has the
    /// columns that ran short of it made again. Gives how many times what
    /// its columns keep on average it has room for where it ran short and
    /// can grow no more, so it must be made again larger.
    pub fn grow_room(&mut self, gpu: &Gpu) -> Result<Option<f64>> {
        let words = self.pool_words();
        // Until the GPU has put the last growth's pages on the free ones, the pool counts what it had before.
        if words[POOL_GROWN] != self.grows {
            return Ok(None);
        }
        self.make_short_again(&words);
        let short = words[2] != 0;
        let free = [words[0], words[1]];
        let least = [FREE_BRICK_PAGES, FREE_MATERIAL_PAGES];
        let low = free[0] < least[0] || free[1] < least[1];
        let room = [self.room.brick_pages, self.room.material_pages];
        let can = self.sparse && (self.bound[0] < room[0] || self.bound[1] < room[1]);
        if !(short || low) {
            return Ok(None);
        }
        if !can {
            return Ok(short.then_some(self.grow));
        }
        // Where it ran short with as many pages free as it keeps, as the pool says now, it grows by none; the GPU
        // still forgets its running short.
        let to: [u32; 2] = std::array::from_fn(|k| grown_to(self.bound[k], free[k], least[k], room[k]));
        let page_bytes = [PAGE_BRICKS * BRICK_BYTES, MATERIAL_PAGE];
        // Never so much that the rest of what is drawn would find the GPU's memory gone: as if it had run out.
        let more: u64 = (0..2).map(|k| u64::from(to[k] - self.bound[k]) * page_bytes[k]).sum();
        if self.keep_free && gpu.memory_left().is_some_and(|left| left < more + MEMORY_KEPT_FREE) {
            let error = anyhow::Error::new(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY)
                .context(format!("growing an endless ring of {} m voxels by {} MB", self.voxel(), more >> 20));
            return self.go_on_short(error);
        }
        let names = ["voxel world bricks", "voxel world materials"];
        let reserved = self.reserved;
        let bound = [&mut self.bricks, &mut self.materials].into_iter().enumerate().try_for_each(|(k, buffer)| {
            gpu.bind_sparse_queued(buffer, names[k], u64::from(reserved[k] + to[k]) * page_bytes[k])
        });
        if let Err(error) = bound {
            return self.go_on_short(error);
        }
        self.starved = false;
        let first: [u32; 2] = std::array::from_fn(|k| self.reserved[k] + self.bound[k]);
        self.grow_pages = [first[0], to[0] - self.bound[0], first[1], to[1] - self.bound[1]];
        self.grows += 1;
        self.bound = to;
        tracing::debug!(
            "an endless ring of {} m voxels grew its room to {} MB of bricks and {} MB of materials",
            self.voxel(),
            u64::from(to[0]) * page_bytes[0] >> 20,
            u64::from(to[1]) * page_bytes[1] >> 20
        );
        Ok(None)
    }

    /// Fails with `error`, or as the last resort goes on in the room it has.
    fn go_on_short(&mut self, error: anyhow::Error) -> Result<Option<f64>> {
        if !self.last_resort || !voxear_rhi::out_of_memory(&error) {
            return Err(error);
        }
        if !std::mem::replace(&mut self.starved, true) {
            tracing::warn!("an endless Voxel Volume goes on in the room it has, some columns left short: {error:#}");
        }
        Ok(None)
    }

    /// Has the columns that ran short of room since it last looked made
    /// again, all of them where more ran short than were noted. The GPU
    /// placed none of them, so the box it has placed all of starts again.
    fn make_short_again(&mut self, words: &[u32; POOL_WORDS]) {
        let shorts = words[POOL_SHORTS];
        if shorts == self.shorts_seen {
            return;
        }
        self.settled = None;
        if shorts.wrapping_sub(self.shorts_seen) as usize > MOST_SHORTS {
            self.made.iter_mut().for_each(|made| *made = None);
        } else {
            for n in self.shorts_seen..shorts {
                let slot = words[POOL_SHORTS + 1 + n as usize % MOST_SHORTS] as usize;
                if let Some(made) = self.made.get_mut(slot) {
                    *made = None;
                }
                // The GPU placed nothing of it.
                if let Some(placed) = self.placed_columns.get_mut(slot) {
                    *placed = None;
                }
            }
        }
        self.shorts_seen = shorts;
    }

    /// How many sectors up the walk goes: to the top of the highest
    /// sector any column has held anything in, as the GPU noted it a frame
    /// or two ago, so a tall volume of low ground walks no more air than a
    /// low one; all of them before it has noted any, as in a ring's first
    /// frames, whose first columns are drawn as they are placed.
    fn top(&self) -> u32 {
        let words: &[u32] = bytemuck::cast_slice(&self.pool.read()[..16]);
        match words[3] {
            0 => self.tall,
            top => top.min(self.tall),
        }
    }

    /// How many sectors its columns have left out, as the GPU counted them a
    /// frame or two ago, for want of room within a column's caps: in all, for
    /// want of a job's room, of the slot's pages, and under the band kept;
    /// and the last column that left one out, in its world's sectors.
    pub fn dropped(&self) -> ([u32; 4], [i32; 2]) {
        let words = self.pool_words();
        let at = POOL_DROPPED;
        ([words[at], words[at + 3], words[at + 4], words[at + 5]], [words[at + 1] as i32, words[at + 2] as i32])
    }

    /// Its voxels' size, in metres.
    pub fn voxel_metres(&self) -> f32 {
        self.voxel()
    }

    /// How many columns are made this frame.
    pub fn making_now(&self) -> u32 {
        self.jobs.len() as u32
    }

    /// Whether any column of the window is still to be made.
    pub fn unfinished(&self) -> bool {
        !self.jobs.is_empty() || self.waiting
    }

    /// The volume as the walk reads it this frame, and its corner.
    pub fn drawn(&self) -> (GpuVoxelVolume, Vec3) {
        let metres = sector_metres(&self.from);
        let voxel = self.voxel();
        let w = self.window as i32;
        let at = Vec3::new(self.window_sector[0] as f32, 0.0, self.window_sector[2] as f32) * metres;
        // The hole and the outer box in its own voxels from where it is drawn from.
        let voxels = |box_: Option<[f32; 4]>| {
            box_.map_or([0.0; 4], |[x0, z0, x1, z1]| {
                [(x0 - at.x) / voxel, (z0 - at.z) / voxel, (x1 - at.x) / voxel, (z1 - at.z) / voxel]
            })
        };
        let record = GpuVoxelVolume {
            sectors: self.table.address,
            bricks: self.bricks.address,
            materials: self.materials.address,
            palette: self.palette.address,
            sector_count: [w, self.top() as i32, w],
            voxel,
            corner: [0.0; 3],
            shines: if self.from.finishes.is_empty() { 0.0 } else { 1.0 },
            window_sector: self.window_sector,
            windowed: 1,
            empty_sector: self.empty.address,
            pages: self.pages.address,
            water: if self.from.water == VoxelWaterLook::Voxels { WATER_COLOUR + 1 } else { 0 },
            shades: WATER_SHADES,
            layers: layers_of(self.tall),
            finer: 0,
            hole: voxels(self.hole),
            outer: voxels(self.outer),
            turn: [0.0; 4],
            was_corner: [0.0; 3],
            moved: 0,
            was_turn: [0.0; 4],
            held: self.held.address,
            finer_held: 0,
        };
        (record, self.corner + at)
    }

    /// What the GPU holds at each of `cells`, in voxels from the volume's
    /// corner: a palette place and one, or 0 for nothing; and the palette's
    /// colours. For checking the GPU's voxels against the CPU's: the cells'
    /// columns must be made.
    pub fn probe(
        &self,
        gpu: &Gpu,
        (pipelines, bindless): (&Pipelines, &Bindless),
        cells: &[[i32; 3]],
    ) -> Result<(Vec<u32>, Vec<[u8; 4]>)> {
        #[repr(C)]
        #[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
        struct Probe {
            volume: GpuVoxelVolume,
            cells: u64,
            found: u64,
            count: u32,
            pad: u32,
        }
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        let count = cells.len().max(1) as u64;
        let at = self.window_sector;
        let local: Vec<[i32; 3]> = cells.iter().map(|c| [c[0] - at[0] * 64, c[1], c[2] - at[2] * 64]).collect();
        let asked = gpu.create_buffer("voxel probe cells", count * 12, usage, MemoryLocation::CpuToGpu)?;
        asked.write(0, &local);
        let found = gpu.create_buffer("voxel probe found", count * 4, usage, MemoryLocation::GpuToCpu)?;
        let record = gpu.create_buffer("voxel probe", size_of::<Probe>() as u64, usage, MemoryLocation::CpuToGpu)?;
        let probe =
            Probe { volume: self.drawn().0, cells: asked.address, found: found.address, count: cells.len() as u32, pad: 0 };
        record.write(0, std::slice::from_ref(&probe));
        let push = crate::gpu::Push { buffers: record.address, ..bytemuck::Zeroable::zeroed() };
        gpu.immediate(|cmd| unsafe {
            gpu.device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, pipelines.voxel_probe);
            bindless.push(gpu, cmd, &push);
            gpu.device.cmd_dispatch(cmd, (cells.len() as u32).div_ceil(64), 1, 1);
        })?;
        let out = bytemuck::cast_slice::<u8, u32>(&found.read()[..cells.len() * 4]).to_vec();
        for buffer in [asked, found, record] {
            gpu.destroy_buffer(buffer);
        }
        Ok((out, self.colours.clone()))
    }

    /// Its palette as columns kept on disk name it.
    fn kept_palette(&self) -> kept::Palette<'_> {
        kept::Palette { colours: &self.colours, sways: &self.sways }
    }

    /// The buffers the walk reads, which making columns writes.
    pub fn pools(&self) -> [&Buffer; 3] {
        [&self.table, &self.bricks, &self.materials]
    }

    /// Writes this frame's record for the passes into its buffer `slot`
    /// (the frame's slot, a batch's made beside the frames, or
    /// [`LOADING_RECORD`]), and gives its address: `None` with no columns to
    /// make.
    pub fn write(&self, slot: usize) -> Option<u64> {
        if self.jobs.is_empty() {
            // What the record's passes kept when it last made any is taken all the same.
            if let Some(keeping) = &self.keeping {
                keeping.take_kept(slot, self.kept_palette());
            }
            return None;
        }
        Some(self.write_any(slot))
    }

    /// Makes record `record`'s room for the columns it keeps and puts back,
    /// where it keeps any: the loading record's, while `loading`, larger.
    pub fn ready_keeping(&mut self, gpu: &Gpu, record: usize, loading: bool) -> Result<()> {
        match &mut self.keeping {
            Some(keeping) => keeping.make_room(gpu, record, kept::room_words(loading, self.baking)),
            None => Ok(()),
        }
    }

    /// Takes the columns record `record`'s passes kept, once the GPU has
    /// finished with it, to keep them on disk.
    pub fn take_kept(&self, record: usize) -> usize {
        match &self.keeping {
            Some(keeping) => keeping.take_kept(record, self.kept_palette()),
            None => 0,
        }
    }

    /// The columns it makes this frame, not those it puts back.
    pub fn making(&self) -> impl Iterator<Item = [i32; 2]> + '_ {
        self.jobs[..self.jobs.len() - self.put_back.len()].iter().map(|(column, _)| *column)
    }

    /// As [`write`](Self::write), with no columns to make as well: the
    /// record the horizon's passes read its generator and palette from.
    pub fn write_any(&self, slot: usize) -> u64 {
        // With neither its own ground nor a generator, its ground is under its floor everywhere, as the CPU has it:
        // nothing is there but what edits put there.
        let ground = match (self.from.ground, &self.from.generator) {
            (Some(ground), _) => ground,
            (None, Some(_)) => VoxelGround { grass: 0.0, flowers: 0.0, ..VoxelGround::default() },
            (None, None) => {
                VoxelGround { height: -self.voxel(), hills: 0.0, grass: 0.0, flowers: 0.0, ..VoxelGround::default() }
            }
        };
        // The jobs made first, each kept or not, then those put back as they were kept, where they start among the
        // record's words.
        let made_count = self.jobs.len() - self.put_back.len();
        let keep: Vec<(usize, u64)> =
            self.keep_jobs.iter().enumerate().filter_map(|(job, stamp)| stamp.map(|stamp| (job, stamp))).collect();
        let (starts, rooms) = match &self.keeping {
            Some(keeping) => {
                let keep = if keeping.writes() { keep } else { Vec::new() };
                (keeping.ready(slot, (&self.put_back, keep), self.kept_palette()), keeping.addresses(slot))
            }
            None => (Vec::new(), None),
        };
        let mut jobs = [GpuWorldJob::default(); MAX_JOBS];
        for (k, (job, (column, place))) in jobs.iter_mut().zip(&self.jobs).enumerate() {
            let from = match k.checked_sub(made_count) {
                Some(back) => starts.get(back).copied().unwrap_or(JOB_MADE),
                None if rooms.is_some() && self.keep_jobs.get(k).is_some_and(Option::is_some) => JOB_KEEP,
                None => JOB_MADE,
            };
            *job = GpuWorldJob { column: *column, slot: *place, from };
        }
        let generator = self.from.generator.as_ref();
        let no_program = GpuProgram::default();
        let (program, words) = match &self.program {
            Some((buffer, program)) => (buffer.address, program),
            None => (0, &no_program),
        };
        let spread = match (&self.program, &self.spread) {
            (Some((buffer, program)), Some(_)) => buffer.address + program_places(program)[0],
            _ => 0,
        };
        // A ring works its ground out at every second column each way and reads between, where its generator has
        // the programs for it.
        let ring = self.ring();
        let ring_programs = self.program.as_ref().filter(|_| ring && self.ring_grid.is_some());
        let ring_of =
            ring_programs.and_then(|(buffer, program)| program.ring.as_ref().map(|made| (buffer, program, made)));
        let make = GpuWorldMake {
            table: self.table.address,
            bricks: self.bricks.address,
            materials: self.materials.address,
            palette: self.palette.address,
            heights: self.heights.address,
            columns: self.columns.address,
            slots: self.slots.address,
            loose: self.loose.address,
            counters: self.counters.address,
            candidates: self.candidates.address,
            program,
            grounds: self.grounds.address,
            laid: self.laid.address,
            height: ground.height,
            hills: ground.hills,
            hill_spacing: ground.hill_spacing,
            grass: ground.grass,
            grass_height: ground.grass_height,
            flowers: ground.flowers,
            seed: ground.seed,
            voxel: self.voxel(),
            window: self.window,
            tall: self.tall,
            layers: layers_of(self.tall),
            made_count: made_count as u32,
            brick_room: JOB_BRICKS as u32,
            material_room: JOB_MATERIALS as u32,
            job_count: self.jobs.len() as u32,
            candidate_room: (MAX_JOBS as u64 * 64 * candidate_rows(self.tall)) as u32,
            program_words: if program == 0 { 0 } else { words.words.len() as u32 },
            outs: [words.height, words.warmth, words.wetness, words.rock],
            floor: generator.map_or(0.0, |generator| generator.floor),
            at: generator.map_or([0.0; 2], |generator| generator.at),
            sea_level: generator.map_or(0.0, |generator| generator.world.sea_level()),
            volume: self.volume.as_ref().map_or(0, |(words, _)| words.address),
            carried: self.volume.as_ref().map_or(0, |(_, carried)| carried.address),
            spread,
            spread_grid: self.spread.as_ref().map_or(0, |grid| grid.address),
            ring_ground: ring_of.map_or(0, |(buffer, program, _)| buffer.address + program_places(program)[1]),
            ring_carried: ring_of.map_or(0, |(buffer, program, _)| buffer.address + program_places(program)[2]),
            ring_grid: self.ring_grid.as_ref().filter(|_| ring_of.is_some()).map_or(0, |grid| grid.address),
            held: self.held.address,
            kept: rooms.map_or(0, |(kept, _, _)| kept),
            unkept: rooms.map_or(0, |(_, unkept, _)| unkept),
            keep_room: rooms.map_or(0, |(_, _, room)| room),
            ring_words: ring_of.map_or(0, |(_, _, made)| made.words.len() as u32),
            ring_carried_words: 0,
            ring_outs: ring_of.map_or([0; 4], |(_, _, made)| made.outs),
            ring_carried_slots: [0; MOST_CARRIED],
            grow: self.grow_pages,
            grown: self.grows,
            spread_words: 0,
            spread_count: 0,
            spread_slots: [0; MOST_SPREAD],
            volume_words: 0,
            density_slot: 0,
            carried_count: 0,
            span_count: 0,
            carried_slots: [0; MOST_CARRIED],
            spans: [0; MOST_SPANS],
            reach: 0.0,
            depth: 0.0,
            forest: self.forest.as_ref().map_or(0, |(buffer, _, _)| buffer.address),
            biomes: self.biomes.as_ref().map_or(0, |buffer| buffer.address),
            column_grounds: self.column_grounds.address,
            trees: self.trees.address,
            tree_carried: self.tree_carried.address,
            tree_kinds: self.forest.as_ref().map_or(0, |(_, kinds, _)| *kinds),
            tree_reach: self.forest.as_ref().map_or(0.0, |(_, _, reach)| *reach),
            pages: self.pages.address,
            material_pages: self.material_pages.address,
            slot_counts: self.slot_counts.address,
            free_pages: self.free_pages.address,
            pool: self.pool.address,
            staging: self.staging.address,
            placed: self.placed.address,
            models: self.models.as_ref().map_or(0, |models| models.address),
            edits: self.edit_buffer.as_ref().map_or(0, |buffer| buffer.address),
            job_edits: self.job_edits.address,
            prints: self.print_buffer.as_ref().map_or(0, |buffer| buffer.address),
            rivers: self.rivers.as_ref().map_or(0, |rivers| rivers.table.address),
            finds: self.finds.as_ref().map_or(0, |finds| finds.table.address),
            growth: self.growth.address,
            river_window: self.rivers.as_ref().map_or(0, |rivers| rivers.window),
            water_voxels: u32::from(self.from.water == VoxelWaterLook::Voxels),
            edit_count: self.edit_total,
            felled_at: self.felled_at,
            cuts_at: self.cuts_at,
            fine: 1.0 / self.fine.clamp(1, MOST_VOXELS_A_METRE) as f32,
            brick_pages: self.room.brick_pages,
            jobs,
        };
        let mut make = make;
        let cells = self.program.as_ref().and_then(|(_, program)| program.volume.as_ref());
        if let (Some(cells), Some(_)) = (cells, &self.volume) {
            let voxel = make.voxel;
            volume_fields(&mut make, cells, voxel, self.ring());
            // A ring reading its ground between columns works out what its Volume's columns carry up from the height
            // read there: without that program it works its ground out at every column.
            match ring_of.and_then(|(_, _, made)| made.carried.as_ref()) {
                Some((words, slots)) => {
                    make.ring_carried_words = words.len() as u32;
                    let mut exact = slots.iter();
                    for (place, &slot) in make.ring_carried_slots.iter_mut().zip(&cells.carried) {
                        if slot & BETWEEN_ROW == 0 {
                            *place = exact.next().copied().unwrap_or(0);
                        }
                    }
                }
                None => make.ring_words = 0,
            }
        }
        let buffer = &self.makes[slot.min(self.makes.len() - 1)];
        buffer.write(0, std::slice::from_ref(&make));
        buffer.address
    }

    /// What recording this frame's passes needs, apart from the volume.
    pub fn recording(&self, record: usize) -> Recording {
        Recording {
            unkept: self.keeping.as_ref().and_then(|keeping| keeping.upload(record)),
            staging: self.staging.handle,
            slots: self.slots.handle,
            counters: self.counters.handle,
            jobs: self.jobs.iter().map(|(_, slot)| *slot).collect(),
            tall: self.tall,
            ring: self.reads_ring_ground(),
        }
    }

    /// Whether its columns pass reads its ground between what the ring ground pass makes, as `write` sets it
    /// up: a ring with the programs for it.
    fn reads_ring_ground(&self) -> bool {
        let Some((_, program)) = self.program.as_ref().filter(|_| self.ring() && self.ring_grid.is_some()) else {
            return false;
        };
        let Some(made) = program.ring.as_ref() else { return false };
        program.volume.is_none() || self.volume.is_none() || made.carried.is_some()
    }
}

/// How many pages a room with memory for `bound` of them, `free` of those
/// free, has memory for once it has grown: as many where it has `least` free
/// or more, else an eighth more or twice `least`, the more, at most `room`.
fn grown_to(bound: u32, free: u32, least: u32, room: u32) -> u32 {
    match free < least {
        true => (bound + (least * 2).max(bound / 8)).min(room),
        false => bound,
    }
}

/// Box `kept` of sector columns, least and past the most, grown on each side,
/// a row of columns at a time, while the whole row past that side is
/// `made`, within `window`.
fn grown_box(mut kept: [i32; 4], window: [i32; 4], made: &dyn Fn([i32; 2]) -> bool) -> [i32; 4] {
    if kept[0] >= kept[2] || kept[1] >= kept[3] {
        return kept;
    }
    loop {
        let mut grew = false;
        if kept[0] > window[0] && (kept[1]..kept[3]).all(|z| made([kept[0] - 1, z])) {
            kept[0] -= 1;
            grew = true;
        }
        if kept[2] < window[2] && (kept[1]..kept[3]).all(|z| made([kept[2], z])) {
            kept[2] += 1;
            grew = true;
        }
        if kept[1] > window[1] && (kept[0]..kept[2]).all(|x| made([x, kept[1] - 1])) {
            kept[1] -= 1;
            grew = true;
        }
        if kept[3] < window[3] && (kept[0]..kept[2]).all(|x| made([x, kept[3]])) {
            kept[3] += 1;
            grew = true;
        }
        if !grew {
            return kept;
        }
    }
}

/// What recording the passes that make a frame's columns needs.
pub(crate) struct Recording {
    /// The columns put back, copied to the GPU's memory first: from where,
    /// to where and how many bytes.
    unkept: Option<(vk::Buffer, vk::Buffer, u64)>,
    staging: vk::Buffer,
    slots: vk::Buffer,
    counters: vk::Buffer,
    jobs: Vec<u32>,
    tall: u32,
    /// Whether it is a ring whose columns read its ground between what the ring ground pass makes.
    ring: bool,
}

/// How many stages making a frame's columns takes ([`Recording::stage`]),
/// and the first of those that place the columns made in the window: the
/// stages before write only what the jobs keep while being made, which the
/// walk never reads, so they may run beside the frames; these give back the
/// slots' pages, take new ones and write the slots' entries and bricks.
pub(crate) const STAGES: usize = 16;
pub(crate) const PLACING: usize = 12;

impl Recording {
    /// How many columns it makes.
    pub fn job_count(&self) -> usize {
        self.jobs.len()
    }

    /// Records stage `stage` of the passes that make this frame's columns,
    /// from the record at `make`, into `cmd`: each job's materials cleared,
    /// then the passes in turn.
    fn stage(
        &self,
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
        (pipelines, bindless): (&Pipelines, &Bindless),
        make: u64,
        stage: usize,
    ) {
        let device = &gpu.device;
        let jobs = self.jobs.len() as u32;
        let push = WorldPush { make };
        let run = |pipeline: vk::Pipeline, groups: [u32; 3]| unsafe {
            device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, pipeline);
            bindless.push(gpu, cmd, &push);
            device.cmd_dispatch(cmd, groups[0], groups[1], groups[2]);
        };
        let indirect = |pipeline: vk::Pipeline, at: u64| unsafe {
            device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, pipeline);
            bindless.push(gpu, cmd, &push);
            device.cmd_dispatch_indirect(cmd, self.counters, (MAX_JOBS as u64 * COUNTERS + at) * 4);
        };
        match stage {
            0 => unsafe {
                device.cmd_fill_buffer(cmd, self.staging, 0, self.jobs.len() as u64 * JOB_MATERIALS, 0);
                device.cmd_fill_buffer(cmd, self.slots, 0, vk::WHOLE_SIZE, 0);
                device.cmd_fill_buffer(cmd, self.counters, 0, vk::WHOLE_SIZE, 0);
                if let Some((from, to, bytes)) = self.unkept {
                    // After the last frame's passes have read what was there.
                    let read = vk::MemoryBarrier2::default()
                        .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                        .src_access_mask(vk::AccessFlags2::SHADER_READ)
                        .dst_stage_mask(vk::PipelineStageFlags2::ALL_TRANSFER)
                        .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE);
                    device.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().memory_barriers(&[read]));
                    let copy = vk::BufferCopy { src_offset: 0, dst_offset: 0, size: bytes };
                    device.cmd_copy_buffer(cmd, from, to, &[copy]);
                }
            },
            // What the Volume's columns read between columns apart, at every fourth column; a ring's ground at every
            // second column, which its columns pass reads between; and the finest ring's columns, which read nothing
            // the others make, beside them.
            1 => {
                // The columns kept on disk put back in their jobs' room, as the passes after would have left them.
                run(pipelines.voxel_world_unkeep, [UNKEEP_GROUPS, jobs, 1]);
                run(pipelines.voxel_world_spread, [((SPREAD_SIDE * SPREAD_SIDE) as u32).div_ceil(64), jobs, 1]);
                run(pipelines.voxel_world_ring_ground, [((RING_SIDE * RING_SIDE) as u32).div_ceil(64), jobs, 1]);
                if !self.ring {
                    run(pipelines.voxel_world_columns, [((SIDE * SIDE) as u32).div_ceil(64), jobs, 1]);
                }
            }
            2 => {
                if self.ring {
                    run(pipelines.voxel_world_columns, [((SIDE * SIDE) as u32).div_ceil(64), jobs, 1]);
                }
                // What the columns carry up read between the spread pass's, once it has made them.
                run(pipelines.voxel_world_between, [((SIDE * SIDE) as u32).div_ceil(64), jobs, 1]);
                // The edits that reach each column before its trees, whose feet they may take away.
                run(pipelines.voxel_world_edits, [1, jobs, 1]);
            }
            3 => run(pipelines.voxel_world_tops, [((TOPS * TOPS) as u32).div_ceil(64), jobs, 1]),
            4 => run(pipelines.voxel_world_trees, [1, jobs, 1]),
            5 => run(pipelines.voxel_world_candidates, [1, jobs, 1]),
            6 => run(pipelines.voxel_world_arguments, [1, 1, 1]),
            7 => indirect(pipelines.voxel_world_coarse, 1),
            8 => run(pipelines.voxel_world_brick_arguments, [1, 1, 1]),
            // A look through each brick the coarse pass leaves, which keeps those with voxels to work out.
            9 => indirect(pipelines.voxel_world_look, 5),
            10 => run(pipelines.voxel_world_kept_arguments, [1, 1, 1]),
            11 => indirect(pipelines.voxel_world_bricks, 1),
            12 => run(pipelines.voxel_world_free, [1, 1, 1]),
            13 => run(pipelines.voxel_world_pack, [1, 1, 1]),
            14 => run(pipelines.voxel_world_sectors, [layers_of(self.tall), jobs, 1]),
            // The columns made kept for the CPU, to keep on disk.
            _ => run(pipelines.voxel_world_keep, [1, jobs, 1]),
        }
    }
}

/// Records the passes that make this frame's columns of each of `rings`,
/// each from the record beside it, into `cmd`: a stage of every ring at a
/// time, with what each reads of the last finished between them, so the
/// rings' small passes run side by side and not one ring after another.
pub(crate) fn record_rings(
    gpu: &Gpu,
    cmd: vk::CommandBuffer,
    made: (&Pipelines, &Bindless),
    rings: &[(Recording, u64)],
) {
    record_stages(gpu, cmd, made, rings, 0..STAGES);
}

/// Records stages `stages` of the passes that make each of `rings`' columns
/// into `cmd`, as [`record_rings`] records them all.
pub(crate) fn record_stages(
    gpu: &Gpu,
    cmd: vk::CommandBuffer,
    (pipelines, bindless): (&Pipelines, &Bindless),
    rings: &[(Recording, u64)],
    stages: std::ops::Range<usize>,
) {
    let barrier = vk::MemoryBarrier2::default()
        .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER | vk::PipelineStageFlags2::ALL_TRANSFER)
        .src_access_mask(vk::AccessFlags2::SHADER_WRITE | vk::AccessFlags2::TRANSFER_WRITE)
        .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER | vk::PipelineStageFlags2::DRAW_INDIRECT)
        .dst_access_mask(
            vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::SHADER_WRITE | vk::AccessFlags2::INDIRECT_COMMAND_READ,
        );
    let last = stages.end;
    for stage in stages {
        for (recording, make) in rings {
            recording.stage(gpu, cmd, (pipelines, bindless), *make, stage);
        }
        if stage + 1 < last {
            unsafe {
                gpu.device.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().memory_barriers(&[barrier]))
            };
        }
    }
}

impl Endless {
    /// Lets go of its buffers.
    pub fn destroy(self, gpu: &Gpu) {
        for buffer in self.into_buffers() {
            gpu.destroy_buffer(buffer);
        }
    }

    /// Its buffers, for letting go once no frame in flight reads them.
    pub fn into_buffers(self) -> Vec<Buffer> {
        let mut all = vec![
            self.table,
            self.bricks,
            self.materials,
            self.palette,
            self.empty,
            self.heights,
            self.columns,
            self.column_grounds,
            self.slots,
            self.loose,
            self.counters,
            self.candidates,
            self.grounds,
            self.laid,
            self.growth,
            self.trees,
            self.tree_carried,
            self.pages,
            self.material_pages,
            self.slot_counts,
            self.free_pages,
            self.pool,
            self.staging,
            self.placed,
            self.held,
        ];
        all.extend(self.forest.map(|(buffer, _, _)| buffer));
        all.extend(self.biomes.and_then(Shared::release));
        all.extend(self.models);
        all.extend(self.edit_buffer);
        all.extend(self.print_buffer.and_then(Shared::release));
        all.extend(self.ahead.into_iter().flat_map(held_prints::Ahead::into_buffers));
        all.push(self.job_edits);
        all.extend(self.program.and_then(|(buffer, _)| buffer.release()));
        all.extend(self.volume.into_iter().flat_map(|(words, carried)| words.release().into_iter().chain([carried])));
        all.extend(self.spread);
        all.extend(self.ring_grid);
        all.extend(self.makes);
        all.extend(self.rivers.map(|rivers| rivers.table));
        all.extend(self.finds.map(|finds| finds.table));
        all.extend(self.keeping.into_iter().chain(self.retired_keeping).flat_map(kept::Keeping::into_buffers));
        all
    }
}


/// The colour table edit `edit` is printed or filled with, where it has one
/// of its own.
fn tinted_of(edit: &VoxelEdit) -> Option<Tinted> {
    match edit.print() {
        Some(printed) => Some(Tinted::Print(printed.print.id, edit.tint)),
        None => edit.fill.zip(edit.tint).map(|(material, tint)| Tinted::Fill(material, tint)),
    }
}

/// What a colour table is made for: a print's palette in a tint (or its
/// own colours), or a ground's or a paving's colours in a tint.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Tinted {
    Print(u64, Option<[u8; 3]>),
    Fill(VoxelMaterial, [u8; 3]),
}

/// The places among the palette's first colours a fill of `material` takes
/// (`fillVoxel` in `shaders/voxel_world.slang`).
pub(super) fn places_of(material: VoxelMaterial) -> Vec<usize> {
    let generated = GROUND_COLORS.len();
    let paving = generated + GENERATED_COLORS.len();
    match material {
        VoxelMaterial::Dirt => vec![1],
        VoxelMaterial::Grass => vec![0, 1],
        VoxelMaterial::Rock => vec![generated, generated + 1, generated + 2],
        VoxelMaterial::Sand => vec![generated + 3, generated + 4],
        VoxelMaterial::Snow => vec![generated + 5, generated + 6, generated + 1],
        VoxelMaterial::Gravel => vec![generated + 7, generated + 8],
        _ => {
            let first = paving + (material as usize - VoxelMaterial::Cobbles as usize) * 4;
            (first..first + 4).collect()
        }
    }
}

/// `colours` in `tint`: their average made the tint, each shaded from it
/// as it was from their average.
pub(super) fn tinted_colours(colours: &[[u8; 4]], tint: [u8; 3]) -> Vec<[u8; 4]> {
    if colours.is_empty() {
        return Vec::new();
    }
    let mean: [f32; 3] =
        [0, 1, 2].map(|i| colours.iter().map(|c| f32::from(c[i])).sum::<f32>() / colours.len() as f32);
    colours
        .iter()
        .map(|c| {
            let shade = |i: usize| (f32::from(c[i]) / mean[i].max(1.0) * f32::from(tint[i])).round().clamp(0.0, 255.0) as u8;
            [shade(0), shade(1), shade(2), c[3]]
        })
        .collect()
}

/// The words `voxelWorldPlaces` writes for each place.
const PLACE_WORDS: usize = 20;

/// What `world` makes at each of `places`, `[x, y, z]` in metres in its
/// world, run on the GPU as an endless volume's columns and voxels run it:
/// the ground's height in metres, how warm it is, how wet, its rock mask,
/// and how far into its Volume's ground a cell `size` metres across at the
/// place is (nothing where it has no Volume on the GPU); and with `biomes`,
/// the biome the place is, by its place in their list (-1 for none). For
/// checking the GPU against the CPU.
pub(crate) fn generated_at(
    gpu: &Gpu,
    (pipelines, bindless): (&Pipelines, &Bindless),
    world: &WorldGen,
    biomes: Option<&VoxelBiomes>,
    places: &[[f32; 3]],
    size: f32,
) -> Result<Vec<[f32; 6]>> {
    anyhow::ensure!(pipelines.voxel_world_made, "the endless volumes' pipelines are still being made");
    let program = world.gpu_program().map_err(|names| anyhow::anyhow!("not on the GPU: {}", names.join(", ")))?;
    let code = program_buffer(gpu, &program)?;
    let cells = program.volume.as_ref().map(|cells| GpuProgram { words: cells.words.clone(), ..GpuProgram::default() });
    let cells = cells.map(|cells| program_buffer(gpu, &cells)).transpose()?;
    let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
    let count = places.len().max(1) as u64;
    let asked = gpu.create_buffer("generator places", count * 12, usage, MemoryLocation::CpuToGpu)?;
    asked.write(0, places);
    let made = gpu.create_buffer("generator made", count * PLACE_WORDS as u64 * 4, usage, MemoryLocation::GpuToCpu)?;
    let record =
        gpu.create_buffer("generator record", size_of::<GpuWorldMake>() as u64, usage, MemoryLocation::CpuToGpu)?;
    let mut make: GpuWorldMake = bytemuck::Zeroable::zeroed();
    make.program = code.address;
    make.program_words = program.words.len() as u32;
    make.outs = [program.height, program.warmth, program.wetness, program.rock];
    make.candidates = asked.address;
    make.loose = made.address;
    make.candidate_room = places.len() as u32;
    make.voxel = size;
    make.sea_level = world.sea_level();
    let biome_buffer = match biomes {
        Some(biomes) => {
            let words = biome_words(biomes, &mut Vec::new());
            let buffer =
                gpu.create_buffer("generator biomes", words.len() as u64 * 4, usage, MemoryLocation::CpuToGpu)?;
            buffer.write(0, &words);
            make.biomes = buffer.address;
            Some(buffer)
        }
        None => None,
    };
    if let (Some(volume), Some(words)) = (&program.volume, &cells) {
        make.volume = words.address;
        volume_fields(&mut make, volume, size, false);
        make.spread = if volume.spread.is_some() { code.address + program_places(&program)[0] } else { 0 };
    }
    // What the generator's nodes find over every place asked about.
    let found = match program.finds.is_empty() || places.is_empty() {
        true => None,
        false => {
            let (low, high) = places.iter().fold(([f32::MAX; 2], [f32::MIN; 2]), |(low, high), p| {
                ([low[0].min(p[0]), low[1].min(p[2])], [high[0].max(p[0]), high[1].max(p[2])])
            });
            let words = finds::table_over(&program.finds, low, high);
            let buffer =
                gpu.create_buffer("generator finds", words.len() as u64 * 4, usage, MemoryLocation::CpuToGpu)?;
            buffer.write(0, &words);
            make.finds = buffer.address;
            Some(buffer)
        }
    };
    record.write(0, std::slice::from_ref(&make));
    let push = WorldPush { make: record.address };
    gpu.immediate(|cmd| unsafe {
        gpu.device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, pipelines.voxel_world_places);
        bindless.push(gpu, cmd, &push);
        gpu.device.cmd_dispatch(cmd, (places.len() as u32).div_ceil(64), 1, 1);
    })?;
    let words: &[f32] = bytemuck::cast_slice(&made.read()[..places.len() * PLACE_WORDS * 4]);
    let out = words
        .chunks(PLACE_WORDS)
        .map(|place| [place[0], place[1], place[2], place[3], place[4], place[PLACE_WORDS - 1]])
        .collect();
    for buffer in [code, asked, made, record].into_iter().chain(cells).chain(biome_buffer).chain(found) {
        gpu.destroy_buffer(buffer);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rings_room_is_less_than_the_finests_and_a_generators_plain_ground_less_than_its_own_grass() {
        let plain = GpuProgram::default();
        let caves = GpuProgram { volume: Some(GpuVolume::default()), ..GpuProgram::default() };
        let room = |program: Option<&GpuProgram>, coarser: u32| room_of(program, &[], 79 * 79, 1.0, coarser, BAND);
        // A Volume's rings keep fewer bricks a column than its finest, each coarser no more, to 16 times its voxels.
        let rooms: Vec<Room> = [1, 2, 4, 8, 16, 32].map(|coarser| room(Some(&caves), coarser)).to_vec();
        for pair in rooms.windows(2) {
            assert!(pair[1].brick_pages <= pair[0].brick_pages, "{rooms:?}");
            assert!(pair[1].material_pages <= pair[0].material_pages, "{rooms:?}");
        }
        // Every column of a ring's window is kept, those under the ring inside it too.
        assert!(
            rooms[1].brick_pages < rooms[0].brick_pages * 3 / 4 && rooms[4].brick_pages < rooms[1].brick_pages,
            "{rooms:?}"
        );
        // A generator's ground without a Volume keeps no more than the volume's own grass and flowers, finest or
        // ring, and fewer materials.
        for coarser in [1, 2] {
            let (generated, own) = (room(Some(&plain), coarser), room(None, coarser));
            assert!(generated.brick_pages <= own.brick_pages && generated.material_pages < own.material_pages);
        }
        assert!(room(Some(&plain), 1).brick_pages < room(None, 1).brick_pages);
        // Enough for the most measured, a quarter more: 290 bricks and 21 KB a finest column of a Volume.
        let columns = 79.0 * 79.0;
        let finest = rooms[0];
        let spare = (MAX_JOBS as u64 * SLOT_PAGES) as f64;
        assert!((f64::from(finest.brick_pages) - spare) * PAGE_BRICKS as f64 / columns > 290.0 * 1.25);
    }

    #[test]
    fn a_room_grows_only_where_it_is_filling_by_an_eighth_or_more_and_never_past_its_most() {
        assert_eq!(grown_to(10_000, 1024, 1024, 40_000), 10_000);
        assert_eq!(grown_to(10_000, 1023, 1024, 40_000), 12_048);
        assert_eq!(grown_to(100_000, 0, 1024, 400_000), 112_500);
        assert_eq!(grown_to(39_000, 0, 1024, 40_000), 40_000);
        assert_eq!(grown_to(40_000, 0, 1024, 40_000), 40_000);
    }

    #[test]
    fn the_box_made_all_of_grows_by_each_whole_row_made_and_never_past_a_gap_or_the_window() {
        let window = [0, 0, 10, 10];
        // Made: all but column (3, 8), in the row past the box's far side two rows on.
        let made = |column: [i32; 2]| column != [3, 8];
        assert_eq!(grown_box([4, 4, 6, 6], window, &made), [0, 0, 10, 8]);
        // Made all round: the whole window.
        assert_eq!(grown_box([4, 4, 6, 6], window, &|_| true), window);
        // Nothing made round it: as it was.
        assert_eq!(
            grown_box([4, 4, 6, 6], window, &|c| (4..6).contains(&c[0]) && (4..6).contains(&c[1])),
            [4, 4, 6, 6]
        );
        // An empty box stays empty.
        assert_eq!(grown_box([4, 4, 4, 4], window, &|_| true), [4, 4, 4, 4]);
    }

    #[test]
    fn sixty_kinds_of_building_each_keep_their_colours_in_a_bank_of_their_own_or_a_shared_one() {
        let mut palette: Vec<[u8; 4]> =
            GROUND_COLORS.iter().chain(&GENERATED_COLORS).chain(&PAVING_COLORS).chain(&WATER_COLORS).copied().collect();
        let mut sways = Vec::new();
        let mut tables = Vec::new();
        for kind in 0..60u8 {
            // Thirty colours a kind, all its own but its first, which is the ground's dirt.
            let mut colours: Vec<[u8; 4]> = (0..29u8).map(|k| [kind * 4, k * 8, 255 - kind, 255]).collect();
            colours.insert(0, GROUND_COLORS[1]);
            tables.push((colours.clone(), place_table(&mut palette, &mut sways, &colours, &[])));
        }
        assert!(palette.len() <= MOST_COLOURS, "{} colours", palette.len());
        for (colours, places) in &tables {
            assert_eq!(places[0], 1, "the dirt is the shared dirt");
            // Each colour where the table says, and all a kind's own colours in one bank.
            for (colour, &place) in colours.iter().zip(places) {
                assert_eq!(palette[place as usize][..3], colour[..3]);
            }
            let banks: std::collections::HashSet<_> = places[1..].iter().map(|&p| bank_of(p as usize)).collect();
            assert_eq!(banks.len(), 1, "one bank: {banks:?}");
        }
        // The same kind printed again takes the places it had.
        let again = place_table(&mut palette, &mut sways, &tables[59].0, &[]);
        assert_eq!(again, tables[59].1);
        // A print's foliage keeps a place for each step it moves at, beside the same colour kept still.
        let leaf = [40, 140, 40, 255];
        let places = place_table(&mut palette, &mut sways, &[leaf, leaf, leaf], &[0, 0x80, 0x83]);
        assert_eq!(sways.len(), palette.len());
        assert!(places[0] != places[1] && places[1] != places[2] && places[0] != places[2], "{places:?}");
        assert_eq!([places[0], places[1], places[2]].map(|p| sways[p as usize]), [0, 0x80, 0x83]);
        assert_eq!(place_table(&mut palette, &mut sways, &[leaf], &[0x83]), vec![places[2]]);
        // Over a shared colour's place, a bank's colour says the shared one nearest it.
        let words = palette_words(&palette);
        let at = tables[10].1[5] as usize;
        assert_eq!((words[at] >> 24) as usize, nearest_of(&palette[..SHARED_COLOURS], palette[at]));
    }
}
