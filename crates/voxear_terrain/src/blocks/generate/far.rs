//! The far view of a world of blocks without end: past its second ring of
//! coarser chunks, its ground is kept as columns of runs, each a block from
//! one height to another, made straight from the generator's heights,
//! climate and sea a level's chunk column (a tile) at a time. Of the
//! generator's Volume, only a band of blocks round each column's surface is
//! asked about: so the far view shows the ground's surface, its layers and
//! its sea, and the overhangs and caves a Volume makes where they reach
//! that surface and are at least a block of the tile's level across.
//!
//! A tile is made into chunks (see [`far_chunks`]) and meshed as a coarse
//! ring's are, kept small on disk (see [`FarTile::to_bytes`]), and takes
//! more blocks into its columns (see [`FarTile::add`]), as a structure or a
//! tree may show far off.

use anyhow::{Result, ensure};

use super::{
    BlockGenerate,
    cells::{Sea, cell, source},
    columns::{Asked, columns_at, sea_of, waters_of},
};
use crate::{
    blocks::{
        chunk::{AIR, BlockId, CHUNK, Chunk, fill_of},
        file::BlockFile,
        flow::{Water, surface_fill},
    },
    generate::{Cells, WorldGen},
};

/// Blocks from `from` up to `to`, not reached, in the tile's level's blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub from: i32,
    pub to: i32,
    pub block: BlockId,
}

/// One chunk column of a level of the far view: each of its columns' surface
/// in the level's blocks and its runs, lowest first, a row along x after
/// another; and its sea's block and top.
#[derive(Clone, Debug, PartialEq)]
pub struct FarTile {
    pub level: u32,
    pub at: [i32; 2],
    pub sea: (BlockId, f32),
    surfaces: Vec<f32>,
    /// Where each column's runs start in `runs`, and where the last ends.
    starts: Vec<u32>,
    runs: Vec<Run>,
}

/// What a tile's bytes start with, and the version of what follows.
const MAGIC: &[u8; 4] = b"VXFR";
const VERSION: u8 = 1;

/// The way tiles are made, counted up when it changes, so tiles kept on
/// disk made another way are made again (see `stream::BlockMaking`).
pub const MADE_AS: u32 = 7;

/// How many blocks under a far column's surface the generator's Volume is
/// asked about, for the caves that open there.
const FAR_UNDER: i32 = 2;

/// How far into the open a far block's middle must lie, as a part of a
/// block, to be taken out by a cave: so a passage narrower than a block of
/// the tile's level leaves no hole, its middle falling in it by chance.
const FAR_OPEN: f32 = 0.25;

/// How the sea of `block`, its top `top` blocks up, stands at block `y` of
/// a far tile's column whose ground's surface is `surface`: as `Sea::at`
/// says, but where the ground lies under the sea, a block its top lies in is
/// at least an eighth full. So the sea still shows far off, where a block is
/// 64 m or more and the sea stands less than a sixteenth of one over its
/// floor, and low land beside it, rounded down to the same block, stays land.
fn far_sea(block: BlockId, top: f32, y: i32, (smooth, surface): (bool, f32)) -> Sea {
    let mut sea = Sea::at(block, top, y, smooth);
    if top > y as f32 && surface < top {
        sea.eighths = sea.eighths.map(|eighths| eighths.max(1.0));
    }
    sea
}

const SIDE: usize = CHUNK as usize;

/// How far under a column's top layers its rock shows its layers, far off,
/// in the world's own blocks: as deep as a cliff could bare it.
const LAYERS_SHOWN: i32 = 512;

impl FarTile {
    /// Takes out every column lying past `limit` blocks of the world's own
    /// along x and z from its corner, or under the corner, where nothing lies
    /// past a world's edge; none where there is no limit.
    pub fn keep_within(&mut self, limit: Option<[u32; 2]>) {
        let Some(limit) = limit else { return };
        let scale = 1i64 << self.level.min(16);
        let side = SIDE as i64;
        let outside = |at: usize| {
            let block = [at as i64 % side, at as i64 / side];
            (0..2).any(|axis| {
                let first = (self.at[axis] as i64 * side + block[axis]) * scale;
                first + scale <= 0 || first >= i64::from(limit[axis])
            })
        };
        if !(0..SIDE * SIDE).any(outside) {
            return;
        }
        let (mut starts, mut runs) = (vec![0u32], Vec::new());
        for at in 0..SIDE * SIDE {
            if !outside(at) {
                runs.extend_from_slice(&self.runs[self.starts[at] as usize..self.starts[at + 1] as usize]);
            }
            starts.push(runs.len() as u32);
        }
        (self.starts, self.runs) = (starts, runs);
    }

    /// The runs of column `[x, z]`, lowest first.
    pub fn column(&self, [x, z]: [u32; 2]) -> &[Run] {
        let at = z as usize * SIDE + x as usize;
        &self.runs[self.starts[at] as usize..self.starts[at + 1] as usize]
    }

