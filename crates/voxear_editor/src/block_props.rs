//! A Block World in the Inspector: its tools, **Build** and **Settings**.
//! Under Build, the brush the Scene view builds with (see `block_tools`)
//! and the block it builds with, picked from the project's blocks. Under
//! Settings, the `.blockworld` asset its blocks are, how large a block is,
//! the ground its blocks start as and the blocks that ground is made of,
//! and whether it casts the sun's shadows.
//!
//! A world can hold any block of the project. It numbers a block the first
//! time it holds one, as the brush first builds with it or its ground is
//! first made of it (see [`number_block`]): that numbering is kept in its
//! file and shown nowhere. A block's own look and rules are the block's,
//! edited in the Blocks panel (see `block_database`).
//!
//! A change to the asset's file makes its blocks again at once, or for a
//! large world on other threads, shown as it was until then; the changes
//! built since are kept on them, and kept in the world for saving and undo
//! as a Terrain's are.

use anyhow::{Context, Result};
use std::sync::{Arc, Mutex};
use voxear_assets::{AssetGuid, AssetKind};
use voxear_ecs::{Entity, World};
use voxear_engine::{
    Game,
    blocks::{BlockWorldAsset, Resolved},
    prefab::BlockWorldParts,
    scene_file::{BlockWorldData, BlockWorldSource},
};
use voxear_render::{BlockLook, Renderer};

use voxear_terrain::{
    blocks::{
        BlockMap, BlockWorld,
        block::BlockDef,
        chunk::{AIR, BlockId},
        edits::{self, BlockEdits, Resize},
        file::{BlockCover, BlockFile, BlockKind, BlockLighting, MAX_LOOKS},
        vox::VoxFile,
    },
    generate::WorldGen,
    surfaces::Biome,
};

use crate::{
    fields::{self, Pick},
    props::{Prop, Value},
};

/// Where Add Component puts a new world of blocks' asset, and a new Voxel
/// Terrain's; and where the project's blocks go, as do those made of an
/// older world's kinds, in a folder of that name beside the world.
const FOLDER: &str = "Blocks";
const SMOOTH_FOLDER: &str = "Voxels";
pub(crate) const BLOCKS_FOLDER: &str = "Blocks";

/// Which of a Block World's tools its Inspector shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BlockTool {
    #[default]
    Build,
    Settings,
}

impl BlockTool {
    pub const ALL: [BlockTool; 2] = [BlockTool::Build, BlockTool::Settings];

    pub fn name(self) -> &'static str {
        match self {
            BlockTool::Build => "Build",
            BlockTool::Settings => "Settings",
        }
    }
}

/// What the brush does where it is clicked: puts the picked block against
/// the face under it, takes away the block under it, turns the blocks under
/// it into the picked one, or builds the picked model of blocks standing on
/// the face under it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BlockBrush {
    #[default]
    Place,
    Break,
    Paint,
    /// Puts the blocks under it back as the world's ground was generated,
    /// its world layers with it: what was placed or broken by hand goes.
    Restore,
    /// Paints land into the world's generator, Shift sea; Ctrl smooths.
    Land,
    /// Paints height into the world's generator, Shift lowers; Ctrl smooths.
    Height,
    /// Paints the biome picked, Shift takes it away.
    Biome,
    /// Takes paint away, back to the generator alone.
    Erase,
    /// Paints a World Area on the world's Area map; Shift takes it off.
    Area,
    Model,
    /// Uses the block clicked, as a player would: opens a door, turns a
    /// lever.
    Use,
    /// Links a lever or a button clicked to each block clicked after it, or
    /// takes a link there away.
    Link,
}

impl BlockBrush {
    pub const ALL: [BlockBrush; 12] = [
        BlockBrush::Place,
        BlockBrush::Break,
        BlockBrush::Paint,
        BlockBrush::Model,
        BlockBrush::Use,
        BlockBrush::Link,
        BlockBrush::Restore,
        BlockBrush::Land,
        BlockBrush::Height,
        BlockBrush::Biome,
        BlockBrush::Erase,
        BlockBrush::Area,
    ];

    pub fn name(self) -> &'static str {
        match self {
            BlockBrush::Place => "Place",
            BlockBrush::Break => "Break",
            BlockBrush::Paint => "Paint",
            BlockBrush::Restore => "Restore",
            BlockBrush::Land => "Land",
            BlockBrush::Height => "Height",
            BlockBrush::Biome => "Biome",
            BlockBrush::Erase => "Erase",
            BlockBrush::Area => "Area",
            BlockBrush::Model => "Model",
            BlockBrush::Use => "Use",
            BlockBrush::Link => "Link",
        }
    }
}

/// What the editor is doing with worlds of blocks: the tool shown, the
/// block of the project the brush builds with, the brush, how many blocks
/// across it reaches and the `.vox` model it builds. Kept in the edit
/// world, not saved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockUi {
    pub tool: BlockTool,
    pub block: Option<AssetGuid>,
    pub brush: BlockBrush,
    pub size: u32,
    pub model: Option<AssetGuid>,
    /// The map brushes': how wide in metres, how strong and how much of the
    /// radius eases out, each 0 to 1; and the biome painted, by its place in
    /// the world's list.
    pub paint_radius: f32,
    pub paint_strength: f32,
    pub paint_falloff: f32,
    pub paint_biome: usize,
    /// The World Area the Area brush paints.
    pub paint_area: Option<voxear_ecs::Entity>,
}

impl BlockBrush {
    /// Whether it paints the world's maps rather than its blocks.
    pub fn paints_maps(self) -> bool {
        matches!(self, BlockBrush::Land | BlockBrush::Height | BlockBrush::Biome | BlockBrush::Erase | BlockBrush::Area)
    }
}

impl Default for BlockUi {
    fn default() -> Self {
        Self {
            tool: BlockTool::Build,
            block: None,
            brush: BlockBrush::Place,
            size: 1,
            model: None,
            paint_radius: 40.0,
            paint_strength: 0.3,
            paint_falloff: 0.5,
            paint_biome: 0,
            paint_area: None,
        }
    }
}

/// Worlds' files changed while a number is dragged by its label, kept
/// until it is let go: each world is made again once from the last, not at
/// every step of the drag, as making a large one again takes a while.
#[derive(Default)]
struct HeldFiles {
    holding: bool,
    files: std::collections::HashMap<Entity, BlockFile>,
}

/// The worlds whose generator's graph has a Volume, and so makes their
/// overhangs and caves itself: their own Overhangs and Caves are not shown.
#[derive(Default, PartialEq)]
struct GeneratorVolumes(std::collections::HashSet<Entity>);

/// The generators Move to Generator wrote since the editor last asked, by
/// path.
#[derive(Default)]
struct WrittenGenerators(Vec<String>);

/// The generators Move to Generator wrote since this was last asked, by
/// path: a graph open on one reads its file again, so that its next save
/// keeps what was moved in.
pub fn take_written_generators(world: &mut World) -> Vec<String> {
    world.resource_mut::<WrittenGenerators>().map(|written| std::mem::take(&mut written.0)).unwrap_or_default()
}

/// Whether the world's generator makes its overhangs and caves itself, as
/// last seen (see [`hold`]).
pub fn generator_has_volume(world: &World, entity: Entity) -> bool {
    world.resource::<GeneratorVolumes>().is_some_and(|volumes| volumes.0.contains(&entity))
}

/// Whether the world's own overhangs and caves can move into its
/// generator: its ground is made by a generator that can be read and has
/// no Volume yet.
pub fn can_move_to_generator(game: &Game, entity: Entity) -> bool {
    let world = &game.engine.world;
    let reference = world.get::<BlockWorldAsset>(entity).and_then(|asset| asset.file.generate.as_ref()?.world.clone());
    let guid = reference.and_then(|r| game.content.parse(&r).ok()).and_then(|parsed| parsed.guid());
    guid.is_some_and(|guid| game.content.db().get(guid).is_some()) && !generator_has_volume(world, entity)
}

/// Sees which worlds' generators make their overhangs and caves
/// themselves, for the rows a world shows.
fn see_generators(game: &mut Game) {
    let generated: Vec<(Entity, String)> = game
        .engine
        .world
        .query_ref::<(Entity, &BlockWorldAsset)>()
        .into_iter()
        .filter_map(|(entity, asset)| Some((entity, asset.file.generate.as_ref()?.world.clone()?)))
        .collect();
    let content = &mut game.content;
    let mut own = |reference: &str| content.world_gen(reference).is_some_and(|world| world.volume().is_some());
    let seen = GeneratorVolumes(
        generated.into_iter().filter(|(_, reference)| own(reference)).map(|(entity, _)| entity).collect(),
    );
    if game.engine.world.resource::<GeneratorVolumes>() != Some(&seen) {
        game.engine.world.insert_resource(seen);
    }
}

/// Moves the world's own overhangs and caves into its generator: wired
/// into the generator's graph as the nodes that make them, their amounts
/// shown as rows of the generator's own, and none left on the world. The
/// generator is saved, and every world it makes ground for is made again
/// from it. The ground of a world placed at its generator's own corner is
/// what it was; one placed elsewhere has its caves where the generator's
/// are there.
pub fn move_to_generator(game: &mut Game, renderer: Option<&mut Renderer>, entity: Entity) -> bool {
    let Some(mut file) = file_of(&game.engine.world, entity) else { return false };
    let Some(generate) = file.generate.as_mut() else { return false };
    let Some(reference) = generate.world.clone() else { return false };
    let Some(guid) = game.content.parse(&reference).ok().and_then(|parsed| parsed.guid()) else { return false };
    let Some(path) = game.content.db().get(guid).map(|entry| entry.path.clone()) else { return false };
    // As its file has it. `Content` keeps the generator it had for as long as the ground is the same, and that one
    // is without the nodes moved and the rows exposed since.
    let at = game.project.root.join(&path);
    let read = |text: String| voxear_terrain::generate::WorldGen::parse(&text).ok();
    let written = std::fs::read_to_string(&at).ok().and_then(read);
    let Some(world) = written.filter(|world| world.volume().is_none()) else { return false };
    let own = voxear_terrain::generate::OwnVoxels {
        overhangs: generate.overhangs.max(0.0),
        caves: generate.caves.clamp(0.0, 1.0),
        roof: voxear_terrain::blocks::generate::CAVE_ROOF * file.block_size,
    };
    let mut graph = world.graph().clone();
    if !graph.add_voxels(own, true) {
        return false;
    }
    let text = format!("{}{}", crate::project_files::NEW_WORLD_GEN, world.with_graph(graph).to_text());
    if let Err(error) = std::fs::write(&at, text) {
        tracing::error!("could not save {path}: {error}");
        return false;
    }
    if game.engine.world.resource::<WrittenGenerators>().is_none() {
        game.engine.world.insert_resource(WrittenGenerators::default());
    }
    game.engine.world.resource_mut::<WrittenGenerators>().expect("inserted above").0.push(path.clone());
    (generate.overhangs, generate.caves) = (0.0, 0.0);
    if game.content.forget_world_gen(guid) {
        crate::terrain_props::regenerate(game, guid);
        regenerate(game, guid);
    }
    see_generators(game);
    change_file(game, renderer, entity, file)
}

/// Whether the land the world lays into its generator's graph as it makes
/// ground (its levels, its biomes' land) can be written into the generator:
/// it lays some in, and its generator can be read.
pub fn can_write_land(game: &Game, entity: Entity) -> bool {
    let world = &game.engine.world;
    let Some(generate) = world.get::<BlockWorldAsset>(entity).and_then(|asset| asset.file.generate.as_ref()) else {
        return false;
    };
    let guid = generate.world.as_ref().and_then(|r| game.content.parse(r).ok()).and_then(|parsed| parsed.guid());
    voxear_terrain::blocks::generate::lays_land(generate)
        && guid.is_some_and(|guid| game.content.db().get(guid).is_some())
}

/// What [`write_land`] wrote: the generator, by path, and how many nodes
/// and comments it gained.
#[derive(Clone, Debug, PartialEq)]
pub struct WrittenLand {
    pub path: String,
    pub nodes: usize,
    pub comments: usize,
}

