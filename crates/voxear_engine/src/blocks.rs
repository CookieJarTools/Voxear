//! Worlds of blocks in a game (the Terrain module).
//!
//! Each Block World loaded from a `.blockworld` asset carries a
//! [`BlockWorldAsset`]: which asset it is, and its file as the game has it
//! now. Its blocks are made from its file's ground as it loads, the same on
//! every machine, and the editor's changes since are made again from the
//! `.blocks` file beside it, which keeps only the chunks they changed. The
//! editor changes a world's file and blocks in the world; [`keep`] keeps
//! them in the game's content as the asset's, and saving the level writes
//! each changed asset's files ([`save`]).
//!
//! A world can hold any block of the project, and numbers a block the
//! first time it holds one ([`block_number`]): its file keeps that
//! numbering, its palette, which only ever grows, so no number changes. How
//! its faces are drawn comes from its file with each entry naming a block
//! given that block's look ([`resolved`]), and a block saved since is taken
//! up by every world holding it ([`refresh`]).
//!
//! The editor's world keeps what it numbers in its asset, saved with the
//! level. A game's world numbers a block a script puts down the same way,
//! but nothing writes its file: such a number is that machine's own, so
//! what scripts changed is kept with which block each is
//! (`voxear_scripting::blocks`).

use std::path::Path;

use anyhow::{Context, Result};
use std::sync::Arc;
use voxear_assets::AssetGuid;
use voxear_ecs::{Component, World};
use voxear_render::{BlockLook, Renderer};
use voxear_scene::Destroying;

use voxear_terrain::{
    blocks::{
        BlockMap, BlockWorld,
        block::{BlockHeat, BlockShape, GroundCover, Liquid, MISSING},
        shape::{BlockState, StateUse},
        chunk::BlockId,
        edits::{BlockEdits, blocks_file},
        file::{BlockFile, BlockKind, MAX_BLOCKS, MAX_LOOKS},
    },
    generate::WorldGen,
};

use crate::{Content, MaterialData, MaterialSource, scene_file::default_material};

/// A Block World's `.blockworld` asset: its file as the game has it now,
/// and the ground its file made, from which its blocks' changes are what
/// differs (its chunks shared with the world's wherever nothing changed).
#[derive(Clone, Debug)]
pub struct BlockWorldAsset {
    pub guid: AssetGuid,
    pub file: BlockFile,
    pub base: Arc<BlockMap>,
    /// For a world without end, the changes kept for its chunks not made
    /// now (see `voxear_terrain::blocks::stream`).
    pub pending: Arc<BlockEdits>,
    /// How many blocks its file had numbered as it was read. One numbered
    /// since by a game is numbered on this machine alone (see
    /// [`blocks_numbered_since`]).
    pub from_file: usize,
    /// Its file with each block it holds given that block's look (see
    /// [`resolved`]), as its world's faces and look were made from it, and
    /// the blocks' version that was at: how things are kept, and no part of
    /// what it is. [`refresh`] makes it anew once a block was saved since.
    pub drawn: Arc<Resolved>,
    pub derived: u64,
}

impl Component for BlockWorldAsset {}

impl PartialEq for BlockWorldAsset {
    fn eq(&self, other: &Self) -> bool {
        self.guid == other.guid
            && self.file == other.file
            && (Arc::ptr_eq(&self.base, &other.base) || self.base == other.base)
            && (Arc::ptr_eq(&self.pending, &other.pending) || self.pending == other.pending)
    }
}

/// The world generator `file`'s ground is made by, where it is generated
/// and its generator can be read.
pub fn generator(content: &mut Content, file: &BlockFile) -> Option<Arc<WorldGen>> {
    let generate = file.generate.as_ref()?;
    let world = content.world_gen(generate.world.as_ref()?)?;
    // Its ground shaped by its biomes' land, once they are read.
    Some(voxear_terrain::blocks::generate::landed(generate, &world))
}

/// The ground `file` makes, by its generator where it has one.
pub fn ground(content: &mut Content, file: &BlockFile) -> BlockMap {
    ground_linked(content, file).0
}

/// [`ground`], and the links of the structures built into it, from the
/// block that drives to the block it drives.
pub fn ground_linked(
    content: &mut Content,
    file: &BlockFile,
) -> (BlockMap, Vec<voxear_terrain::blocks::structure::BuiltLink>) {
    let generator = generator(content, file);
    file.make_ground_linked(generator.as_deref())
}

/// A world of blocks' file with every entry naming a block given that
/// block's look and name, and which block each is: what its faces are drawn
/// from (see [`resolved`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    file: BlockFile,
    /// The `.block` each entry is, by its place in the list; none for a kind
    /// of the world's own, a place left empty, or a block that is not there.
    guids: Vec<Option<AssetGuid>>,
    /// How hot or cold each entry's block is, by its place in the list,
    /// where it says (see `crate::heat`).
    heats: Vec<Option<BlockHeat>>,
}

impl std::ops::Deref for Resolved {
    type Target = BlockFile;

    fn deref(&self) -> &BlockFile {
        &self.file
    }
}

impl Resolved {
    /// The `.block` numbered `block`, where that is one.
    pub fn guid(&self, block: BlockId) -> Option<AssetGuid> {
        usize::from(block).checked_sub(1).and_then(|at| self.guids.get(at).copied()).flatten()
    }

    /// How hot or cold the block numbered `block` is, where it says.
    pub fn heat(&self, block: BlockId) -> Option<BlockHeat> {
        usize::from(block).checked_sub(1).and_then(|at| self.heats.get(at).copied()).flatten()
    }

    /// Whether any block it numbers is hot or cold.
    pub fn has_heat(&self) -> bool {
        self.heats.iter().any(Option::is_some)
    }

    /// How far the farthest reaching of its hot and cold blocks reaches.
    pub fn heat_reach(&self) -> f32 {
        self.heats.iter().flatten().map(|heat| heat.reach).fold(0.0, f32::max)
    }

    /// The number of the `.block` at `guid` in the state it is placed in
    /// when nothing says (see `BlockState::default_for`), where it is
    /// listed so.
    pub fn number_of(&self, guid: AssetGuid) -> Option<BlockId> {
        let first =
            self.guids.iter().zip(&self.file.blocks).position(|(listed, kind)| *listed == Some(guid) && !kind.slab)?;
        let shape = self.file.blocks[first].shape;
        self.number_of_state(guid, BlockState::default_for(shape).normalized(shape).to_byte())
    }

    /// The number of the `.block` at `guid` placed in `state`, where it is
    /// listed so: the block itself, never a slab made of it.
    pub fn number_of_state(&self, guid: AssetGuid, state: u8) -> Option<BlockId> {
        let at = self.guids.iter().zip(&self.file.blocks).position(|(listed, kind)| {
            *listed == Some(guid)
                && !kind.slab
                && kind.state == BlockState::from_byte(state).normalized(kind.shape).to_byte()
        })?;
        Some((at + 1) as BlockId)
    }

    /// The number of the slab made of the `.block` at `guid` (see
    /// `BlockKind::slab`), placed in `state`, where it is listed so.
    pub fn slab_number_of(&self, guid: AssetGuid, state: u8) -> Option<BlockId> {
        let state = BlockState::from_byte(state).normalized(BlockShape::Slab).to_byte();
        let at =
            self.guids.iter().zip(&self.file.blocks).position(|(listed, kind)| {
                *listed == Some(guid) && kind.slab && kind.is_live() && kind.state == state
            })?;
        Some((at + 1) as BlockId)
    }

    /// The shape of the block numbered `block`.
    pub fn shape(&self, block: BlockId) -> Option<BlockShape> {
        self.file.kind(block).map(|kind| kind.shape)
    }
}

/// `file` with each entry naming a block drawn as the block says and
/// called as its file is. One whose block cannot be found is drawn in a
/// colour loud enough to see.
pub fn resolved(content: &mut Content, file: &BlockFile) -> Resolved {
    let mut file = file.clone();
    let mut guids = Vec::with_capacity(file.blocks.len());
    let mut heats = vec![None; file.blocks.len()];
    let mut covered = vec![None; file.blocks.len()];
    for (at, kind) in file.blocks.iter_mut().enumerate() {
        let Some(reference) = kind.block.clone().filter(|_| kind.is_live()) else {
            guids.push(None);
            continue;
        };
        match content.block(&reference) {
            Some((guid, block)) => {
                block.fill(kind);
                kind.state = BlockState::from_byte(kind.state).normalized(kind.shape).to_byte();
                kind.name = content.block_name(guid).unwrap_or_default();
                guids.push(Some(guid));
                heats[at] = block.heat;
                covered[at] = block.covered.as_deref().and_then(|reference| Some(content.block(reference)?.0));
            }
            None => {
                (kind.material, kind.top, kind.bottom, kind.water) = (None, None, None, false);
                (kind.name, kind.color) = ("Missing Block".into(), MISSING);
                guids.push(None);
            }
        }
    }
    // A block drawn with a material that is cut out is seen through, as leaves are: every face against it shows.
    for kind in file.blocks.iter_mut().filter(|kind| kind.is_live()) {
        let mut cut_out = |material: &Option<String>| {
            let guid = material.as_deref().and_then(|reference| content.parse(reference).ok()?.guid());
            guid.and_then(|guid| content.material_data(guid).ok())
                .is_some_and(|data| data.cutout.is_some_and(|c| c > 0.0))
        };
        kind.cutout = cut_out(&kind.material) || cut_out(&kind.top) || cut_out(&kind.bottom);
    }
    // And one drawn with a material that bends in the wind, as a foliage material does, sways as leaves do.
    for kind in file.blocks.iter_mut().filter(|kind| kind.is_live()) {
        let mut bends = |material: &Option<String>| {
            let guid = material.as_deref().and_then(|reference| content.parse(reference).ok()?.guid());
            guid.and_then(|guid| content.material_data(guid).ok()).is_some_and(|data| data.wind_bend() > 0.0)
        };
        kind.sways |= bends(&kind.material) || bends(&kind.top) || bends(&kind.bottom);
    }
    // And a face drawn with a material whose pictures are a joining face's five tiles joins those of its block
    // beside it, as panes of glass do.
    for kind in file.blocks.iter_mut().filter(|kind| kind.is_live()) {
        use voxear_terrain::blocks::file::{JOINS_BOTTOM, JOINS_SIDES, JOINS_TOP};
        let mut joins = |material: &Option<String>, bit: u8| {
            let guid = material.as_deref().and_then(|reference| content.parse(reference).ok()?.guid());
            if guid.is_some_and(|guid| crate::texture_packs::material_connected(content, guid)) { bit } else { 0 }
        };
        kind.connected = joins(&kind.material, JOINS_SIDES) | joins(&kind.top, JOINS_TOP) | joins(&kind.bottom, JOINS_BOTTOM);
    }
    // The texture pack worn draws the blocks it names, and with a grain those of a colour alone, with faces of
    // its own: after what a block's own materials say of it is read, which stays so under any pack.
    if let Some(pack) = content.textures().pack().cloned() {
        let own = file.clone();
        for (kind, guid) in file.blocks.iter_mut().zip(&guids) {
            if let Some(guid) = guid.filter(|_| kind.is_live()) {
                pack.dress(guid, kind);
            }
        }
        // A world can draw only so many looks: one the pack's faces would take past that keeps its blocks' own.
        if file.looks() > MAX_LOOKS && own.looks() <= MAX_LOOKS {
            tracing::warn!("a world of blocks draws {MAX_LOOKS} looks at most, so the texture pack is left off it");
            file = own;
        }
    }
    // What each block shows as while covered, by its number: the block it names, in the same state, or that
    // block's slab for a slab (see `BlockDef::covered`). One the world does not hold shows as itself.
    let mut drawn = Resolved { file, guids, heats };
    for (at, guid) in covered.into_iter().enumerate() {
        let Some(guid) = guid else { continue };
        let kind = &drawn.file.blocks[at];
        let number = match kind.slab {
            true => drawn.slab_number_of(guid, kind.state),
            false => drawn.number_of_state(guid, kind.state),
        };
        drawn.file.blocks[at].covered = number.unwrap_or(voxear_terrain::blocks::chunk::AIR);
    }
    drawn
}