    /// The surface of column `[x, z]`, in the level's blocks.
    pub fn surface(&self, [x, z]: [u32; 2]) -> f32 {
        self.surfaces[z as usize * SIDE + x as usize]
    }

    /// Puts `block` into column `[x, z]` from `from` up to `to`, over
    /// whatever was there: how something placed on the ground, a structure
    /// or a tree as a few blocks, shows in the far view. Air takes blocks out.
    pub fn add(&mut self, [x, z]: [u32; 2], from: i32, to: i32, block: BlockId) {
        if from >= to {
            return;
        }
        let at = z as usize * SIDE + x as usize;
        let (first, last) = (self.starts[at] as usize, self.starts[at + 1] as usize);
        let mut column: Vec<Run> = Vec::with_capacity(last - first + 2);
        for run in &self.runs[first..last] {
            if run.from < from {
                column.push(Run { to: run.to.min(from), ..*run });
            }
            if run.to > to {
                column.push(Run { from: run.from.max(to), ..*run });
            }
        }
        if block != AIR {
            column.push(Run { from, to, block });
        }
        column.sort_by_key(|run| run.from);
        // Runs of one block that meet are one.
        let mut merged: Vec<Run> = Vec::with_capacity(column.len());
        for run in column {
            match merged.last_mut() {
                Some(last) if last.to == run.from && last.block == run.block => last.to = run.to,
                _ => merged.push(run),
            }
        }
        let grown = merged.len() as i64 - (last - first) as i64;
        self.runs.splice(first..last, merged);
        for start in &mut self.starts[at + 1..] {
            *start = (*start as i64 + grown) as u32;
        }
    }

    /// Its runs as a few bytes, compressed: to keep on disk, so a place seen
    /// once comes back at once.
    pub fn to_bytes(&self) -> Vec<u8> {
        lz4_flex::compress_prepend_size(&self.to_raw())
    }

    /// A tile from what [`FarTile::to_bytes`] gave.
    pub fn from_bytes(compressed: &[u8]) -> Result<Self> {
        Self::from_raw(&lz4_flex::decompress_size_prepended(compressed)?)
    }

    /// Its runs as bytes, not compressed: for a store that compresses many
    /// together (see `blocks::kept`).
    pub fn to_raw(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(16 + self.surfaces.len() * 6 + self.runs.len() * 10);
        bytes.extend(MAGIC);
        bytes.push(VERSION);
        bytes.extend(self.level.to_le_bytes());
        bytes.extend(self.at[0].to_le_bytes());
        bytes.extend(self.at[1].to_le_bytes());
        bytes.extend(self.sea.0.to_le_bytes());
        bytes.extend(self.sea.1.to_le_bytes());
        for at in 0..self.surfaces.len() {
            bytes.extend(self.surfaces[at].to_le_bytes());
            let runs = &self.runs[self.starts[at] as usize..self.starts[at + 1] as usize];
            bytes.extend((runs.len() as u16).to_le_bytes());
            for run in runs {
                bytes.extend(run.from.to_le_bytes());
                bytes.extend(run.to.to_le_bytes());
                bytes.extend(run.block.to_le_bytes());
            }
        }
        bytes
    }

    /// A tile from what [`FarTile::to_raw`] gave.
    pub fn from_raw(bytes: &[u8]) -> Result<Self> {
        let mut read = Reader { bytes, at: 0 };
        ensure!(read.take(4)? == MAGIC && read.take(1)?[0] == VERSION, "not a far tile this version reads");
        let level = read.u32()?;
        let at = [read.i32()?, read.i32()?];
        let sea = (read.u16()?, read.f32()?);
        let mut tile = FarTile { level, at, sea, surfaces: Vec::new(), starts: vec![0], runs: Vec::new() };
        for _ in 0..SIDE * SIDE {
            tile.surfaces.push(read.f32()?);
            for _ in 0..read.u16()? {
                tile.runs.push(Run { from: read.i32()?, to: read.i32()?, block: read.u16()? });
            }
            tile.starts.push(tile.runs.len() as u32);
        }
        ensure!(read.at == bytes.len(), "a far tile with more after it");
        Ok(tile)
    }
}

