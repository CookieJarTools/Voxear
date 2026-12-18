//! Changes to a world's blocks from what they were made as, in as few bytes
//! as say them: for each chunk changed, the blocks in it that differ, one by
//! one while they are few, or the whole chunk once that is smaller. A
//! `.blocks` file beside a `.blockworld` keeps the editor's changes from its
//! ground; a save of the scene keeps the changes scripts made, and a game
//! sends them to a player who joins.
//!
//! In a world drawn smooth, a block changes with how full it is (see
//! `chunk::Fill`), and a whole chunk keeps how full each of its blocks is.
//!
//! When a world's blocks change size, what was built stays where it was, in
//! metres: each block of the new size whose middle lies in a changed block
//! takes that block ([`resized`]).
//!
//! As bytes: `VXBLOCKS`, its version, then the rest compressed with zstd:
//! how many chunks, and each chunk's place, whether it is its blocks one by
//! one, whole, or its blocks one by one with how full each is, and then
//! either its runs, or its palette, bits and words (see
//! `chunk::Chunk::parts`) and whether its fills follow, a byte a block; then
//! how many links from a lever or a button to the blocks it drives (see
//! `usable`), each where it is from and how far to what it drives, a byte
//! each way. A run is blocks one after another in the chunk's order, along
//! x, then z, then up, all set to one block (and fill): how many blocks
//! after the last run it starts, how many it is and its block, each in as
//! few bytes as it takes (seven bits a byte, the eighth saying more
//! follow). Walls, floors and fills are a few runs where they were
//! thousands of blocks: a hand-built town of 2.5 million changed blocks
//! went from 10 MB to 42 KB.
//!
//! Since version 6, after the version a byte says whether the rest is
//! compressed: a few changes are left as they are, a handful of bytes each,
//! as zstd's own frame would be larger than they; many are compressed. The
//! counts are in as few bytes as they take, and each chunk's place and each
//! link's start are how far they are from the last, so a change of one block
//! takes twenty-five bytes where it took forty-eight.
//!
//! Version 4 and before were compressed with lz4 and listed each block
//! with its place, two bytes each; version 1 had no fills, version 2 no
//! links. Version 5 was always compressed and kept places and counts four
//! bytes each. All are read.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, bail, ensure};

use super::{
    BlockMap,
    chunk::{AIR, BlockId, CHUNK, CHUNK_LEN, Chunk, EMPTY, FULL, Fill, depth_of, fill_of},
};

const MAGIC: &[u8; 8] = b"VXBLOCKS";
/// The format this version writes. 4 is 3's, written once dungeons went into
/// dimensions of their own: changes of an older file may lie in a dungeon
/// that was under the land and is rock now.
/// 5 keeps blocks one by one as runs, compressed with zstd. 6 compresses
/// only where that is smaller, and keeps places as how far each is from the
/// last.
pub const VERSION: u32 = 6;

/// Version 6's byte after the version: the rest as it is, or compressed.
const RAW: u8 = 0;
const ZSTD: u8 = 1;

/// Writes `value`, which may be below zero, in as few bytes as it takes:
/// near zero either way, few bytes.
fn put_signed(bytes: &mut Vec<u8>, value: i32) {
    put_varint(bytes, ((value << 1) ^ (value >> 31)) as u32);
}

/// How hard changes are compressed: zstd's usual level, quick both ways.
const LEVEL: i32 = 3;

/// Writes `chunk` whole: its palette, bits and words, and whether its fills
/// follow, a byte a block.
fn put_whole(body: &mut Vec<u8>, chunk: &Chunk) {
    let (palette, bits, words) = chunk.parts();
    body.extend((palette.len() as u16).to_le_bytes());
    palette.iter().for_each(|block| body.extend(block.to_le_bytes()));
    body.push(bits as u8);
    words.iter().for_each(|word| body.extend(word.to_le_bytes()));
    match chunk.fills() {
        Some(fills) => {
            body.push(1);
            body.extend(fills);
        }
        None => body.push(0),
    }
}

/// Writes `value` in as few bytes as it takes, seven bits a byte, the
/// eighth saying another follows.
fn put_varint(bytes: &mut Vec<u8>, mut value: u32) {
    loop {
        let low = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            bytes.push(low);
            return;
        }
        bytes.push(low | 0x80);
    }
}

/// The runs of `list`, blocks one after another in a chunk's order all of
/// one value, by place: each where it starts, how many it is, its value.
/// Sorted first where it is not, the last of a place kept, as applying it
/// would.
fn runs_of<T: Copy + PartialEq>(list: &[(u16, T)]) -> Vec<(u16, u32, T)> {
    let sorted = list.windows(2).all(|pair| pair[0].0 < pair[1].0);
    let owned;
    let list = if sorted {
        list
    } else {
        let mut by_place: BTreeMap<u16, T> = BTreeMap::new();
        for &(index, value) in list {
            by_place.insert(index, value);
        }
        owned = by_place.into_iter().collect::<Vec<_>>();
        &owned[..]
    };
    let mut runs: Vec<(u16, u32, T)> = Vec::new();
    for &(index, value) in list {
        match runs.last_mut() {
            Some((start, count, kept)) if u32::from(*start) + *count == u32::from(index) && *kept == value => {
                *count += 1
            }
            _ => runs.push((index, 1, value)),
        }
    }
    runs
}

/// The version of the changes `bytes` hold, where they are changes.
pub fn version_of(bytes: &[u8]) -> Option<u32> {
    (bytes.len() >= 12 && &bytes[..8] == MAGIC)
        .then(|| u32::from_le_bytes(bytes[8..12].try_into().expect("four bytes")))
}

/// How one chunk changed.
#[derive(Clone, Debug, PartialEq)]
pub enum ChunkChange {
    /// Its blocks that differ, each by its place in the chunk (along x, then
    /// z, then up) and what it is now.
    Blocks(Vec<(u16, BlockId)>),
    /// Its blocks that differ, as with `Blocks`, each with how full it is
    /// now: for a world drawn smooth.
    Cells(Vec<(u16, BlockId, Fill)>),
    /// All of it, as it is now.
    Whole(Chunk),
}

/// Every chunk changed, by where it is, and the world's links from a lever
/// or a button to each block it drives, as they are now (see `usable`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlockEdits {
    pub chunks: BTreeMap<[i32; 3], ChunkChange>,
    pub links: Vec<([i32; 3], [i32; 3])>,
}