/// Numbers in `file` the block each block it holds shows as while covered
/// (see `BlockDef::covered`), where it holds none yet: in the state the
/// block is placed in, or that block's slab for a slab, after those it has
/// in the order of its entries, so the same file gives the same numbers on
/// every machine. Only a block of the same shape is numbered, as only one
/// is shown so (a slab's of a plain cube), and none where the world has no
/// room for more.
pub fn with_covered(content: &mut Content, file: &mut BlockFile) {
    let mut wanted: Vec<(AssetGuid, u8, bool)> = Vec::new();
    for kind in file.blocks.iter().filter(|kind| kind.is_live()) {
        let Some((_, block)) = kind.block.as_deref().and_then(|reference| content.block(reference)) else { continue };
        let Some((guid, under)) = block.covered.as_deref().and_then(|reference| content.block(reference)) else {
            continue;
        };
        let liquids = block.liquid != Liquid::None || under.liquid != Liquid::None;
        let alike = match kind.slab {
            true => under.shape == BlockShape::Cube,
            false => under.shape == block.shape,
        };
        if liquids || !alike {
            continue;
        }
        let shape = if kind.slab { BlockShape::Slab } else { under.shape };
        let state = BlockState::from_byte(kind.state).normalized(shape).to_byte();
        if !wanted.contains(&(guid, state, kind.slab)) {
            wanted.push((guid, state, kind.slab));
        }
    }
    if wanted.is_empty() {
        return;
    }
    let mut drawn = resolved(content, file);
    for (guid, state, slab) in wanted {
        let known = if slab { drawn.slab_number_of(guid, state) } else { drawn.number_of_state(guid, state) };
        if known.is_some() || file.blocks.len() >= MAX_BLOCKS {
            continue;
        }
        let reference = guid.to_string();
        let entry = match slab {
            true => BlockKind::slab_placed(&BlockKind::of(&reference), state),
            false => BlockKind::of_state(&reference, state),
        };
        let mut grown = file.clone();
        grown.blocks.push(entry);
        let grown_drawn = resolved(content, &grown);
        if grown_drawn.looks() > MAX_LOOKS {
            continue;
        }
        (*file, drawn) = (grown, grown_drawn);
    }
}

/// `file` with the block at `guid` numbered after those it has, and that
/// file as it is drawn: none where the world can number no more, or draw no
/// more ways than it does (see `MAX_LOOKS`).
pub fn with_block(content: &mut Content, file: &BlockFile, guid: AssetGuid) -> Option<(BlockFile, Resolved)> {
    let state = content.block(&guid.to_string()).map_or(0, |(_, block)| {
        let shape = if block.liquid == Liquid::None { block.shape } else { BlockShape::Cube };
        BlockState::default_for(shape).normalized(shape).to_byte()
    });
    with_block_state(content, file, guid, state)
}

/// `file` with the block at `guid` placed in `state` numbered after those
/// it has, as [`with_block`] numbers it.
pub fn with_block_state(
    content: &mut Content,
    file: &BlockFile,
    guid: AssetGuid,
    state: u8,
) -> Option<(BlockFile, Resolved)> {
    if file.blocks.len() >= MAX_BLOCKS {
        return None;
    }
    let mut file = file.clone();
    file.blocks.push(BlockKind::of_state(&guid.to_string(), state));
    let drawn = resolved(content, &file);
    (drawn.looks() <= MAX_LOOKS).then_some((file, drawn))
}

/// The number of what painting the `.block` at `guid` over the block
/// numbered `over` puts there, in the world `file` holds, `file` growing by
/// the entry it needs. A block drawn as a cube, a bush or a vine becomes
/// the painted block, placed as it is when nothing says. A block of parts
/// keeps its shape and the way it stands: it becomes the painted block
/// placed so where that block has its shape, or the painted block's slab
/// (see `BlockKind::slab_placed`) where it is a slab and the painted block
/// a plain cube, as generated ground makes its slabs. None where the
/// painted block has no such shape, so the block is left as it is (a stair
/// painted with a plain cube stays a stair), and where the world has no
/// room for another.
pub fn painted(content: &mut Content, file: &mut BlockFile, guid: AssetGuid, over: BlockId) -> Option<BlockId> {
    let (_, block) = content.block(&guid.to_string())?;
    let shape = if block.liquid == Liquid::None { block.shape } else { BlockShape::Cube };
    let drawn = resolved(content, file);
    let kind = drawn.file.kind(over)?;
    let standing = BlockState::from_byte(kind.state);
    let (state, slab) = if !kind.drawn_shape().is_part() {
        (BlockState::default_for(shape).normalized(shape), false)
    } else if shape == kind.shape {
        (standing.normalized(shape), false)
    } else if kind.shape == BlockShape::Slab && block.liquid == Liquid::None && shape == BlockShape::Cube {
        // A slab only of a cube that is drawn whole: none of leaves or glass, as generated ground lays none.
        let (_, with) = with_block(content, file, guid)?;
        let cube = with.file.blocks.last()?;
        if cube.cutout || cube.water {
            return None;
        }
        (standing.normalized(BlockShape::Slab), true)
    } else {
        return None;
    };
    let byte = state.to_byte();
    let known = if slab { drawn.slab_number_of(guid, byte) } else { drawn.number_of_state(guid, byte) };
    if known.is_some() {
        return known;
    }
    if file.blocks.len() >= MAX_BLOCKS {
        return None;
    }
    let reference = guid.to_string();
    let entry = match slab {
        true => BlockKind::slab_placed(&BlockKind::of(&reference), byte),
        false => BlockKind::of_state(&reference, byte),
    };
    let mut grown = file.clone();
    grown.blocks.push(entry);
    if resolved(content, &grown).looks() > MAX_LOOKS {
        return None;
    }
    *file = grown;
    let number = file.blocks.len() as BlockId;
    with_covered(content, file);
    Some(number)
}

/// `file` with its generated ground's biomes read (see
/// `voxear_terrain::generate::biomes`): each biome its `[generate]` lists,
/// with the blocks it names numbered by the world, a block the world did
/// not hold yet numbered after those it has, in the order the biomes name
/// them, so the same file gives the same numbers on every machine. A biome
/// or a block that cannot be found is left out, with a warning; a file
/// that lists no biomes comes back with none read. Where its ground's top
/// is laid in half blocks, the slabs of the blocks that top can be are
/// numbered too (see [`with_halves`]), and then the blocks the world's
/// blocks show as while covered (see [`with_covered`]).
pub fn with_biomes(content: &mut Content, file: &BlockFile) -> BlockFile {
    let mut file = biomes_read(content, file);
    with_halves(content, &mut file);
    with_covered(content, &mut file);
    file
}

/// Numbers the slab of each block `file`'s generated ground can lay on its
/// top, where it says its top is laid in half blocks: its own top and
/// under blocks, its biomes' top, under, steep and shore blocks, and every
/// block that covers. A block's slab is the block made half as high (see
/// `voxear_terrain::blocks::file::BlockKind::slab`), numbered after those
/// the world has where it has none yet; only a cube's, of no water and not
/// seen through, and none where the world has no room for more.
pub fn with_halves(content: &mut Content, file: &mut BlockFile) {
    let Some(generate) = file.generate.as_ref() else { return };
    if !generate.slabs {
        if let Some(generate) = file.generate.as_mut() {
            generate.halves = None;
        }
        return;
    }
    let mut tops = vec![file.ground.top, file.ground.under];
    if let Some(placed) = generate.placed.as_deref() {
        tops.extend(placed.blocks.iter().flat_map(|blocks| [blocks.top, blocks.under, blocks.steep, blocks.shore]));
    }
    tops.extend((1..=file.blocks.len()).filter(|&at| file.blocks[at - 1].cover.is_some()).map(|at| at as BlockId));
    let mut halves = vec![voxear_terrain::blocks::chunk::AIR; file.blocks.len() + 1];
    // Each block as it is drawn: its shape, whether it is water and whether it is seen through.
    let drawn = resolved(content, file).file.blocks;
    for block in tops {
        let at = usize::from(block);
        if at == 0 || at > halves.len() - 1 || halves[at] != voxear_terrain::blocks::chunk::AIR {
            continue;
        }
        let kind = &drawn[at - 1];
        let whole = kind.is_live() && kind.shape == BlockShape::Cube && !kind.water && !kind.cutout && !kind.slab;
        if !whole {
            continue;
        }
        let slab = BlockKind::slab_of(&file.blocks[at - 1]);
        let same = |other: &BlockKind| {
            other.slab
                && other.is_live()
                && other.block == slab.block
                && (slab.block.is_some()
                    || (other.name == slab.name && other.color == slab.color && other.material == slab.material))
        };
        let number = match file.blocks.iter().position(same) {
            Some(found) => found + 1,
            None if file.blocks.len() < MAX_BLOCKS => {
                let mut grown = file.clone();
                grown.blocks.push(slab);
                if resolved(content, &grown).looks() > MAX_LOOKS {
                    continue;
                }
                *file = grown;
                file.blocks.len()
            }
            None => continue,
        };
        halves[at] = number as BlockId;
    }
    // One for every block it holds now, its slabs too.
    halves.resize(file.blocks.len() + 1, voxear_terrain::blocks::chunk::AIR);
    if let Some(generate) = file.generate.as_mut() {
        generate.halves = Some(Arc::new(halves));
    }
}

/// `file` with its generated ground's biomes read, as [`with_biomes`] says.
fn biomes_read(content: &mut Content, file: &BlockFile) -> BlockFile {
    use voxear_terrain::generate::{BiomeBlocks, Biomes, WorldBiomes};
    let mut file = file.clone();
    let listed = biome_list(content, &file);
    let laid = laid_by_generator(content, &file);
    let Some(generate) = file.generate.clone().filter(|_| !listed.is_empty()) else {
        // None listed, or none any more: its ground is the world's own layers.
        if let Some(generate) = file.generate.as_mut() {
            generate.placed = None;
        }
        return file;
    };
    let seed = generator(content, &file).map_or(0, |world| world.seed());
    let (mut list, mut blocks) = (Vec::new(), Vec::new());
    for reference in &listed {
        let Some((_, biome)) = content.biome(reference) else {
            // A Biome node keeps its number with no biome: the world's own ground where it lies.
            if laid.is_some() {
                list.push(voxear_terrain::generate::BiomeDef::default());
                blocks.push(BiomeBlocks::default());
                continue;
            }
            tracing::warn!("a world of blocks lists the biome {reference}, which is not in the project");
            continue;
        };
        let numbered = BiomeBlocks::of(&biome.ground, |named| number_named(content, &mut file, reference, named));
        let numbered = numbered.with_vines(&biome.vines, |named| number_named(content, &mut file, reference, named));
        list.push((*biome).clone());
        blocks.push(numbered);
    }
    // How far a world's climate strays, for weighing temperature against humidity: a generator's usual spread.
    let biomes = Biomes::new(list, 15.0, 0.3, seed);
    // Laid by the generator's Biome nodes, where they are: then no regions, which the climate would choose.
    if let Some(laid) = laid {
        let biomes = biomes.laid_by(laid);
        if let Some(generate) = file.generate.as_mut() {
            generate.placed = Some(Arc::new(WorldBiomes { painted: None, regions: None, biomes, blocks }));
        }
        return file;
    }
    // Biomes a region at a time, where the world keeps them to regions: each region's from its generator's own
    // climate, not as its biomes' land shapes it.
    let raw = generate.world.as_ref().and_then(|reference| content.world_gen(reference));
    // Where the land lies in levels, the regions are its areas, as wide as they are, and each is one level.
    let levels = generate.levels.as_ref();
    let spacing = levels.map_or(generate.biome_size, |levels| levels.size);
    let regions = raw.filter(|_| spacing > 0.0).map(|raw| {
        let regions = voxear_terrain::generate::Regions::new(spacing, REGION_BORDER, biomes.clone(), raw);
        Arc::new(match levels {
            Some(levels) => {
                let keep = (generate.land_from > 0.0).then_some(generate.position);
                regions.with_levels(voxear_terrain::generate::LevelPlan { keep, ..levels.plan() })
            }
            None => regions,
        })
    });
    if let Some(generate) = file.generate.as_mut() {
        generate.placed = Some(Arc::new(WorldBiomes { painted: None, regions, biomes, blocks }));
    }
    file
}