/// Writes the land the world lays into its generator's graph as it makes
/// ground into the generator itself, as nodes of its graph laid out under
/// its own, each part in a comment: its levels, its biomes' land, the
/// rivers, its own overhangs and caves, and its biomes' pillars, bridges
/// and overhangs. The world lays none in from then on and has no Overhangs
/// or Caves of its own, so its ground is what it was, and every node that
/// makes it can be seen and changed in the graph. The generator is saved,
/// and every world it makes ground for is made again from it.
pub fn write_land(game: &mut Game, renderer: Option<&mut Renderer>, entity: Entity) -> Result<WrittenLand, String> {
    let Some(mut file) = file_of(&game.engine.world, entity) else { return Err("it is not a Block World".into()) };
    let block_size = file.block_size;
    let Some(generate) = file.generate.as_mut() else { return Err("its ground is not generated".into()) };
    if !voxear_terrain::blocks::generate::lays_land(generate) {
        return Err("it lays no land into its generator: no Levels and no biome with land of its own".into());
    }
    let Some(reference) = generate.world.clone() else { return Err("it has no generator".into()) };
    let guid = game.content.parse(&reference).ok().and_then(|parsed| parsed.guid());
    let path = guid.and_then(|guid| game.content.db().get(guid).map(|entry| entry.path.clone()));
    let (Some(guid), Some(path)) = (guid, path) else {
        return Err(format!("its generator {reference} is not in the project"));
    };
    // As its file has it, as Move to Generator reads it.
    let at = game.project.root.join(&path);
    let text = std::fs::read_to_string(&at).map_err(|error| format!("could not read {path}: {error}"))?;
    let raw = voxear_terrain::generate::WorldGen::parse(&text)
        .map_err(|error| format!("could not read {path}: {error:#}"))?;
    // The biomes' names, as the world lists those it found.
    let db = game.content.db();
    let names: Vec<String> = generate
        .biomes
        .iter()
        .filter_map(|reference| {
            let guid = game.content.parse(reference).ok()?.guid()?;
            let entry = db.get(guid).filter(|entry| entry.kind == AssetKind::Biome)?;
            Some(file_stem(&entry.path).to_string())
        })
        .collect();
    let Some(graph) = voxear_terrain::blocks::generate::write_land(generate, &raw, block_size, &names) else {
        return Err(format!("{path} holds land written out of a world already"));
    };
    let written = WrittenLand {
        path: path.clone(),
        nodes: graph.nodes.len() - raw.graph().nodes.len(),
        comments: graph.comments.len() - raw.graph().comments.len(),
    };
    let text = format!("{}{}", crate::project_files::NEW_WORLD_GEN, raw.with_graph(graph).to_text());
    std::fs::write(&at, text).map_err(|error| format!("could not save {path}: {error}"))?;
    if game.engine.world.resource::<WrittenGenerators>().is_none() {
        game.engine.world.insert_resource(WrittenGenerators::default());
    }
    game.engine.world.resource_mut::<WrittenGenerators>().expect("inserted above").0.push(path);
    // Its own overhangs and caves are nodes of the graph now, where it had them.
    generate.land_written = true;
    (generate.overhangs, generate.caves) = (0.0, 0.0);
    if game.content.forget_world_gen(guid) {
        crate::terrain_props::regenerate(game, guid);
        regenerate(game, guid);
    }
    see_generators(game);
    change_file(game, renderer, entity, file);
    Ok(written)
}

/// Holds changes to worlds' files from now on while `dragging`, a number
/// dragged by its label; once it is not, makes each world held again from
/// its last file. The Inspector calls it each frame before it reads its
/// rows, so a world made again on letting go is one edit.
pub fn hold(game: &mut Game, mut renderer: Option<&mut Renderer>, dragging: bool) {
    see_generators(game);
    let world = &mut game.engine.world;
    if world.resource::<HeldFiles>().is_none() {
        if !dragging {
            return;
        }
        world.insert_resource(HeldFiles::default());
    }
    let held = world.resource_mut::<HeldFiles>().expect("inserted above");
    held.holding = dragging;
    if dragging || held.files.is_empty() {
        return;
    }
    for (entity, file) in std::mem::take(&mut held.files) {
        change_file(game, renderer.as_deref_mut(), entity, file);
    }
}

/// The file a world of blocks shows: the one held for it while a number is
/// dragged, the one it is being made again from, or its asset's.
fn shown_file(world: &World, entity: Entity) -> Option<&BlockFile> {
    let held = world.resource::<HeldFiles>().and_then(|held| held.files.get(&entity));
    held.or_else(|| making(world, entity).map(|remake| &remake.file))
        .or_else(|| world.get::<BlockWorldAsset>(entity).map(|asset| &asset.file))
}

/// The file a change to a world of blocks starts from: the one it is being
/// made again from, or its asset's.
fn file_of(world: &World, entity: Entity) -> Option<BlockFile> {
    let making = making(world, entity).map(|remake| &remake.file);
    making.or_else(|| world.get::<BlockWorldAsset>(entity).map(|asset| &asset.file)).cloned()
}

/// A world of blocks' file as it is drawn, each block it holds with that
/// block's look: the one it is being made again from, or its asset's.
fn drawn_of(world: &World, entity: Entity) -> Option<&Resolved> {
    let making = making(world, entity).map(|remake| &*remake.drawn);
    making.or_else(|| world.get::<BlockWorldAsset>(entity).map(|asset| &*asset.drawn))
}

/// Worlds of blocks being made again on other threads from a changed file,
/// each too large to make within a frame: until its new blocks are made, a
/// world shows what it was and its Inspector the file it is made from (see
/// [`finish`]).
#[derive(Default)]
struct Making(std::collections::HashMap<Entity, Remake>);

/// A world of blocks being made again: the file it is made from, as it is
/// drawn and at which version of the blocks, what it was made from when it
/// started (its file, its ground and its blocks), and where its new ground
/// and world come once made.
struct Remake {
    file: BlockFile,
    drawn: Arc<Resolved>,
    derived: u64,
    from: (BlockFile, Arc<BlockMap>, Arc<BlockMap>),
    made: Arc<Mutex<Option<(Arc<BlockMap>, BlockWorld)>>>,
}

/// How many columns of blocks a world can have and still be made again
/// within a frame; past it, it is made on other threads (see [`Making`]). A
/// smooth one's count four times, as its faces take longer to work out.
const MADE_AT_ONCE: f32 = 65_536.0;

/// Whether `file`'s world takes too long to make within a frame.
fn made_slowly(file: &BlockFile) -> bool {
    let columns = file.ground.size[0] as f32 * file.ground.size[1] as f32;
    columns * if file.smooth { 4.0 } else { 1.0 } > MADE_AT_ONCE
}

fn making(world: &World, entity: Entity) -> Option<&Remake> {
    world.resource::<Making>().and_then(|making| making.0.get(&entity))
}

/// The worlds of blocks made on other threads, waiting for [`finish`].
pub fn made(world: &World) -> Vec<Entity> {
    let Some(making) = world.resource::<Making>() else { return Vec::new() };
    let done = |remake: &Remake| remake.made.lock().is_ok_and(|made| made.is_some());
    making.0.iter().filter(|(_, remake)| done(remake)).map(|(entity, _)| *entity).collect()
}

/// Puts in world `entity` as it was made on other threads, its asset given
/// the file it was made from; whether it was. One whose blocks, ground or
/// file changed while it was made, as by building, is made again from what
/// it is now instead.
pub fn finish(game: &mut Game, renderer: Option<&mut Renderer>, entity: Entity) -> bool {
    let world = &mut game.engine.world;
    let Some((ground, mut made)) = making(world, entity).and_then(|remake| remake.made.lock().ok()?.take()) else {
        return false;
    };
    let remake = world.resource_mut::<Making>().and_then(|making| making.0.remove(&entity)).expect("found above");
    let (old, base, blocks) = &remake.from;
    let asset =
        world.get::<BlockWorldAsset>(entity).filter(|asset| asset.file == *old && Arc::ptr_eq(&asset.base, base));
    let now = world.get::<BlockWorld>(entity).filter(|now| Arc::ptr_eq(&now.blocks, blocks));
    let (Some(_), Some(now)) = (asset, now) else {
        change_file(game, renderer, entity, remake.file);
        return false;
    };
    made.cast_shadows = now.cast_shadows;
    world.insert(entity, made);
    if let Some(asset) = world.get_mut::<BlockWorldAsset>(entity) {
        (asset.file, asset.base, asset.drawn, asset.derived) =
            (remake.file, ground, remake.drawn.clone(), remake.derived);
    }
    restyle(game, renderer, entity, &remake.drawn);
    true
}

/// Lets go of every world of blocks being made again, each left as it is,
/// as when an edit is undone or done again.
pub fn stop_making(world: &mut World) {
    if let Some(making) = world.resource_mut::<Making>() {
        making.0.clear();
    }
}

/// Starts making world `entity` again from `file`, drawn as `drawn` at
/// blocks' version `derived`, on another thread, from what it is now
/// (`from`: its file, its ground and its world), kept in [`Making`] until
/// [`finish`] puts it in.
fn start_making(
    world: &mut World,
    entity: Entity,
    (file, drawn, derived): (BlockFile, Arc<Resolved>, u64),
    (old, base, blocks): (BlockFile, Arc<BlockMap>, BlockWorld),
    carried: Option<BlockEdits>,
    generator: Option<Arc<WorldGen>>,
) {
    let made = Arc::new(Mutex::new(None));
    let from = (old.clone(), base.clone(), blocks.blocks.clone());
    let (job, making, drawing) = (made.clone(), file.clone(), drawn.clone());
    voxear_terrain::workers::spawn(move || {
        let ground = Arc::new(making.make_ground(generator.as_deref()));
        // Let go of while its ground was made, as when another file took its place: nothing more to make.
        if Arc::strong_count(&job) == 1 {
            return;
        }
        let world = made_on((&making, &drawing), &ground, (&old, &base, &blocks), carried);
        *job.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some((ground, world));
    });
    if world.resource::<Making>().is_none() {
        world.insert_resource(Making::default());
    }
    let remake = Remake { file, drawn, derived, from, made };
    world.resource_mut::<Making>().expect("inserted above").0.insert(entity, remake);
}

/// The editor's block tools as they are.
pub fn ui(world: &World) -> BlockUi {
    world.resource::<BlockUi>().copied().unwrap_or_default()
}

/// The editor's block tools, to change.
pub fn ui_mut(world: &mut World) -> &mut BlockUi {
    if world.resource::<BlockUi>().is_none() {
        world.insert_resource(BlockUi::default());
    }
    world.resource_mut::<BlockUi>().expect("inserted above")
}

/// A value a Block World shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockField {
    Data,
    BlockSize,
    /// Whether it is drawn smooth: a Voxel Terrain.
    Smooth,
    /// How many small cubes its cubes' faces are drawn as made of along a
    /// block's side, and how many deep they sink.
    Voxels,
    Relief,
    /// How its faces take the light from all round them, and the colour
    /// and strength of the light its blocks give (see
    /// `voxear_terrain::blocks::file::BlockLighting`).
    Lighting,
    GlowColor,
    Glow,
    /// How many blocks its ground reaches along x and z, and how many up.
    GroundSize,
    GroundHeight,
    Shadows,
    /// Whether its ground is flat or made by a world generator, and then
    /// which generator, from where in its world, down to which block, how
    /// far its surface is pushed in and out, and how much is caves.
    Ground,
    Generator,
    Offset,
    Lowest,
    /// Whether its generated ground has a floor at its bottom that nothing
    /// digs through or falls past, of which block, and how many deep.
    Floor,
    FloorBlock,
    FloorDepth,
    Overhangs,
    Caves,
    /// Whether rivers run down its generated ground, where its generator
    /// makes no water of its own.
    Rivers,
    /// Whether its generated ground's top is laid in half blocks, slabs of
    /// its top blocks where it lies half a block higher.
    Slabs,
    /// How far from its start its biomes' own land starts to rise: the
    /// ground nearer is the generator's own.
    LandFrom,
    /// How far apart its biomes' regions are, each one biome through:
    /// nothing for each place to take the biome its climate is nearest.
    BiomeSize,
    /// Whether its generated land lies in levels: areas at a few set
    /// heights with sheer walls between, how many, from what height to
    /// what, how wide an area is, how much of the walls are ramps, and how
    /// often each character of area comes, and how much of the world lies
    /// under open ocean.
    Levels,
    LevelCount,
    LevelLow,
    LevelHigh,
    AreaSize,
    Ramps,
    Plains,
    Rolling,
    Steps,
    Canyons,
    Spires,
    Peaks,
    Basins,
    Oceans,
    /// Whether its generated ground goes on without end, made round the
    /// camera, and how far its own chunks and its coarser ones reach.
    Endless,
    ViewDistance,
    FarDistance,
    /// Whether a world without end is streamed only to a set size, how many
    /// blocks it reaches along X and Z, and what lies past its edge: the
    /// sea, how deep, how far in the coast begins; nothing; or cliffs, how
    /// high.
    SetSize,
    WorldSize,
    /// Whether flat ground is made round the camera as it goes, so it can be
    /// any size: it becomes ground generated flat, streamed to its size.
    Streamed,
    Edge,
    EdgeWidth,
    SeaDepth,
    CliffHeight,
    /// The blocks its ground is made of: its top, the layers under it and
    /// how deep they go, and the rest; and the block its generated ground's
    /// sea is filled with.
    TopBlock,
    UnderBlock,
    UnderDepth,
    BaseBlock,
    SeaBlock,
    /// The brush: what it does, and how many blocks across or the model it
    /// builds.
    Brush,
    BrushSize,
    PaintRadius,
    PaintStrength,
    PaintFalloff,
    PaintBiome,
    PaintArea,
    Model,
    /// The block of the project the brush builds with.
    Block,
    /// The biomes its generated ground has: where its list of them goes
    /// among its rows (see `block_panel`), and the one to add to it.
    Biomes,
    NewBiome,
    /// The structures its generator builds, in the order it tries them:
    /// where their list goes among its rows (see `block_panel`), and the one
    /// to add to it.
    Structures,
    NewStructure,
    /// Where the brush's block covers this world's generated ground:
    /// whether it does, by which biome, between which temperatures,
    /// humidities and heights, and how many blocks deep.
    Cover,
    CoverBiome,
    TemperatureMask,
    Temperatures,
    HumidityMask,
    Humidities,
    HeightMask,
    Heights,
    CoverDepth,
    /// A model picked here becomes a Foliage under the world that grows by
    /// itself on its ground (see `objs::create_grown_plant`).
    AddPlant,
}

use BlockField as F;