impl BlockEdits {
    /// Takes away the changes to the blocks `keep` does not keep, by their
    /// places in the world's blocks; a chunk kept whole goes whole where its
    /// middle is not kept. Returns how many blocks' changes went.
    pub fn retain_blocks(&mut self, keep: impl Fn([i32; 3]) -> bool) -> usize {
        let side = CHUNK as i32;
        let mut gone = 0;
        let at = |key: [i32; 3], index: u16| {
            let [x, y, z] = place(usize::from(index));
            [key[0] * side + x as i32, key[1] * side + y as i32, key[2] * side + z as i32]
        };
        self.chunks.retain(|key, change| match change {
            ChunkChange::Blocks(blocks) => {
                let before = blocks.len();
                blocks.retain(|(index, _)| keep(at(*key, *index)));
                gone += before - blocks.len();
                !blocks.is_empty()
            }
            ChunkChange::Cells(cells) => {
                let before = cells.len();
                cells.retain(|(index, ..)| keep(at(*key, *index)));
                gone += before - cells.len();
                !cells.is_empty()
            }
            ChunkChange::Whole(_) => {
                let middle = [key[0] * side + side / 2, key[1] * side + side / 2, key[2] * side + side / 2];
                let kept = keep(middle);
                if !kept {
                    gone += CHUNK_LEN;
                }
                kept
            }
        });
        gone
    }
}

/// Block `index` of a chunk, as `(x, y, z)`.
fn place(index: usize) -> [u32; 3] {
    let index = index as u32;
    [index % CHUNK, index / (CHUNK * CHUNK), (index / CHUNK) % CHUNK]
}

/// One block changed: where it is in blocks from its world's corner, what
/// it is now and how full.
pub type Cell = ([i32; 3], BlockId, Fill);

/// The blocks of `now` that differ from `base`, each as it is now: chunks
/// shared by both are passed over at once.
pub fn changed(base: &BlockMap, now: &BlockMap) -> Vec<Cell> {
    let keys: BTreeSet<[i32; 3]> = base.chunks().chain(now.chunks()).map(|(key, _)| *key).collect();
    let air = Chunk::filled(AIR);
    let mut cells = Vec::new();
    for key in keys {
        let (was, is) = (base.chunk(key), now.chunk(key));
        if let (Some(was), Some(is)) = (was, is)
            && std::sync::Arc::ptr_eq(was, is)
        {
            continue;
        }
        let (was, is) = (was.map_or(&air, |c| &**c), is.map_or(&air, |c| &**c));
        let corner = key.map(|v| v * CHUNK as i32);
        for index in 0..CHUNK_LEN {
            let [x, y, z] = place(index);
            let (block, fill) = (is.get(x, y, z), is.fill(x, y, z));
            if block != was.get(x, y, z) || fill != was.fill(x, y, z) {
                cells.push(([corner[0] + x as i32, corner[1] + y as i32, corner[2] + z as i32], block, fill));
            }
        }
    }
    cells
}

/// How a world's blocks change size: from blocks `from` metres a side to
/// blocks `to` metres a side, drawn smooth or not, `water` saying which
/// kinds are water (whose fill is how it flows, not how full it is).
pub struct Resize<'a> {
    pub from: f32,
    pub to: f32,
    pub smooth: bool,
    pub water: &'a dyn Fn(BlockId) -> bool,
}

/// What `cells`, changed blocks of a world, become once its blocks change
/// size as `resize` says, each staying where it was in metres: every block
/// of the new size whose middle lies in one of them takes its kind. Drawn
/// smooth and given the world they were changed in (`old`), each new block
/// near them is as full as that world's blocks say round its middle, read
/// between their middles, so the ground's surface stays where it was;
/// without it, as full as the block it lies in, in its own blocks.
pub fn resized(cells: &[Cell], old: Option<&BlockMap>, resize: &Resize) -> Vec<Cell> {
    let ratio = resize.from / resize.to;
    // The blocks of the new size along an axis whose middles lie in old block `c`.
    let span = |c: i32| ((c as f32 * ratio - 0.5).ceil() as i32)..(((c + 1) as f32 * ratio - 0.5).ceil() as i32);
    let within =
        |c: [i32; 3]| span(c[1]).flat_map(move |y| span(c[2]).flat_map(move |z| span(c[0]).map(move |x| [x, y, z])));
    let mut made = Vec::new();
    let Some(old) = old.filter(|_| resize.smooth) else {
        for &(at, block, fill) in cells {
            // How full ground is counts in blocks, so in blocks of the new size; water's fill is how it flows.
            let as_it_was = !resize.smooth || (resize.water)(block);
            let fill = if as_it_was { fill } else { fill_of(depth_of(fill) * ratio, block != AIR) };
            made.extend(within(at).map(|new| (new, block, fill)));
        }
        return made;
    };
    // Drawn smooth: every block of the new size in a changed block or one beside it, read from the old world.
    let mut near: BTreeSet<[i32; 3]> = BTreeSet::new();
    for &([x, y, z], ..) in cells {
        for dy in -1..=1 {
            for dz in -1..=1 {
                near.extend((-1..=1).map(|dx| [x + dx, y + dy, z + dz]));
            }
        }
    }
    // How deep in the ground an old block's middle is: water is out of it.
    let depth = |at: [i32; 3]| if (resize.water)(old.get(at)) { -1.0 } else { depth_of(old.fill(at)) };
    for cell in near {
        for new in within(cell) {
            let block = old.get(cell);
            if (resize.water)(block) {
                made.push((new, block, old.fill(cell)));
                continue;
            }
            // Where its middle is among the old blocks' middles, and how deep the ground is there.
            let at = new.map(|v| (v as f32 + 0.5) / ratio - 0.5);
            let low = at.map(|v| v.floor() as i32);
            let part = [0, 1, 2].map(|i| at[i] - low[i] as f32);
            let mut deep = 0.0;
            let mut ground: Option<(f32, BlockId)> = None;
            for corner in 0..8 {
                let step = [corner & 1, (corner >> 1) & 1, (corner >> 2) & 1];
                let from = [0, 1, 2].map(|i| low[i] + step[i]);
                let weight: f32 = (0..3).map(|i| if step[i] == 1 { part[i] } else { 1.0 - part[i] }).product();
                let here = depth(from);
                deep += weight * here;
                let kind = old.get(from);
                if kind != AIR && !(resize.water)(kind) && ground.is_none_or(|(d, _)| here > d) {
                    ground = Some((here, kind));
                }
            }
            let deep = (deep * ratio).clamp(-1.0, 1.0);
            let kind = if block != AIR { Some(block) } else { ground.map(|(_, kind)| kind) };
            made.push(match kind.filter(|_| deep > 0.0) {
                Some(kind) => (new, kind, fill_of(deep, true)),
                None => (new, AIR, fill_of(deep.min(-0.01), false)),
            });
        }
    }
    made
}