/// How wide the strip is over which one biome region's land blends into the
/// next's, in metres.
const REGION_BORDER: f32 = 96.0;

/// The number `file` gives the block `named`, which `owner` names: the one
/// it has, or the next after those it has, `file` growing to hold it. Air,
/// with a warning, for a block not in the project or one the world has no
/// room for.
fn number_named(content: &mut Content, file: &mut BlockFile, owner: &str, named: &str) -> BlockId {
    number_placed(content, file, owner, named, None)
}

/// The numbers `file` gives the log `wood`, which `owner` names, in each
/// way a tree's wood stands but whole and upright (the block's own number):
/// thinner than a block or lying down, each by its state's byte, `file`
/// growing to hold them. None where the wood is no log.
fn log_numbers(content: &mut Content, file: &mut BlockFile, owner: &str, wood: Option<&str>) -> Vec<(u8, BlockId)> {
    use voxear_terrain::blocks::shape::{BlockFacing, LOG_SIZES};
    let Some(wood) = wood.filter(|wood| content.block(wood).is_some_and(|(_, block)| block.shape == BlockShape::Log))
    else {
        return Vec::new();
    };
    let mut numbers = Vec::new();
    for facing in [BlockFacing::Up, BlockFacing::East, BlockFacing::North] {
        for size in std::iter::once(0).chain(LOG_SIZES) {
            if facing == BlockFacing::Up && size == 0 {
                continue;
            }
            let state = BlockState { facing, size, ..BlockState::default() };
            numbers.push((state.to_byte(), number_placed(content, file, owner, wood, Some(state))));
        }
    }
    numbers
}

/// Each block that faces a way, by its number, as it is numbered turned each
/// way and mirrored (see `WorldStructures::turns`).
type Turns = std::collections::BTreeMap<BlockId, [BlockId; 8]>;

/// The numbers `file` gives each entry of `model`'s palette, which `owner`
/// names, each in the state the model places it in, `file` growing to hold
/// them; and of each that faces a way, its numbers turned and mirrored, in
/// `turns`, so it turns as its structure does.
fn number_model(
    content: &mut Content,
    file: &mut BlockFile,
    owner: &str,
    model: &voxear_terrain::blocks::structure::StructureModel,
    turns: &mut Turns,
) -> Vec<BlockId> {
    let mut numbers = Vec::with_capacity(model.palette.len());
    for (at, named) in model.palette.iter().enumerate() {
        let state = model.state_of(at + 1);
        let number = number_placed(content, file, owner, named, state);
        numbers.push(number);
        let shape = content.block(named).map(|(_, block)| block.shape);
        let faces = shape.is_some_and(|shape| StateUse::of(shape).facings > 0);
        if !faces || number == voxear_terrain::blocks::chunk::AIR || turns.contains_key(&number) {
            continue;
        }
        let shape = shape.expect("checked above");
        let state = state.unwrap_or_else(|| BlockState::default_for(shape));
        let turned: [BlockId; 8] = std::array::from_fn(|way| {
            let placed = state.turned((way % 4) as u8, way >= 4);
            number_placed(content, file, owner, named, Some(placed))
        });
        turns.insert(number, turned);
    }
    numbers
}

/// As [`number_named`], the block placed in `state` where it says.
fn number_placed(content: &mut Content, file: &mut BlockFile, owner: &str, named: &str, state: Option<BlockState>) -> BlockId {
    let Some((guid, block)) = content.block(named) else {
        tracing::warn!("{owner} names the block {named}, which is not in the project");
        return voxear_terrain::blocks::chunk::AIR;
    };
    let shape = if block.liquid == Liquid::None { block.shape } else { BlockShape::Cube };
    let state = state.unwrap_or_else(|| BlockState::default_for(shape)).normalized(shape).to_byte();
    if let Some(number) = resolved(content, file).number_of_state(guid, state) {
        return number;
    }
    match with_block_state(content, file, guid, state) {
        Some((grown, _)) => {
            *file = grown;
            file.blocks.len() as BlockId
        }
        None => voxear_terrain::blocks::chunk::AIR,
    }
}

/// `file` with its generated ground's structures read (see
/// `voxear_terrain::blocks::structure`): each structure its `[generate]`
/// lists, its blocks or its plant's wood and leaves numbered by the world as
/// [`with_biomes`] numbers a biome's, and the biomes it stands in found
/// among the world's own. A structure, plant or block that cannot be found
/// is left out, with a warning. The blocks those show as while covered are
/// numbered after (see [`with_covered`]).
pub fn with_structures(content: &mut Content, file: &BlockFile) -> BlockFile {
    use voxear_terrain::blocks::structure::{
        Dungeon, DungeonBlocks, PlacedStructure, StructureBlocks, StructureSource, Town, TownHouseKind, TownPiece,
        WorldStructures,
    };
    let Some(generate) = file.generate.as_ref().filter(|generate| !generate.structures.is_empty()) else {
        return file.clone();
    };
    let references = generate.structures.clone();
    let biomes = biome_list(content, file);
    let mut file = file.clone();
    let biome_guids: Vec<Option<AssetGuid>> =
        biomes.iter().map(|reference| content.biome(reference).map(|(guid, _)| guid)).collect();
    let mut list = Vec::new();
    let mut sources = Vec::new();
    let mut links = Vec::new();
    let mut turns = Turns::new();
    for reference in &references {
        let mut linked = Vec::new();
        // Each file named by its GUID where the project knows it, so scripts compare them as their fields hold them.
        let guid_of = |content: &Content, named: &str| match content.parse(named).ok().and_then(|found| found.guid()) {
            Some(guid) => guid.to_string(),
            None => named.to_string(),
        };
        let mut source = StructureSource { structure: guid_of(content, reference), ..StructureSource::default() };
        let Some((_, structure)) = content.structure(reference) else {
            tracing::warn!("a world of blocks lists the structure {reference}, which is not in the project");
            continue;
        };
        let blocks = match (&structure.model, &structure.plant) {
            (Some(model), _) => {
                let Some(entries) = model.blocks() else {
                    tracing::warn!("the structure {reference} has a model whose blocks do not fill its size");
                    continue;
                };
                let numbers = number_model(content, &mut file, reference, model, &mut turns);
                let blocks =
                    entries.iter().map(|&entry| if entry == 0 { 0 } else { numbers[usize::from(entry) - 1] }).collect();
                linked = model.links.iter().filter_map(|link| link.centred(model.size)).collect();
                StructureBlocks::Model { size: model.size, blocks }
            }
            (None, Some(plant)) => {
                let Some((_, def)) = content.plant(plant) else {
                    tracing::warn!("the structure {reference} grows the plant {plant}, which is not in the project");
                    continue;
                };
                let mut number = |named: &Option<String>| {
                    named.as_deref().map_or(0, |named| number_named(content, &mut file, plant, named))
                };
                let (wood, leaves) = (number(&def.wood), number(&def.leaves));
                // A plant that grows no vines numbers no block for them.
                let vine = if def.vines > 0.0 { number(&def.vine) } else { 0 };
                let logs = log_numbers(content, &mut file, plant, def.wood.as_deref());
                StructureBlocks::Plant { plant: (*def).clone(), wood, leaves, vine, logs }
            }
            (None, None) if structure.dungeon.is_some() => {
                let dungeon = structure.dungeon.as_ref().expect("checked above");
                let piece = |content: &mut Content, file: &mut BlockFile, turns: &mut Turns, named: &str| -> Option<TownPiece> {
                    let (_, part) = content.structure(named).or_else(|| {
                        tracing::warn!("the dungeon {reference} names {named}, which is not in the project");
                        None
                    })?;
                    let model = part.model.as_ref()?;
                    let entries = model.blocks()?;
                    let numbers = number_model(content, file, named, model, turns);
                    let blocks =
                        entries.iter().map(|&e| if e == 0 { 0 } else { numbers[usize::from(e) - 1] }).collect();
                    Some(TownPiece { size: model.size, blocks, ground: part.ground, sink: part.sink })
                };
                let entrance = dungeon.entrance.as_deref().and_then(|named| piece(content, &mut file, &mut turns, named));
                let mut rooms = Vec::new();
                for room in &dungeon.rooms {
                    let Some(piece) = piece(content, &mut file, &mut turns, &room.structure) else { continue };
                    let kind = TownHouseKind {
                        piece,
                        weight: room.weight,
                        most: room.most,
                        zone: room.zone,
                        biomes: Vec::new(),
                    };
                    rooms.push((room.role, kind));
                }
                let names = &dungeon.blocks;
                // A dungeon written before themes names its walls and floors: its stone and floor.
                let stone_name = names.stone.as_ref().or(dungeon.wall.as_ref());
                let floor_name = names.floor.as_ref().or(dungeon.floor.as_ref());
                let mut block = |named: Option<&String>| {
                    named.map_or(0, |named| number_named(content, &mut file, reference, named))
                };
                let mut blocks = DungeonBlocks {
                    stone: block(stone_name),
                    trim: block(names.trim.as_ref()),
                    floor: block(floor_name),
                    rubble: block(names.rubble.as_ref()),
                    cracked: block(names.cracked.as_ref()),
                    mossy: block(names.mossy.as_ref()),
                    slab: block(names.slab.as_ref()),
                    stairs: [0; 4],
                    statue: block(names.statue.as_ref()),
                    metal: block(names.metal.as_ref()),
                    light: block(names.light.as_ref()),
                    cold_light: block(names.cold_light.as_ref()),
                    water: block(names.water.as_ref()),
                    lava: block(names.lava.as_ref()),
                    vine: block(names.vine.as_ref()),
                };
                // Stairs rising towards each way round.
                if let Some(named) = names.stairs.as_deref() {
                    use voxear_terrain::blocks::shape::BlockFacing;
                    blocks.stairs = BlockFacing::AROUND.map(|facing| {
                        let state = BlockState { facing, ..BlockState::default() };
                        number_placed(content, &mut file, reference, named, Some(state))
                    });
                }
                StructureBlocks::Dungeon(Dungeon {
                    theme: dungeon.theme,
                    size: dungeon.size,
                    floors: dungeon.floors,
                    place: dungeon.place,
                    dimension: dungeon.dimension.clone(),
                    entrances: dungeon.entrances.clone(),
                    cover: dungeon.cover,
                    caves: dungeon.caves,
                    shafts: dungeon.shafts,
                    blocks,
                    passes: dungeon.passes,
                    sizes: dungeon.sizes,
                    entrance,
                    rooms,
                })
            }
            (None, None) => {
                let Some(town) = &structure.town else { continue };
                // Each of its pieces a structure with a model, read and numbered as one would be.
                let piece = |content: &mut Content, file: &mut BlockFile, turns: &mut Turns, named: &str| -> Option<TownPiece> {
                    let (_, part) = content.structure(named).or_else(|| {
                        tracing::warn!("the town {reference} names {named}, which is not in the project");
                        None
                    })?;
                    let model = part.model.as_ref()?;
                    let entries = model.blocks()?;
                    let numbers = number_model(content, file, named, model, turns);
                    let blocks =
                        entries.iter().map(|&e| if e == 0 { 0 } else { numbers[usize::from(e) - 1] }).collect();
                    Some(TownPiece { size: model.size, blocks, ground: part.ground, sink: part.sink })
                };
                let middle = town.middle.as_deref().and_then(|named| piece(content, &mut file, &mut turns, named));
                source.middle =
                    town.middle.as_deref().filter(|_| middle.is_some()).map(|named| guid_of(content, named));
                // Each kind of house with the world's biomes it stands in, by their place in the world's list.
                let in_biomes = |content: &mut Content, named: &[String]| -> Vec<usize> {
                    let wanted: Vec<Option<AssetGuid>> =
                        named.iter().map(|named| content.biome(named).map(|(guid, _)| guid)).collect();
                    let guids = biome_guids.iter().enumerate();
                    guids.filter(|(_, guid)| guid.is_some() && wanted.contains(guid)).map(|(at, _)| at).collect()
                };
                let mut houses = Vec::new();
                for house in &town.houses {
                    let Some(piece) = piece(content, &mut file, &mut turns, &house.structure) else { continue };
                    let biomes = in_biomes(content, &house.biomes);
                    source.houses.push(guid_of(content, &house.structure));
                    houses.push(TownHouseKind {
                        piece,
                        weight: house.weight,
                        most: house.most,
                        zone: house.zone,
                        biomes,
                    });
                }
                let path = town.path.as_deref().map_or(0, |named| number_named(content, &mut file, reference, named));
                StructureBlocks::Town(Town {
                    middle,
                    houses,
                    count: town.count,
                    radius: town.radius,
                    path,
                    path_width: town.path_width,
                    wander: town.wander,
                    branching: town.branching,
                    roads: town.roads,
                    road: town.road.as_deref().map_or(0, |named| number_named(content, &mut file, reference, named)),
                    road_width: town.road_width,
                    bridge: town
                        .bridge
                        .as_deref()
                        .map_or(0, |named| number_named(content, &mut file, reference, named)),
                    link: town.link,
                })
            }
        };
        // The world's biomes it stands in, by their place in the world's list.
        let wanted: Vec<Option<AssetGuid>> =
            structure.placement.biomes.iter().map(|named| content.biome(named).map(|(guid, _)| guid)).collect();
        let in_biomes = biome_guids
            .iter()
            .enumerate()
            .filter(|(_, guid)| guid.is_some() && wanted.contains(guid))
            .map(|(at, _)| at)
            .collect();
        sources.push(source);
        // The World Areas' tags it keeps to, by their assets' numbers.
        let mut placement = structure.placement.clone();
        let tags = |named: &[String]| -> Vec<u128> {
            let guid = |named: &String| content.parse(named).ok().and_then(|parsed| parsed.guid());
            named.iter().filter_map(guid).map(AssetGuid::to_u128).collect()
        };
        placement.tags.within = tags(&placement.within);
        placement.tags.never = tags(&placement.never_within);
        list.push(PlacedStructure {
            placement,
            ground: structure.ground,
            sink: structure.sink,
            blocks,
            biomes: in_biomes,
        });
        links.push(linked);
    }
    if let Some(generate) = file.generate.as_mut() {
        generate.built = Some(Arc::new(WorldStructures { list, turns, sources, links }));
    }
    // And what those blocks show as while covered.
    with_covered(content, &mut file);
    file
}