/// The values a Block World shows, for the tool showing: its asset's where
/// it has one.
pub fn props(world: &World, entity: Entity) -> Vec<Prop> {
    let state = ui(world);
    let file = drawn_of(world, entity);
    let fields = match (state.tool, file) {
        (BlockTool::Build, Some(file)) => {
            // A model brings its own colours; any other brush builds with the block picked.
            if state.brush == BlockBrush::Model {
                vec![F::Brush, F::Model]
            } else if state.brush.paints_maps() {
                // The map brushes paint the generator's land, height and biomes, metres across.
                let mut fields = vec![F::Brush, F::PaintRadius, F::PaintStrength, F::PaintFalloff];
                if state.brush == BlockBrush::Biome {
                    fields.push(F::PaintBiome);
                }
                if state.brush == BlockBrush::Area {
                    fields = vec![F::Brush, F::PaintRadius, F::PaintArea];
                }
                fields
            } else {
                let mut fields = vec![F::Brush, F::BrushSize, F::Block];
                let held = held_at(world, entity).and_then(|at| file.blocks.get(at));
                // Covers lay a block on generated ground; its sea, water. A world that lists biomes takes its ground's
                // blocks from them, and shows no covers to set.
                let covered = file.generate.as_ref().is_some_and(|generate| generate.biomes.is_empty());
                if covered && state.block.is_some() && !held.is_some_and(|kind| kind.water) {
                    fields.push(F::Cover);
                    if let Some(cover) = held.and_then(|kind| kind.cover) {
                        fields.extend([F::CoverBiome, F::TemperatureMask]);
                        fields.extend(cover.temperature.map(|_| F::Temperatures));
                        fields.push(F::HumidityMask);
                        fields.extend(cover.humidity.map(|_| F::Humidities));
                        fields.push(F::HeightMask);
                        fields.extend(cover.height.map(|_| F::Heights));
                        fields.push(F::CoverDepth);
                    }
                }
                fields
            }
        }
        (BlockTool::Build, None) => vec![F::Data],
        (BlockTool::Settings, Some(file)) => {
            let mut fields = vec![F::Data, F::BlockSize, F::Smooth];
            // Cubes' faces can be cut into small cubes, and a smooth surface's flat ground and cliffs.
            fields.push(F::Voxels);
            if file.voxels > 0 {
                fields.push(F::Relief);
            }
            if !file.smooth {
                // Lit by its blocks' light, or as the scene is; a smooth surface is lit as the scene is.
                fields.push(F::Lighting);
                if file.lighting.is_blocks() {
                    fields.extend([F::GlowColor, F::Glow]);
                }
            }
            fields.push(F::Ground);
            // A generator whose graph has a Volume makes the overhangs and caves itself.
            let own_voxels = if generator_has_volume(world, entity) { vec![] } else { vec![F::Overhangs, F::Caves] };
            match file.generate {
                Some(ref generate) => {
                    fields.extend([F::Generator, F::Offset, F::Endless]);
                    match generate.endless {
                        Some(endless) => {
                            fields.extend([F::ViewDistance, F::FarDistance, F::SetSize]);
                            if endless.size.is_some() {
                                fields.extend([F::WorldSize, F::Edge]);
                                use voxear_terrain::blocks::generate::WorldEdgeKind as E;
                                match endless.edge {
                                    E::Sea => fields.extend([F::SeaDepth, F::EdgeWidth]),
                                    E::Cliffs => fields.extend([F::CliffHeight, F::EdgeWidth]),
                                    E::Nothing => {}
                                }
                            }
                        }
                        None => fields.push(F::GroundSize),
                    }
                    fields.extend([F::Lowest, F::Floor]);
                    if generate.floor.on {
                        fields.extend([F::FloorBlock, F::FloorDepth]);
                    }
                    fields.extend(own_voxels);
                    fields.extend([F::Rivers, F::Slabs]);
                    fields.extend([F::Biomes, F::Structures]);
                    // Where the land lies in levels, its areas are the biomes' regions.
                    match generate.levels {
                        Some(_) => fields.extend([
                            F::Levels,
                            F::LevelCount,
                            F::LevelLow,
                            F::LevelHigh,
                            F::AreaSize,
                            F::Ramps,
                            F::Plains,
                            F::Rolling,
                            F::Steps,
                            F::Canyons,
                            F::Spires,
                            F::Peaks,
                            F::Basins,
                            F::Oceans,
                        ]),
                        None => fields.extend([F::BiomeSize, F::Levels]),
                    }
                    fields.push(F::LandFrom);
                }
                None => fields.extend([F::GroundSize, F::GroundHeight, F::Streamed]),
            }
            fields.extend([F::TopBlock, F::UnderBlock, F::UnderDepth, F::BaseBlock]);
            if file.generate.is_some() {
                fields.push(F::SeaBlock);
            }
            fields.extend([F::Shadows, F::AddPlant]);
            fields
        }
        (BlockTool::Settings, None) => vec![F::Data, F::Shadows],
    };
    fields.into_iter().map(Prop::BlockWorld).collect()
}

pub fn label(field: BlockField) -> &'static str {
    match field {
        F::Data => "Data",
        F::AddPlant => "Add plant",
        F::BlockSize => "Block size",
        F::Smooth => "Smooth",
        F::Voxels => "Voxels",
        F::Relief => "Relief",
        F::Lighting => "Lighting",
        F::GlowColor => "Light color",
        F::Glow => "Light strength",
        F::GroundSize => "Ground size",
        F::GroundHeight => "Ground height",
        F::Shadows => "Cast shadows",
        F::Brush => "Brush",
        F::BrushSize => "Size",
        F::PaintRadius => "Radius",
        F::PaintStrength => "Strength",
        F::PaintFalloff => "Falloff",
        F::PaintBiome => "Biome",
        F::PaintArea => "World Area",
        F::Model => "Model",
        F::Block => "Block",
        F::Biomes => "Biomes",
        F::NewBiome => "Biome",
        F::Structures => "Structures",
        F::NewStructure => "Structure",
        F::Ground => "Ground",
        F::Generator => "Generator",
        F::Offset => "Offset",
        F::Lowest => "Lowest block",
        F::Floor => "Floor",
        F::FloorBlock => "Floor block",
        F::FloorDepth => "Floor depth",
        F::Overhangs => "Overhangs",
        F::Caves => "Caves",
        F::Rivers => "Rivers",
        F::Slabs => "Slabs",
        F::LandFrom => "Land from",
        F::BiomeSize => "Biome size",
        F::Levels => "Levels",
        F::LevelCount => "Level count",
        F::LevelLow => "Lowest level",
        F::LevelHigh => "Highest level",
        F::AreaSize => "Area size",
        F::Ramps => "Ramps",
        F::Plains => "Plains",
        F::Rolling => "Rolling",
        F::Steps => "Steps",
        F::Canyons => "Canyons",
        F::Spires => "Spires",
        F::Peaks => "Peaks",
        F::Basins => "Basins",
        F::Oceans => "Oceans",
        F::Endless => "Endless",
        F::ViewDistance => "View distance",
        F::FarDistance => "Far distance",
        F::SetSize => "Set size",
        F::Streamed => "Streamed",
        F::WorldSize => "World size",
        F::Edge => "Edge",
        F::EdgeWidth => "Edge width",
        F::SeaDepth => "Sea depth",
        F::CliffHeight => "Cliff height",
        F::TopBlock => "Top block",
        F::UnderBlock => "Under block",
        F::UnderDepth => "Under depth",
        F::BaseBlock => "Base block",
        F::SeaBlock => "Sea block",
        F::Cover => "Cover",
        F::CoverBiome => "Biome",
        F::TemperatureMask => "Temperature",
        F::Temperatures => "Temperatures",
        F::HumidityMask => "Humidity",
        F::Humidities => "Humidities",
        F::HeightMask => "Height",
        F::Heights => "Heights",
        F::CoverDepth => "Depth",
    }
}

/// The name a prefab's locks give the value.
pub fn key(field: BlockField) -> &'static str {
    match field {
        F::Data => "data",
        F::Shadows => "cast_shadows",
        // The rest are the asset's or the editor's, not the scene's.
        _ => "",
    }
}

pub fn unit(field: BlockField) -> Option<&'static str> {
    match field {
        F::BlockSize
        | F::Offset
        | F::Overhangs
        | F::Heights
        | F::ViewDistance
        | F::FarDistance
        | F::EdgeWidth
        | F::SeaDepth
        | F::CliffHeight
        | F::LandFrom
        | F::BiomeSize
        | F::LevelLow
        | F::LevelHigh
        | F::AreaSize => Some("m"),
        F::Temperatures => Some("°C"),
        _ => None,
    }
}

/// How a world of cubes may be lit, each with the name its menu shows.
const LIGHTINGS: [(BlockLighting, &str); 2] = [(BlockLighting::Blocks, "Block Light"), (BlockLighting::Scene, "Scene")];

/// The range a value's slider spans, for those shown as sliders.
pub fn range(field: BlockField) -> Option<[f32; 2]> {
    match field {
        F::Caves | F::Ramps => Some([0.0, 1.0]),
        F::Oceans => Some([0.0, 0.97]),
        F::Glow => Some([0.0, 4.0]),
        F::Plains | F::Rolling | F::Steps | F::Canyons | F::Spires | F::Peaks | F::Basins => Some([0.0, 4.0]),
        _ => None,
    }
}

/// Whether the value is an asset picked from a list.
pub fn is_picked(field: BlockField) -> bool {
    takes(field).is_some()
}

/// Whether the value is a block of the project's.
pub fn is_block(field: BlockField) -> bool {
    takes(field) == Some(AssetKind::Block)
}

/// The kind of asset the value is, for those picked from a list.
fn takes(field: BlockField) -> Option<AssetKind> {
    match field {
        F::Data => Some(AssetKind::BlockWorld),
        F::Generator => Some(AssetKind::WorldGen),
        F::Model => Some(AssetKind::VoxModel),
        F::AddPlant => Some(AssetKind::Model),
        F::Block | F::TopBlock | F::UnderBlock | F::BaseBlock | F::SeaBlock | F::FloorBlock => {
            Some(AssetKind::Block)
        }
        F::NewBiome => Some(AssetKind::Biome),
        F::NewStructure => Some(AssetKind::Structure),
        _ => None,
    }
}

/// What the picker of an asset's value calls what it takes.
pub fn takes_name(field: BlockField) -> &'static str {
    match takes(field) {
        Some(AssetKind::Block) => "Block",
        Some(AssetKind::Biome) => "Biome",
        Some(AssetKind::WorldGen) => "Generator",
        Some(AssetKind::VoxModel | AssetKind::Model) => "Model",
        _ => "Block World",
    }
}

/// The number `file` has the block at `guid` by, where it holds it.
fn number_in(game: &Game, file: &BlockFile, guid: AssetGuid) -> Option<BlockId> {
    let is = |kind: &BlockKind| {
        let block = kind.block.as_deref().filter(|_| kind.is_live())?;
        game.content.parse(block).ok()?.guid()
    };
    file.blocks.iter().position(|kind| is(kind) == Some(guid)).map(|at| (at + 1) as BlockId)
}

/// The place in the world's palette of the block the brush builds with,
/// where the world holds it.
fn held_at(world: &World, entity: Entity) -> Option<usize> {
    let number = drawn_of(world, entity)?.number_of(ui(world).block?)?;
    Some(usize::from(number) - 1)
}

/// The number the world on `entity` has the block at `guid` by: the one it
/// has, or the next after those it has numbered, which is the block's from
/// now on, kept in its file. None where the world can draw no more, which
/// it says once.
pub(crate) fn number_block(
    game: &mut Game,
    renderer: Option<&mut Renderer>,
    entity: Entity,
    guid: AssetGuid,
) -> Option<BlockId> {
    let mut file = file_of(&game.engine.world, entity)?;
    let number = number_into(game, entity, &mut file, guid)?;
    change_file(game, renderer, entity, file);
    Some(number)
}

/// As [`number_block`], the block placed in `state`, a byte (see
/// `voxear_terrain::blocks::shape::BlockState`): each state a world holds
/// a block in is a number of its own.
pub(crate) fn number_block_state(
    game: &mut Game,
    renderer: Option<&mut Renderer>,
    entity: Entity,
    guid: AssetGuid,
    state: u8,
) -> Option<BlockId> {
    let known = drawn_of(&game.engine.world, entity).and_then(|drawn| drawn.number_of_state(guid, state));
    if known.is_some() {
        return known;
    }
    let mut file = file_of(&game.engine.world, entity)?;
    let Some((with, _)) = voxear_engine::blocks::with_block_state(&mut game.content, &file, guid, state) else {
        if let Some(world) = game.engine.world.get::<BlockWorldAsset>(entity).map(|asset| asset.guid) {
            voxear_engine::blocks::say_full(&mut game.content, world, guid);
        }
        return None;
    };
    file = with;
    let number = file.blocks.len() as BlockId;
    change_file(game, renderer, entity, file);
    Some(number)
}

/// What painting the block at `guid` puts over each of `over`, blocks of
/// the world on `entity` by their numbers (see
/// `voxear_engine::blocks::painted`): none for a block left as it is. The
/// world numbers what it has not held yet, kept in its file.
pub(crate) fn number_painted(
    game: &mut Game,
    renderer: Option<&mut Renderer>,
    entity: Entity,
    guid: AssetGuid,
    over: &[BlockId],
) -> Vec<(BlockId, Option<BlockId>)> {
    let Some(mut file) = file_of(&game.engine.world, entity) else { return Vec::new() };
    let held = file.blocks.len();
    let painted: Vec<_> = over
        .iter()
        .map(|&block| (block, voxear_engine::blocks::painted(&mut game.content, &mut file, guid, block)))
        .collect();
    if file.blocks.len() > held {
        change_file(game, renderer, entity, file);
    }
    painted
}

/// As [`number_block`], in `file`, the world's file about to be changed.
fn number_into(game: &mut Game, entity: Entity, file: &mut BlockFile, guid: AssetGuid) -> Option<BlockId> {
    if let Some(number) = number_in(game, file, guid) {
        return Some(number);
    }
    let Some((with, _)) = voxear_engine::blocks::with_block(&mut game.content, file, guid) else {
        if let Some(world) = game.engine.world.get::<BlockWorldAsset>(entity).map(|asset| asset.guid) {
            voxear_engine::blocks::say_full(&mut game.content, world, guid);
        }
        return None;
    };
    *file = with;
    Some(file.blocks.len() as BlockId)
}