impl BlockEdits {
    /// Every block these changes set, each as it sets it: a whole chunk's,
    /// all of them.
    pub fn cells(&self) -> Vec<Cell> {
        let mut cells = Vec::new();
        for (key, change) in &self.chunks {
            let corner = key.map(|v| v * CHUNK as i32);
            let at = |index: usize| {
                let [x, y, z] = place(index);
                [corner[0] + x as i32, corner[1] + y as i32, corner[2] + z as i32]
            };
            match change {
                ChunkChange::Blocks(changed) => cells.extend(
                    changed
                        .iter()
                        .map(|&(i, block)| (at(usize::from(i)), block, if block == AIR { EMPTY } else { FULL })),
                ),
                ChunkChange::Cells(changed) => {
                    cells.extend(changed.iter().map(|&(i, block, fill)| (at(usize::from(i)), block, fill)))
                }
                ChunkChange::Whole(chunk) => cells.extend((0..CHUNK_LEN).map(|i| {
                    let [x, y, z] = place(i);
                    (at(i), chunk.get(x, y, z), chunk.fill(x, y, z))
                })),
            }
        }
        cells
    }

    /// Changes that set each of `cells`, block by block.
    pub fn of_cells(cells: impl IntoIterator<Item = Cell>) -> Self {
        let mut chunks: BTreeMap<[i32; 3], BTreeMap<u16, (BlockId, Fill)>> = BTreeMap::new();
        for (at, block, fill) in cells {
            let (key, [x, y, z]) = BlockMap::chunk_of(at);
            chunks.entry(key).or_default().insert(((y * CHUNK + z) * CHUNK + x) as u16, (block, fill));
        }
        let listed = |cells: BTreeMap<u16, (BlockId, Fill)>| {
            ChunkChange::Cells(cells.into_iter().map(|(index, (block, fill))| (index, block, fill)).collect())
        };
        Self { chunks: chunks.into_iter().map(|(key, cells)| (key, listed(cells))).collect(), links: Vec::new() }
    }

    /// Adds the changes that set each of `cells`, block by block, after
    /// those it holds: a block it changed already takes the newer change.
    pub fn put_cells(&mut self, cells: impl IntoIterator<Item = Cell>) {
        let mut by_chunk: BTreeMap<[i32; 3], Vec<(usize, BlockId, Fill)>> = BTreeMap::new();
        for (at, block, fill) in cells {
            let (key, [x, y, z]) = BlockMap::chunk_of(at);
            by_chunk.entry(key).or_default().push((((y * CHUNK + z) * CHUNK + x) as usize, block, fill));
        }
        for (key, cells) in by_chunk {
            if let Some(ChunkChange::Whole(chunk)) = self.chunks.get_mut(&key) {
                for (index, block, fill) in cells {
                    let [x, y, z] = place(index);
                    chunk.set_cell(x, y, z, block, fill);
                }
                continue;
            }
            let mut kept: BTreeMap<u16, (BlockId, Fill)> = match self.chunks.remove(&key) {
                Some(ChunkChange::Blocks(list)) => list
                    .into_iter()
                    .map(|(index, block)| (index, (block, if block == AIR { EMPTY } else { FULL })))
                    .collect(),
                Some(ChunkChange::Cells(list)) => {
                    list.into_iter().map(|(index, block, fill)| (index, (block, fill))).collect()
                }
                _ => BTreeMap::new(),
            };
            for (index, block, fill) in cells {
                kept.insert(index as u16, (block, fill));
            }
            let list = kept.into_iter().map(|(index, (block, fill))| (index, block, fill)).collect();
            self.chunks.insert(key, ChunkChange::Cells(list));
        }
    }

    /// These changes for a world whose blocks change size as `resize` says,
    /// each staying where it was in metres (see [`resized`]).
    pub fn resized(&self, resize: &Resize) -> Self {
        Self::of_cells(resized(&self.cells(), None, resize))
    }