/// Says, once for each world, that the world of blocks at `world` has no
/// room for the block at `block`.
pub fn say_full(content: &mut Content, world: AssetGuid, block: AssetGuid) {
    if !content.block_world_full(world) {
        return;
    }
    let path = |guid| content.db().get(guid).map_or_else(|| guid.to_string(), |entry| entry.path.clone());
    let block = content.block_name(block).unwrap_or_else(|| path(block));
    tracing::warn!("{} is full: a world draws {MAX_LOOKS} looks at most. {block} was not added.", path(world));
}

/// The number of the block `reference` names in the world of blocks on
/// `entity`: the one it has, or, with `grow`, the next after those it has
/// numbered, which is the block's from now on. None where there is no such
/// block, the world is not an asset's, or it can draw no more.
pub fn block_number(
    world: &mut World,
    content: &mut Content,
    entity: voxear_ecs::Entity,
    reference: &str,
    grow: bool,
) -> Option<BlockId> {
    let (guid, _) = content.block(reference)?;
    let asset = world.get::<BlockWorldAsset>(entity)?;
    if let Some(known) = asset.drawn.number_of(guid) {
        return Some(known);
    }
    if !grow {
        return None;
    }
    let Some((mut file, drawn)) = with_block(content, &asset.file, guid) else {
        say_full(content, asset.guid, guid);
        return None;
    };
    // And the block it shows as while covered, after it.
    let number = file.blocks.len() as BlockId;
    with_covered(content, &mut file);
    let drawn = if file.blocks.len() == usize::from(number) { drawn } else { resolved(content, &file) };
    // Its faces take the new block's on at their end, so nothing made is made again; its look is taken up by
    // `refresh`, which has the renderer.
    let (_, faces) = drawn.faces();
    let asset = BlockWorldAsset { file, drawn: Arc::new(drawn), derived: u64::MAX, ..asset.clone() };
    world.get_mut::<BlockWorld>(entity)?.faces = faces.into();
    world.insert(entity, asset);
    Some(number)
}

/// As [`block_number`], the block placed in `state`.
pub fn block_number_state(
    world: &mut World,
    content: &mut Content,
    entity: voxear_ecs::Entity,
    reference: &str,
    state: u8,
    grow: bool,
) -> Option<BlockId> {
    let (guid, block) = content.block(reference)?;
    let shape = if block.liquid == Liquid::None { block.shape } else { BlockShape::Cube };
    let state = BlockState::from_byte(state).normalized(shape).to_byte();
    let asset = world.get::<BlockWorldAsset>(entity)?;
    if let Some(known) = asset.drawn.number_of_state(guid, state) {
        return Some(known);
    }
    if !grow {
        return None;
    }
    let Some((mut file, drawn)) = with_block_state(content, &asset.file, guid, state) else {
        say_full(content, asset.guid, guid);
        return None;
    };
    let number = file.blocks.len() as BlockId;
    with_covered(content, &mut file);
    let drawn = if file.blocks.len() == usize::from(number) { drawn } else { resolved(content, &file) };
    let (_, faces) = drawn.faces();
    let asset = BlockWorldAsset { file, drawn: Arc::new(drawn), derived: u64::MAX, ..asset.clone() };
    world.get_mut::<BlockWorld>(entity)?.faces = faces.into();
    world.insert(entity, asset);
    Some(number)
}

/// Puts the block at `at` of the world of blocks on `entity` in `state`,
/// the same block: where only whether it is open (or on) changes, as using
/// it would, with a door's pair and what a lever drives, by their motions
/// where `animate` says; any other change at once, alone. How many blocks
/// changed.
pub fn change_state(
    world: &mut World,
    content: &mut Content,
    entity: voxear_ecs::Entity,
    at: [i32; 3],
    state: u8,
    animate: bool,
) -> usize {
    use voxear_terrain::blocks::usable::{StateChange, state_of};
    let Some(blocks) = world.get::<BlockWorld>(entity) else { return 0 };
    let id = blocks.blocks.get(at);
    let Some(kind) = blocks.faces.get(usize::from(id)).copied().filter(|_| id != voxear_terrain::blocks::chunk::AIR)
    else {
        return 0;
    };
    let Some(now) = state_of(&blocks.faces, id) else { return 0 };
    let wanted = BlockState::from_byte(state).normalized(kind.shape);
    if wanted == now {
        return 0;
    }
    if wanted == now.moved(kind.shape, wanted.is_moved()) {
        return set_moved(world, content, entity, at, wanted.is_moved(), animate);
    }
    let change = StateChange { at, family: kind.family, state: wanted.to_byte(), animate };
    change_states(world, content, entity, &[change])
}

/// The `.block` numbered `block` in the world of blocks on `entity`, as its
/// GUID: none for air, a kind of the world's own, or a world that is no
/// asset's.
pub fn block_guid(world: &World, entity: voxear_ecs::Entity, block: BlockId) -> Option<String> {
    Some(world.get::<BlockWorldAsset>(entity)?.drawn.guid(block)?.to_string())
}

/// The blocks the world of blocks on `entity` numbered since its file was
/// read, each with its number: those whose numbers are this machine's own
/// in a game.
pub fn blocks_numbered_since(world: &World, entity: voxear_ecs::Entity) -> Vec<(BlockId, String)> {
    let Some(asset) = world.get::<BlockWorldAsset>(entity) else { return Vec::new() };
    let since = asset.from_file + 1..=asset.drawn.blocks.len();
    since.filter_map(|at| Some((at as BlockId, asset.drawn.guid(at as BlockId)?.to_string()))).collect()
}

/// Whether the world of blocks on `entity` is made without end, round where
/// it is seen from.
fn is_endless(world: &World, entity: voxear_ecs::Entity) -> bool {
    let asset = world.get::<BlockWorldAsset>(entity);
    asset.is_some_and(|asset| asset.file.generate.as_ref().is_some_and(|generate| generate.endless.is_some()))
}

/// For a world of blocks without end, all its changes from its ground: those
/// of the chunks made now and those kept for chunks not made (its asset's
/// `pending`), as the editor saves them. None for any other world.
pub fn endless_changes(world: &World, entity: voxear_ecs::Entity) -> Option<BlockEdits> {
    if !is_endless(world, entity) {
        return None;
    }
    let asset = world.get::<BlockWorldAsset>(entity)?;
    let blocks = world.get::<BlockWorld>(entity)?;
    // With those made to columns not made yet, not taken in by the streamer yet.
    let mut pending = asset.pending.clone();
    if !blocks.unmade.is_empty() {
        Arc::make_mut(&mut pending).put_cells(blocks.unmade.cells());
    }
    Some(voxear_terrain::blocks::stream::all_changes(&asset.base, &blocks.blocks, &pending))
}

/// For a world of blocks without end, makes `edits` all its changes from its
/// ground: the chunks made now become their ground with those changes, and
/// the rest are kept for when their chunks are made. False for any other
/// world.
pub fn put_endless_changes(world: &mut World, entity: voxear_ecs::Entity, edits: &BlockEdits) -> bool {
    use voxear_terrain::blocks::chunk::CHUNK;
    if !is_endless(world, entity) {
        return false;
    }
    let (Some(asset), Some(mut now)) =
        (world.get::<BlockWorldAsset>(entity).cloned(), world.get::<BlockWorld>(entity).cloned())
    else {
        return false;
    };
    let near = now.columns.clone().unwrap_or_default();
    let is_near = |key: &[i32; 3]| near.contains(&[key[0], key[2]]);
    let (mut wanted, mut pending) = (BlockEdits::default(), BlockEdits::default());
    for (key, change) in &edits.chunks {
        match is_near(key) {
            true => drop(wanted.chunks.insert(*key, change.clone())),
            false => drop(pending.chunks.insert(*key, change.clone())),
        }
    }
    // Each chunk made now that is changed, or is to be, as its ground with the changes wanted.
    let changed_now = BlockEdits::between(&asset.base, &now.blocks);
    let mut touched: Vec<[i32; 3]> = changed_now.chunks.keys().chain(wanted.chunks.keys()).copied().collect();
    touched.sort_unstable();
    touched.dedup();
    let mut target = BlockMap::default();
    for key in &touched {
        if let Some(chunk) = asset.base.chunk(*key) {
            target.put_shared(*key, chunk.clone());
        }
    }
    wanted.apply(&mut target);
    let side = CHUNK as i32;
    let mut cells = Vec::new();
    for key in touched {
        for z in 0..side {
            for y in 0..side {
                for x in 0..side {
                    let at = [key[0] * side + x, key[1] * side + y, key[2] * side + z];
                    let (block, fill) = (target.get(at), target.fill(at));
                    if now.blocks.get(at) != block || now.blocks.fill(at) != fill {
                        cells.push((at, block, fill));
                    }
                }
            }
        }
    }
    now.set_cells(cells);
    now.unmade = Arc::default();
    now.set_links(&edits.links);
    // Kept as built from here, so a save after holds what changed.
    if !world.has::<voxear_terrain::blocks::BuiltBlocks>(entity) {
        world.insert(entity, voxear_terrain::blocks::BuiltBlocks(asset.base.clone()));
    }
    world.insert(entity, now);
    if let Some(asset) = world.get_mut::<BlockWorldAsset>(entity) {
        asset.pending = Arc::new(pending);
    }
    true
}

/// Whether `block` is the number of a block in the world of blocks on
/// `entity`: any number in a world that is no asset's.
pub fn block_listed(world: &World, entity: voxear_ecs::Entity, block: BlockId) -> bool {
    world.get::<BlockWorldAsset>(entity).is_none_or(|asset| asset.drawn.lists(block))
}

/// Every block of the project, by its GUID, in the order of their paths.
pub fn every_block(content: &Content) -> Vec<String> {
    let blocks = content.db().entries().filter(|entry| entry.kind == voxear_assets::AssetKind::Block);
    let mut found: Vec<_> = blocks.collect();
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found.into_iter().map(|entry| entry.guid.to_string()).collect()
}