/// What a row naming one of the world's blocks by its number shows: the
/// block's file, a kind of the world's own by its name, or none for air.
fn block_value(game: &Game, entity: Entity, number: BlockId) -> Value {
    let drawn = drawn_of(&game.engine.world, entity);
    let named = drawn.and_then(|drawn| match drawn.guid(number) {
        Some(guid) => game.content.db().get(guid).map(|entry| entry.path.clone()),
        None => drawn.kind(number).map(|kind| kind.name.clone()),
    });
    Value::Asset(named.unwrap_or_else(|| "None".into()))
}

/// An asset's path, by the reference a file holds, or "None".
fn path_of(game: &Game, reference: Option<&str>) -> String {
    let guid = reference.and_then(|r| game.content.parse(r).ok()).and_then(|reference| reference.guid());
    guid.and_then(|guid| game.content.db().get(guid)).map_or("None".into(), |entry| entry.path.clone())
}

pub fn get(game: &Game, entity: Entity, field: BlockField) -> Option<Value> {
    let world = &game.engine.world;
    // What its rows show: its numbers from its file, as it is held while one is dragged (see `hold`).
    let file = || shown_file(world, entity);
    // Where the block the brush builds with covers this world's ground, where the world holds the block.
    let held = || held_at(world, entity).and_then(|at| file()?.blocks.get(at));
    let cover = || held().and_then(|kind| kind.cover);
    let state = ui(world);
    Some(match field {
        F::Data => Value::Asset(path_of(game, Some(&world.get::<BlockWorldSource>(entity)?.0.data))),
        F::BlockSize => Value::Number(file()?.block_size),
        F::Smooth => Value::Toggle(file()?.smooth),
        F::Voxels => Value::Number(file()?.voxels as f32),
        F::Relief => Value::Number(file()?.relief),
        F::Lighting => {
            let lighting = file()?.lighting;
            let at = LIGHTINGS.iter().position(|(kind, _)| *kind == lighting).unwrap_or_default();
            Value::Choice(at, LIGHTINGS.iter().map(|(_, name)| name.to_string()).collect())
        }
        F::GlowColor => Value::Color(file()?.glow_color),
        F::Glow => Value::Number(file()?.glow),
        F::GroundSize => Value::Vector(file()?.ground.size.map(|v| v as f32).to_vec()),
        F::Streamed => Value::Toggle(file()?.generate.as_ref().is_some_and(|g| g.endless.is_some())),
        F::GroundHeight => Value::Number(file()?.ground.height as f32),
        F::Shadows => Value::Toggle(world.get::<BlockWorld>(entity)?.cast_shadows),
        F::Brush => {
            let at = BlockBrush::ALL.iter().position(|&b| b == state.brush).unwrap_or_default();
            Value::Choice(at, BlockBrush::ALL.iter().map(|b| b.name().to_string()).collect())
        }
        F::BrushSize => Value::Number(state.size as f32),
        F::PaintRadius => Value::Number(state.paint_radius),
        F::PaintStrength => Value::Number(state.paint_strength),
        F::PaintFalloff => Value::Number(state.paint_falloff),
        F::PaintBiome => {
            let names: Vec<String> = file()?
                .generate
                .as_ref()?
                .biomes
                .iter()
                .map(|reference| {
                    let path = path_of(game, Some(reference.as_str()));
                    std::path::Path::new(&path)
                        .file_stem()
                        .map_or(path.clone(), |stem| stem.to_string_lossy().into_owned())
                })
                .collect();
            Value::Choice(state.paint_biome.min(names.len().saturating_sub(1)), names)
        }
        F::PaintArea => {
            let areas = world_areas(world);
            let names = areas.iter().map(|(_, name)| name.clone()).collect::<Vec<_>>();
            let at = state.paint_area.and_then(|picked| areas.iter().position(|(obj, _)| *obj == picked));
            match names.is_empty() {
                true => Value::Choice(0, vec!["None".into()]),
                false => Value::Choice(at.unwrap_or(0), names),
            }
        }
        F::Model => Value::Asset(
            state.model.and_then(|guid| game.content.db().get(guid)).map_or("None".into(), |e| e.path.clone()),
        ),
        F::Block => Value::Asset(
            state.block.and_then(|guid| game.content.db().get(guid)).map_or("None".into(), |e| e.path.clone()),
        ),
        // The list is the panel's to show; the one to add is picked into it.
        F::Biomes | F::Structures => Value::Fixed(String::new()),
        F::NewBiome | F::NewStructure => Value::Asset(String::new()),
        F::Ground => {
            let names = ["Flat", "Generated"].map(String::from).to_vec();
            Value::Choice(usize::from(file()?.generate.is_some()), names)
        }
        F::Generator => Value::Asset(path_of(game, file()?.generate.as_ref()?.world.as_deref())),
        F::Offset => Value::Vector(file()?.generate.as_ref()?.position.to_vec()),
        F::Lowest => Value::Number(file()?.generate.as_ref()?.bottom as f32),
        F::Floor => Value::Toggle(file()?.generate.as_ref()?.floor.on),
        F::FloorBlock => block_value(game, entity, file()?.generate.as_ref()?.floor.block),
        F::FloorDepth => Value::Whole(file()?.generate.as_ref()?.floor.depth.into()),
        F::Overhangs => Value::Number(file()?.generate.as_ref()?.overhangs),
        F::Caves => Value::Number(file()?.generate.as_ref()?.caves),
        F::Rivers => Value::Toggle(file()?.generate.as_ref()?.rivers),
        F::LandFrom => Value::Number(file()?.generate.as_ref()?.land_from),
        F::BiomeSize => Value::Number(file()?.generate.as_ref()?.biome_size),
        F::Levels => Value::Toggle(file()?.generate.as_ref()?.levels.is_some()),
        F::LevelCount => Value::Whole(file()?.generate.as_ref()?.levels.as_ref()?.levels.into()),
        F::LevelLow => Value::Number(file()?.generate.as_ref()?.levels.as_ref()?.low),
        F::LevelHigh => Value::Number(file()?.generate.as_ref()?.levels.as_ref()?.high),
        F::AreaSize => Value::Number(file()?.generate.as_ref()?.levels.as_ref()?.size),
        F::Ramps => Value::Number(file()?.generate.as_ref()?.levels.as_ref()?.ramps),
        F::Oceans => Value::Number(file()?.generate.as_ref()?.levels.as_ref()?.oceans),
        F::Plains | F::Rolling | F::Steps | F::Canyons | F::Spires | F::Peaks | F::Basins => {
            let levels = file()?.generate.as_ref()?.levels.as_ref()?;
            Value::Number(levels.characters()[character_of(field)?])
        }
        F::Slabs => Value::Toggle(file()?.generate.as_ref()?.slabs),
        F::Endless => Value::Toggle(file()?.generate.as_ref()?.endless.is_some()),
        F::ViewDistance => Value::Number(file()?.generate.as_ref()?.endless?.distance),
        F::FarDistance => Value::Number(file()?.generate.as_ref()?.endless?.far),
        F::SetSize => Value::Toggle(file()?.generate.as_ref()?.endless?.size.is_some()),
        F::WorldSize => {
            let size = file()?.generate.as_ref()?.endless?.size?;
            Value::Vector(size.map(|blocks| blocks as f32).to_vec())
        }
        F::Edge => {
            use voxear_terrain::blocks::generate::WorldEdgeKind;
            let edge = file()?.generate.as_ref()?.endless?.edge;
            let at = WorldEdgeKind::ALL.iter().position(|&kind| kind == edge).unwrap_or(0);
            Value::Choice(at, WorldEdgeKind::ALL.iter().map(|kind| kind.name().to_string()).collect())
        }
        F::EdgeWidth => Value::Number(file()?.generate.as_ref()?.endless?.edge_width),
        F::SeaDepth => Value::Number(file()?.generate.as_ref()?.endless?.edge_depth),
        F::CliffHeight => Value::Number(file()?.generate.as_ref()?.endless?.edge_height),
        F::TopBlock => block_value(game, entity, file()?.ground.top),
        F::UnderBlock => block_value(game, entity, file()?.ground.under),
        F::UnderDepth => Value::Number(file()?.ground.under_depth as f32),
        F::BaseBlock => block_value(game, entity, file()?.ground.bottom),
        F::SeaBlock => block_value(game, entity, file()?.generate.as_ref()?.sea),
        F::Cover => Value::Toggle(cover().is_some()),
        // Nothing is kept here: a model picked is made a plant at once.
        F::AddPlant => Value::Asset("None".into()),
        F::CoverBiome => {
            // Any, each biome, and its own ranges where they are none's.
            let cover = cover()?;
            let mut names = vec!["Any".to_string()];
            names.extend(Biome::ALL.map(|biome| biome.name().to_string()));
            let ranges = (cover.temperature, cover.humidity);
            let at = match Biome::ALL.iter().position(|biome| biome.ranges() == ranges) {
                _ if ranges == (None, None) => 0,
                Some(at) => at + 1,
                None => {
                    names.push("Custom".to_string());
                    names.len() - 1
                }
            };
            Value::Choice(at, names)
        }
        F::TemperatureMask => Value::Toggle(cover()?.temperature.is_some()),
        F::Temperatures => Value::Vector(cover()?.temperature?.to_vec()),
        F::HumidityMask => Value::Toggle(cover()?.humidity.is_some()),
        F::Humidities => Value::Vector(cover()?.humidity?.to_vec()),
        F::HeightMask => Value::Toggle(cover()?.height.is_some()),
        F::Heights => Value::Vector(cover()?.height?.to_vec()),
        F::CoverDepth => Value::Number(cover()?.depth as f32),
    })
}

fn pair(value: &Value) -> Option<[f32; 2]> {
    match value {
        Value::Vector(v) if v.len() >= 2 => Some([v[0].min(v[1]), v[0].max(v[1])]),
        _ => None,
    }
}

/// Sets one of a cover's values.
fn set_cover(cover: &mut BlockCover, field: BlockField, value: &Value) {
    match (field, value) {
        (F::CoverBiome, Value::Choice(at, _)) => match at.checked_sub(1).and_then(|at| Biome::ALL.get(at)) {
            Some(biome) => (cover.temperature, cover.humidity) = biome.ranges(),
            None if *at == 0 => (cover.temperature, cover.humidity) = (None, None),
            None => {}
        },
        (F::TemperatureMask, Value::Toggle(on)) => {
            cover.temperature = on.then_some(cover.temperature.unwrap_or([-10.0, 0.0]))
        }
        (F::Temperatures, v) => cover.temperature = pair(v).or(cover.temperature),
        (F::HumidityMask, Value::Toggle(on)) => cover.humidity = on.then_some(cover.humidity.unwrap_or([0.0, 0.5])),
        (F::Humidities, v) => cover.humidity = pair(v).map(|r| r.map(|h| h.clamp(0.0, 1.0))).or(cover.humidity),
        (F::HeightMask, Value::Toggle(on)) => cover.height = on.then_some(cover.height.unwrap_or([0.0, 100.0])),
        (F::Heights, v) => cover.height = pair(v).or(cover.height),
        (F::CoverDepth, v) => cover.depth = number(v).unwrap_or(1.0).round().clamp(1.0, 64.0) as u32,
        _ => {}
    }
}

/// Which of a level world's characters a field weighs, by its place among
/// them.
fn character_of(field: BlockField) -> Option<usize> {
    [F::Plains, F::Rolling, F::Steps, F::Canyons, F::Spires, F::Peaks, F::Basins].iter().position(|&f| f == field)
}

fn number(value: &Value) -> Option<f32> {
    match value {
        Value::Number(n) => Some(*n),
        Value::Whole(n) => Some(*n as f32),
        _ => None,
    }
}