/// Puts what the world's `layers` make of the ground into `tile` (see
/// `blocks::world_layers`): kept on disk without them, so a layer changed
/// makes again no tile, only shapes it again as it is taken.
pub fn shape_tile(tile: &mut FarTile, layers: &crate::blocks::world_layers::WorldLayers) {
    let side = SIDE as i32;
    if !layers.reaches_level(tile.level, tile.at) {
        return;
    }
    let (sea, sea_top) = tile.sea;
    for z in 0..SIDE as u32 {
        for x in 0..SIDE as u32 {
            let ground = (tile.surface([x, z]) - 0.5).ceil() as i32;
            let at = [tile.at[0] * side + x as i32, tile.at[1] * side + z as i32];
            let Some(shaped) = layers.shape_at(tile.level, at, ground) else { continue };
            let runs = tile.column([x, z]);
            let under = |y: i32| runs.iter().find(|run| run.from <= y && y < run.to && run.block != sea);
            let old_top = under(ground - 1).map_or(AIR, |run| run.block);
            let old_fill = under(ground - 2).map_or(old_top, |run| run.block);
            let highest = runs.last().map_or(ground, |run| run.to).max(ground);
            let top_block = if shaped.top_block != AIR { shaped.top_block } else { old_top };
            let fill = if shaped.fill != AIR { shaped.fill } else { old_fill };
            let top = shaped.top;
            if top > ground {
                tile.add([x, z], ground - 1, top - 1, fill);
            }
            if top != ground || shaped.top_block != AIR {
                tile.add([x, z], top - 1, top, top_block);
            }
            if shaped.cleared || top < ground {
                tile.add([x, z], top, highest + 1, AIR);
                let sea_to = sea_top.ceil() as i32;
                if sea != AIR && sea_to > top {
                    tile.add([x, z], top, sea_to, sea);
                }
            }
            tile.surfaces[z as usize * SIDE + x as usize] = top as f32;
        }
    }
}

/// Reads a tile's bytes in order.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, count: usize) -> Result<&[u8]> {
        ensure!(self.at + count <= self.bytes.len(), "a far tile cut short");
        self.at += count;
        Ok(&self.bytes[self.at - count..self.at])
    }

    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into()?))
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }

    fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into()?))
    }

    fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into()?))
    }
}

/// The far view's tile `at` of level `level` of the ground `generate` makes
/// for `file` with generator `world`: each column's blocks as a plain
/// height's are, its layers and its sea, as `column_chunks` makes them where
/// the ground is not pushed about or hollowed.
pub fn far_tile(file: &BlockFile, generate: &BlockGenerate, world: &WorldGen, level: u32, at: [i32; 2]) -> FarTile {
    far_tile_from(file, generate, world, level, at, None)
}