/// What the block `reference` names says, for scripts, as JSON: its GUID,
/// its name, its look and its rules, what it names as its file does.
pub fn block_json(content: &mut Content, reference: &str) -> Result<String> {
    use voxear_terrain::blocks::signals::Signal;
    let (guid, block) = content.block(reference).with_context(|| format!("the project has no block {reference}"))?;
    let drops: Vec<_> = block
        .drops
        .iter()
        .map(|drop| serde_json::json!({ "item": drop.item, "count": drop.count, "chance": drop.chance }))
        .collect();
    let said = serde_json::json!({
        "guid": guid.to_string(),
        "name": content.block_name(guid).unwrap_or_default(),
        "color": block.color,
        "liquid": match block.liquid { Liquid::None => "none", Liquid::Water => "water" },
        "hardness": block.hardness,
        "unbreakable": block.unbreakable,
        "tool": block.tool,
        "tier": block.tier,
        "data": block.data,
        "drops": drops,
        "sounds": { "break": block.sounds.broken, "place": block.sounds.placed, "step": block.sounds.step },
        "shape": BlockShape::ALL.iter().position(|shape| *shape == block.shape).unwrap_or(0),
        "chops": block.slice().map_or(0, |_| block.chops),
        "fells": block.fells,
        "withers": block.withers,
        "signal": Signal::ALL.iter().position(|signal| *signal == block.signal).unwrap_or(0),
        "light": block.light.min(voxear_terrain::blocks::block::MOST_BLOCK_LIGHT),
        "grows": block.grows,
        "covered": block.covered,
        "ground_cover": block.ground_cover.iter().map(|cover| serde_json::json!({
            "plant": cover.plant,
            "density": cover.density,
            "scale": cover.scale,
            "draw_distance": cover.draw_distance,
        })).collect::<Vec<_>>(),
        "usable": block.part_look().usable || matches!(
            block.shape,
            BlockShape::Door | BlockShape::TrapDoor | BlockShape::FenceGate | BlockShape::Lever | BlockShape::Button
        ),
    });
    Ok(said.to_string())
}

/// Takes up the blocks and biomes as they are now in every world of blocks
/// made before one of them was last saved: its look, its faces made again
/// where they are not as they were, and, where a biome it lists lies
/// elsewhere or names other blocks now, its ground made again from it with
/// what was built on it kept. A world without end is made anew by its
/// streamer instead (see [`stream`]).
pub fn refresh(world: &mut World, content: &mut Content, mut renderer: Option<&mut Renderer>) {
    let version = content.blocks_version();
    let stale: Vec<(voxear_ecs::Entity, BlockWorldAsset)> = world
        .query_ref::<(voxear_ecs::Entity, &BlockWorldAsset)>()
        .without::<Destroying>()
        .into_iter()
        .filter(|(_, asset)| asset.derived != version)
        .map(|(entity, asset)| (entity, asset.clone()))
        .collect();
    for (entity, mut asset) in stale {
        // Its biomes as their files have them now, the blocks they name numbered.
        let placed = with_biomes(content, &asset.file);
        let regrown = regrown(&asset.file, &placed);
        asset.file = placed;
        let file = Arc::new(resolved(content, &asset.file));
        let endless = file.generate.as_ref().is_some_and(|generate| generate.endless.is_some());
        let (_, faces) = file.faces();
        let remade = match world.get::<BlockWorld>(entity) {
            Some(blocks) if regrown && !endless => {
                let ground = Arc::new(ground(content, &asset.file));
                let mut changes = BlockEdits::between(&asset.base, &blocks.blocks);
                changes.links = blocks.link_list();
                let mut made = make(&file, &ground, Some(&changes));
                made.cast_shadows = blocks.cast_shadows;
                asset.base = ground;
                Some(made)
            }
            Some(blocks) if !endless && *blocks.faces != faces[..] => Some(blocks.restyled(&faces, file.smooth)),
            _ => None,
        };
        if let Some(remade) = remade {
            world.insert(entity, remade);
        }
        if let Some(renderer) = renderer.as_deref_mut() {
            match look(content, renderer, &file) {
                Ok(look) => drop(world.insert(entity, look)),
                Err(error) => tracing::warn!("a world of blocks' look: {error:#}"),
            }
        }
        world.insert(entity, BlockWorldAsset { drawn: file, derived: version, ..asset });
    }
}

/// Whether `placed`, a file with its biomes read again, makes other ground
/// than `was`: its biomes lie elsewhere or name other blocks. A biome's
/// colour changed makes none.
pub(crate) fn regrown(was: &BlockFile, placed: &BlockFile) -> bool {
    let of = |file: &BlockFile| file.generate.as_ref().and_then(|generate| generate.placed.clone());
    match (of(was), of(placed)) {
        (None, None) => false,
        (Some(was), Some(placed)) => !was.same_ground(&placed),
        _ => true,
    }
}

/// The biomes `file`'s generated ground has, by GUID, in the order its
/// biomes as read are in (see [`with_biomes`]): those it lists that are in
/// the project.
pub fn listed_biomes(content: &mut Content, file: &BlockFile) -> Vec<Option<AssetGuid>> {
    let listed = biome_list(content, file);
    let layered = laid_by_generator(content, file).is_some();
    let found = |content: &mut Content, reference: &String| content.biome(reference).map(|(guid, _)| guid);
    match layered {
        // Each Biome node's, by its number, a node with none picked or a biome not found among them.
        true => listed.iter().map(|reference| found(content, reference)).collect(),
        false => listed.iter().filter_map(|reference| found(content, reference)).map(Some).collect(),
    }
}

/// The biomes `file`'s ground is made of, by reference: those its
/// generator's Biome nodes lay, in the order of their numbers, where Biome
/// nodes are wired into its Output (an empty reference for a node with
/// none picked); else those its `[generate]` lists.
pub fn biome_list(content: &mut Content, file: &BlockFile) -> Vec<String> {
    if let Some(world) = laid_by_generator(content, file) {
        return world.biome_layers().into_iter().map(|layer| layer.unwrap_or_default().to_string()).collect();
    }
    file.generate.as_ref().map(|generate| generate.biomes.clone()).unwrap_or_default()
}

/// The generator of `file`'s ground, where Biome nodes wired into its
/// Output lay its biomes (see `voxear_terrain::generate::nodes::BiomeLayer`).
pub fn laid_by_generator(content: &mut Content, file: &BlockFile) -> Option<Arc<WorldGen>> {
    let reference = file.generate.as_ref()?.world.clone()?;
    content.world_gen(&reference).filter(|world| world.has_biomes())
}

/// The biome the place at `position` is, in the first world of blocks whose
/// generated ground has biomes and reaches there: its GUID. A place's biome
/// is its ground's, however high over it or deep under it the place is.
pub fn biome_at(world: &World, content: &mut Content, position: voxear_core::math::Vec3) -> Option<AssetGuid> {
    use voxear_scene::{Transform, WorldTransform};
    let mut worlds: Vec<(voxear_ecs::Entity, BlockWorldAsset, voxear_core::math::Vec3)> = world
        .query_ref::<(voxear_ecs::Entity, &BlockWorldAsset, &Transform, Option<&WorldTransform>)>()
        .without::<Destroying>()
        .into_iter()
        .filter(|(_, asset, ..)| asset.file.generate.as_ref().is_some_and(|generate| generate.placed.is_some()))
        .map(|(entity, asset, local, placed)| (entity, asset.clone(), voxear_terrain::corner(local, placed)))
        .collect();
    // Of the dimension the game is seen from.
    let current = crate::dimensions::current(world);
    worlds.retain(|(entity, ..)| voxear_scene::dimension_of(world, *entity) == current);
    worlds.sort_by_key(|(entity, ..)| entity.to_bits());
    for (_, asset, corner) in worlds {
        let Some(generate) = asset.file.generate.as_ref() else { continue };
        let Some(placed) = generate.placed.as_deref() else { continue };
        // In metres from the world's corner; one of a set size reaches only so far.
        let (x, z) = (position.x - corner.x, position.z - corner.z);
        let size = asset.file.ground.size.map(|blocks| blocks as f32 * asset.file.block_size);
        let within = (0.0..size[0]).contains(&x) && (0.0..size[1]).contains(&z);
        if generate.endless.is_none() && !within {
            continue;
        }
        let Some(generator) = generator(content, &asset.file) else { continue };
        let (x, z) = (x + generate.position[0], z + generate.position[1]);
        let height = generator.height_at(x, z);
        let (temperature, humidity) = generator.climate(x, z, height);
        let above_sea = height - generator.sea_level();
        // How far the ground there is sunk under the land round about, where a biome keeps to sunk ground.
        let sunk = if placed.any_sunk() { generator.sunk(&[x], &[z], &[height]) } else { None };
        let sunk = sunk.map_or(0.0, |sunk| sunk[0]);
        let place = voxear_terrain::generate::biomes::Place { temperature, humidity, above_sea, sunk };
        let Some(biome) = placed.index_at(x, z, place) else { continue };
        return listed_biomes(content, &asset.file).get(biome).copied().flatten();
    }
    None
}

/// What the biome `reference` names says, for scripts, as JSON: its GUID,
/// its name and its colour.
pub fn biome_json(content: &mut Content, reference: &str) -> Result<String> {
    let (guid, biome) = content.biome(reference).with_context(|| format!("the project has no biome {reference}"))?;
    let name = content.biome_name(guid).unwrap_or_default();
    Ok(serde_json::json!({ "guid": guid.to_string(), "name": name, "color": biome.color }).to_string())
}

/// The world of blocks made on `base`, `file`'s ground, with `edits` made
/// to it, each chunk's faces worked out on every core.
pub fn make(file: &Resolved, base: &Arc<BlockMap>, edits: Option<&BlockEdits>) -> BlockWorld {
    let (_, faces) = file.faces();
    let mut blocks = (**base).clone();
    if let Some(edits) = edits {
        edits.apply(&mut blocks);
    }
    let mut world = BlockWorld::made(blocks, &faces, file.block_size, file.smooth);
    world.floor = file.generate.as_ref().and_then(|generate| generate.floor_top());
    if let Some(edits) = edits.filter(|edits| !edits.links.is_empty()) {
        world.set_links(&edits.links);
    }
    world
}

/// A face drawn with its block's colour alone: matt, as earth and stone
/// are, so it shines back nothing of the sky. A block that should shine
/// names a material.
fn colored(color: [f32; 3]) -> MaterialData {
    MaterialData { color, roughness: 1.0, ..default_material() }
}

/// How a world of blocks looks: each way its faces are drawn, with its
/// material where it names one and else its colour, a picture a block.
pub fn look(content: &mut Content, renderer: &mut Renderer, file: &Resolved) -> Result<BlockLook> {
    let fallback = content.material(renderer, &MaterialSource::Inline(colored(default_material().color)))?;
    let (looks, _) = file.faces();
    let mut surfaces = Vec::with_capacity(looks.len());
    for face in looks {
        let named = face.material.as_ref().and_then(|reference| {
            // A face of the texture pack worn: its picture on the block's own material, or on plain white.
            if let Some(face) = reference.strip_prefix(crate::texture_packs::FACE_PREFIX) {
                let made = crate::texture_packs::face_material(content, renderer, face);
                return made.map_err(|error| tracing::warn!("a block's face under the texture pack: {error:#}")).ok();
            }
            let source = MaterialSource::Asset(content.parse(reference).ok()?);
            content.material(renderer, &source).map_err(|error| tracing::warn!("a block's material: {error:#}")).ok()
        });
        let material = match named {
            Some(material) => material,
            None => {
                content.material(renderer, &MaterialSource::Inline(colored(face.color)))?
            }
        };
        surfaces.push(voxear_render::SurfaceLook {
            material,
            size: file.block_size,
            sharpness: 0.0,
            triplanar: true,
            tracks: 0.0,
            fills_in: 0.0,
            liquid: Default::default(),
            glitter: false,
            leafy: face.leafy,
            mixed: face.mixed,
            tint: face.tint,
            repeats: Default::default(),
        });
    }
    let voxels = voxear_render::BlockVoxels { count: file.voxels, relief: file.relief };
    let motions: Vec<voxear_render::GpuBlockMotion> =
        file.motions().iter().map(|(motion, swing)| voxear_render::GpuBlockMotion::of(motion.as_ref(), *swing)).collect();
    let light = voxear_render::BlockLight {
        kept: file.lighting.is_blocks() && !file.smooth,
        glow: voxear_core::math::Vec3::from(crate::content::linear(file.glow_color))
            * file.glow.clamp(0.0, voxear_render::BlockLight::BRIGHTEST),
    };
    let ground_cover = ground_cover(content, renderer, file).into();
    Ok(BlockLook {
        material: fallback,
        surfaces: surfaces.into(),
        voxels,
        motions: motions.into(),
        light,
        ground_cover,
    })
}