/// Sets a value: the brush's on the editor, whether it casts shadows on
/// the world, the rest on its asset's file, its blocks made again from it.
pub fn set(game: &mut Game, renderer: Option<&mut Renderer>, entity: Entity, field: BlockField, value: Value) -> bool {
    let world = &mut game.engine.world;
    match (field, &value) {
        (F::Shadows, Value::Toggle(on)) => {
            let Some(blocks) = world.get_mut::<BlockWorld>(entity) else { return false };
            blocks.cast_shadows = *on;
            return true;
        }
        (F::Brush, Value::Choice(at, _)) => {
            let brush = BlockBrush::ALL[(*at).min(BlockBrush::ALL.len() - 1)];
            return std::mem::replace(&mut ui_mut(world).brush, brush) != brush;
        }
        (F::BrushSize, v) => {
            let size = number(v).unwrap_or(1.0).round().clamp(1.0, 16.0) as u32;
            return std::mem::replace(&mut ui_mut(world).size, size) != size;
        }
        (F::PaintRadius, v) => {
            let radius = number(v).unwrap_or(40.0).clamp(1.0, 2000.0);
            return std::mem::replace(&mut ui_mut(world).paint_radius, radius) != radius;
        }
        (F::PaintStrength, v) => {
            let strength = number(v).unwrap_or(0.3).clamp(0.0, 1.0);
            return std::mem::replace(&mut ui_mut(world).paint_strength, strength) != strength;
        }
        (F::PaintFalloff, v) => {
            let falloff = number(v).unwrap_or(0.5).clamp(0.0, 1.0);
            return std::mem::replace(&mut ui_mut(world).paint_falloff, falloff) != falloff;
        }
        (F::PaintBiome, Value::Choice(at, _)) => {
            return std::mem::replace(&mut ui_mut(world).paint_biome, *at) != *at;
        }
        (F::PaintArea, Value::Choice(at, _)) => {
            let picked = world_areas(world).get(*at).map(|(obj, _)| *obj);
            return std::mem::replace(&mut ui_mut(world).paint_area, picked) != picked;
        }
        _ => {}
    }
    let Some(mut file) = file_of(world, entity) else { return false };
    let brush = ui(world).block;
    match (field, &value) {
        // Its ground stays as large in metres, counted again in blocks of the new size.
        (F::BlockSize, v) => drop(file.set_block_size(number(v).unwrap_or(file.block_size))),
        (F::Smooth, Value::Toggle(on)) => file.smooth = *on,
        (F::Voxels, v) => {
            let most = voxear_terrain::blocks::file::MOST_VOXELS as f32;
            file.voxels = number(v).map_or(file.voxels, |count| count.round().clamp(0.0, most) as u32);
        }
        (F::Relief, v) => {
            let deepest = voxear_terrain::blocks::file::DEEPEST_RELIEF;
            file.relief = number(v).map_or(file.relief, |deep| (deep * 2.0).round().clamp(0.0, deepest * 2.0) / 2.0);
        }
        (F::Lighting, Value::Choice(at, _)) => file.lighting = LIGHTINGS[(*at).min(LIGHTINGS.len() - 1)].0,
        (F::GlowColor, Value::Color(color)) => file.glow_color = color.map(|c| c.clamp(0.0, 1.0)),
        (F::Glow, v) => {
            let brightest = voxear_render::BlockLight::BRIGHTEST;
            file.glow = number(v).map_or(file.glow, |glow| glow.clamp(0.0, brightest));
        }
        (F::GroundSize, Value::Vector(v)) if v.len() >= 2 => {
            // Past what flat ground made whole can be, it is streamed instead (see `stream_flat`).
            file.ground.size = [v[0], v[1]].map(|n| n.round().clamp(0.0, (1u32 << 30) as f32) as u32);
        }
        (F::GroundHeight, v) => {
            file.ground.height = number(v).unwrap_or(file.ground.height as f32).round().clamp(0.0, 1024.0) as u32;
        }
        (F::Ground, Value::Choice(at, _)) => {
            // Ground newly generated has rivers, and its top laid in half blocks.
            let fresh =
                || voxear_terrain::blocks::generate::BlockGenerate {
                    rivers: true,
                    slabs: true,
                    biome_size: 768.0,
                    ..Default::default()
                };
            let generate = file.generate.clone().unwrap_or_else(fresh);
            file.generate = (*at == 1).then_some(generate);
        }
        (F::Offset, v) => {
            let Some(generate) = &mut file.generate else { return false };
            if let Value::Vector(v) = v
                && v.len() >= 2
            {
                generate.position = [v[0], v[1]];
            }
        }
        (F::Lowest, v) => {
            let Some(generate) = &mut file.generate else { return false };
            generate.bottom = number(v).unwrap_or(generate.bottom as f32).round().clamp(-8192.0, 8192.0) as i32;
        }
        (F::Floor, Value::Toggle(on)) => {
            let Some(generate) = &mut file.generate else { return false };
            generate.floor.on = *on;
        }
        (F::FloorDepth, v) => {
            let Some(generate) = &mut file.generate else { return false };
            let deepest = voxear_terrain::blocks::generate::BlockFloor::DEEPEST as f32;
            generate.floor.depth = number(v).unwrap_or(generate.floor.depth as f32).round().clamp(1.0, deepest) as u32;
        }
        (F::Overhangs, v) => {
            let Some(generate) = &mut file.generate else { return false };
            generate.overhangs = number(v).unwrap_or(generate.overhangs).clamp(0.0, 100.0);
        }
        (F::Caves, v) => {
            let Some(generate) = &mut file.generate else { return false };
            generate.caves = number(v).unwrap_or(generate.caves).clamp(0.0, 1.0);
        }
        (F::Slabs, Value::Toggle(on)) => {
            let Some(generate) = &mut file.generate else { return false };
            generate.slabs = *on;
        }
        (F::Rivers, Value::Toggle(on)) => {
            let Some(generate) = &mut file.generate else { return false };
            generate.rivers = *on;
        }
        (F::LandFrom, v) => {
            let Some(generate) = &mut file.generate else { return false };
            generate.land_from = number(v).unwrap_or(generate.land_from).clamp(0.0, 100_000.0);
        }
        (F::BiomeSize, v) => {
            let Some(generate) = &mut file.generate else { return false };
            // Nothing, or regions at least 64 m apart.
            let size = number(v).unwrap_or(generate.biome_size);
            generate.biome_size = if size <= 0.0 { 0.0 } else { size.clamp(64.0, 20_000.0) };
        }
        (F::Levels, Value::Toggle(on)) => {
            let Some(generate) = &mut file.generate else { return false };
            generate.levels = on.then(|| generate.levels.clone().unwrap_or_default());
        }
        (
            F::LevelCount
            | F::LevelLow
            | F::LevelHigh
            | F::AreaSize
            | F::Ramps
            | F::Plains
            | F::Rolling
            | F::Steps
            | F::Canyons
            | F::Spires
            | F::Peaks
            | F::Basins
            | F::Oceans,
            v,
        ) => {
            let Some(levels) = file.generate.as_mut().and_then(|generate| generate.levels.as_mut()) else { return false };
            let Some(n) = number(v) else { return false };
            match field {
                F::LevelCount => levels.levels = n.round().clamp(1.0, 12.0) as u32,
                F::LevelLow => levels.low = n.clamp(-500.0, 5000.0),
                F::LevelHigh => levels.high = n.clamp(-500.0, 8000.0),
                F::AreaSize => levels.size = n.clamp(200.0, 50_000.0),
                F::Ramps => levels.ramps = n.clamp(0.0, 1.0),
                F::Plains => levels.plains = n.clamp(0.0, 10.0),
                F::Rolling => levels.rolling = n.clamp(0.0, 10.0),
                F::Steps => levels.steps = n.clamp(0.0, 10.0),
                F::Canyons => levels.canyons = n.clamp(0.0, 10.0),
                F::Spires => levels.spires = n.clamp(0.0, 10.0),
                F::Peaks => levels.peaks = n.clamp(0.0, 10.0),
                F::Oceans => levels.oceans = n.clamp(0.0, 0.97),
                _ => levels.basins = n.clamp(0.0, 10.0),
            }
        }
        (F::Endless, Value::Toggle(on)) => {
            let Some(generate) = &mut file.generate else { return false };
            let wide = voxear_terrain::blocks::generate::BlockEndless::wide;
            generate.endless = on.then(|| generate.endless.unwrap_or_else(wide));
        }
        (F::SetSize | F::WorldSize | F::Edge | F::EdgeWidth | F::SeaDepth | F::CliffHeight, v) => {
            use voxear_terrain::blocks::generate::WorldEdgeKind;
            let Some(endless) = file.generate.as_mut().and_then(|g| g.endless.as_mut()) else { return false };
            // As large as a world can be: its blocks are counted from its corner in whole numbers.
            let most = 1u32 << 30;
            match (field, v) {
                // A size to begin with as wide as the flat ground of a set size can be.
                (F::SetSize, Value::Toggle(on)) => endless.size = on.then(|| endless.size.unwrap_or([4096, 4096])),
                (F::WorldSize, Value::Vector(v)) if v.len() >= 2 && endless.size.is_some() => {
                    endless.size = Some([v[0], v[1]].map(|n| n.round().clamp(32.0, most as f32) as u32));
                }
                (F::Edge, Value::Choice(at, _)) => endless.edge = WorldEdgeKind::ALL[(*at).min(2)],
                (F::EdgeWidth, v) => endless.edge_width = number(v).unwrap_or(160.0).clamp(1.0, 10_000.0),
                (F::SeaDepth, v) => endless.edge_depth = number(v).unwrap_or(40.0).clamp(1.0, 10_000.0),
                (F::CliffHeight, v) => endless.edge_height = number(v).unwrap_or(160.0).clamp(1.0, 10_000.0),
                _ => return false,
            }
        }
        (F::ViewDistance | F::FarDistance, v) => {
            let Some(endless) = file.generate.as_mut().and_then(|g| g.endless.as_mut()) else { return false };
            let distance = number(v).unwrap_or(0.0).clamp(16.0, 100_000.0);
            match field {
                F::ViewDistance => endless.distance = distance,
                _ => endless.far = distance,
            }
        }
        (F::UnderDepth, v) => {
            file.ground.under_depth =
                number(v).unwrap_or(file.ground.under_depth as f32).round().clamp(0.0, 256.0) as u32;
        }
        (F::Cover, Value::Toggle(on)) => {
            // A block the world does not hold yet is numbered as it first covers.
            let Some(guid) = brush else { return false };
            let number = match on {
                true => number_into(game, entity, &mut file, guid),
                false => number_in(game, &file, guid),
            };
            let Some(kind) = number.and_then(|number| file.blocks.get_mut(usize::from(number) - 1)) else {
                return false;
            };
            kind.cover = on.then(|| kind.cover.unwrap_or_default());
        }
        (F::CoverBiome | F::TemperatureMask | F::Temperatures | F::HumidityMask | F::Humidities, _)
        | (F::HeightMask | F::Heights | F::CoverDepth, _) => {
            let number = brush.and_then(|guid| number_in(game, &file, guid));
            let kind = number.and_then(|number| file.blocks.get_mut(usize::from(number) - 1));
            let Some(cover) = kind.and_then(|kind| kind.cover.as_mut()) else { return false };
            set_cover(cover, field, &value);
        }
        (F::Streamed, Value::Toggle(on)) if file.generate.is_none() => {
            if !*on {
                return false;
            }
            return match stream_flat(game, entity, &mut file) {
                Ok(()) => change_file(game, renderer, entity, file),
                Err(error) => {
                    tracing::error!("{error:#}");
                    false
                }
            };
        }
        _ => return false,
    }
    let holding = game.engine.world.resource::<HeldFiles>().is_some_and(|held| held.holding);
    let most = voxear_terrain::blocks::file::MOST_ACROSS;
    let too_large = file.generate.is_none() && file.ground.size.iter().any(|&side| side > most);
    // While a number is dragged by its label, its world is made again only once it is let go (see `hold`); flat ground
    // dragged past what can be made whole is shown at the most until then.
    if let Some(held) = game.engine.world.resource_mut::<HeldFiles>().filter(|held| held.holding) {
        let mut shown = file.clone();
        shown.ground.size = shown.ground.size.map(|side| side.min(most));
        return held.files.insert(entity, shown.clone()).is_none_or(|was| was != shown);
    }
    if too_large && !holding {
        if let Err(error) = stream_flat(game, entity, &mut file) {
            tracing::error!("{error:#}");
            file.ground.size = file.ground.size.map(|side| side.min(most));
        }
    }
    change_file(game, renderer, entity, file)
}

/// Makes the flat ground of `file`, the world on `entity`, streamed: a world
/// generator beside its file that makes the same flat ground, at its height,
/// and its ground generated by it without end, made round the camera as it
/// goes, to its size, with nothing past its edge. Its own blocks stay its
/// top, under and base blocks, as ground generated with no biomes takes them.
fn stream_flat(game: &mut Game, entity: Entity, file: &mut BlockFile) -> anyhow::Result<()> {
    use voxear_terrain::{
        blocks::generate::{BlockEndless, BlockGenerate, WorldEdgeKind},
        generate::{
            Graph, NodeKind, WorldGen,
            nodes::{Constant, Output},
        },
    };
    let guid = game.engine.world.get::<BlockWorldAsset>(entity).map(|asset| asset.guid);
    let guid = guid.ok_or_else(|| anyhow::anyhow!("the world has no file"))?;
    let path = game.content.db().get(guid).map(|entry| entry.path.clone());
    let path = path.ok_or_else(|| anyhow::anyhow!("the world's file is not in the project"))?;
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", &path));
    let stem = format!("{} Flat", name.strip_suffix(".blockworld").unwrap_or(name));
    // Its ground's top, in metres over its corner: the generator's height.
    let height = file.ground.height as f32 * file.block_size;
    let mut graph = Graph::default();
    let ground = graph.add(NodeKind::Constant(Constant { value: height }), [0.0, 0.0]);
    let output = graph.add(NodeKind::Output(Output::default()), [240.0, 0.0]);
    anyhow::ensure!(graph.connect(ground, 0, output, Output::HEIGHT), "a flat generator wires up");
    // Its sea well under its ground, so it has none.
    let world = WorldGen::new(1, 1.0, height - 1000.0, graph);
    let root = game.project.root.clone();
    std::fs::create_dir_all(root.join(folder))?;
    let mut file_name = format!("{stem}.worldgen");
    let mut count = 1;
    while root.join(folder).join(&file_name).exists() {
        count += 1;
        file_name = format!("{stem} {count}.worldgen");
    }
    let made = if folder.is_empty() { file_name.clone() } else { format!("{folder}/{file_name}") };
    std::fs::write(root.join(&made), crate::project_files::NEW_WORLD_GEN.to_string() + &world.to_text())?;
    game.content.rescan()?;
    let reference = game.content.parse(&made)?.to_string();
    let size = file.ground.size.map(|side| side.max(32));
    file.generate = Some(BlockGenerate {
        world: Some(reference),
        bottom: 0,
        caves: 0.0,
        overhangs: 0.0,
        endless: Some(BlockEndless { size: Some(size), edge: WorldEdgeKind::Nothing, ..BlockEndless::wide() }),
        ..BlockGenerate::default()
    });
    file.ground.size = size.map(|side| side.min(voxear_terrain::blocks::file::MOST_ACROSS));
    Ok(())
}