    /// How `now` differs from `base`: chunks shared by both are passed over
    /// at once, the rest compared block by block.
    pub fn between(base: &BlockMap, now: &BlockMap) -> Self {
        let mut keys: Vec<[i32; 3]> = base.chunks().map(|(key, _)| *key).collect();
        keys.extend(now.chunks().map(|(key, _)| *key));
        keys.sort_unstable();
        keys.dedup();
        let mut chunks = BTreeMap::new();
        let air = Chunk::filled(AIR);
        for key in keys {
            let (was, is) = (base.chunk(key), now.chunk(key));
            if let (Some(was), Some(is)) = (was, is)
                && std::sync::Arc::ptr_eq(was, is)
            {
                continue;
            }
            let (was, is) = (was.map_or(&air, |c| &**c), is.map_or(&air, |c| &**c));
            let filled = was.has_fills() || is.has_fills();
            let mut changed = Vec::new();
            for index in 0..CHUNK_LEN {
                let [x, y, z] = place(index);
                let (block, fill) = (is.get(x, y, z), is.fill(x, y, z));
                if block != was.get(x, y, z) || (filled && fill != was.fill(x, y, z)) {
                    changed.push((index as u16, block, fill));
                }
            }
            if changed.is_empty() {
                continue;
            }
            // Four bytes a block one by one (five with its fill), or its palette and words whole: whichever is
            // smaller.
            let (palette, _, words) = is.parts();
            let whole = palette.len() * 2 + words.len() * 8 + if is.has_fills() { CHUNK_LEN } else { 0 };
            let each = if filled { 5 } else { 4 };
            let change = if changed.len() * each > whole {
                ChunkChange::Whole(is.clone())
            } else if filled {
                ChunkChange::Cells(changed)
            } else {
                ChunkChange::Blocks(changed.into_iter().map(|(index, block, _)| (index, block)).collect())
            };
            chunks.insert(key, change);
        }
        Self { chunks, links: Vec::new() }
    }

    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty() && self.links.is_empty()
    }

    /// These changes with every block they make renumbered by `change`, as
    /// for a world whose kinds of block were taken out or moved.
    pub fn remapped(&self, change: impl Fn(BlockId) -> BlockId) -> Self {
        let renumber = |kept: &ChunkChange| match kept {
            ChunkChange::Blocks(changed) => {
                ChunkChange::Blocks(changed.iter().map(|&(index, block)| (index, change(block))).collect())
            }
            ChunkChange::Cells(changed) => ChunkChange::Cells(
                changed
                    .iter()
                    .map(|&(index, block, fill)| {
                        // Ground that became air is wholly air.
                        let block = change(block);
                        (index, block, if block == AIR && fill >= 128 { EMPTY } else { fill })
                    })
                    .collect(),
            ),
            ChunkChange::Whole(chunk) => ChunkChange::Whole(chunk.remapped(&change)),
        };
        Self { chunks: self.chunks.iter().map(|(key, kept)| (*key, renumber(kept))).collect(), links: self.links.clone() }
    }

    /// Makes these changes to `blocks`; the chunks changed, by where they are.
    /// Each block the changes put that is not air, where it is in the
    /// world's blocks: what was built.
    pub fn placed(&self) -> Vec<([i32; 3], BlockId)> {
        let mut placed = Vec::new();
        for (key, change) in &self.chunks {
            let base = key.map(|v| v * CHUNK as i32);
            let at = |index: usize| {
                let [x, y, z] = place(index);
                [base[0] + x as i32, base[1] + y as i32, base[2] + z as i32]
            };
            match change {
                ChunkChange::Blocks(changed) => {
                    placed.extend(changed.iter().filter(|(_, b)| *b != AIR).map(|&(i, b)| (at(usize::from(i)), b)));
                }
                ChunkChange::Cells(changed) => {
                    placed
                        .extend(changed.iter().filter(|(_, b, _)| *b != AIR).map(|&(i, b, _)| (at(usize::from(i)), b)));
                }
                ChunkChange::Whole(chunk) => {
                    for index in 0..(CHUNK * CHUNK * CHUNK) as usize {
                        let [x, y, z] = place(index);
                        let block = chunk.get(x, y, z);
                        if block != AIR {
                            placed.push((at(index), block));
                        }
                    }
                }
            }
        }
        placed
    }

    /// Each place these changes make air, block by block: ground taken out.
    /// A chunk changed whole says nothing of what it held before, and is
    /// left out.
    pub fn taken(&self) -> Vec<[i32; 3]> {
        let mut taken = Vec::new();
        for (key, change) in &self.chunks {
            let base = key.map(|v| v * CHUNK as i32);
            let at = |index: usize| {
                let [x, y, z] = place(index);
                [base[0] + x as i32, base[1] + y as i32, base[2] + z as i32]
            };
            match change {
                ChunkChange::Blocks(changed) => {
                    taken.extend(changed.iter().filter(|(_, b)| *b == AIR).map(|&(i, _)| at(usize::from(i))));
                }
                ChunkChange::Cells(changed) => {
                    taken.extend(changed.iter().filter(|(_, b, _)| *b == AIR).map(|&(i, _, _)| at(usize::from(i))));
                }
                ChunkChange::Whole(_) => {}
            }
        }
        taken
    }

    pub fn apply(&self, blocks: &mut BlockMap) -> Vec<[i32; 3]> {
        for (key, change) in &self.chunks {
            match change {
                ChunkChange::Whole(chunk) => blocks.put_chunk(*key, chunk.clone()),
                ChunkChange::Blocks(changed) => {
                    let base = key.map(|v| v * CHUNK as i32);
                    for &(index, block) in changed {
                        let [x, y, z] = place(usize::from(index));
                        blocks.set([base[0] + x as i32, base[1] + y as i32, base[2] + z as i32], block);
                    }
                }
                ChunkChange::Cells(changed) => {
                    let base = key.map(|v| v * CHUNK as i32);
                    for &(index, block, fill) in changed {
                        let [x, y, z] = place(usize::from(index));
                        blocks.set_cell([base[0] + x as i32, base[1] + y as i32, base[2] + z as i32], block, fill);
                    }
                }
            }
        }
        self.chunks.keys().copied().collect()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let body = self.runs_body(true);
        let mut bytes = MAGIC.to_vec();
        bytes.extend(VERSION.to_le_bytes());
        let packed = zstd::encode_all(&body[..], LEVEL).expect("compressing in memory");
        match packed.len() < body.len() {
            true => {
                bytes.push(ZSTD);
                bytes.extend(packed);
            }
            false => {
                bytes.push(RAW);
                bytes.extend(body);
            }
        }
        bytes
    }

    /// The changes as runs, uncompressed: places and counts as near as
    /// version 6 keeps them, or four bytes each as version 5 kept them.
    fn runs_body(&self, near: bool) -> Vec<u8> {
        let mut body = Vec::new();
        match near {
            true => put_varint(&mut body, self.chunks.len() as u32),
            false => body.extend((self.chunks.len() as u32).to_le_bytes()),
        }
        let mut last = [0i32; 3];
        for (key, change) in &self.chunks {
            match near {
                true => (0..3).for_each(|axis| put_signed(&mut body, key[axis].wrapping_sub(last[axis]))),
                false => key.iter().for_each(|v| body.extend(v.to_le_bytes())),
            }
            last = *key;
            match change {
                ChunkChange::Blocks(changed) => {
                    body.push(0);
                    let runs = runs_of(changed);
                    put_varint(&mut body, runs.len() as u32);
                    let mut after = 0u32;
                    for (start, count, block) in runs {
                        put_varint(&mut body, u32::from(start) - after);
                        put_varint(&mut body, count);
                        put_varint(&mut body, u32::from(block));
                        after = u32::from(start) + count;
                    }
                }
                ChunkChange::Whole(chunk) => {
                    body.push(1);
                    put_whole(&mut body, chunk);
                }
                ChunkChange::Cells(changed) => {
                    body.push(2);
                    let pairs: Vec<(u16, (BlockId, Fill))> =
                        changed.iter().map(|&(index, block, fill)| (index, (block, fill))).collect();
                    let runs = runs_of(&pairs);
                    put_varint(&mut body, runs.len() as u32);
                    let mut after = 0u32;
                    for (start, count, (block, fill)) in runs {
                        put_varint(&mut body, u32::from(start) - after);
                        put_varint(&mut body, count);
                        put_varint(&mut body, u32::from(block));
                        body.push(fill);
                        after = u32::from(start) + count;
                    }
                }
            }
        }
        match near {
            true => self.put_near_links(&mut body),
            false => self.put_links(&mut body),
        }
        body
    }

    /// Each link where it is from, as how far from the last link's start,
    /// and how far to what it drives, a byte each way; how many first.
    fn put_near_links(&self, body: &mut Vec<u8>) {
        let near = |(from, to): &&([i32; 3], [i32; 3])| (0..3).all(|i| (to[i] - from[i]).abs() <= 127);
        let links: Vec<_> = self.links.iter().filter(near).collect();
        put_varint(body, links.len() as u32);
        let mut last = [0i32; 3];
        for (from, to) in links {
            (0..3).for_each(|axis| put_signed(body, from[axis].wrapping_sub(last[axis])));
            last = *from;
            body.extend((0..3).map(|i| (to[i] - from[i]) as i8 as u8));
        }
    }

    /// The bytes an older version wrote: version 5's runs, always compressed
    /// with zstd; else version 4's blocks one by one compressed with lz4,
    /// marked as of `version` (1 to 4). For testing how older files are read.
    pub fn to_bytes_as(&self, version: u32) -> Vec<u8> {
        if version == 5 {
            let mut bytes = MAGIC.to_vec();
            bytes.extend(5u32.to_le_bytes());
            bytes.extend(zstd::encode_all(&self.runs_body(false)[..], LEVEL).expect("compressing in memory"));
            return bytes;
        }
        let mut body = Vec::new();
        body.extend((self.chunks.len() as u32).to_le_bytes());
        for (key, change) in &self.chunks {
            key.iter().for_each(|v| body.extend(v.to_le_bytes()));
            match change {
                ChunkChange::Blocks(changed) => {
                    body.push(0);
                    body.extend((changed.len() as u32).to_le_bytes());
                    for &(index, block) in changed {
                        body.extend(index.to_le_bytes());
                        body.extend(block.to_le_bytes());
                    }
                }
                ChunkChange::Whole(chunk) => {
                    body.push(1);
                    put_whole(&mut body, chunk);
                }
                ChunkChange::Cells(changed) => {
                    body.push(2);
                    body.extend((changed.len() as u32).to_le_bytes());
                    for &(index, block, fill) in changed {
                        body.extend(index.to_le_bytes());
                        body.extend(block.to_le_bytes());
                        body.push(fill);
                    }
                }
            }
        }
        self.put_links(&mut body);
        let mut bytes = MAGIC.to_vec();
        bytes.extend(version.clamp(1, 4).to_le_bytes());
        bytes.extend(lz4_flex::compress_prepend_size(&body));
        bytes
    }

    /// Each link where it is from, and how far to what it drives, a byte
    /// each way.
    fn put_links(&self, body: &mut Vec<u8>) {
        let links: Vec<_> = self.links.iter().filter(|(from, to)| (0..3).all(|i| (to[i] - from[i]).abs() <= 127)).collect();
        body.extend((links.len() as u32).to_le_bytes());
        for (from, to) in links {
            from.iter().for_each(|v| body.extend(v.to_le_bytes()));
            body.extend((0..3).map(|i| (to[i] - from[i]) as i8 as u8));
        }
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() >= 12 && &bytes[..8] == MAGIC, "not a file of block changes");
        let version = u32::from_le_bytes(bytes[8..12].try_into().expect("four bytes"));
        ensure!((1..=VERSION).contains(&version), "block changes of version {version}, past {VERSION}");
        let body = match version {
            6.. => match bytes.get(12) {
                Some(&RAW) => bytes[13..].to_vec(),
                Some(&ZSTD) => zstd::decode_all(&bytes[13..]).context("its changes do not decompress")?,
                _ => bail!("block changes packed an unknown way"),
            },
            5 => zstd::decode_all(&bytes[12..]).context("its changes do not decompress")?,
            _ => lz4_flex::decompress_size_prepended(&bytes[12..]).context("its changes do not decompress")?,
        };
        let near = version >= 6;
        let mut read = Reader { bytes: &body, at: 0 };
        let word = |b: &[u8]| u32::from_le_bytes(b.try_into().expect("four bytes"));
        let count = if near { read.varint()? } else { word(read.take(4)?) };
        let mut chunks = BTreeMap::new();
        let mut last = [0i32; 3];
        for _ in 0..count {
            let mut key = [0i32; 3];
            for (axis, v) in key.iter_mut().enumerate() {
                *v = match near {
                    true => last[axis].wrapping_add(read.signed()?),
                    false => i32::from_le_bytes(read.take(4)?.try_into().expect("four bytes")),
                };
            }
            last = key;
            let change = match read.take(1)?[0] {
                0 if version >= 5 => {
                    ChunkChange::Blocks(read.runs(false)?.into_iter().map(|(index, block, _)| (index, block)).collect())
                }
                2 if version >= 5 => ChunkChange::Cells(read.runs(true)?),
                0 => {
                    let changed = word(read.take(4)?) as usize;
                    ensure!(changed <= CHUNK_LEN, "more changes than a chunk has blocks");
                    let mut list = Vec::with_capacity(changed);
                    for _ in 0..changed {
                        let pair = read.take(4)?;
                        let index = u16::from_le_bytes([pair[0], pair[1]]);
                        ensure!(usize::from(index) < CHUNK_LEN, "a block past its chunk");
                        list.push((index, u16::from_le_bytes([pair[2], pair[3]])));
                    }
                    ChunkChange::Blocks(list)
                }
                1 => {
                    let entries = u16::from_le_bytes(read.take(2)?.try_into().expect("two bytes")) as usize;
                    let palette = (0..entries)
                        .map(|_| Ok(u16::from_le_bytes(read.take(2)?.try_into().expect("two bytes"))))
                        .collect::<Result<Vec<_>>>()?;
                    let bits = u32::from(read.take(1)?[0]);
                    let words = if bits == 0 { 0 } else { CHUNK_LEN.div_ceil((64 / bits.max(1)) as usize) };
                    let words = (0..words)
                        .map(|_| Ok(u64::from_le_bytes(read.take(8)?.try_into().expect("eight bytes"))))
                        .collect::<Result<Vec<_>>>()?;
                    let chunk = Chunk::from_parts(palette, bits, words).context("a chunk that is not one")?;
                    match version >= 2 && read.take(1)?[0] == 1 {
                        true => {
                            let fills = read.take(CHUNK_LEN)?.to_vec();
                            ChunkChange::Whole(chunk.with_fills(fills).context("fills that are not its blocks'")?)
                        }
                        false => ChunkChange::Whole(chunk),
                    }
                }
                2 => {
                    let changed = word(read.take(4)?) as usize;
                    ensure!(changed <= CHUNK_LEN, "more changes than a chunk has blocks");
                    let mut list = Vec::with_capacity(changed);
                    for _ in 0..changed {
                        let cell = read.take(5)?;
                        let index = u16::from_le_bytes([cell[0], cell[1]]);
                        ensure!(usize::from(index) < CHUNK_LEN, "a block past its chunk");
                        list.push((index, u16::from_le_bytes([cell[2], cell[3]]), cell[4]));
                    }
                    ChunkChange::Cells(list)
                }
                other => bail!("a chunk changed in an unknown way, {other}"),
            };
            chunks.insert(key, change);
        }
        let mut links = Vec::new();
        if version >= 3 {
            let count = if near { read.varint()? } else { word(read.take(4)?) };
            let mut last = [0i32; 3];
            for _ in 0..count {
                let mut from = [0i32; 3];
                for (axis, v) in from.iter_mut().enumerate() {
                    *v = match near {
                        true => last[axis].wrapping_add(read.signed()?),
                        false => i32::from_le_bytes(read.take(4)?.try_into().expect("four bytes")),
                    };
                }
                last = from;
                let by = read.take(3)?;
                links.push((from, std::array::from_fn(|i| from[i] + i32::from(by[i] as i8))));
            }
        }
        Ok(Self { chunks, links })
    }
}