/// The plants a world's blocks grow on their tops (see
/// `BlockDef::ground_cover`), each kind with its model loaded and the
/// surfaces it grows on (see [`ground_cover_kinds`]). One whose model
/// cannot be loaded grows nothing, with a warning.
pub fn ground_cover(
    content: &mut Content,
    renderer: &mut Renderer,
    file: &Resolved,
) -> Vec<voxear_render::GroundCoverLook> {
    let mut looks = Vec::new();
    for (cover, surfaces) in ground_cover_kinds(content, file) {
        let loaded = content.parse(&cover.plant).ok().and_then(|reference| reference.guid()).and_then(|guid| {
            let nodes = content.model(renderer, guid);
            let nodes = nodes.map_err(|error| tracing::warn!("ground cover {}: {error:#}", cover.plant)).ok()?;
            let node = nodes.first()?;
            Some((node.mesh, node.material))
        });
        let Some((mesh, material)) = loaded else {
            tracing::warn!("a block grows {}, which is no model the project has", cover.plant);
            continue;
        };
        looks.push(voxear_render::GroundCoverLook {
            mesh,
            material,
            density: cover.density,
            scale: cover.scale,
            draw_distance: cover.draw_distance,
            surfaces,
            color: crate::grown_plants::model_color(content, &cover.plant),
        });
    }
    looks
}

/// Each kind of plant a world's blocks grow on their tops, its numbers kept
/// within bounds, with the surfaces it grows on, a bit each: the top of
/// every block that grows it, and that top's twin, which it is drawn with
/// where another block's picture creeps over it. Blocks growing the same
/// plant alike share a kind.
pub fn ground_cover_kinds(content: &mut Content, file: &Resolved) -> Vec<(GroundCover, [u32; 8])> {
    use voxear_terrain::blocks::file::MIXED_LOOK;
    let (looks, faces) = file.faces();
    let mut kinds: Vec<(GroundCover, [u32; 8])> = Vec::new();
    for (at, kind) in file.blocks.iter().enumerate().filter(|(_, kind)| kind.is_live()) {
        let Some((_, block)) = kind.block.as_deref().and_then(|reference| content.block(reference)) else { continue };
        let Some(top) = faces.get(at + 1).map(|faces| usize::from(faces.top)) else { continue };
        for cover in &block.ground_cover {
            let cover = GroundCover {
                density: cover.density.clamp(0.0, voxear_terrain::blocks::block::MOST_COVER),
                scale: [cover.scale[0].max(0.0), cover.scale[1].max(cover.scale[0]).max(0.0)],
                draw_distance: cover.draw_distance.max(0.0),
                plant: cover.plant.clone(),
            };
            if cover.plant.is_empty() || cover.density <= 0.0 {
                continue;
            }
            let index = match kinds.iter().position(|(kept, _)| *kept == cover) {
                Some(index) => index,
                None => {
                    kinds.push((cover, [0; 8]));
                    kinds.len() - 1
                }
            };
            let twin = top + usize::from(MIXED_LOOK);
            for surface in [Some(top), (looks.len() > twin).then_some(twin)].into_iter().flatten() {
                if surface < voxear_render::MAX_BLOCK_SURFACES {
                    kinds[index].1[surface >> 5] |= 1 << (surface & 31);
                }
            }
        }
    }
    kinds
}

/// Keeps every world of blocks' file and blocks in `content` as its
/// asset's, as the world has them now, marking those that changed to be
/// written.
pub fn keep(world: &World, content: &mut Content) {
    for (asset, blocks) in world.query_ref::<(&BlockWorldAsset, &BlockWorld)>().without::<Destroying>() {
        content.keep_block_world(asset.guid, (&asset.file, asset.derived), (&asset.base, &asset.pending), blocks);
    }
}

/// Writes each world of blocks changed since it was last written into the
/// project's folder: its `.blockworld`, and beside it its changes from its
/// ground in a `.blocks` file, or none where it has none; gives the paths
/// written.
pub fn save(content: &mut Content, project: &Path) -> Result<Vec<String>> {
    let mut written = Vec::new();
    for (path, file, blocks) in content.take_unsaved_block_worlds() {
        std::fs::write(project.join(&path), file.to_text()).with_context(|| format!("saving {path}"))?;
        let mut edits = match file.generate.as_ref().and_then(|g| g.endless) {
            Some(_) => voxear_terrain::blocks::stream::all_changes(&blocks.base, &blocks.world.blocks, &blocks.pending),
            None => BlockEdits::between(&blocks.base, &blocks.world.blocks),
        };
        edits.links = blocks.world.link_list();
        let changes = project.join(blocks_file(&path));
        if edits.is_empty() {
            if changes.is_file() {
                std::fs::remove_file(&changes).with_context(|| format!("removing {}", changes.display()))?;
            }
        } else {
            std::fs::write(&changes, edits.to_bytes()).with_context(|| format!("saving {}", changes.display()))?;
        }
        written.push(path);
    }
    // And the painted maps changed since they were written, beside their worlds.
    for (path, maps) in content.take_unsaved_painted() {
        let file = project.join(crate::content::maps_file(&path));
        match maps.is_empty() {
            true if file.is_file() => {
                std::fs::remove_file(&file).with_context(|| format!("removing {}", file.display()))?
            }
            true => {}
            false => std::fs::write(&file, maps.to_bytes()).with_context(|| format!("saving {}", file.display()))?,
        }
        written.push(crate::content::maps_file(&path));
    }
    Ok(written)
}

/// A generated world of blocks' ground as something other than its chunks
/// shows it, as an endless Voxel Volume does (see [`world_ground`]).
pub struct WorldGround {
    /// Its ground generator, as its chunks are made by it.
    pub generator: Arc<WorldGen>,
    /// Its biomes, where it lists any.
    pub biomes: Option<Arc<voxear_terrain::generate::WorldBiomes>>,
    /// How large its blocks are, in metres.
    pub block_size: f32,
    /// Its own ground's blocks, where a biome names none.
    pub ground: voxear_terrain::blocks::file::Ground,
    /// Each of its blocks' colour, by its number, as sRGB.
    pub colours: Vec<[u8; 3]>,
}

/// The ground of the world of blocks `guid` as its chunks are made: its
/// world generator shaped by its biomes' land, its painted maps read, its
/// rivers and its own overhangs and caves wired in; its biomes, where it
/// lists any; and its blocks' colours. None where it is not generated.
pub fn world_ground(content: &mut Content, guid: AssetGuid) -> Option<WorldGround> {
    let loaded = content.block_world(guid)?;
    let file = &loaded.file;
    let mut generate = file.generate.clone()?;
    let landed = generator(content, file)?;
    if let Some(painted) = content.painted(guid, false) {
        generate.placed = generate.placed.map(|placed| painted_biomes(&placed, &painted));
        generate.painted = voxear_terrain::blocks::generate::PaintedRef(Some(painted));
    }
    let size = file.block_size.max(0.01);
    let ground = voxear_terrain::blocks::generate::ground_generator(&generate, &landed, size);
    let (_, faces) = resolved(content, file).file.faces();
    Some(WorldGround {
        generator: ground,
        biomes: generate.placed.clone(),
        block_size: size,
        ground: file.ground.clone(),
        colours: faces.iter().map(|faces| faces.color).collect(),
    })
}

/// What a generated world of blocks' chunks are made from, as its file and
/// its blocks are now: none without a generator.
pub fn making(content: &mut Content, asset: &BlockWorldAsset) -> Option<voxear_terrain::blocks::stream::BlockMaking> {
    let generate = asset.file.generate.clone()?;
    let generator = generator(content, &asset.file)?;
    // Its file as its blocks are now, so a block saved since makes it anew; a block it comes to hold changes
    // its faces alone, and nothing made is made again.
    let (file, faces) = ground_of(&asset.drawn);
    // Its far view kept in the project's own folder of what is made, so ground seen once comes back at once.
    let far_folder = Some(content.db().root().join(".voxear").join("FarView").join(asset.guid.to_string()));
    // Its painted maps, read by its generator and its biomes (see `voxear_terrain::generate::painted`).
    let mut generate = generate;
    if let Some(painted) = content.painted(asset.guid, false) {
        generate.placed = generate.placed.map(|placed| painted_biomes(&placed, &painted));
        generate.painted = voxear_terrain::blocks::generate::PaintedRef(Some(painted));
    }
    Some(voxear_terrain::blocks::stream::BlockMaking {
        file,
        generate,
        world: generator,
        faces,
        far_folder,
        // Nothing built over its ground: who streams it adds what it grows.
        far_built: Vec::new(),
    })
}

/// What a streamed world of blocks' chunks are made from as it streams:
/// its file and generator (see [`making`]), the woods of the plants it
/// grows built into its far view, and the world layers its scene puts over
/// its ground. A bake of its far view makes it the same way, so what it
/// keeps is what streaming reads.
fn streamed_making(
    world: &mut World,
    content: &mut Content,
    entity: voxear_ecs::Entity,
    asset: &BlockWorldAsset,
    corner: voxear_core::math::Vec3,
) -> Option<voxear_terrain::blocks::stream::BlockMaking> {
    let made = voxear_core::profile_marker!("Making").scope();
    let mut making = making(content, asset)?;
    drop(made);
    let wooded = voxear_core::profile_marker!("Far Built").scope();
    // Woods of the plants it grows, where they are thick enough to show so far off.
    making.far_built = crate::grown_plants::far_built(world, content, entity);
    drop(wooded);
    // The world layers its scene puts over its ground: Ground Fits.
    let place = crate::ground_fit::WorldPlace { corner, block_size: asset.file.block_size };
    let drawn = asset.drawn.clone();
    let layers =
        crate::ground_fit::layers_of(world, entity, place, &|guid| drawn.number_of(guid), None, &making.generate);
    making.generate.layers = voxear_terrain::blocks::generate::Layers(layers);
    Some(making)
}

/// A bake of a streamed world's far view under way (see
/// [`start_far_bake`]).
pub struct FarBake {
    pub world: voxear_ecs::Entity,
    pub baking: Arc<voxear_terrain::blocks::stream::Baking>,
    pub done: std::sync::mpsc::Receiver<Result<usize, String>>,
}

/// How far round the camera a world without end's far view is baked when
/// no reach is given, in metres.
pub const FAR_BAKE_REACH: f32 = 16_384.0;

/// Starts baking the far view of the streamed world of blocks on `entity`
/// on threads of its own (see `voxear_terrain::blocks::stream::bake`): from
/// level `from` out, over the whole of a world of a set size, or `reach`
/// metres round the camera (or its corner) of one without end. Streaming
/// reads what it bakes as it goes; the levels it finishes come first.
pub fn start_far_bake(
    world: &mut World,
    content: &mut Content,
    entity: voxear_ecs::Entity,
    from: u32,
    reach: Option<f32>,
    threads: usize,
) -> Result<FarBake> {
    use voxear_scene::{Transform, WorldTransform};
    let asset = world.get::<BlockWorldAsset>(entity).context("not a world of blocks")?.clone();
    let streamed = asset.file.generate.as_ref().is_some_and(|generate| generate.endless.is_some());
    anyhow::ensure!(streamed, "only a streamed world of blocks has a far view to bake");
    let local = world.get::<Transform>(entity).copied().unwrap_or_default();
    let placed = world.get::<WorldTransform>(entity).copied();
    let corner = voxear_terrain::corner(&local, placed.as_ref());
    let making = streamed_making(world, content, entity, &asset, corner).context("its generator is missing")?;
    let block = asset.file.block_size.max(0.01);
    let area = match (voxear_terrain::blocks::stream::bake_area(&making), reach) {
        (Some(area), None) => area,
        (_, reach) => {
            let round = crate::terrain::viewer(world).map_or([0.0, 0.0], |at| [at.x - corner.x, at.z - corner.z]);
            let reach = reach.unwrap_or(FAR_BAKE_REACH).max(0.0);
            let blocks = |v: f32| (v / block).round() as i64;
            [round.map(|v| blocks(v - reach)), round.map(|v| blocks(v + reach))]
        }
    };
    let baking = Arc::new(voxear_terrain::blocks::stream::Baking::default());
    let (send, done) = std::sync::mpsc::channel();
    let shared = baking.clone();
    std::thread::Builder::new().name("voxear-far-bake".into()).spawn(move || {
        let baked = voxear_terrain::blocks::stream::bake(&making, from, area, threads, &shared);
        let _ = send.send(baked);
    })?;
    Ok(FarBake { world: entity, baking, done })
}