/// Puts `file` on the world's asset and makes its blocks again from it: its
/// ground anew where that changed, with the changes built on the old ground
/// kept on it, and its look made again where its faces are drawn another
/// way. A block numbered after those the world has changes neither.
fn change_file(game: &mut Game, renderer: Option<&mut Renderer>, entity: Entity, file: BlockFile) -> bool {
    // Its biomes as it lists them now and as their files have them, the blocks they name numbered.
    let file = voxear_engine::blocks::with_biomes(&mut game.content, &file);
    // One being made again from an earlier file is let go: it is made from this one now.
    let making = game.engine.world.resource_mut::<Making>();
    let was_making = making.is_some_and(|making| making.0.remove(&entity).is_some());
    let world = &game.engine.world;
    let Some(asset) = world.get::<BlockWorldAsset>(entity).cloned() else { return false };
    let (old, base) = (asset.file.clone(), asset.base.clone());
    let Some(blocks) = world.get::<BlockWorld>(entity).cloned() else { return false };
    if old == file {
        return was_making;
    }
    // Its file as it is drawn, each block it holds with that block's look, kept on its asset with the file.
    let drawn = Arc::new(voxear_engine::blocks::resolved(&mut game.content, &file));
    let derived = game.content.blocks_version();
    // Blocks of another size: what was built stays where it was in metres, read again in the new blocks.
    let resized = old.block_size != file.block_size;
    let water = |block: BlockId| voxear_terrain::blocks::is_water(&blocks.faces, block);
    let resize = Resize { from: old.block_size, to: file.block_size, smooth: file.smooth, water: &water };
    // A world without end is made round where it is seen as it goes (see `voxear_engine::blocks::stream`), from its
    // file: only that changes here. One just made endless starts again with nothing made and every change kept.
    let endless = |file: &BlockFile| file.generate.as_ref().is_some_and(|g| g.endless.is_some());
    if endless(&file) {
        let world = &mut game.engine.world;
        if !endless(&old) || resized {
            let changes = match endless(&old) {
                true => voxear_terrain::blocks::stream::all_changes(&base, &blocks.blocks, &asset.pending),
                false => BlockEdits::between(&base, &blocks.blocks),
            };
            let changes = if resized { changes.resized(&resize) } else { changes };
            let (_, faces) = drawn.faces();
            let mut empty = BlockWorld::made(BlockMap::default(), &faces, file.block_size, file.smooth);
            empty.cast_shadows = blocks.cast_shadows;
            empty.floor = file.generate.as_ref().and_then(|generate| generate.floor_top());
            world.insert(entity, empty);
            let pending = Arc::new(changes);
            let kept = BlockWorldAsset { file, base: Arc::default(), pending, drawn: drawn.clone(), derived, ..asset };
            world.insert(entity, kept);
        } else {
            if let Some(kept) = world.get_mut::<BlockWorldAsset>(entity) {
                (kept.file, kept.drawn, kept.derived) = (file, drawn.clone(), derived);
            }
            // A block numbered at the end joins the world's faces at once, so what is built with it this frame is
            // drawn as it; its streamer makes nothing again for it.
            let (_, faces) = drawn.faces();
            if let Some(now) = world.get_mut::<BlockWorld>(entity).filter(|now| faces.starts_with(&now.faces)) {
                now.faces = faces.into();
            }
        }
        restyle(game, renderer, entity, &drawn);
        return true;
    }
    // One no longer endless keeps every change it had, near or away.
    let carried =
        endless(&old).then(|| voxear_terrain::blocks::stream::all_changes(&base, &blocks.blocks, &asset.pending));
    let (_, faces) = drawn.faces();
    // Blocks numbered at the end leave the ground as it was.
    let grounded = old.ground != file.ground
        || old.generate != file.generate
        || old.block_size != file.block_size
        || old.smooth != file.smooth
        || old.blocks.iter().map(|k| k.cover).ne(file.blocks.iter().map(|k| k.cover));
    let (base, remade) = if grounded {
        let generator = voxear_engine::blocks::generator(&mut game.content, &file);
        // A large world is made on other threads, and shows what it was until then.
        if made_slowly(&file) {
            let world = &mut game.engine.world;
            start_making(world, entity, (file, drawn, derived), (old, base, blocks), carried, generator);
            return true;
        }
        let ground = Arc::new(file.make_ground(generator.as_deref()));
        let made = made_on((&file, &drawn), &ground, (&old, &base, &blocks), carried);
        (ground, made)
    } else if *faces != *blocks.faces {
        (base, blocks.restyled(&faces, file.smooth))
    } else {
        (base, blocks)
    };
    let world = &mut game.engine.world;
    world.insert(entity, remade);
    if let Some(asset) = world.get_mut::<BlockWorldAsset>(entity) {
        (asset.file, asset.base, asset.drawn, asset.derived) = (file, base, drawn.clone(), derived);
    }
    restyle(game, renderer, entity, &drawn);
    true
}

/// The world of blocks `file` makes on `ground`, drawn as `drawn`, with
/// what was built on the world `blocks`, which `old` made on `base`, kept on
/// it, where it was in metres where blocks changed size; or, in their
/// place, `carried`, every change a world without end had.
fn made_on(
    (file, drawn): (&BlockFile, &Resolved),
    ground: &Arc<BlockMap>,
    (old, base, blocks): (&BlockFile, &BlockMap, &BlockWorld),
    carried: Option<BlockEdits>,
) -> BlockWorld {
    let resized = old.block_size != file.block_size;
    let water = |block: BlockId| voxear_terrain::blocks::is_water(&blocks.faces, block);
    let resize = Resize { from: old.block_size, to: file.block_size, smooth: file.smooth, water: &water };
    let changes = match carried {
        Some(carried) if resized => carried.resized(&resize),
        Some(carried) => carried,
        None if resized => {
            let mut built = (**ground).clone();
            let cells = edits::changed(base, &blocks.blocks);
            for (at, block, fill) in edits::resized(&cells, Some(&blocks.blocks), &resize) {
                built.set_cell(at, block, fill);
            }
            BlockEdits::between(ground, &built)
        }
        None => BlockEdits::between(base, &blocks.blocks),
    };
    let mut made = voxear_engine::blocks::make(drawn, ground, Some(&changes));
    made.cast_shadows = blocks.cast_shadows;
    made
}

/// Reads the world of blocks `guid` again from its files, as after a tool
/// wrote them, into each Block World drawing it, and returns how many did.
pub fn read_again(game: &mut Game, mut renderer: Option<&mut Renderer>, guid: AssetGuid) -> usize {
    game.content.forget_block_world(guid);
    let content = &game.content;
    let using: Vec<(Entity, BlockWorldData)> = game
        .engine
        .world
        .query_ref::<(Entity, &BlockWorldSource)>()
        .into_iter()
        .filter(|(_, source)| content.parse(&source.0.data).ok().and_then(|r| r.guid()) == Some(guid))
        .map(|(entity, source)| (entity, source.0.clone()))
        .collect();
    let mut read = 0;
    for (entity, data) in using {
        match voxear_engine::prefab::block_world(&mut game.content, renderer.as_deref_mut(), &data) {
            Ok(parts) => {
                put(&mut game.engine.world, entity, parts);
                read += 1;
            }
            Err(error) => tracing::error!("could not read {} again: {error:#}", data.data),
        }
    }
    read
}

/// Makes every world of blocks whose ground the world generator `guid`
/// makes again from it, the changes built on its old ground kept, as after
/// the generator changed.
pub fn regenerate(game: &mut Game, guid: voxear_assets::AssetGuid) {
    let world = &game.engine.world;
    let using: Vec<Entity> = world
        .query_ref::<(Entity, &BlockWorldAsset)>()
        .into_iter()
        .filter(|(_, asset)| {
            // One without end is made again from its generator by its streamer, which sees the generator change.
            if asset.file.generate.as_ref().is_some_and(|g| g.endless.is_some()) {
                return false;
            }
            let reference = asset.file.generate.as_ref().and_then(|g| g.world.as_deref());
            reference.and_then(|r| game.content.parse(r).ok()).and_then(|parsed| parsed.guid()) == Some(guid)
        })
        .map(|(entity, _)| entity)
        .collect();
    for entity in using {
        let world = &game.engine.world;
        let (Some(asset), Some(blocks)) =
            (world.get::<BlockWorldAsset>(entity).cloned(), world.get::<BlockWorld>(entity).cloned())
        else {
            continue;
        };
        let ground = Arc::new(voxear_engine::blocks::ground(&mut game.content, &asset.file));
        let changes = BlockEdits::between(&asset.base, &blocks.blocks);
        let mut made = voxear_engine::blocks::make(&asset.drawn, &ground, Some(&changes));
        made.cast_shadows = blocks.cast_shadows;
        game.engine.world.insert(entity, made);
        game.engine.world.insert(entity, BlockWorldAsset { base: ground, ..asset });
    }
}

/// Gives the world's look its file's surfaces again, each material loaded,
/// where there is a renderer to load them and a look to change.
fn restyle(game: &mut Game, renderer: Option<&mut Renderer>, entity: Entity, file: &voxear_engine::blocks::Resolved) {
    if !game.engine.world.has::<BlockLook>(entity) {
        return;
    }
    let Some(renderer) = renderer else {
        // Without a renderer at hand, the looks it has, each as large as a block.
        if let Some(look) = game.engine.world.get::<BlockLook>(entity).cloned() {
            let size = file.block_size;
            let surfaces: Vec<_> =
                look.surfaces.iter().map(|surface| voxear_render::SurfaceLook { size, ..*surface }).collect();
            let voxels = voxear_render::BlockVoxels { count: file.voxels, relief: file.relief };
            let light = voxear_render::BlockLight {
                kept: file.lighting.is_blocks() && !file.smooth,
                glow: voxear_core::math::Vec3::from(voxear_engine::linear(file.glow_color)) * file.glow,
            };
            game.engine.world.insert(entity, BlockLook { surfaces: surfaces.into(), voxels, light, ..look });
        }
        return;
    };
    match voxear_engine::blocks::look(&mut game.content, renderer, file) {
        Ok(look) => drop(game.engine.world.insert(entity, look)),
        Err(error) => tracing::error!("a world of blocks' look: {error:#}"),
    }
}

/// What a picker offers: the project's worlds of blocks, its blocks, its
/// world generators or its models of small blocks. A ground's block may be
/// none, for air; the brush always builds with some block.
pub fn choices(game: &Game, field: BlockField) -> Vec<(String, Pick)> {
    let Some(kind) = takes(field) else { return Vec::new() };
    let mut found = fields::assets_of(game, Some(kind));
    if matches!(field, F::Block | F::NewBiome | F::NewStructure) {
        found.retain(|(_, pick)| *pick != Pick::Asset(None));
    }
    // A plant to grow: any model, or a starter plant the project has not yet, made as it is picked. Before them,
    // every starter plant at once, and the starter trees of blocks.
    if field == F::AddPlant {
        let has = |path: &str| found.iter().any(|(_, pick)| *pick == Pick::Asset(Some(path.to_string())));
        let sets = [("All Starter Plants", crate::objs::ALL_STARTER_PLANTS), ("Starter Trees of Blocks", crate::objs::STARTER_TREES)];
        let sets = sets.into_iter().map(|(name, pick)| (name.to_string(), Pick::Asset(Some(pick.to_string()))));
        let new = voxear_render::StarterPlant::ALL
            .into_iter()
            .map(|plant| (plant, crate::objs::starter_plant_path(plant)))
            .filter(|(_, path)| !has(path))
            .map(|(plant, path)| (format!("New {}", plant.name()), Pick::Asset(Some(path))));
        let new: Vec<(String, Pick)> = sets.chain(new).collect();
        found.splice(1..1, new);
    }
    found
}

/// Takes what was picked: another asset for its blocks, the block the
/// brush builds with or the model it builds, its generator, or a block its
/// ground is made of, which the world numbers where it has not held it yet.
pub fn pick(
    game: &mut Game,
    renderer: Option<&mut Renderer>,
    entity: Entity,
    field: BlockField,
    choice: &Pick,
) -> bool {
    let Pick::Asset(path) = choice else { return false };
    let reference = match path {
        Some(path) => match game.content.parse(path) {
            Ok(reference) => Some(reference),
            Err(_) => return false,
        },
        None => None,
    };
    let guid = reference.as_ref().and_then(|reference| reference.guid());
    match field {
        F::Model => std::mem::replace(&mut ui_mut(&mut game.engine.world).model, guid) != guid,
        F::Block => guid.is_some_and(|guid| build_with(game, guid)),
        F::NewBiome => guid.is_some_and(|guid| add_biome(game, renderer, entity, guid)),
        F::NewStructure => guid.is_some_and(|guid| list_structures(game, renderer, entity, &[guid])),
        F::Generator => {
            let Some(mut file) = file_of(&game.engine.world, entity) else { return false };
            let Some(generate) = &mut file.generate else { return false };
            // A world first given a generator, listing no biomes, starts with the showcase biomes and their trees.
            let first = generate.world.is_none() && reference.is_some() && generate.biomes.is_empty();
            generate.world = reference.map(|r| r.to_string());
            let mut renderer = renderer;
            let changed = change_file(game, renderer.as_deref_mut(), entity, file);
            if !first {
                return changed;
            }
            match crate::starter_biomes::add_showcase(game, renderer, entity) {
                Ok(listed) => changed || listed,
                Err(error) => {
                    tracing::error!("Could not make the showcase biomes: {error:#}");
                    changed
                }
            }
        }
        F::TopBlock | F::UnderBlock | F::BaseBlock | F::SeaBlock | F::FloorBlock => {
            let Some(mut file) = file_of(&game.engine.world, entity) else { return false };
            let block = match guid {
                Some(guid) => match number_into(game, entity, &mut file, guid) {
                    Some(number) => number,
                    None => return false,
                },
                None => AIR,
            };
            match field {
                F::TopBlock => file.ground.top = block,
                F::UnderBlock => file.ground.under = block,
                F::BaseBlock => file.ground.bottom = block,
                F::FloorBlock => match &mut file.generate {
                    Some(generate) => generate.floor.block = block,
                    None => return false,
                },
                _ => match &mut file.generate {
                    Some(generate) => generate.sea = block,
                    None => return false,
                },
            }
            change_file(game, renderer, entity, file)
        }
        F::Data => {
            let Some(source) = game.engine.world.get::<BlockWorldSource>(entity).cloned() else { return false };
            let data = BlockWorldData { data: reference.map_or_else(String::new, |r| r.to_string()), ..source.0 };
            match voxear_engine::prefab::block_world(&mut game.content, renderer, &data) {
                Ok(parts) => {
                    put(&mut game.engine.world, entity, parts);
                    true
                }
                Err(error) => {
                    tracing::error!("{error:#}");
                    false
                }
            }
        }
        _ => false,
    }
}