/// Where a `.blockworld`'s changes from its ground are kept: beside it,
/// named as it is.
pub fn blocks_file(world: &str) -> String {
    match world.strip_suffix(".blockworld") {
        Some(stem) => format!("{stem}.blocks"),
        None => format!("{world}.blocks"),
    }
}

/// Reads changes' bytes from the start.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let taken = self.bytes.get(self.at..self.at + count).context("the changes end early")?;
        self.at += count;
        Ok(taken)
    }

    /// A number in as few bytes as it takes (see `put_varint`).
    fn varint(&mut self) -> Result<u32> {
        let mut value = 0u32;
        for shift in (0..35).step_by(7) {
            let byte = self.take(1)?[0];
            value |= u32::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        bail!("a number too long")
    }

    /// A number that may be below zero (see `put_signed`).
    fn signed(&mut self) -> Result<i32> {
        let value = self.varint()?;
        Ok((value >> 1) as i32 ^ -((value & 1) as i32))
    }

    /// A chunk's runs, each block one by one with its fill: read where
    /// `fills` says the runs keep them, whole where not.
    fn runs(&mut self, fills: bool) -> Result<Vec<(u16, BlockId, Fill)>> {
        let count = self.varint()? as usize;
        ensure!(count <= CHUNK_LEN, "more runs than a chunk has blocks");
        let mut list = Vec::new();
        let mut after = 0usize;
        for _ in 0..count {
            let start = after + self.varint()? as usize;
            let length = self.varint()? as usize;
            let block = self.varint()?;
            ensure!(block <= u32::from(BlockId::MAX), "a block past those there are");
            let block = block as BlockId;
            let fill = if fills { self.take(1)?[0] } else if block == AIR { EMPTY } else { FULL };
            ensure!(length > 0 && start + length <= CHUNK_LEN, "a run past its chunk");
            list.extend((start..start + length).map(|index| (index as u16, block, fill)));
            after = start + length;
        }
        Ok(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_built_stays_where_it_was_when_blocks_change_size() {
        use super::super::file::{BlockFile, Ground};
        // Flat ground 16 m a side and 4 m high in blocks a metre a side, a pillar of stone on it and a hole dug in it.
        let mut file =
            BlockFile { ground: Ground { size: [16, 16], height: 4, ..Ground::default() }, ..BlockFile::default() };
        let base = file.make_ground(None);
        let mut built = base.clone();
        for y in 4..7 {
            built.set([5, y, 9], 3);
        }
        built.set([10, 3, 2], AIR);
        let cells = changed(&base, &built);
        assert_eq!(cells.len(), 4);
        // Blocks half a metre a side: its ground as large in metres, twice as many blocks each way.
        assert_eq!(file.set_block_size(0.5), 0.5);
        assert_eq!((file.ground.size, file.ground.height, file.ground.under_depth), ([32, 32], 8, 6));
        let ground = file.make_ground(None);
        let none = |_: BlockId| false;
        let resize = Resize { from: 1.0, to: 0.5, smooth: false, water: &none };
        let mut now = ground.clone();
        for (at, block, fill) in resized(&cells, None, &resize) {
            now.set_cell(at, block, fill);
        }
        // The pillar: the same 1 m by 1 m by 3 m of stone, now 2 by 2 by 6 blocks; the hole 2 blocks each way.
        let stone = |map: &BlockMap, at: [i32; 3]| map.get(at) == 3;
        let pillar = (8..14).flat_map(|y| (18..20).flat_map(move |z| (10..12).map(move |x| [x, y, z])));
        assert!(pillar.into_iter().all(|at| stone(&now, at)));
        assert!(!stone(&now, [12, 8, 18]) && !stone(&now, [10, 14, 18]) && now.get([9, 8, 18]) == AIR);
        let hole = (6..8).flat_map(|y| (4..6).flat_map(move |z| (20..22).map(move |x| [x, y, z])));
        assert!(hole.into_iter().all(|at| now.get(at) == AIR));
        assert_eq!((now.get([19, 7, 4]), now.get([20, 5, 4])), (1, 2), "the ground round the hole as it is made");
        // As changes alone, as a world without end keeps those out of reach: the same blocks.
        let edits = BlockEdits::between(&base, &built).resized(&resize);
        let mut again = ground.clone();
        edits.apply(&mut again);
        assert_eq!(again, now);
        // And back to a metre: as it was built.
        let back = Resize { from: 0.5, to: 1.0, smooth: false, water: &none };
        file.set_block_size(1.0);
        let mut first = file.make_ground(None);
        for (at, block, fill) in resized(&changed(&ground, &now), None, &back) {
            first.set_cell(at, block, fill);
        }
        assert_eq!(first, built);
    }

    #[test]
    fn smooth_ground_built_up_keeps_its_surface_when_blocks_change_size() {
        use super::super::smooth::{Ball, ball};
        // Smooth ground 4.3 m up in blocks a metre a side, a mound added on it.
        let ground = |size: f32| {
            let mut map = BlockMap::default();
            let cells = (16.0 / size) as i32;
            for z in 0..cells {
                for x in 0..cells {
                    for y in 0..(6.0 / size) as i32 {
                        let depth = 4.3 / size - (y as f32 + 0.5);
                        map.set_cell([x, y, z], if depth > 0.0 { 1 } else { AIR }, fill_of(depth, depth > 0.0));
                    }
                }
            }
            map
        };
        let base = ground(1.0);
        let mut built = base.clone();
        for (at, block, fill) in ball(&built.clone(), [8.5, 4.5, 8.5], 2.0, Ball::Add(1), &[]) {
            built.set_cell(at, block, fill);
        }
        let none = |_: BlockId| false;
        let resize = Resize { from: 1.0, to: 0.5, smooth: true, water: &none };
        let mut now = ground(0.5);
        for (at, block, fill) in resized(&changed(&base, &built), Some(&built), &resize) {
            now.set_cell(at, block, fill);
        }
        // How high the ground stands over a spot, in metres, by its blocks and how full they are.
        let top = |map: &BlockMap, size: f32, x: f32, z: f32| {
            let column = [(x / size) as i32, (z / size) as i32];
            let y = (0..40).rev().find(|&y| map.get([column[0], y, column[1]]) != AIR).unwrap();
            (y as f32 + 0.5 + depth_of(map.fill([column[0], y, column[1]]))) * size
        };
        // The mound's top, 6.5 m up, and the ground away from it, 4.3 m up, stand where they did.
        for (x, z) in [(8.5, 8.5), (8.5, 9.5), (2.5, 3.5)] {
            let (was, is) = (top(&built, 1.0, x, z), top(&now, 0.5, x + 0.01, z + 0.01));
            assert!((was - is).abs() < 0.3, "at {x}, {z}: {was} m before, {is} m after");
        }
        assert!(top(&now, 0.5, 8.5, 8.5) > 6.0);
    }

    #[test]
    fn changes_from_the_ground_are_kept_small_and_come_back_as_they_were() {
        let file = super::super::file::BlockFile::default();
        let base = file.make_ground(None);
        let mut now = base.clone();
        // A few blocks dug out: kept one by one.
        for x in 3..6 {
            now.set([x, 7, 10], AIR);
        }
        // A chunk filled with a pattern: kept whole.
        for y in 0..32 {
            for z in 0..32 {
                for x in 0..32 {
                    now.set([96 + x, y, z], 1 + ((x + y + z) % 3) as u16);
                }
            }
        }
        let edits = BlockEdits::between(&base, &now);
        assert_eq!(edits.chunks.len(), 2);
        assert!(matches!(edits.chunks[&[0, 0, 0]], ChunkChange::Blocks(ref list) if list.len() == 3));
        assert!(matches!(edits.chunks[&[3, 0, 0]], ChunkChange::Whole(_)));
        let bytes = edits.to_bytes();
        // Three blocks dug at a dozen bytes, and a chunk of three kinds in less than its two bits a block.
        assert!(bytes.len() < CHUNK_LEN / 4, "{} bytes", bytes.len());
        let few = BlockEdits { chunks: edits.chunks.iter().take(1).map(|(k, c)| (*k, c.clone())).collect(), links: Vec::new() };
        assert!(few.to_bytes().len() < 64, "{} bytes for three blocks", few.to_bytes().len());
        let back = BlockEdits::from_bytes(&bytes).unwrap();
        assert_eq!(back, edits);
        let mut rebuilt = base.clone();
        back.apply(&mut rebuilt);
        assert_eq!(BlockEdits::between(&now, &rebuilt), BlockEdits::default(), "the same blocks again");
        assert!(BlockEdits::from_bytes(b"VXBLOCKS\x01\0\0\0nonsense").is_err());
        assert_eq!(blocks_file("Blocks/Field.blockworld"), "Blocks/Field.blocks");
    }

    #[test]
    fn smooth_changes_keep_how_full_each_block_is_and_older_changes_still_read() {
        use super::super::chunk::fill_of;
        // Smooth ground 4.3 blocks up over a chunk.
        let mut base = BlockMap::default();
        for z in 0..32 {
            for x in 0..32 {
                for y in 0..6 {
                    let depth = 4.3 - (y as f32 + 0.5);
                    base.set_cell([x, y, z], if depth > 0.0 { 1 } else { AIR }, fill_of(depth, depth > 0.0));
                }
            }
        }
        // A dent: a block a little less full, and the air over another a little fuller.
        let mut now = base.clone();
        now.set_cell([3, 4, 3], 1, 140);
        now.set_cell([8, 4, 8], AIR, 120);
        let edits = BlockEdits::between(&base, &now);
        assert!(matches!(edits.chunks[&[0, 0, 0]], ChunkChange::Cells(ref list) if list.len() == 2));
        let back = BlockEdits::from_bytes(&edits.to_bytes()).unwrap();
        assert_eq!(back, edits);
        let mut rebuilt = base.clone();
        back.apply(&mut rebuilt);
        assert_eq!((rebuilt.fill([3, 4, 3]), rebuilt.fill([8, 4, 8]), rebuilt.get([8, 4, 8])), (140, 120, AIR));
        // A whole chunk keeps its fills.
        let whole =
            BlockEdits { chunks: [([0, 0, 0], ChunkChange::Whole((**now.chunk([0, 0, 0]).unwrap()).clone()))].into(), links: Vec::new() };
        assert_eq!(BlockEdits::from_bytes(&whole.to_bytes()).unwrap(), whole);
        // Version 1: a block dug out, as it was written then.
        let mut body = 1u32.to_le_bytes().to_vec();
        [0i32, 0, 0].iter().for_each(|v| body.extend(v.to_le_bytes()));
        body.push(0);
        body.extend(1u32.to_le_bytes());
        body.extend(7u16.to_le_bytes());
        body.extend(0u16.to_le_bytes());
        let mut old = b"VXBLOCKS".to_vec();
        old.extend(1u32.to_le_bytes());
        old.extend(lz4_flex::compress_prepend_size(&body));
        assert!(
            matches!(BlockEdits::from_bytes(&old).unwrap().chunks[&[0, 0, 0]], ChunkChange::Blocks(ref list) if list == &[(7, AIR)])
        );
    }

    #[test]
    fn a_few_changes_go_as_a_few_bytes_each_uncompressed_and_many_compressed_and_version_five_reads_the_same() {
        let size = |cells: &[([i32; 3], BlockId)]| {
            let edits = BlockEdits::of_cells(cells.iter().map(|&(at, block)| (at, block, FULL)));
            let (now, before) = (edits.to_bytes(), edits.to_bytes_as(5));
            assert_eq!(BlockEdits::from_bytes(&now).unwrap(), edits);
            assert_eq!(BlockEdits::from_bytes(&before).unwrap(), edits, "version 5 read");
            (now.len(), before.len(), now[12])
        };
        // A block dug, as a player does in a moment: raw, a third of what version 5 took.
        let (one, was, packed) = size(&[([1000, 40, -2000], AIR)]);
        assert_eq!(packed, RAW);
        assert!(one <= 25 && one * 2 < was + 4, "one block: {one} bytes, was {was}");
        // Ten blocks dug along a tunnel, and ten scattered over a few chunks.
        let tunnel: Vec<_> = (0..10).map(|x| ([1000 + x, 40, -2000], AIR)).collect();
        let (dug, was_dug, _) = size(&tunnel);
        assert!(dug <= 27 && dug * 2 < was_dug + 4, "a tunnel: {dug} bytes, was {was_dug}");
        let scattered: Vec<_> = (0..10).map(|i| ([i * 37, 40 + i, i * -53], 7)).collect();
        let (spread, was_spread, _) = size(&scattered);
        assert!(spread < was_spread, "scattered: {spread} bytes, was {was_spread}");
        // A room of 8000 blocks hollowed: compressed, and no larger than before.
        let room: Vec<_> = (0..20).flat_map(|y| (0..20).flat_map(move |z| (0..20).map(move |x| ([x, y, z], AIR)))).collect();
        let (hollow, was_hollow, packed) = size(&room);
        assert!(hollow <= was_hollow, "a room: {hollow} bytes, was {was_hollow}");
        // Measured, for the record.
        eprintln!("one {one}/{was}, tunnel {dug}/{was_dug}, scattered {spread}/{was_spread}, room {hollow}/{was_hollow} ({packed})");
    }

    #[test]
    fn walls_and_floors_are_kept_as_runs_far_smaller_and_every_older_version_reads_the_same() {
        // A house: a floor 20 by 20, four walls 6 high of another block, a door cut out, over two chunks.
        let mut now = BlockMap::default();
        for z in 20..40 {
            for x in 20..40 {
                now.set([x, 10, z], 4);
            }
        }
        for y in 11..17 {
            for i in 20..40 {
                for at in [[i, y, 20], [i, y, 39], [20, y, i], [39, y, i]] {
                    now.set(at, 5);
                }
            }
        }
        now.set([30, 11, 20], AIR);
        now.set([30, 12, 20], AIR);
        let mut edits = BlockEdits::between(&BlockMap::default(), &now);
        edits.links = vec![([30, 11, 21], [30, 11, 20])];
        assert!(edits.chunks.values().all(|change| matches!(change, ChunkChange::Blocks(_))));
        let blocks: usize = edits.cells().len();
        let bytes = edits.to_bytes();
        assert_eq!(version_of(&bytes), Some(VERSION));
        assert_eq!(BlockEdits::from_bytes(&bytes).unwrap(), edits);
        // Four bytes a block before compressing, as version 4 wrote them; a few runs a row now.
        let older = edits.to_bytes_as(4);
        assert!(bytes.len() * 4 < older.len(), "{} bytes against {} for {blocks} blocks", bytes.len(), older.len());
        for version in 1..=4 {
            let older = edits.to_bytes_as(version);
            assert_eq!(version_of(&older), Some(version));
            let back = BlockEdits::from_bytes(&older).unwrap();
            assert_eq!(back.chunks, edits.chunks, "version {version}");
        }
        // Smooth cells come back with their fills, as runs too.
        let cells = BlockEdits::of_cells((0..40).map(|x| ([x, 3, 3], 2, if x < 20 { 200 } else { 255 })));
        assert_eq!(BlockEdits::from_bytes(&cells.to_bytes()).unwrap(), cells);
    }

    #[test]
    fn a_list_out_of_order_is_kept_in_order_the_last_of_a_place_winning_and_runs_past_a_chunk_are_refused() {
        let mixed = BlockEdits {
            chunks: [([0, 0, 0], ChunkChange::Blocks(vec![(9, 2), (3, 1), (4, 1), (9, 5)]))].into(),
            links: Vec::new(),
        };
        let back = BlockEdits::from_bytes(&mixed.to_bytes()).unwrap();
        assert_eq!(back.chunks[&[0, 0, 0]], ChunkChange::Blocks(vec![(3, 1), (4, 1), (9, 5)]));
        // One run of a block reaching past the chunk's last block.
        let mut body = 1u32.to_le_bytes().to_vec();
        [0i32, 0, 0].iter().for_each(|v| body.extend(v.to_le_bytes()));
        body.push(0);
        body.push(1);
        put_varint(&mut body, (CHUNK_LEN - 2) as u32);
        put_varint(&mut body, 5);
        put_varint(&mut body, 1);
        body.extend(0u32.to_le_bytes());
        let mut bad = MAGIC.to_vec();
        bad.extend(VERSION.to_le_bytes());
        bad.extend(zstd::encode_all(&body[..], 3).unwrap());
        assert!(BlockEdits::from_bytes(&bad).is_err());
    }
}

#[cfg(test)]
mod link_tests {
    use super::*;

    #[test]
    fn a_worlds_links_are_kept_with_its_changes_a_few_bytes_each() {
        let mut map = BlockMap::default();
        map.set([3, 4, 5], 2);
        let mut edits = BlockEdits::between(&BlockMap::default(), &map);
        let bare = edits.to_bytes().len();
        edits.links = vec![([3, 4, 5], [10, 4, -20]), ([3, 4, 5], [3, 5, 5])];
        let bytes = edits.to_bytes();
        assert_eq!(BlockEdits::from_bytes(&bytes).unwrap(), edits);
        assert!(bytes.len() <= bare + 2 * 15, "{} past {bare}", bytes.len());
        assert!(!BlockEdits { chunks: BTreeMap::new(), links: edits.links.clone() }.is_empty());
    }
}