/// `placed`, a world's biomes, choosing its painted biomes first: kept, so a
/// world streamed every frame makes the copy once.
fn painted_biomes(
    placed: &Arc<voxear_terrain::generate::WorldBiomes>,
    painted: &voxear_terrain::generate::painted::Painted,
) -> Arc<voxear_terrain::generate::WorldBiomes> {
    type Biomes = Arc<voxear_terrain::generate::WorldBiomes>;
    type Kept = Vec<(Biomes, u64, Biomes)>;
    thread_local! {
        static KEPT: std::cell::RefCell<Kept> = const { std::cell::RefCell::new(Vec::new()) };
    }
    KEPT.with_borrow_mut(|kept| {
        if let Some((_, _, made)) = kept.iter().find(|(from, id, _)| Arc::ptr_eq(from, placed) && *id == painted.id) {
            return made.clone();
        }
        let made =
            Arc::new(voxear_terrain::generate::WorldBiomes { painted: Some(painted.clone()), ..(**placed).clone() });
        if kept.len() >= 8 {
            kept.remove(0);
        }
        kept.push((placed.clone(), painted.id, made.clone()));
        made
    })
}

/// A world's file as its ground is made from it, and its blocks' faces,
/// worked out once for each file its blocks were given their looks in
/// (see [`resolved`]): asked for every frame a world streams.
fn ground_of(drawn: &Arc<Resolved>) -> (BlockFile, Arc<[voxear_terrain::blocks::BlockFaces]>) {
    type Kept = Vec<(Arc<Resolved>, BlockFile, Arc<[voxear_terrain::blocks::BlockFaces]>)>;
    thread_local! {
        static KEPT: std::cell::RefCell<Kept> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let found = |kept: &Kept| {
        kept.iter().find(|(file, ..)| Arc::ptr_eq(file, drawn)).map(|(_, f, faces)| (f.clone(), faces.clone()))
    };
    if let Some(made) = KEPT.with_borrow(found) {
        return made;
    }
    let (_, faces) = drawn.faces();
    let made = (drawn.for_ground(), Arc::<[voxear_terrain::blocks::BlockFaces]>::from(faces));
    KEPT.with_borrow_mut(|kept| {
        if kept.len() >= 8 {
            kept.remove(0);
        }
        kept.push((drawn.clone(), made.0.clone(), made.1.clone()));
    });
    made
}

/// The blocks of `cells` of the world of blocks on `entity` that differ
/// from its ground as generated, with its world layers, each with the block
/// it was generated as: what putting them back changes. Only cells of chunks
/// it has made, and none of the floor nothing changes.
pub fn restored(world: &World, entity: voxear_ecs::Entity, cells: &[[i32; 3]]) -> Vec<([i32; 3], BlockId)> {
    let (Some(blocks), Some(asset)) = (world.get::<BlockWorld>(entity), world.get::<BlockWorldAsset>(entity)) else {
        return Vec::new();
    };
    let side = voxear_terrain::blocks::chunk::CHUNK as i32;
    let floor = blocks.floor;
    // A column made, its chunks as generated are kept, those all air left out: air is what was generated there.
    let made = |at: &[i32; 3]| {
        let column = [at[0].div_euclid(side), at[2].div_euclid(side)];
        blocks.columns.as_ref().map_or(true, |columns| columns.contains(&column))
    };
    cells
        .iter()
        .filter(|at| made(at))
        .filter(|at| floor.is_none_or(|top| at[1] > top))
        .filter_map(|&at| {
            let generated = asset.base.get(at);
            (blocks.blocks.get(at) != generated).then_some((at, generated))
        })
        .collect()
}

/// Each world of blocks without end's streamer, by its Obj.
#[derive(Default)]
struct Streams(std::collections::HashMap<voxear_ecs::Entity, voxear_terrain::blocks::stream::BlockStreamer>);

/// Brings each world of blocks without end's chunks round where it is seen
/// from: the editor's view where there is one (`terrain::TerrainViewer`), or
/// else the game's camera; and on a server or a host, round every player in
/// their own dimension, near ground alone, for them to stand and move on.
/// Without any of those or a generator, left as it is.
pub fn stream(world: &mut World, content: &mut Content) {
    use voxear_scene::{Transform, WorldTransform};
    use voxear_terrain::blocks::stream::StreamFrom;
    voxear_core::profile_scope!("Block Streaming");
    let finding = voxear_core::profile_marker!("Worlds").scope();
    let endless: Vec<(voxear_ecs::Entity, BlockWorldAsset, voxear_core::math::Vec3)> = world
        .query_ref::<(voxear_ecs::Entity, &BlockWorld, &BlockWorldAsset, &Transform, Option<&WorldTransform>)>()
        .without::<Destroying>()
        .into_iter()
        .filter(|(_, _, asset, ..)| asset.file.generate.as_ref().is_some_and(|g| g.endless.is_some()))
        .map(|(entity, _, asset, local, placed)| (entity, asset.clone(), voxear_terrain::corner(local, placed)))
        .collect();
    if endless.is_empty() {
        world.remove_resource::<Streams>();
        world.remove_resource::<voxear_render::FarHaze>();
        return;
    }
    let viewer = crate::terrain::viewer(world);
    let players = crate::net::player_places(world);
    if viewer.is_none() && players.is_empty() {
        return;
    }
    let budget = voxear_terrain::WorldBudget::of(world);
    // Each world is made round the places in its own dimension: the viewer where it is in it, and each player.
    let seen = viewer.map(|_| crate::dimensions::seen_from(world));
    let dimension_of = |entity: voxear_ecs::Entity| voxear_scene::dimension_of(world, entity);
    let dimensions: std::collections::HashMap<voxear_ecs::Entity, voxear_scene::DimensionId> =
        endless.iter().map(|(entity, ..)| (*entity, dimension_of(*entity))).collect();
    // The haze closes in where the furthest far view of the dimension seen ends, so its last land fades into the sky.
    let furthest = endless
        .iter()
        .filter(|(entity, ..)| Some(dimensions[entity]) == seen)
        .filter_map(|(_, asset, _)| asset.file.generate.as_ref()?.endless)
        .map(|far| budget.far(far.far, budget.near(far.distance)))
        .fold(0.0f32, f32::max);
    world.insert_resource(voxear_render::FarHaze(furthest));
    // The far sides of the Portals near enough to show them are made too, less far.
    let exits = crate::portals::exits(world);
    // How high the game's camera sees, which how large far blocks show depends on.
    let fov = voxear_render::seen_camera(world)
        .and_then(|entity| world.get::<voxear_render::Camera>(entity))
        .map_or(60.0f32, |camera| camera.fov_y_degrees)
        .to_radians();
    drop(finding);
    let mut streams = world.remove_resource::<Streams>().unwrap_or_default();
    streams.0.retain(|entity, _| endless.iter().any(|(e, ..)| e == entity));
    let mut moves = crate::ground_streaming::GroundMoves::default();
    for (entity, mut asset, corner) in endless {
        // The far sides of Portals into its dimension; and where it is seen from, if that is in it. A world with
        // neither is left as it is, its streamer kept for when it is seen again.
        let here = dimensions[&entity];
        let exits_here: Vec<&crate::portals::PortalExit> = exits.iter().filter(|exit| exit.dimension == here).collect();
        let players_here: Vec<voxear_core::math::Vec3> =
            players.iter().filter(|(_, _, dimension)| *dimension == here).map(|(_, at, _)| *at).collect();
        if Some(here) != seen && exits_here.is_empty() && players_here.is_empty() {
            continue;
        }
        let Some(far) = asset.file.generate.as_ref().and_then(|generate| generate.endless) else { continue };
        let Some(making) = streamed_making(world, content, entity, &asset, corner) else { continue };
        let Some(mut blocks) = world.get::<BlockWorld>(entity).cloned() else { continue };
        let streamer = streams.0.entry(entity).or_default();
        // As many columns at once as the game's budget lets it, and as many times as far as the world says as
        // its details, within its limits. Every ring is as many columns of its own across as the near ones, so
        // further near or far only widens the rings or adds coarser ones round them.
        streamer.at_once = budget.columns as usize;
        let near = budget.near(far.distance);
        let distances = (near, budget.far(far.far, near));
        // Its rings pushed out until their blocks show no larger than the budget says, its own drawn on past them;
        // a world drawn smooth keeps its rings where they are.
        let pushed = match asset.file.smooth {
            true => 1.0,
            false => budget.far_pushed_for(near, asset.file.block_size, fov),
        };
        let mut from = Vec::new();
        let viewer = viewer.filter(|_| Some(here) == seen);
        if let Some(viewer) = viewer {
            let camera = [viewer.x - corner.x, viewer.z - corner.z];
            from.push(StreamFrom { at: camera, distance: distances.0, far: distances.1, pushed });
        }
        // Each player's near ground, but where the camera is with them already; with no camera, nothing far.
        for at in
            players_here.iter().filter(|at| viewer.is_none_or(|viewer| viewer.distance(**at) > PLAYER_WITH_CAMERA))
        {
            let far = if from.is_empty() { distances.0 } else { distances.1 };
            from.push(StreamFrom { at: [at.x - corner.x, at.z - corner.z], distance: distances.0, far, pushed: 1.0 });
        }
        from.extend(exits_here.iter().map(|exit| StreamFrom {
            at: [exit.at.x - corner.x, exit.at.z - corner.z],
            distance: exit.distance.min(distances.0),
            far: distances.1,
            pushed: 1.0,
        }));
        let changed = streamer.update_from(&mut blocks, &mut asset.base, &mut asset.pending, making, &from);
        // Which columns came and went, for what stands on them (see `ground_streaming`).
        let (came, went) = streamer.take_moves();
        let moved = crate::ground_streaming::WorldMoves {
            world: entity,
            dimension: here,
            corner,
            block_size: asset.file.block_size,
            near: blocks.columns.clone().unwrap_or_default(),
            came,
            went,
        };
        crate::ground_streaming::note_columns(world, &moved);
        moves.worlds.push(moved);
        if changed {
            world.insert(entity, blocks);
            world.insert(entity, asset);
        }
    }
    world.insert_resource(streams);
    world.insert_resource(moves);
}

/// Makes changes that came from elsewhere, as a server's edits to a player
/// joining, to the world of blocks on `entity`: each block as they say, and
/// their links. In a world without end, those of columns not made now are
/// kept with its other changes for chunks not made, put in as they come.
pub fn take_in(world: &mut World, entity: voxear_ecs::Entity, edits: &BlockEdits) {
    let endless = world
        .get::<BlockWorldAsset>(entity)
        .is_some_and(|asset| asset.file.generate.as_ref().is_some_and(|generate| generate.endless.is_some()));
    let streamer = world.resource::<Streams>().and_then(|streams| streams.0.get(&entity));
    let (mut now, mut later) = (BlockEdits::default(), BlockEdits::default());
    for (key, change) in &edits.chunks {
        let made = !endless || streamer.is_some_and(|streamer| streamer.holds([key[0], key[2]]));
        match made {
            true => now.chunks.insert(*key, change.clone()),
            false => later.chunks.insert(*key, change.clone()),
        };
    }
    if !later.chunks.is_empty()
        && let Some(asset) = world.get_mut::<BlockWorldAsset>(entity)
    {
        Arc::make_mut(&mut asset.pending).chunks.extend(later.chunks);
    }
    let Some(blocks) = world.get_mut::<BlockWorld>(entity) else { return };
    blocks.set_cells(now.cells());
    for &(from, to) in &edits.links {
        blocks.link(from, to);
    }
}

/// How near the camera a player may be for the ground made round the camera
/// to be theirs too, in metres.
const PLAYER_WITH_CAMERA: f32 = 8.0;

/// Whether every world of blocks without end has made its own blocks, with
/// their faces, within `radius` metres of `at`: there is ground to see
/// there, and to stand on once physics has taken it up. `None` where no
/// world of blocks is without end, so nothing is being made anywhere.
pub fn made_round(
    world: &World,
    (at, dimension): (voxear_core::math::Vec3, voxear_scene::DimensionId),
    radius: f32,
) -> Option<bool> {
    use voxear_scene::{Transform, WorldTransform};
    let streams = world.resource::<Streams>()?;
    let mut made = None;
    // Only the worlds of the dimension the place is in.
    for (entity, streamer) in
        streams.0.iter().filter(|(entity, _)| voxear_scene::dimension_of(world, **entity) == dimension)
    {
        let Some(local) = world.get::<Transform>(*entity) else { continue };
        let corner = voxear_terrain::corner(local, world.get::<WorldTransform>(*entity));
        made = Some(made.unwrap_or(true) && streamer.drawn_round([at.x - corner.x, at.z - corner.z], radius));
    }
    made
}

/// How far into its next step the worlds of blocks' water is, in seconds.
struct FlowClock(f32);

/// The most steps water takes in a frame, however long the frame: a long
/// one slows it rather than stalling the game.
const FLOW_STEPS_A_FRAME: u32 = 4;

/// Moves each world of blocks' water on (see `voxear_terrain::blocks::flow`):
/// `STEPS_A_SECOND` steps a second of `delta`, while any is flowing.
pub fn flow(world: &mut World, delta: f32) {
    use voxear_terrain::blocks::flow::STEPS_A_SECOND;
    let flowing: Vec<voxear_ecs::Entity> = world
        .query_ref::<(voxear_ecs::Entity, &BlockWorld)>()
        .without::<Destroying>()
        .into_iter()
        .filter(|(_, blocks)| !blocks.flowing.is_empty())
        .map(|(entity, _)| entity)
        .collect();
    if flowing.is_empty() {
        world.remove_resource::<FlowClock>();
        return;
    }
    let each = 1.0 / STEPS_A_SECOND;
    let since = world.remove_resource::<FlowClock>().map_or(0.0, |clock| clock.0) + delta.max(0.0);
    let steps = ((since / each) as u32).min(FLOW_STEPS_A_FRAME);
    world.insert_resource(FlowClock((since - steps as f32 * each).min(each)));
    for entity in flowing {
        if let Some(blocks) = world.get_mut::<BlockWorld>(entity) {
            for _ in 0..steps {
                blocks.flow();
            }
        }
    }
}

/// Whether every world of blocks without end in the dimension the game is
/// seen from has made all its chunks round where it is seen from.
pub fn streamed(world: &World) -> bool {
    let seen = crate::dimensions::seen_from(world);
    world.resource::<Streams>().is_none_or(|streams| {
        streams
            .0
            .iter()
            .filter(|(entity, _)| voxear_scene::dimension_of(world, **entity) == seen)
            .all(|(_, s)| s.settled())
    })
}

#[cfg(test)]
mod tests {
    use voxear_terrain::blocks::{
        chunk::AIR,
        file::BlockKind,
        flow::{STEPS_A_SECOND, Water},
    };

    use super::*;

    #[test]
    fn a_face_of_its_blocks_colour_alone_is_matt() {
        let face = colored([0.2, 0.6, 0.1]);
        assert_eq!((face.color, face.roughness, face.metallic), ([0.2, 0.6, 0.1], 1.0, 0.0));
    }

    #[test]
    fn water_placed_flows_as_the_game_ticks_the_same_however_its_frames_fall() {
        let mut file = BlockFile::default();
        file.blocks.push(BlockKind { water: true, ..BlockKind::colored("Water", [0.04, 0.46, 0.33]) });
        let (_, faces) = file.faces();
        let mut blocks = BlockWorld::new(file.make_ground(None), &faces, 1.0);
        blocks.set_blocks([([10, 8, 10], 4)]);
        // Three seconds of frames, short ones and long ones: water runs a block each step either way.
        let run = |frames: &[f32]| {
            let mut world = World::new();
            let entity = world.spawn((blocks.clone(), voxear_scene::Transform::default()));
            for &delta in frames {
                flow(&mut world, delta);
            }
            world.get::<BlockWorld>(entity).unwrap().clone()
        };
        let short = run(&[0.03; 100]);
        let long = run(&[0.1; 30]);
        assert!(short.flowing.is_empty() && long.flowing.is_empty(), "settled within {} steps", 3.0 * STEPS_A_SECOND);
        assert_eq!(short.blocks, long.blocks);
        let water = |x: i32| (short.blocks.get([x, 8, 10]) == 4).then(|| Water::of(short.blocks.fill([x, 8, 10])));
        assert_eq!((water(17), water(18)), (Some(Water::Flowing { level: 1, up: 2 }), None), "seven blocks out");
        // A frame a second long takes no more than a few steps.
        let mut world = World::new();
        let entity = world.spawn((blocks.clone(), voxear_scene::Transform::default()));
        flow(&mut world, 1.0);
        let reached = world.get::<BlockWorld>(entity).unwrap().blocks.get([15, 8, 10]);
        assert_eq!(reached, AIR, "four steps at most in one frame");
    }
}

/// The number of the block whose first number is `family` placed in
/// `state`, in the world of blocks on `entity`: the one it has, or the next
/// after those it has numbered, which is that state's from now on. None
/// where it is no block of a `.block` asset, or the world has no room.
pub fn state_number(
    world: &mut World,
    content: &mut Content,
    entity: voxear_ecs::Entity,
    family: BlockId,
    state: u8,
) -> Option<BlockId> {
    let asset = world.get::<BlockWorldAsset>(entity)?;
    let guid = asset.drawn.guid(family)?;
    if let Some(known) = asset.drawn.number_of_state(guid, state) {
        return Some(known);
    }
    let Some((file, drawn)) = with_block_state(content, &asset.file, guid, state) else {
        say_full(content, asset.guid, guid);
        return None;
    };
    let (_, faces) = drawn.faces();
    let number = file.blocks.len() as BlockId;
    let asset = BlockWorldAsset { file, drawn: Arc::new(drawn), derived: u64::MAX, ..asset.clone() };
    world.get_mut::<BlockWorld>(entity)?.faces = faces.into();
    world.insert(entity, asset);
    Some(number)
}

/// What using a block did: what kind of use it was, whether the block is
/// open (or on) now, and how many blocks changed for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Used {
    pub kind: voxear_terrain::blocks::shape::UseKind,
    pub now: bool,
    pub changed: usize,
}