/// Picks the block at `guid` for the brush to build with; whether it is
/// another than it was.
pub fn build_with(game: &mut Game, guid: AssetGuid) -> bool {
    // Read now, so the brush knows whether it builds with water.
    if game.content.block(&guid.to_string()).is_none() {
        return false;
    }
    std::mem::replace(&mut ui_mut(&mut game.engine.world).block, Some(guid)) != Some(guid)
}

/// The block the brush builds with, where one is picked and still there.
pub fn built_with(game: &Game) -> Option<AssetGuid> {
    ui(&game.engine.world).block.filter(|&guid| game.content.db().get(guid).is_some())
}

/// Builds `model` in the world, its lowest blocks at `at` and its middle
/// over it: a kind of the world's own for each of its colours the world
/// has none of, as long as it can draw more.
pub(crate) fn place_model(
    game: &mut Game,
    renderer: Option<&mut Renderer>,
    entity: Entity,
    model: &VoxFile,
    at: [i32; 3],
) -> bool {
    let Some(mut file) = file_of(&game.engine.world, entity) else {
        return false;
    };
    let room = MAX_LOOKS.saturating_sub(looks(game, entity));
    let changes = voxear_terrain::blocks::vox::place(&mut file, model, at, room);
    change_file(game, renderer, entity, file);
    let Some(blocks) = game.engine.world.get_mut::<BlockWorld>(entity) else { return false };
    blocks.set_blocks(changes);
    true
}

/// How many ways of drawing a face the world has now, of the `MAX_LOOKS`
/// it can.
fn looks(game: &Game, entity: Entity) -> usize {
    game.engine.world.get::<BlockWorldAsset>(entity).map_or(0, |asset| asset.drawn.looks())
}

/// Shows tool `tool`.
pub fn show_tool(world: &mut World, tool: BlockTool) {
    ui_mut(world).tool = tool;
}

/// Whether a data asset of the project places the block at `guid`: an item
/// it is carried as.
pub(crate) fn placed_by(game: &Game, guid: AssetGuid) -> bool {
    let db = game.content.db();
    db.entries().filter(|entry| entry.kind == AssetKind::Data).any(|entry| {
        let read = std::fs::read_to_string(db.file(&entry.path)).ok();
        let Some(table) = read.and_then(|text| toml::from_str::<toml::Table>(&text).ok()) else { return false };
        let places = table.get("fields").and_then(|fields| fields.get("places")).and_then(toml::Value::as_str);
        places.and_then(|block| game.content.parse(block).ok()).and_then(|block| block.guid()) == Some(guid)
    })
}

/// One of the biomes a world's generated ground lists, as its list shows
/// it: what it is called, its file where the project has it, and its
/// colour once it is read.
#[derive(Clone, Debug, PartialEq)]
pub struct ListedBiome {
    pub name: String,
    pub path: Option<String>,
    pub color: Option<[f32; 3]>,
}

/// The biomes the world's generated ground lists, in its order: those of
/// the file it shows, as held while it is being made again.
pub fn biomes(game: &Game, entity: Entity) -> Vec<ListedBiome> {
    let Some(file) = shown_file(&game.engine.world, entity) else { return Vec::new() };
    let laid = laid_biomes(game, entity);
    let listed = match &laid {
        Some(laid) => laid.as_slice(),
        None => file.generate.as_ref().map(|generate| generate.biomes.as_slice()).unwrap_or_default(),
    };
    let db = game.content.db();
    let shown = |reference: &String| {
        let guid = game.content.parse(reference).ok().and_then(|parsed| parsed.guid());
        let entry = guid.and_then(|guid| db.get(guid)).filter(|entry| entry.kind == AssetKind::Biome);
        ListedBiome {
            name: entry.map_or("Missing Biome".into(), |entry| file_stem(&entry.path).to_string()),
            path: entry.map(|entry| entry.path.clone()),
            color: guid.and_then(|guid| game.content.loaded_biome(guid)).map(|biome| biome.color),
        }
    };
    listed.iter().map(shown).collect()
}

/// The biomes the world's generator lays by its Biome nodes, by reference
/// in the order of their numbers, an empty one for a node with none
/// picked: none where the world's own list says, or its biomes are not
/// read yet.
pub fn laid_biomes(game: &Game, entity: Entity) -> Option<Vec<String>> {
    let asset = game.engine.world.get::<BlockWorldAsset>(entity)?;
    let placed = asset.file.generate.as_ref()?.placed.as_deref()?;
    let layers = placed.biomes.layers()?;
    Some(layers.biome_layers().into_iter().map(|layer| layer.unwrap_or_default().to_string()).collect())
}

/// Whether the world's biomes, and its blocks' covers, can be written into
/// its generator as Biome nodes: it lists any, its generator is in the
/// project and lays none yet.
pub fn can_write_biomes(game: &Game, entity: Entity) -> bool {
    let Some(file) = game.engine.world.get::<BlockWorldAsset>(entity).map(|asset| &asset.file) else { return false };
    let Some(generate) = file.generate.as_ref() else { return false };
    let covers = file.blocks.iter().any(|kind| kind.cover.is_some() && kind.block.is_some());
    let any = !generate.biomes.is_empty() || covers;
    let guid = generate.world.as_ref().and_then(|r| game.content.parse(r).ok()).and_then(|parsed| parsed.guid());
    any && laid_biomes(game, entity).is_none() && guid.is_some_and(|guid| game.content.db().get(guid).is_some())
}

/// What [`write_biomes`] wrote: the generator, by path, how many Biome
/// nodes it gained, and the biomes made for its blocks' covers.
#[derive(Clone, Debug, PartialEq)]
pub struct WrittenBiomes {
    pub path: String,
    pub biomes: usize,
    pub covers: Vec<String>,
}

/// Writes the biomes the world lists into its generator as Biome nodes,
/// each where its climate, height and sunk ground lie, laid as the world
/// chose among them (see `voxear_terrain::generate::written_biomes`); and
/// each block that covers its ground by climate and height as a biome of
/// its own over them, made in the Biomes folder beside its blocks, its
/// top and under the block as deep as it covered. The world then lists
/// none and its blocks cover nothing: its generator lays its biomes. The
/// generator is saved, and every world it makes ground for is made again.
pub fn write_biomes(
    game: &mut Game,
    renderer: Option<&mut Renderer>,
    entity: Entity,
) -> Result<WrittenBiomes, String> {
    use voxear_terrain::generate::{BiomeDef, BiomeGround, written_biomes::Laid};
    if !can_write_biomes(game, entity) {
        return Err("it lists no biomes or covers, or its generator lays biomes already".into());
    }
    let Some(mut file) = file_of(&game.engine.world, entity) else { return Err("it is not a Block World".into()) };
    let Some(generate) = file.generate.clone() else { return Err("its ground is not generated".into()) };
    let Some(reference) = generate.world.clone() else { return Err("it has no generator".into()) };
    let guid = game.content.parse(&reference).ok().and_then(|parsed| parsed.guid());
    let path = guid.and_then(|guid| game.content.db().get(guid).map(|entry| entry.path.clone()));
    let (Some(guid), Some(path)) = (guid, path) else {
        return Err(format!("its generator {reference} is not in the project"));
    };
    let at = game.project.root.join(&path);
    let text = std::fs::read_to_string(&at).map_err(|error| format!("could not read {path}: {error}"))?;
    let raw = voxear_terrain::generate::WorldGen::parse(&text)
        .map_err(|error| format!("could not read {path}: {error:#}"))?;
    let sea = raw.sea_level();
    // The listed biomes, each where it lies.
    let mut biomes = Vec::new();
    for listed in &generate.biomes {
        let Some((guid, biome)) = game.content.biome(listed) else { continue };
        biomes.push(Laid::of(&guid.to_string(), &biome));
    }
    // Each covering block a biome of its own, made beside the world's blocks.
    let world_path = world_path(game, entity).ok_or("the world has no asset")?;
    let blocks_folder = blocks_beside(&world_path);
    let folder = match blocks_folder.rsplit_once('/') {
        Some((beside, _)) => format!("{beside}/Biomes"),
        None => "Biomes".to_string(),
    };
    let root = game.project.root.clone();
    let mut made = Vec::new();
    let mut covering = Vec::new();
    for kind in &file.blocks {
        let (Some(cover), Some(block)) = (kind.cover, kind.block.as_ref()) else { continue };
        let name = block
            .parse::<AssetGuid>()
            .ok()
            .and_then(|guid| game.content.db().get(guid).map(|entry| file_stem(&entry.path).to_string()))
            .unwrap_or_else(|| file_stem(block).to_string());
        let biome = BiomeDef {
            ground: BiomeGround {
                top: Some(block.clone()),
                under: Some(block.clone()),
                under_depth: cover.depth.max(1) - 1,
                ..BiomeGround::default()
            },
            temperature: cover.temperature.unwrap_or([-100.0, 100.0]),
            humidity: cover.humidity.unwrap_or([0.0, 1.0]),
            ..BiomeDef::default()
        };
        let biome_path = format!("{folder}/{name} Cover.biome");
        if !root.join(&biome_path).is_file() {
            std::fs::create_dir_all(root.join(&folder)).map_err(|error| format!("could not make {folder}: {error}"))?;
            std::fs::write(root.join(&biome_path), crate::project_files::biome_text(&biome))
                .map_err(|error| format!("could not make {biome_path}: {error}"))?;
        }
        made.push(biome_path.clone());
        let height = cover.height.map(|[low, high]| [low - sea, high - sea]);
        let laid = Laid {
            reference: String::new(),
            temperature: cover.temperature,
            humidity: cover.humidity,
            height,
            sunk: None,
        };
        covering.push((biome_path, laid));
    }
    if !covering.is_empty() {
        game.content.rescan().map_err(|error| format!("could not find the biomes made: {error:#}"))?;
    }
    let covers: Vec<Laid> = covering
        .into_iter()
        .filter_map(|(biome_path, laid)| {
            let guid = game.content.db().guid_of(&biome_path)?;
            Some(Laid { reference: guid.to_string(), ..laid })
        })
        .collect();
    let Some(graph) = voxear_terrain::generate::written_biomes::write_biomes(raw.graph(), sea, &biomes, &covers) else {
        return Err(format!("{path} lays biomes already"));
    };
    let written = WrittenBiomes { path: path.clone(), biomes: biomes.len() + covers.len(), covers: made };
    let text = format!("{}{}", crate::project_files::NEW_WORLD_GEN, raw.with_graph(graph).to_text());
    std::fs::write(&at, text).map_err(|error| format!("could not save {path}: {error}"))?;
    if game.engine.world.resource::<WrittenGenerators>().is_none() {
        game.engine.world.insert_resource(WrittenGenerators::default());
    }
    game.engine.world.resource_mut::<WrittenGenerators>().expect("inserted above").0.push(path);
    // The generator lays them from now on.
    if let Some(generate) = file.generate.as_mut() {
        generate.biomes.clear();
    }
    for kind in &mut file.blocks {
        if kind.block.is_some() {
            kind.cover = None;
        }
    }
    if game.content.forget_world_gen(guid) {
        crate::terrain_props::regenerate(game, guid);
        regenerate(game, guid);
    }
    see_generators(game);
    change_file(game, renderer, entity, file);
    Ok(written)
}

fn file_stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// Lists the biome at `guid` at the end of the world's biomes, and makes
/// its ground again with it; one listed already is not listed twice.
pub fn add_biome(game: &mut Game, renderer: Option<&mut Renderer>, entity: Entity, guid: AssetGuid) -> bool {
    list_biomes(game, renderer, entity, &[guid])
}

/// Lists each of `biomes` the world does not list yet at the end of its
/// biomes, and makes its ground again once with them all.
pub fn list_biomes(game: &mut Game, renderer: Option<&mut Renderer>, entity: Entity, biomes: &[AssetGuid]) -> bool {
    let Some(mut file) = file_of(&game.engine.world, entity) else { return false };
    let Some(generate) = file.generate.as_mut() else { return false };
    let listed = |generate: &voxear_terrain::blocks::generate::BlockGenerate, guid: AssetGuid| {
        let is = |reference: &String| game.content.parse(reference).ok().and_then(|parsed| parsed.guid());
        generate.biomes.iter().any(|reference| is(reference) == Some(guid))
    };
    for &guid in biomes {
        if !listed(generate, guid) {
            generate.biomes.push(guid.to_string());
        }
    }
    change_file(game, renderer, entity, file)
}