/// As [`far_tile`], from what the chunk column of the same level and place
/// asked of the generator, where it kept that (see `column_chunks_asking`):
/// the same as the tile would ask, so none of it is asked again.
pub fn far_tile_from(
    file: &BlockFile,
    generate: &BlockGenerate,
    world: &WorldGen,
    level: u32,
    at: [i32; 2],
    asked: Option<Asked>,
) -> FarTile {
    let scale = (1u32 << level.min(16)) as f32;
    let size = file.block_size.max(0.01) * scale;
    let side = CHUNK as i32;
    // A tile wholly past a world's edge with nothing past it is empty: nothing is asked of the generator for it.
    if let Some(limit) = generate.endless.and_then(|endless| endless.limit()) {
        let span = i64::from(CHUNK) << level.min(16);
        let past = (0..2).any(|axis| {
            let first = at[axis] as i64 * span;
            first + span <= 0 || first >= i64::from(limit[axis])
        });
        if past {
            let (surfaces, starts) = (vec![0.0; SIDE * SIDE], vec![0; SIDE * SIDE + 1]);
            return FarTile { level, at, sea: (AIR, 0.0), surfaces, starts, runs: Vec::new() };
        }
    }
    let source = source(generate, world, file.block_size.max(0.01));
    let world = source.world();
    let Asked { xs, zs, heights, columns, waters } = asked.unwrap_or_else(|| {
        let middle = |v: i32, axis: usize| generate.position[axis] + (v as f32 + 0.5) * size;
        let places = (0..side).flat_map(|z| (0..side).map(move |x| (at[0] * side + x, at[1] * side + z)));
        let (xs, zs): (Vec<f32>, Vec<f32>) = places.map(|(x, z)| (middle(x, 0), middle(z, 1))).unzip();
        let mut heights = vec![0.0; xs.len()];
        world.heights(&xs, &zs, &mut heights);
        let columns = columns_at(file, world, level, (&xs, &zs, &heights));
        // Rivers and lakes over the sea, each column's own; far off, no waterfall shows.
        let waters = waters_of(file, generate, world, level, (&xs, &zs));
        Asked { xs, zs, heights, columns, waters }
    });
    let (sea, sea_top) = sea_of(file, generate, world, level);
    let low = generate.bottom.div_euclid(scale as i32);
    let mut tile = FarTile { level, at, sea: (sea, sea_top), surfaces: Vec::new(), starts: vec![0], runs: Vec::new() };
    let halves = generate.halves.as_deref().filter(|_| generate.slabs && !file.smooth);
    for (index, column) in columns.iter().enumerate() {
        let water_top = waters.as_ref().map_or(sea_top, |waters| waters[index].0.max(sea_top));
        let high = (column.surface.max(water_top) + 1.0).ceil() as i32;
        let mut runs: Vec<Run> = Vec::new();
        // Under every layer the column is its bottom block all the way down: one run, not asked a block at a time.
        let layered = column.layers[0].1 + column.layers[1].1 + 3.0;
        let rock_to = ((column.surface - layered).floor() as i32).clamp(low, high.max(low));
        if rock_to > low && column.bottom != AIR {
            // Rock in layers shows them as far down as a cliff could bare them; under that, its bottom block.
            let banded = if column.strata.is_some() { (rock_to - LAYERS_SHOWN / scale as i32).max(low) } else { rock_to };
            if banded > low {
                runs.push(Run { from: low, to: banded, block: column.bottom });
            }
            for y in banded..rock_to {
                let block = column.bottom_at(y);
                match runs.last_mut() {
                    Some(last) if last.to == y && last.block == block => last.to = y + 1,
                    _ => runs.push(Run { from: y, to: y + 1, block }),
                }
            }
        }
        let asked_from = if column.bottom != AIR { rock_to } else { low };
        for y in asked_from..=high {
            let plainly = column.surface - (y as f32 + 0.5);
            let sea_at = far_sea(sea, water_top, y, (file.smooth, column.surface));
            let made = cell(column, plainly, plainly, plainly, plainly, sea_at, file.smooth);
            let Some((block, _)) = made.filter(|(block, _)| *block != AIR) else { continue };
            match runs.last_mut() {
                Some(last) if last.to == y && last.block == block => last.to = y + 1,
                _ => runs.push(Run { from: y, to: y + 1, block }),
            }
        }
        // Of cubes, ground under the sea whose top block reaches the sea's level shows no water over it: that block
        // is the sea's, so a shallow sea far off is water, as drawn smooth it takes the ground's top block too.
        let under_sea = sea != AIR && !file.smooth && column.surface < water_top;
        if let Some(last) = runs.last_mut().filter(|last| under_sea && last.block != sea) {
            if last.to - last.from > 1 {
                last.to -= 1;
                let top = last.to;
                runs.push(Run { from: top, to: top + 1, block: sea });
            } else {
                last.block = sea;
            }
        }
        // Where its top is laid in half blocks, the block within a quarter of one of its surface a slab, as near by.
        if let Some(slab) = halves.and_then(|halves| far_slab(column, &runs, halves, water_top)) {
            match runs.last_mut() {
                Some(last) if last.to == slab.from + 1 && last.to - last.from > 1 => last.to -= 1,
                Some(last) if last.to == slab.from + 1 => last.block = slab.block,
                _ => {}
            }
            if runs.last().is_none_or(|last| last.to == slab.from) {
                runs.push(slab);
            }
        }
        tile.surfaces.push(column.surface);
        tile.runs.extend(runs);
        tile.starts.push(tile.runs.len() as u32);
    }
    // Ground the generator's Volume stands apart from the columns' own, arches and raised land: each column's
    // blocks whose middles lie in it, the column's top block over its bottom one.
    let standing = match world.volume().filter(|volume| source.own() && volume.spanned()) {
        Some(volume) => volume.standing(&xs, &zs, &heights),
        None => Vec::new(),
    };
    for (at, spans) in standing.iter().enumerate() {
        let place = [at as u32 % CHUNK, at as u32 / CHUNK];
        for [foot, top] in spans {
            // Its top block is that of ground as high as it stands.
            let raised = columns_at(file, world, level, (&xs[at..=at], &zs[at..=at], &[*top]));
            let cover = raised.first().map_or(columns[at].layers[0].0, |column| column.layers[0].0);
            let (from, to) = ((foot / size - 0.5).ceil() as i32, (top / size - 0.5).floor() as i32 + 1);
            let from = from.max((columns[at].surface - 0.5).floor() as i32 + 1);
            // What is thinner than a block of this level is a block still, where it stands clear of the ground.
            let to = if to <= from && top - foot > 0.0 && (top / size).floor() as i32 >= from { from + 1 } else { to };
            if to > from {
                for y in from..to - 1 {
                    tile.add(place, y, y + 1, columns[at].bottom_at(y));
                }
                tile.add(place, to - 1, to, cover);
            }
        }
    }
    // The overhangs and caves of the generator's Volume where they reach the ground's surface, from a few blocks
    // under it to as high as the Volume reaches over it: blocks whose middles it puts in the ground are ground, and
    // those it puts in the open by more than a quarter of a block are air.
    let shaped = world.volume().filter(|volume| !volume.plain() || volume.caved());
    if let Some(volume) = shaped {
        let carried = volume.carried(&xs, &zs, &heights);
        let over = (volume.reach() / size).ceil().max(1.0) as i32;
        // Column `at`'s place among the level's blocks along x or z.
        let corner = tile.at;
        let at_in = |at: usize, axis: usize| corner[axis] * side + [at as i32 % side, at as i32 / side][axis];
        for (at, column) in columns.iter().enumerate() {
            let place = [at as u32 % CHUNK, at as u32 / CHUNK];
            let top = (column.surface - 0.5).floor() as i32;
            let (from, to) = ((top - FAR_UNDER).max(low), top + over + 1);
            if from >= to {
                continue;
            }
            let ys: Vec<f32> = (from..to).map(|y| (y as f32 + 0.5) * size).collect();
            let (mut inside, mut whole) = (vec![0.0f32; ys.len()], vec![0.0f32; ys.len()]);
            let carried = carried.column(at);
            // The generator's own Volume is read where the world lies in the generator's world; the world's own
            // overhangs and caves from the world's corner, as near by.
            let (x, z) = match source.own() {
                true => (xs[at], zs[at]),
                false => [0, 1].map(|axis| (at_in(at, axis) as f32 + 0.5) * size).into(),
            };
            let cells = Cells { x: &[x], y: &ys, z: &[z], carried: &carried, size };
            volume.densities(cells, false, &mut inside, &mut whole);
            for (k, y) in (from..to).enumerate() {
                let held = tile.column(place).iter().find(|run| run.from <= y && y < run.to).map(|run| run.block);
                let ground = held.is_some_and(|block| block != tile.sea.0);
                let solid = inside[k] > 0.0;
                if solid && !ground {
                    // Its top block where the block over it is open, as the ground's top is.
                    let open_over = inside.get(k + 1).is_none_or(|over| *over <= 0.0);
                    let block = if open_over { column.layers[0].0 } else { column.bottom_at(y) };
                    tile.add(place, y, y + 1, block);
                } else if ground && inside[k] < -FAR_OPEN * size && y <= top {
                    tile.add(place, y, y + 1, AIR);
                }
            }
        }
    }
    // The floor, under whatever the ground or its water put there: its coarser blocks may hold the ground's top or
    // the sea (see `columns::lay_floor`).
    let floor = generate.floor_top().map(|top| (top.div_euclid(scale as i32), generate.floor_block(file)));
    if let Some((high, block)) = floor.filter(|(_, block)| *block != AIR) {
        for at in 0..CHUNK * CHUNK {
            let place = [at % CHUNK, at / CHUNK];
            let lowest = tile.column(place).first().map_or(high + 1, |run| run.from);
            tile.add(place, low, lowest.min(high + 1), block);
        }
    }
    // Nothing past a world's edge, where it says so.
    tile.keep_within(generate.endless.and_then(|endless| endless.limit()));
    tile
}