/// Puts each of `changes` in place in the world of blocks on `entity`, each
/// state numbered (the world numbering those it has not held), those marked
/// to move by their motions from now by its clock. How many changed.
pub fn change_states(
    world: &mut World,
    content: &mut Content,
    entity: voxear_ecs::Entity,
    changes: &[voxear_terrain::blocks::usable::StateChange],
) -> usize {
    let mut numbered = Vec::with_capacity(changes.len());
    for change in changes {
        if let Some(block) = state_number(world, content, entity, change.family, change.state) {
            numbered.push((change.at, block, change.animate));
        }
    }
    let Some(blocks) = world.get_mut::<BlockWorld>(entity) else { return 0 };
    blocks.change_states(&numbered);
    numbered.len()
}

/// Uses the block at `at`, in blocks from the corner of the world of blocks
/// on `entity` (see `voxear_terrain::blocks::usable`): a door opens or
/// shuts with its pair, a lever turns over and drives what it is linked
/// to, a button turns on for its time. None where it is no block a player
/// uses.
pub fn use_block(world: &mut World, content: &mut Content, entity: voxear_ecs::Entity, at: [i32; 3]) -> Option<Used> {
    use voxear_terrain::blocks::{shape::UseKind, usable};
    let blocks = world.get::<BlockWorld>(entity)?;
    let using = usable::use_at(&blocks.blocks, &blocks.faces, &blocks.links, at)?;
    let press = blocks.faces.get(usize::from(blocks.blocks.get(at))).map_or(100, |faces| faces.press);
    let changed = change_states(world, content, entity, &using.changes);
    if using.kind == UseKind::Presses && using.now {
        world.get_mut::<BlockWorld>(entity)?.press(at, f32::from(press) / 100.0);
    }
    Some(Used { kind: using.kind, now: using.now, changed })
}

/// Sets the block at `at` of the world of blocks on `entity` open (or on),
/// or shut, as `moved` says: with a door its pair too, and a lever or a
/// button driving what it is linked to; by their motions where `animate`
/// says, or at once. How many blocks changed.
pub fn set_moved(
    world: &mut World,
    content: &mut Content,
    entity: voxear_ecs::Entity,
    at: [i32; 3],
    moved: bool,
    animate: bool,
) -> usize {
    use voxear_terrain::blocks::usable;
    let Some(blocks) = world.get::<BlockWorld>(entity) else { return 0 };
    let mut changes = usable::set_moved(&blocks.blocks, &blocks.faces, at, moved);
    let drives = matches!(
        usable::use_kind(&blocks.faces, blocks.blocks.get(at)),
        voxear_terrain::blocks::shape::UseKind::Toggles | voxear_terrain::blocks::shape::UseKind::Presses
    );
    if drives {
        changes.extend(usable::driven(&blocks.blocks, &blocks.faces, &blocks.links, at, moved));
    }
    changes.iter_mut().for_each(|change| change.animate = animate);
    change_states(world, content, entity, &changes)
}

/// The blocks `changes` set in the world of blocks on `entity`, with what
/// goes with each: a door's upper block over a door put down where there
/// is room for it, and a door's other block taken away with it.
pub fn with_door_halves(
    world: &mut World,
    content: &mut Content,
    entity: voxear_ecs::Entity,
    changes: Vec<([i32; 3], BlockId)>,
) -> Vec<([i32; 3], BlockId)> {
    use voxear_terrain::blocks::{chunk::AIR, shape::BlockHalf, usable};
    let Some(blocks) = world.get::<BlockWorld>(entity) else { return changes };
    if !blocks.faces.iter().any(|faces| faces.shape == BlockShape::Door) {
        return changes;
    }
    let (map, faces) = (blocks.blocks.clone(), blocks.faces.clone());
    let mut more: Vec<([i32; 3], BlockId)> = Vec::new();
    let mut uppers: Vec<([i32; 3], BlockId, u8)> = Vec::new();
    for &(at, block) in &changes {
        let up = [at[0], at[1] + 1, at[2]];
        let is_door = |id: BlockId| faces.get(usize::from(id)).is_some_and(|kind| kind.shape == BlockShape::Door);
        if block == AIR {
            if let Some(other) = usable::other_half(&map, &faces, at) {
                more.push((other, AIR));
            }
        } else if is_door(block) {
            let state = BlockState::from_byte(faces[usize::from(block)].state);
            let room = map.get(up) == AIR && changes.iter().all(|(place, _)| *place != up);
            if state.half == BlockHalf::Lower && room {
                uppers.push((up, faces[usize::from(block)].family, usable::upper_door(state).to_byte()));
            }
        }
    }
    for (at, family, state) in uppers {
        if let Some(number) = state_number(world, content, entity, family, state) {
            more.push((at, number));
        }
    }
    let mut all = changes;
    for (at, block) in more {
        if all.iter().all(|(place, _)| *place != at) {
            all.push((at, block));
        }
    }
    all
}

/// Moves each world of blocks' clock on `delta` seconds (see
/// `BlockWorld::tick`): its blocks done moving rest, and each button whose
/// time is up turns off, with what it drives.
pub fn tick(world: &mut World, content: &mut Content, delta: f32) {
    let worlds: Vec<voxear_ecs::Entity> =
        world.query_ref::<(voxear_ecs::Entity, &BlockWorld)>().without::<Destroying>().into_iter().map(|(e, _)| e).collect();
    for entity in worlds {
        // A world with nothing moving keeps its clock as it is: only how long since something started matters.
        let idle = world
            .get::<BlockWorld>(entity)
            .is_none_or(|blocks| blocks.moving.is_empty() && blocks.pressed.is_empty() && blocks.waiting.is_empty());
        if idle {
            continue;
        }
        let Some(blocks) = world.get_mut::<BlockWorld>(entity) else { continue };
        let up = blocks.tick(delta);
        for at in up {
            set_moved(world, content, entity, at, false, true);
        }
    }
}