/// Lists each of `structures` the world's generator does not build yet at
/// the end of its structures, and makes its ground again once with them
/// all. Nothing for a world whose ground is not generated.
pub fn list_structures(
    game: &mut Game,
    renderer: Option<&mut Renderer>,
    entity: Entity,
    structures: &[AssetGuid],
) -> bool {
    let Some(mut file) = file_of(&game.engine.world, entity) else { return false };
    let Some(generate) = file.generate.as_mut() else { return false };
    let listed = |generate: &voxear_terrain::blocks::generate::BlockGenerate, guid: AssetGuid| {
        let is = |reference: &String| game.content.parse(reference).ok().and_then(|parsed| parsed.guid());
        generate.structures.iter().any(|reference| is(reference) == Some(guid))
    };
    for &guid in structures {
        if !listed(generate, guid) {
            generate.structures.push(guid.to_string());
        }
    }
    // Its structures as it lists them now, the blocks they name numbered.
    let file = voxear_engine::blocks::with_structures(&mut game.content, &file);
    change_file(game, renderer, entity, file)
}

/// Lists `structure` first under the world's generator, before everything
/// it builds now, moving it there where it is listed already, and makes its
/// ground again with it: what is listed later keeps clear of it, so a
/// dungeon listed first is never left out for a tree. Nothing for a world
/// whose ground is not generated.
pub fn list_structure_first(game: &mut Game, renderer: Option<&mut Renderer>, entity: Entity, structure: AssetGuid) -> bool {
    let Some(mut file) = file_of(&game.engine.world, entity) else { return false };
    let Some(generate) = file.generate.as_mut() else { return false };
    let is = |reference: &String| game.content.parse(reference).ok().and_then(|parsed| parsed.guid()) == Some(structure);
    if generate.structures.first().is_some_and(is) {
        return false;
    }
    generate.structures.retain(|reference| !is(reference));
    generate.structures.insert(0, structure.to_string());
    let file = voxear_engine::blocks::with_structures(&mut game.content, &file);
    change_file(game, renderer, entity, file)
}

/// Takes the biome at `at` out of the world's biomes, and makes its ground
/// again without it. The blocks it brought stay numbered.
pub fn remove_biome(game: &mut Game, renderer: Option<&mut Renderer>, entity: Entity, at: usize) -> bool {
    let Some(mut file) = file_of(&game.engine.world, entity) else { return false };
    let Some(generate) = file.generate.as_mut().filter(|generate| at < generate.biomes.len()) else { return false };
    generate.biomes.remove(at);
    change_file(game, renderer, entity, file)
}

/// Moves the biome at `from` in the world's biomes to `to`. Of two biomes
/// a place is as much within and that are as narrow, the one listed first
/// has it.
pub fn move_biome(game: &mut Game, renderer: Option<&mut Renderer>, entity: Entity, from: usize, to: usize) -> bool {
    let Some(mut file) = file_of(&game.engine.world, entity) else { return false };
    let Some(generate) = file.generate.as_mut().filter(|generate| from < generate.biomes.len()) else { return false };
    let moved = generate.biomes.remove(from);
    generate.biomes.insert(to.min(generate.biomes.len()), moved);
    change_file(game, renderer, entity, file)
}

/// One of the structures a world's generator builds, as its list shows it:
/// its name, and its path where it is in the project.
#[derive(Clone, Debug, PartialEq)]
pub struct ListedStructure {
    pub name: String,
    pub path: Option<String>,
}

/// The structures the world of blocks on `entity` builds on its generated
/// ground, in the order it tries them: one listed first is built before
/// anything after it, which keeps clear of it.
pub fn structures(game: &Game, entity: Entity) -> Vec<ListedStructure> {
    let Some(file) = shown_file(&game.engine.world, entity) else { return Vec::new() };
    let listed = file.generate.as_ref().map(|generate| generate.structures.as_slice()).unwrap_or_default();
    let db = game.content.db();
    let shown = |reference: &String| {
        let guid = game.content.parse(reference).ok().and_then(|parsed| parsed.guid());
        let entry = guid.and_then(|guid| db.get(guid)).filter(|entry| entry.kind == AssetKind::Structure);
        ListedStructure {
            name: entry.map_or("Missing Structure".into(), |entry| file_stem(&entry.path).to_string()),
            path: entry.map(|entry| entry.path.clone()),
        }
    };
    listed.iter().map(shown).collect()
}

/// Takes the structure at `at` out of those the world builds, and makes its
/// ground again without it. The blocks it brought stay numbered.
pub fn remove_structure(game: &mut Game, renderer: Option<&mut Renderer>, entity: Entity, at: usize) -> bool {
    let Some(mut file) = file_of(&game.engine.world, entity) else { return false };
    let Some(generate) = file.generate.as_mut().filter(|generate| at < generate.structures.len()) else {
        return false;
    };
    generate.structures.remove(at);
    change_file(game, renderer, entity, file)
}

/// Moves the structure at `from` among those the world builds to `to`:
/// what is listed earlier is built first, and later ones keep clear of it.
pub fn move_structure(
    game: &mut Game,
    renderer: Option<&mut Renderer>,
    entity: Entity,
    from: usize,
    to: usize,
) -> bool {
    let Some(mut file) = file_of(&game.engine.world, entity) else { return false };
    let Some(generate) = file.generate.as_mut().filter(|generate| from < generate.structures.len()) else {
        return false;
    };
    let moved = generate.structures.remove(from);
    generate.structures.insert(to.min(generate.structures.len()), moved);
    change_file(game, renderer, entity, file)
}

/// The path of the world of blocks on `entity`, where it has an asset.
pub fn world_path(game: &Game, entity: Entity) -> Option<String> {
    let asset = game.engine.world.get::<BlockWorldAsset>(entity)?;
    Some(game.content.db().get(asset.guid)?.path.clone())
}

/// A colour of its own for the `number`th block made: round the wheel.
pub(crate) fn fresh_color(number: usize) -> [f32; 3] {
    let hue = number.saturating_sub(1) as f32 * 0.38;
    [0.0, 2.0, 4.0].map(|offset: f32| 0.45 + 0.3 * ((hue + offset / 3.0) * std::f32::consts::TAU).cos())
}

/// Whether a kind of the world's own is one a model of small blocks brought
/// its colour as, which stays the world's: a colour alone, named as those
/// are.
fn is_model_color(kind: &BlockKind) -> bool {
    let plain = !kind.water && kind.material.is_none() && kind.top.is_none() && kind.bottom.is_none();
    plain && kind.name.strip_prefix("Color ").is_some_and(|number| number.parse::<u32>().is_ok())
}

/// How many kinds `file` keeps itself that are a block's to be: all but
/// the colours models brought. A world written before blocks were assets
/// kept every kind so.
pub fn kinds_to_make(file: &BlockFile) -> usize {
    file.blocks.iter().filter(|kind| kind.is_inline() && !is_model_color(kind)).count()
}

/// Where the blocks made of the kinds of the world at `path` go: a Blocks
/// folder beside it, or its own folder where that is one.
pub(crate) fn blocks_beside(path: &str) -> String {
    let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
    match folder.rsplit('/').next() {
        Some(BLOCKS_FOLDER) => folder.to_string(),
        _ if folder.is_empty() => BLOCKS_FOLDER.to_string(),
        _ => format!("{folder}/{BLOCKS_FOLDER}"),
    }
}

/// Makes a block of each kind an older world keeps itself, but for the
/// colours models brought, named after the kind, in a Blocks folder beside
/// the world, and has the world hold the block in the kind's place: one
/// there already of its name and look is the block. Every block keeps its
/// number and its look, so nothing built changes. Gives the folder and how
/// many kinds were made blocks, where any were.
pub fn make_kinds_blocks(game: &mut Game, renderer: Option<&mut Renderer>, entity: Entity) -> Option<(String, usize)> {
    let asset = game.engine.world.get::<BlockWorldAsset>(entity)?;
    if kinds_to_make(&asset.file) == 0 {
        return None;
    }
    // A package's world is the package's to change.
    let entry = game.content.db().get(asset.guid).filter(|entry| entry.mount == voxear_assets::Mount::Project)?;
    let folder = blocks_beside(&entry.path);
    let made = blocks_for_kinds(game, renderer, entity, true, &folder);
    (made > 0).then_some((folder, made))
}

/// As [`make_kinds_blocks`], into `folder`; or, not `as_drawn`, with the
/// block there already of a kind's name taken as it is, whatever its look:
/// how a new world comes by the project's own grass, dirt and stone. How
/// many kinds were made blocks.
fn blocks_for_kinds(
    game: &mut Game,
    renderer: Option<&mut Renderer>,
    entity: Entity,
    as_drawn: bool,
    folder: &str,
) -> usize {
    let Some(mut file) = file_of(&game.engine.world, entity) else {
        return 0;
    };
    let root = game.project.root.clone();
    let mut made: Vec<(usize, String)> = Vec::new();
    for (at, kind) in file.blocks.iter().enumerate() {
        if !kind.is_inline() || is_model_color(kind) {
            continue;
        }
        let block = BlockDef::from_kind(kind);
        let found = match as_drawn {
            true => crate::project_files::block_for(&root, folder, &kind.name, &block),
            false => crate::project_files::block_named(&root, folder, &kind.name, &block),
        };
        match found {
            Ok(path) => made.push((at, path)),
            Err(error) => tracing::error!("{error:#}"),
        }
    }
    if made.is_empty() {
        return 0;
    }
    if let Err(error) = game.content.rescan() {
        tracing::error!("{error:#}");
        return 0;
    }
    let mut count = 0;
    for (at, path) in made {
        let Some(guid) = game.content.parse(&path).ok().and_then(|parsed| parsed.guid()) else { continue };
        // Read as it is now, where a block of that name was there already.
        game.content.forget_block(guid);
        file.blocks[at] = BlockKind { cover: file.blocks[at].cover, ..BlockKind::of(&guid.to_string()) };
        count += 1;
    }
    change_file(game, renderer, entity, file);
    count
}

/// The worlds of blocks holding the block at `guid`, by path: those of the
/// level open as they are now, and every other as its file has it.
pub fn worlds_holding(game: &Game, guid: AssetGuid) -> Vec<String> {
    let world = &game.engine.world;
    let open: std::collections::HashMap<AssetGuid, &BlockFile> =
        world.query_ref::<&BlockWorldAsset>().into_iter().map(|asset| (asset.guid, &asset.file)).collect();
    let db = game.content.db();
    let mut holding: Vec<String> = db
        .entries()
        .filter(|entry| entry.kind == AssetKind::BlockWorld)
        .filter(|entry| match open.get(&entry.guid) {
            Some(file) => number_in(game, file, guid).is_some(),
            None => {
                let read = std::fs::read_to_string(db.file(&entry.path)).ok();
                let file = read.and_then(|text| BlockFile::parse(&text).ok());
                file.is_some_and(|file| number_in(game, &file, guid).is_some())
            }
        })
        .map(|entry| entry.path.clone())
        .collect();
    holding.sort();
    holding
}

fn put(world: &mut World, entity: Entity, parts: BlockWorldParts) {
    world.insert(entity, parts.blocks);
    match parts.look {
        Some(look) => world.insert(entity, look),
        None => world.remove::<BlockLook>(entity).is_some(),
    };
    match parts.asset {
        Some(asset) => world.insert(entity, asset),
        None => world.remove::<BlockWorldAsset>(entity).is_some(),
    };
    world.insert(entity, parts.source);
}

/// Add Component's Block World: flat ground of grass, dirt and stone on a
/// new asset of its own, named for its Obj, in the project's Blocks folder;
/// or, `smooth`, its Voxel Terrain, the same drawn smooth, in its Voxels
/// folder. Its grass, dirt and stone are the project's blocks of those
/// names, made where it has none, and a brush with no block yet builds with
/// its grass.
pub fn add(game: &mut Game, mut renderer: Option<&mut Renderer>, entity: Entity, smooth: bool) -> Result<()> {
    let name = game.engine.world.get::<voxear_scene::Name>(entity).map_or("Blocks".into(), |n| n.0.clone());
    let root = game.project.root.clone();
    let folder = if smooth { SMOOTH_FOLDER } else { FOLDER };
    let path = crate::project_files::create_block_world(&root, folder, &name, smooth)?;
    game.content.rescan()?;
    let guid = game.content.parse(&path)?.guid().with_context(|| format!("{path} is not an asset"))?;
    let data = BlockWorldData { data: guid.to_string(), cast_shadows: true };
    let parts = voxear_engine::prefab::block_world(&mut game.content, renderer.as_deref_mut(), &data)?;
    put(&mut game.engine.world, entity, parts);
    blocks_for_kinds(game, renderer, entity, false, BLOCKS_FOLDER);
    if built_with(game).is_none() {
        let first = drawn_of(&game.engine.world, entity).and_then(|drawn| drawn.guid(1));
        ui_mut(&mut game.engine.world).block = first;
    }
    Ok(())
}

pub fn remove(world: &mut World, entity: Entity) {
    world.remove::<BlockWorld>(entity);
    world.remove::<BlockLook>(entity);
    world.remove::<BlockWorldAsset>(entity);
    world.remove::<BlockWorldSource>(entity);
}

/// The World Areas of the scene the Area brush can paint, each with its Obj's
/// name, in a lasting order.
pub fn world_areas(world: &World) -> Vec<(voxear_ecs::Entity, String)> {
    let mut found: Vec<(voxear_ecs::Entity, String)> = world
        .query_ref::<(voxear_ecs::Entity, &voxear_engine::world_areas::WorldArea)>()
        .without::<voxear_scene::Destroying>()
        .into_iter()
        .map(|(obj, _)| {
            (obj, world.get::<voxear_scene::Name>(obj).map_or_else(|| "World Area".into(), |n| n.0.clone()))
        })
        .collect();
    found.sort_by_key(|(obj, _)| obj.to_bits());
    found
}