/// The slab a far column's top is laid with, where its ground lies within a
/// quarter of a block of a block's middle, as `columns::slab_cell` lays it
/// near by: a run of one block, of the slab of the block on top there, or
/// of its top block where that block is open air over ground. None near a
/// whole block, under water, or where its block has no slab.
fn far_slab(column: &super::columns::Column, runs: &[Run], halves: &[BlockId], water_top: f32) -> Option<Run> {
    let y = (column.surface - 0.25).floor() as i32;
    if column.surface - y as f32 >= 0.75 || water_top > y as f32 {
        return None;
    }
    let last = runs.last()?;
    let block = match last.to {
        to if to == y + 1 => last.block,
        to if to == y => column.block(0.0),
        _ => return None,
    };
    let slab = halves.get(usize::from(block)).copied().filter(|&slab| slab != AIR)?;
    Some(Run { from: y, to: y + 1, block: slab })
}

/// The chunks of `tile`, of a world drawn `smooth` or of cubes: each run's
/// blocks, and where the ground and the sea keep how full a block is, as
/// `column_chunks` keeps it for a plain height.
pub fn far_chunks(tile: &FarTile, smooth: bool) -> Vec<([i32; 3], Chunk)> {
    let side = CHUNK as i32;
    let (sea, sea_top) = tile.sea;
    let mut chunks: std::collections::BTreeMap<i32, Chunk> = std::collections::BTreeMap::new();
    let mut put = |[x, y, z]: [u32; 3], at: i32, block: BlockId, fill: Option<u8>| {
        let chunk = chunks.entry(at.div_euclid(side)).or_insert_with(|| Chunk::filled(AIR));
        match fill {
            Some(fill) => chunk.set_cell(x, y, z, block, fill),
            None => chunk.set(x, y, z, block),
        }
    };
    // Chunks that are one block of rock in every column, from block `rock.0` up to `rock.1`, are not put a block
    // at a time.
    let places = || (0..CHUNK).flat_map(|z| (0..CHUNK).map(move |x| [x, z]));
    let lowest = |at: [u32; 2]| tile.column(at).first().copied();
    let rock = lowest([0, 0]).filter(|first| first.block != sea || sea == AIR).and_then(|first| {
        let mut within = (first.from, first.to);
        for at in places() {
            let run = lowest(at).filter(|run| run.block == first.block)?;
            let deep = (tile.surface(at) - 1.5).floor() as i32;
            within = (within.0.max(run.from), within.1.min(run.to).min(deep));
        }
        let from = within.0.div_euclid(side) + i32::from(within.0.rem_euclid(side) != 0);
        let to = within.1.div_euclid(side);
        (to > from).then_some((from * side, to * side, first.block))
    });
    for z in 0..CHUNK {
        for x in 0..CHUNK {
            let surface = tile.surface([x, z]);
            let runs = tile.column([x, z]);
            for run in runs {
                for y in run.from..run.to {
                    if rock.is_some_and(|(from, to, _)| (from..to).contains(&y)) {
                        continue;
                    }
                    // A river's or a lake's water over the sea is whole blocks far off.
                    let fill = if sea != AIR && run.block == sea && y as f32 >= sea_top {
                        None
                    } else if sea != AIR && run.block == sea {
                        let over = sea_top - (y as f32 + 0.5);
                        match far_sea(sea, sea_top, y, (smooth, surface)).eighths {
                            _ if smooth => Some(surface_fill(over)),
                            Some(eighths) if eighths < 8.0 => {
                                Some(Water::Flowing { level: eighths as u8, up: 2 }.fill())
                            }
                            _ => None,
                        }
                    } else {
                        smooth.then(|| fill_of(surface - (y as f32 + 0.5), true))
                    };
                    put([x, y.rem_euclid(side) as u32, z], y, run.block, fill);
                }
            }
            // Drawn smooth, the air a block from the surface keeps how far it is from it too.
            if smooth {
                let mut y = (surface - 0.5).ceil() as i32;
                while surface - (y as f32 + 0.5) > -1.0 {
                    if !runs.iter().any(|run| (run.from..run.to).contains(&y)) {
                        put(
                            [x, y.rem_euclid(side) as u32, z],
                            y,
                            AIR,
                            Some(fill_of(surface - (y as f32 + 0.5), false)),
                        );
                    }
                    y += 1;
                }
            }
        }
    }
    if let Some((from, to, block)) = rock {
        for cy in from.div_euclid(side)..to.div_euclid(side) {
            chunks.insert(cy, Chunk::filled(block));
        }
    }
    chunks.into_iter().map(|(cy, chunk)| ([tile.at[0], cy, tile.at[1]], chunk.tidied())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        blocks::{
            file::{BlockKind, Ground},
            generate::column_chunks,
        },
        generate::{Landmass, Preset},
    };

    /// A world of plain ground: no overhangs or caves, and a sea.
    fn plain(smooth: bool) -> (BlockFile, BlockGenerate, WorldGen) {
        plain_with(smooth, true)
    }

    fn plain_with(smooth: bool, sea: bool) -> (BlockFile, BlockGenerate, WorldGen) {
        let mut file =
            BlockFile { smooth, ground: Ground { size: [0, 0], ..Ground::default() }, ..BlockFile::default() };
        file.blocks.push(BlockKind { water: true, ..BlockKind::colored("Water", [0.04, 0.46, 0.33]) });
        let generate = BlockGenerate {
            world: Some("hills".into()),
            overhangs: 0.0,
            caves: 0.0,
            bottom: -32,
            sea: if sea { file.blocks.len() as BlockId } else { AIR },
            position: [300.0, -700.0],
            ..BlockGenerate::default()
        };
        file.generate = Some(generate.clone());
        (file, generate, Preset::RollingHills.world())
    }

    #[test]
    fn raised_land_and_arches_stand_in_the_far_view() {
        use crate::generate::{
            Graph, NodeKind,
            nodes::{Arches, Noise, Output, Plateaus, RaisedLand},
        };
        let (file, generate, _) = plain_with(false, false);
        let generate = BlockGenerate { position: [0.0, 0.0], ..generate };
        let world_of = |height: NodeKind, volume: NodeKind| {
            let mut graph = Graph::default();
            let (height, volume) = (graph.add(height, [0.0; 2]), graph.add(volume, [0.0; 2]));
            let output = graph.add(NodeKind::Output(Output::default()), [0.0; 2]);
            assert!(graph.connect(height, 0, output, Output::HEIGHT));
            assert!(graph.connect(volume, 0, output, Output::VOLUME));
            WorldGen::new(4, 1.0, -50.0, graph)
        };
        let hills = NodeKind::Noise(Noise { size: 400.0, low: 0.0, high: 80.0, ..Noise::default() });
        let land = Plateaus { size: 500.0, low: 0.0, high: 200.0, ramps: 0.0, canyon: 90.0, ..Plateaus::default() };
        let worlds = [
            world_of(hills, NodeKind::RaisedLand(RaisedLand { often: 0.7, ..RaisedLand::default() })),
            world_of(
                NodeKind::Plateaus(land),
                NodeKind::Arches(Arches { span_from: 90.0, span_to: 200.0, often: 1.0, ..Arches::default() }),
            ),
        ];
        for (which, world) in worlds.iter().enumerate() {
            // Blocks 8 m a side, tiles 256 m: over four kilometres, columns with blocks standing clear of the
            // ground under them, air between, and the same blocks in the tile's chunks.
            let (mut clear, mut found) = (0, 0);
            for at in (0..64).map(|at| [at % 8 - 4, at / 8 - 4]) {
                let tile = far_tile(&file, &generate, world, 3, at);
                let chunks = far_chunks(&tile, false);
                for column in (0..CHUNK * CHUNK).map(|at| [at % CHUNK, at / CHUNK]) {
                    let runs = tile.column(column);
                    let Some(gap) = runs.windows(2).find(|pair| pair[1].from > pair[0].to) else { continue };
                    clear += 1;
                    assert!(gap[1].from as f32 > tile.surface(column), "it stands over the ground");
                    let y = gap[1].to - 1;
                    let chunk = chunks.iter().find(|(key, _)| key[1] == y.div_euclid(CHUNK as i32));
                    let within = y.rem_euclid(CHUNK as i32) as u32;
                    let block = chunk.map(|(_, chunk)| chunk.get(column[0], within, column[1]));
                    assert_eq!(block, Some(gap[1].block), "a run is its chunk's blocks");
                    found += usize::from(gap[1].from - gap[0].to >= 3);
                }
            }
            assert!(clear > 40 && found > 10, "world {which}: {clear} columns stand clear, {found} by 24 m or more");
        }
    }

    #[test]
    fn a_tile_made_from_what_its_coarse_chunk_column_asked_is_the_tile_made_alone() {
        use crate::{
            blocks::generate::column_chunks_asking,
            generate::{
                Graph, NodeKind,
                nodes::{Noise, Output, RaisedLand},
            },
        };
        // Rolling hills with their sea and rivers; and hills with land raised over them, a Volume asked about.
        let (file, generate, hills) = plain_with(false, true);
        let generate = BlockGenerate { rivers: true, ..generate };
        let mut graph = Graph::default();
        let height =
            graph.add(NodeKind::Noise(Noise { size: 400.0, low: 0.0, high: 80.0, ..Noise::default() }), [0.0; 2]);
        let volume = graph.add(NodeKind::RaisedLand(RaisedLand { often: 0.7, ..RaisedLand::default() }), [0.0; 2]);
        let output = graph.add(NodeKind::Output(Output::default()), [0.0; 2]);
        assert!(graph.connect(height, 0, output, Output::HEIGHT));
        assert!(graph.connect(volume, 0, output, Output::VOLUME));
        let raised = WorldGen::new(4, 1.0, -50.0, graph);
        let (mut asked, mut watered) = (0, 0);
        for world in [&hills, &raised] {
            for level in [1, 2] {
                for at in [[0, 0], [3, -2], [-5, 7], [9, 4], [-12, -3]] {
                    let mut kept = None;
                    let chunks = column_chunks_asking(&file, &generate, world, level, at, Some(&mut kept));
                    assert!(kept.is_some() || chunks.is_empty(), "kept where any chunks were made");
                    asked += usize::from(kept.is_some());
                    watered += usize::from(kept.as_ref().is_some_and(|kept| kept.waters.is_some()));
                    let alone = far_tile(&file, &generate, world, level, at);
                    assert_eq!(
                        far_tile_from(&file, &generate, world, level, at, kept),
                        alone,
                        "level {level} at {at:?}"
                    );
                }
            }
        }
        assert!(asked == 20 && watered > 0, "{asked} kept, {watered} with water");
    }

    #[test]
    fn a_far_tile_is_made_into_the_same_chunks_as_a_coarse_column_of_plain_ground() {
        for smooth in [false, true] {
            // Of cubes, the far view's sea keeps to the ground under it, where coarse chunks keep to their blocks.
            let (file, generate, world) = plain_with(smooth, smooth);
            for (level, at) in [(3, [0, 0]), (3, [-2, 1]), (5, [1, -1])] {
                let tile = far_tile(&file, &generate, &world, level, at);
                let mut made = far_chunks(&tile, smooth);
                let mut coarse = column_chunks(&file, &generate, &world, level, at, None);
                made.sort_by_key(|(key, _)| key[1]);
                coarse.sort_by_key(|(key, _)| key[1]);
                assert_eq!(made.len(), coarse.len(), "level {level} at {at:?}, smooth {smooth}");
                for ((key, chunk), (kept, want)) in made.iter().zip(&coarse) {
                    assert_eq!(key, kept);
                    assert!(chunk == want, "chunk {key:?} of level {level}, smooth {smooth}");
                }
                // Each column a few runs: its layers, and the sea over it where the ground is low.
                let runs = (0..CHUNK).flat_map(|z| (0..CHUNK).map(move |x| [x, z])).map(|c| tile.column(c).len());
                assert!(runs.max().unwrap() <= 5);
            }
        }
    }

    #[test]
    fn the_sea_shows_in_the_farthest_tiles_where_it_stands_less_than_an_eighth_of_a_block_over_their_floor() {
        let (file, mut generate, _) = plain(false);
        generate.position = [0.0, 0.0];
        let sea = generate.sea;
        // Blocks 128 m a side, the sea at a block's floor and a few metres over it.
        let mut wet = 0;
        for (sea_level, at) in
            [0.0, 3.0].into_iter().flat_map(|level| [[0, 0], [1, 0], [0, 1], [-1, -1]].map(|at| (level, at)))
        {
            let world: WorldGen = Landmass { sea_level, ..Preset::Archipelago.landmass() }.into();
            let tile = far_tile(&file, &generate, &world, 7, at);
            assert!(tile.sea.1.fract() < 1.0 / 16.0, "less than a sixteenth of a block: {}", tile.sea.1);
            for column in (0..CHUNK).flat_map(|z| (0..CHUNK).map(move |x| [x, z])) {
                // Water where the ground lies under the sea, and land where it does not, however near its level.
                let top = tile.column(column).last().map(|run| run.block);
                if tile.surface(column) < tile.sea.1 {
                    assert_eq!(top, Some(sea), "{column:?} of {at:?}");
                    wet += 1;
                } else {
                    assert_ne!(top, Some(sea), "{column:?} of {at:?}");
                }
            }
        }
        assert!(wet > 100, "sea far off: {wet} columns");
    }

    #[test]
    fn overhangs_and_caves_that_reach_the_surface_show_in_the_far_view_where_a_block_across() {
        // Highlands' leaning crags, and the same ground as heights alone: blocks 8 m a side, tiles 256 m.
        let (file, plain, _) = plain_with(false, false);
        use crate::generate::nodes::Output;
        let highlands = crate::generate::starters().into_iter().find(|starter| starter.name == "Highlands");
        let world = highlands.expect("the Highlands starter").world(4, 1.0);
        let mut graph = world.graph().clone();
        let output = graph.output().expect("an output").id;
        assert!(graph.disconnect(output, Output::VOLUME), "Highlands has a Volume");
        let heights_alone = WorldGen::new(world.seed(), world.scale(), world.sea_level(), graph);
        let (mut added, mut taken, mut columns) = (0, 0, 0);
        for at in [[0, 0], [1, -1], [-2, 3], [4, 2]] {
            let before = far_tile(&file, &plain, &heights_alone, 3, at);
            let after = far_tile(&file, &plain, &world, 3, at);
            for column in (0..CHUNK * CHUNK).map(|at| [at % CHUNK, at / CHUNK]) {
                let solid = |tile: &FarTile, y: i32| tile.column(column).iter().any(|run| run.from <= y && y < run.to);
                let top = (before.surface(column) - 0.5).floor() as i32;
                let changed = (top - 4..top + 8).filter(|&y| solid(&before, y) != solid(&after, y));
                let (more, less) = changed.fold((0, 0), |(more, less), y| match solid(&after, y) {
                    true => (more + 1, less),
                    false => (more, less + 1),
                });
                added += more;
                taken += less;
                columns += usize::from(more + less > 0);
                // Nothing changes far under the surface: only a band round it is asked about.
                let deep = top - FAR_UNDER - 1;
                assert_eq!(solid(&before, deep), solid(&after, deep), "column {column:?} of tile {at:?}");
            }
        }
        eprintln!("{added} blocks added, {taken} taken out, over {columns} of 4096 columns");
        assert!(added > 20 && taken > 20, "{added} blocks added and {taken} taken out");
        assert!(columns < 2048, "most columns as they were: {columns}");
        // Asked again, the same tile.
        assert_eq!(far_tile(&file, &plain, &world, 3, [1, -1]), far_tile(&file, &plain, &world, 3, [1, -1]));
    }

    #[test]
    fn a_far_tile_keeps_as_a_few_bytes_and_takes_blocks_added_to_its_columns() {
        let (file, generate, world) = plain(false);
        let mut tile = far_tile(&file, &generate, &world, 4, [2, -3]);
        let bytes = tile.to_bytes();
        assert!(bytes.len() < 16 * 1024, "{} bytes", bytes.len());
        assert_eq!(FarTile::from_bytes(&bytes).unwrap(), tile);
        assert!(FarTile::from_bytes(&bytes[..bytes.len() / 2]).is_err());
        // A tower of stone over a column, a block of it taken out, and nothing else changed.
        let block_at =
            |runs: &[Run], y: i32| runs.iter().find(|run| (run.from..run.to).contains(&y)).map(|run| run.block);
        let column = tile.column([5, 7]).to_vec();
        let top = column.last().unwrap().to;
        tile.add([5, 7], top - 1, top + 20, 3);
        tile.add([5, 7], top + 10, top + 11, AIR);
        let now = tile.column([5, 7]);
        assert_eq!(block_at(now, top - 2), block_at(&column, top - 2), "under it as it was");
        assert!((top - 1..top + 10).chain(top + 11..top + 20).all(|y| block_at(now, y) == Some(3)), "{now:?}");
        assert_eq!((block_at(now, top + 10), block_at(now, top + 20)), (None, None));
        assert!(
            now.windows(2)
                .all(|two| two[0].to <= two[1].from && (two[0].to < two[1].from || two[0].block != two[1].block))
        );
        assert_eq!(tile.column([6, 7]), far_tile(&file, &generate, &world, 4, [2, -3]).column([6, 7]));
        assert_eq!(FarTile::from_bytes(&tile.to_bytes()).unwrap(), tile);
    }
}
