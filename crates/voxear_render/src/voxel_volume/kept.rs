//! An endless Voxel Volume's columns as they were made, kept on disk, so a
//! column seen once is read back in place of being made again from the
//! generator and every edit that reaches it.
//!
//! What is kept of a column is what its job kept before it was placed in the
//! window: its bricks, their materials, how many bricks each sector holds and
//! where each brick of the column is (`voxelWorldKeep` in
//! `shaders/voxel_world.slang`). Put back in a job's room
//! (`voxelWorldUnkeep`), the passes that place a made column place it as
//! they would have.
//!
//! A column is kept by its ring and place, in region files eight by eight
//! columns to a file (`voxear_terrain::blocks::kept`), in a folder named by
//! what makes the volume's ground ([`ground_hash`]), with a stamp of the
//! edits that reach it ([`EditStamps`]). An edit changes the stamps of the
//! columns it reaches, so only those are made again; the rest are read.
//! Edits stay what is saved and sent to players: what is kept here is made
//! from them, and may be thrown away at any time.

use std::{
    collections::HashMap,
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

use anyhow::{Context, Result, ensure};
use voxear_core::math::Vec3;
use voxear_rhi::{Buffer, Gpu, MemoryLocation, vk};
use voxear_terrain::blocks::kept as store;

use super::{VoxelChanges, VoxelEdit, VoxelEdits, VoxelShape, VoxelVolume, edit_index};

/// The words of a brick as a job keeps it (`BRICK_WORDS`).
pub(crate) const BRICK_WORDS: usize = 20;
/// The words before a column's own in the GPU's keeping room, and in the
/// room it is put back from: how many in all, its place, its bricks, its
/// materials' words, its first sector, how many sectors and how many of its
/// slots' words are set (`KEEP_HEADER` in `shaders/voxel_world.slang`).
pub(crate) const HEADER_WORDS: usize = 8;
/// Where in a brick's words its average colour, marks and bank are, the
/// bank in the top five bits (`BANK_SHIFT`).
const BRICK_LOOK: usize = 19;
const BANK_SHIFT: u32 = 27;
/// How many shared colours the palette starts with, and how many a bank
/// holds after them (see `endless::bank_start`).
const SHARED_COLOURS: usize = 128;
const BANK: usize = 128;
/// What a kept column's bytes start with, and the form they are in.
const MAGIC: &[u8; 4] = b"VXWC";
const VERSION: u32 = 1;

/// A column as its job kept it, before it was placed.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KeptColumn {
    /// Its place, in sector columns of its ring.
    pub column: [i32; 2],
    /// The first sector its counts are of, and how many of its own bricks
    /// and of its trees' each sector holds from there.
    pub low: u32,
    pub own: Vec<u32>,
    pub trees: Vec<u32>,
    /// Each word set of the column's map of bricks (`slots`), from the first
    /// row of sector `low`, in order: where, and the word.
    pub slots: Vec<(u32, u32)>,
    /// Its bricks, [`BRICK_WORDS`] each, and its materials, four bytes a word.
    pub bricks: Vec<u32>,
    pub materials: Vec<u32>,
    /// How many of the palette's colours its bricks may use, and a hash of
    /// those colours as they were when it was made: read back only while the
    /// palette starts with the same.
    pub palette: (u32, u64),
}

impl KeptColumn {
    /// A column as the GPU's keeping pass wrote it, `words` from its first;
    /// none where they are not one.
    pub fn from_words(words: &[u32]) -> Option<Self> {
        let header = words.get(..HEADER_WORDS)?;
        let total = header[0] as usize;
        let (bricks, materials, low, sectors, set) =
            (header[3] as usize, header[4] as usize, header[5], header[6] as usize, header[7] as usize);
        let wanted = HEADER_WORDS + 2 * sectors + 2 * set + bricks * BRICK_WORDS + materials;
        if total != wanted || words.len() < total {
            return None;
        }
        let mut at = HEADER_WORDS;
        let mut take = |count: usize| {
            let taken = &words[at..at + count];
            at += count;
            taken
        };
        let own = take(sectors).to_vec();
        let trees = take(sectors).to_vec();
        let mut slots: Vec<(u32, u32)> = take(2 * set).chunks_exact(2).map(|pair| (pair[0], pair[1])).collect();
        // The GPU writes them in whatever order its threads come in.
        slots.sort_unstable();
        let bricks = take(bricks * BRICK_WORDS).to_vec();
        let materials = take(materials).to_vec();
        let column = [header[1] as i32, header[2] as i32];
        Some(Self { column, low, own, trees, slots, bricks, materials, palette: (0, 0) })
    }

    /// Its words as the GPU puts a column back from them, as
    /// [`from_words`](Self::from_words) reads them.
    pub fn to_words(&self) -> Vec<u32> {
        let total = HEADER_WORDS + 2 * self.own.len() + 2 * self.slots.len() + self.bricks.len() + self.materials.len();
        let mut words = Vec::with_capacity(total);
        words.extend([
            total as u32,
            self.column[0] as u32,
            self.column[1] as u32,
            (self.bricks.len() / BRICK_WORDS) as u32,
            self.materials.len() as u32,
            self.low,
            self.own.len() as u32,
            self.slots.len() as u32,
        ]);
        words.extend(&self.own);
        words.extend(&self.trees);
        words.extend(self.slots.iter().flat_map(|&(at, word)| [at, word]));
        words.extend(&self.bricks);
        words.extend(&self.materials);
        words
    }

    /// How many of the palette's colours its bricks may use: the shared
    /// ones, and every bank up to the last any of its bricks keeps.
    pub fn colours_used(&self) -> usize {
        let banks = self.bricks.chunks_exact(BRICK_WORDS).map(|brick| (brick[BRICK_LOOK] >> BANK_SHIFT) as usize);
        match banks.max() {
            Some(bank) => SHARED_COLOURS + BANK * (bank + 1),
            None => SHARED_COLOURS,
        }
    }

    /// Its bytes as kept on disk, before they are compressed: the words of
    /// each kind laid out together, each brick word's bricks in a run, so
    /// the compression finds what repeats.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(64 + 4 * self.to_words_len());
        bytes.extend(MAGIC);
        put(&mut bytes, VERSION);
        put(&mut bytes, self.column[0] as u32);
        put(&mut bytes, self.column[1] as u32);
        put(&mut bytes, self.palette.0);
        bytes.extend(self.palette.1.to_le_bytes());
        put(&mut bytes, self.low);
        put(&mut bytes, self.own.len() as u32);
        self.own.iter().chain(&self.trees).for_each(|&count| varint(&mut bytes, count));
        put(&mut bytes, self.slots.len() as u32);
        let mut last = 0u32;
        for &(at, _) in &self.slots {
            varint(&mut bytes, at - last);
            last = at;
        }
        for &(_, word) in &self.slots {
            put(&mut bytes, word);
        }
        let bricks = self.bricks.len() / BRICK_WORDS;
        put(&mut bytes, bricks as u32);
        for word in 0..BRICK_WORDS {
            for brick in 0..bricks {
                put(&mut bytes, self.bricks[brick * BRICK_WORDS + word]);
            }
        }
        put(&mut bytes, self.materials.len() as u32);
        self.materials.iter().for_each(|&word| put(&mut bytes, word));
        bytes
    }

    pub fn to_words_len(&self) -> usize {
        HEADER_WORDS + 2 * self.own.len() + 2 * self.slots.len() + self.bricks.len() + self.materials.len()
    }

    /// The column [`to_bytes`](Self::to_bytes) gave.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut read = Reader { bytes, at: 0 };
        ensure!(read.take(4)? == MAGIC, "not a kept column");
        ensure!(read.word()? == VERSION, "a kept column of another form");
        let column = [read.word()? as i32, read.word()? as i32];
        let palette = (read.word()?, u64::from_le_bytes(read.take(8)?.try_into()?));
        let low = read.word()?;
        let sectors = read.word()? as usize;
        ensure!(sectors <= 256, "a kept column taller than any");
        let own = (0..sectors).map(|_| read.varint()).collect::<Result<Vec<_>>>()?;
        let trees = (0..sectors).map(|_| read.varint()).collect::<Result<Vec<_>>>()?;
        let set = read.word()? as usize;
        ensure!(set <= bytes.len(), "kept slots past its end");
        let mut places = Vec::with_capacity(set);
        let mut last = 0u32;
        for _ in 0..set {
            last = last.checked_add(read.varint()?).context("kept slots out of order")?;
            places.push(last);
        }
        let slots = places.into_iter().map(|at| Ok((at, read.word()?))).collect::<Result<Vec<_>>>()?;
        let count = read.word()? as usize;
        ensure!(count * BRICK_WORDS * 4 <= bytes.len(), "kept bricks past its end");
        let mut bricks = vec![0u32; count * BRICK_WORDS];
        for word in 0..BRICK_WORDS {
            for brick in 0..count {
                bricks[brick * BRICK_WORDS + word] = read.word()?;
            }
        }
        let materials = read.word()? as usize;
        ensure!(materials * 4 <= bytes.len(), "kept materials past its end");
        let materials = (0..materials).map(|_| read.word()).collect::<Result<Vec<_>>>()?;
        ensure!(read.at == bytes.len(), "a kept column with more after it");
        Ok(Self { column, low, own, trees, slots, bricks, materials, palette })
    }
}

fn put(bytes: &mut Vec<u8>, word: u32) {
    bytes.extend(word.to_le_bytes());
}

fn varint(bytes: &mut Vec<u8>, mut value: u32) {
    while value >= 0x80 {
        bytes.push((value as u8) | 0x80);
        value >>= 7;
    }
    bytes.push(value as u8);
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let taken = self.bytes.get(self.at..self.at + count).context("a kept column cut short")?;
        self.at += count;
        Ok(taken)
    }

    fn word(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }

    fn varint(&mut self) -> Result<u32> {
        let mut value = 0u32;
        for shift in (0..35).step_by(7) {
            let byte = self.take(1)?[0];
            value |= u32::from(byte & 0x7F) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        anyhow::bail!("a kept number too long")
    }
}

/// An endless volume's palette as kept columns name it: its colours, and
/// beside them their sway bytes, none for none.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Palette<'a> {
    pub colours: &'a [[u8; 4]],
    pub sways: &'a [u8],
}

impl<'a> From<&'a [[u8; 4]]> for Palette<'a> {
    fn from(colours: &'a [[u8; 4]]) -> Self {
        Self { colours, sways: &[] }
    }
}

impl<'a> From<&'a Vec<[u8; 4]>> for Palette<'a> {
    fn from(colours: &'a Vec<[u8; 4]>) -> Self {
        Self { colours, sways: &[] }
    }
}

/// A hash of the first `used` of a palette's colours, at most all of them:
/// what a column's materials name. With their sway bytes where any of
/// those sway, so a palette of no foliage hashes as one kept before there
/// was any.
pub(crate) fn palette_hash<'a>(palette: impl Into<Palette<'a>>, used: usize) -> (u32, u64) {
    let Palette { colours, sways } = palette.into();
    let used = used.min(colours.len());
    let swaying = &sways[..used.min(sways.len())];
    if swaying.iter().all(|&sway| sway == 0) {
        return (used as u32, stable(colours[..used].as_flattened()));
    }
    let mut bytes = colours[..used].as_flattened().to_vec();
    bytes.extend_from_slice(swaying);
    (used as u32, stable(&bytes))
}

/// A hash that is the same in every run and on every machine.
fn stable(bytes: &[u8]) -> u64 {
    voxear_terrain::layers::stable_hash(bytes)
}

/// Writes text into a hash as it comes, without keeping it: what a volume's
/// settings print as is hashed this way.
struct Hashing(u64);

impl Hashing {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01B3);
        }
    }

    fn word(&mut self, word: u32) {
        self.bytes(&word.to_le_bytes());
    }

    fn number(&mut self, number: f32) {
        self.word(number.to_bits());
    }
}

impl std::fmt::Write for Hashing {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.bytes(text.as_bytes());
        Ok(())
    }
}

/// A hash of how this build makes columns: its making passes.
fn maker_hash() -> u64 {
    static HASH: OnceLock<u64> = OnceLock::new();
    *HASH.get_or_init(|| stable(include_bytes!(concat!(env!("OUT_DIR"), "/voxel_world.spv"))))
}

/// A hash of everything that makes a ring's ground apart from its edits:
/// its voxels and height (not its reach, which sets only how many columns
/// it holds at once), its own ground or its generator, its trees,
/// cover, areas and water, and how this build makes columns. Not where the
/// volume is: its columns are counted from its corner, and what they hold
/// is the same wherever that is, as when a game moves the world's middle
/// round a camera far out. Columns kept under another hash are not read.
pub(crate) fn ground_hash(volume: &VoxelVolume, fine: u32) -> u64 {
    let mut hash = Hashing::new();
    hash.bytes(&maker_hash().to_le_bytes());
    hash.word(VERSION);
    hash.word(volume.voxels_per_metre);
    hash.word(volume.larger);
    hash.word(fine);
    hash.number(volume.size.y);
    let _ = write!(hash, "{:?}{:?}{:?}{:?}", volume.ground, volume.trees, volume.water, volume.cover);
    let _ = write!(hash, "{:?}", volume.areas);
    match &volume.generator {
        Some(generator) => {
            hash.bytes(&generator.world.hash().to_le_bytes());
            hash.number(generator.floor);
            generator.at.into_iter().for_each(|v| hash.number(v));
            if let Some(biomes) = &generator.biomes {
                biomes.words.iter().for_each(|&word| hash.word(word));
                hash.bytes(biomes.colours.as_flattened());
            }
        }
        None => hash.word(0),
    }
    hash.0
}

/// A hash of what an edit makes: its shape, where it is and how turned, the
/// print it prints by its voxels and colours, its fill, tint and clearing.
pub(crate) fn edit_hash(edit: &VoxelEdit) -> u64 {
    let mut hash = Hashing::new();
    let vector = |hash: &mut Hashing, v: Vec3| [v.x, v.y, v.z].into_iter().for_each(|a| hash.number(a));
    match &edit.shape {
        VoxelShape::Ball { at, radius } => {
            hash.word(0);
            vector(&mut hash, *at);
            hash.number(*radius);
        }
        VoxelShape::Box { at, size, rotation } | VoxelShape::Ramp { at, size, rotation } => {
            hash.word(if matches!(edit.shape, VoxelShape::Box { .. }) { 1 } else { 2 });
            vector(&mut hash, *at);
            vector(&mut hash, *size);
            rotation.to_array().into_iter().for_each(|a| hash.number(a));
        }
        VoxelShape::Area { points, low, high } => {
            hash.word(3);
            points.iter().flatten().for_each(|&a| hash.number(a));
            hash.number(*low);
            hash.number(*high);
        }
        VoxelShape::Cover { points, depth } => {
            hash.word(4);
            points.iter().flatten().for_each(|&a| hash.number(a));
            hash.number(*depth);
        }
        VoxelShape::Print(printed) => {
            hash.word(5);
            hash.bytes(&printed.print.id.to_le_bytes());
            vector(&mut hash, printed.at);
            printed.rotation.to_array().into_iter().for_each(|a| hash.number(a));
            hash.word(u32::from(printed.fit));
        }
    }
    let _ = write!(hash, "{:?}{:?}", edit.fill, edit.tint);
    hash.number(edit.clear);
    hash.0
}

/// The stamps of a ring's columns: a hash of the edits that reach each, in
/// the order they were made, or none where the volume's changes made in
/// play reach it, which are not kept.
pub(crate) struct EditStamps {
    /// The edits they are of, and each one's hash.
    edits: VoxelEdits,
    hashes: Vec<u64>,
    /// A hash of every edit's, in order.
    all: u64,
    changes: Arc<VoxelChanges>,
    /// The columns changes made in play reach.
    changed: std::collections::HashSet<[i32; 2]>,
    /// How many metres a column is a side, and how far round it an edit
    /// still changes it: the reach of the trees standing in it, and a voxel.
    metres: f32,
    border: f32,
    /// Each column's stamp, as far as asked for.
    known: std::sync::Mutex<HashMap<[i32; 2], Option<u64>>>,
}

impl EditStamps {
    /// The stamps of columns `metres` a side, an edit within `border`
    /// metres of one reaching it.
    pub fn new(metres: f32, border: f32) -> Self {
        Self {
            edits: VoxelEdits::default(),
            hashes: Vec::new(),
            all: Hashing::new().0,
            changes: Arc::new(VoxelChanges::default()),
            changed: Default::default(),
            metres,
            border,
            known: Default::default(),
        }
    }

    /// Takes `edits` and `changes` as those its stamps are of. Edits only
    /// added after the last forget only the stamps of the columns they
    /// reach; any other change forgets them all.
    pub fn set(&mut self, edits: &VoxelEdits, changes: &Arc<VoxelChanges>, fine_voxel: f32) {
        if !(Arc::ptr_eq(changes, &self.changes) || *changes == self.changes) {
            self.changed.clear();
            let mut note = |low: [f32; 2], high: [f32; 2]| {
                let [x0, z0] = low.map(|a| ((a - self.border) / self.metres).floor() as i32);
                let [x1, z1] = high.map(|a| ((a + self.border) / self.metres).floor() as i32);
                for z in z0..=z1 {
                    for x in x0..=x1 {
                        self.changed.insert([x, z]);
                    }
                }
            };
            let none = VoxelChanges::default();
            for (low, high) in changes.changed_from(&none) {
                note(
                    [low[0], low[2]].map(|a| a as f32 * fine_voxel),
                    [high[0] + 1, high[2] + 1].map(|a| a as f32 * fine_voxel),
                );
            }
            for (low, high) in changes.cuts_changed_from(&none) {
                note(low.map(|a| a as f32 * fine_voxel), high.map(|a| (a + 1) as f32 * fine_voxel));
            }
            self.changes = changes.clone();
            self.known.get_mut().unwrap_or_else(|poisoned| poisoned.into_inner()).clear();
        }
        if edits.same(&self.edits) {
            return;
        }
        let same = self.edits.alike(edits);
        if same == self.edits.len() && same <= edits.len() {
            for edit in &edits[same..] {
                let (low, high) = edit.reach();
                self.forget([low.x, low.z], [high.x, high.z]);
            }
        } else {
            self.known.get_mut().unwrap_or_else(|poisoned| poisoned.into_inner()).clear();
        }
        self.hashes.truncate(same);
        self.hashes.extend(edits[same..].iter().map(edit_hash));
        let mut all = Hashing::new();
        self.hashes.iter().for_each(|hash| all.bytes(&hash.to_le_bytes()));
        self.all = all.0;
        self.edits = edits.clone();
    }

    /// Forgets the stamps of the columns an edit from `low` to `high`, along
    /// X and Z in metres from the corner, reaches.
    fn forget(&mut self, low: [f32; 2], high: [f32; 2]) {
        let [x0, z0] = low.map(|a| ((a - self.border) / self.metres).floor() as i32);
        let [x1, z1] = high.map(|a| ((a + self.border) / self.metres).floor() as i32);
        let known = self.known.get_mut().unwrap_or_else(|poisoned| poisoned.into_inner());
        if (x1 - x0 + 1) as i64 * (z1 - z0 + 1) as i64 > known.len() as i64 {
            let reaches = |[x, z]: &[i32; 2]| !(x0..=x1).contains(x) || !(z0..=z1).contains(z);
            known.retain(|column, _| reaches(column));
            return;
        }
        for z in z0..=z1 {
            for x in x0..=x1 {
                known.remove(&[x, z]);
            }
        }
    }

    /// Each edit it has, in order: its hash, and the least and most X and Z
    /// it reaches, in metres from the corner.
    pub fn reached(&self) -> Vec<(u64, [f32; 4])> {
        let reach = |edit: &VoxelEdit| {
            let (low, high) = edit.reach();
            [low.x, low.z, high.x, high.z]
        };
        self.hashes.iter().zip(self.edits.iter()).map(|(&hash, edit)| (hash, reach(edit))).collect()
    }

    /// A hash of every edit it has, in order: a bake made from other edits
    /// is out of date.
    pub fn edits_hash(&self) -> u64 {
        self.all
    }

    /// Column `column`'s stamp: none where changes made in play reach it.
    pub fn stamp(&self, column: [i32; 2]) -> Option<u64> {
        if let Some(known) = self.known.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(&column) {
            return *known;
        }
        let stamp = (!self.changed.contains(&column)).then(|| {
            let low = Vec3::new(
                column[0] as f32 * self.metres - self.border,
                f32::MIN,
                column[1] as f32 * self.metres - self.border,
            );
            let high =
                Vec3::new(low.x + self.metres + 2.0 * self.border, f32::MAX, low.z + self.metres + 2.0 * self.border);
            let mut hash = Hashing::new();
            if !self.edits.is_empty() {
                for e in edit_index::index_of(&self.edits).near(low, high) {
                    hash.bytes(&self.hashes[e].to_le_bytes());
                }
            }
            hash.0
        });
        self.known.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(column, stamp);
        stamp
    }
}

/// The folder columns are kept in from now on, and the folders they are
/// read from too, where nothing is written: the editor keeps them in the
/// project's `.voxear/VoxelColumns`, a game beside its saves, reading what
/// was baked with its build.
fn folders() -> &'static std::sync::Mutex<(Option<PathBuf>, Vec<PathBuf>)> {
    static FOLDERS: OnceLock<std::sync::Mutex<(Option<PathBuf>, Vec<PathBuf>)>> = OnceLock::new();
    FOLDERS.get_or_init(Default::default)
}

/// Keeps endless Voxel Volumes' columns in `folder` from now on, reading
/// them back from there; `None` keeps none.
pub fn keep_columns_in(folder: Option<PathBuf>) {
    folders().lock().unwrap_or_else(|poisoned| poisoned.into_inner()).0 = folder;
}

/// Reads endless Voxel Volumes' columns from `folders` too, where nothing
/// is written: what a game's build baked.
pub fn read_columns_from(read: Vec<PathBuf>) {
    folders().lock().unwrap_or_else(|poisoned| poisoned.into_inner()).1 = read;
}

/// The folder columns are kept in, where any are.
pub fn columns_folder() -> Option<PathBuf> {
    folders().lock().unwrap_or_else(|poisoned| poisoned.into_inner()).0.clone()
}

/// Where the columns of a ring whose ground hashes to `ground` are kept,
/// and where else they may be read from.
pub(crate) fn places_of(ground: u64) -> (Option<PathBuf>, Vec<PathBuf>) {
    // Columns are neither kept nor read with VOXEAR_VOXEL_COLUMNS=off, as to measure making them; with `read`, read
    // and never kept, as a game reads its build's bake.
    let told = std::env::var("VOXEAR_VOXEL_COLUMNS").unwrap_or_default();
    if told == "off" {
        return (None, Vec::new());
    }
    let folders = folders().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let name = format!("{ground:016x}");
    if told == "read" {
        let read = folders.0.iter().chain(&folders.1).map(|folder| folder.join(&name)).collect();
        return (None, read);
    }
    (folders.0.as_ref().map(|kept| kept.join(&name)), folders.1.iter().map(|read| read.join(&name)).collect())
}

/// Which level of the store a ring's columns are kept at: by the size of
/// its voxels, so each ring has its own files.
pub(crate) fn level_of(voxel_metres: f32) -> u32 {
    (voxel_metres.log2().round() as i32 + 16).clamp(0, 31) as u32
}

/// Column `column` of a ring at `level` kept in `folder` made from `stamp`,
/// read back where it is, and its palette's colours are still `colours`'.
pub(crate) fn read<'a>(
    folder: &Path,
    level: u32,
    column: [i32; 2],
    stamp: u64,
    colours: impl Into<Palette<'a>>,
) -> Option<KeptColumn> {
    let bytes = store::read(folder, store::Kind::Built, level, column, stamp)?;
    let kept = KeptColumn::from_bytes(&bytes).ok()?;
    (kept.column == column && palette_hash(colours, kept.palette.0 as usize) == kept.palette).then_some(kept)
}

/// Whether column `column` of a ring at `level` is kept in `folder` made
/// from `stamp`, without reading it.
pub(crate) fn has(folder: &Path, level: u32, column: [i32; 2], stamp: u64) -> bool {
    store::has(folder, store::Kind::Built, level, column, stamp)
}

/// Keeps `column`, of a ring at `level`, in `folder`, made from `stamp`.
pub(crate) fn write(folder: &Path, level: u32, stamp: u64, column: &KeptColumn) {
    let place = (store::Kind::Built, level, column.column, stamp);
    store::write_packed(folder, place, &column.to_bytes(), PACKING);
}

/// How hard a column kept is compressed: zstd's level 9 packs a column of
/// ring 0 about a tenth smaller than its usual 3, on threads of their own,
/// and it reads back as quickly.
const PACKING: i32 = 9;
/// How many threads compress and write the columns kept.
const KEEPERS: usize = 4;

/// The file in a folder of kept columns that says a bake made every column
/// of some rings over an area, a ring a line: its level, and the least and
/// past the most column along X and Z.
const BAKED: &str = "baked";

/// Notes in `folder` that a bake kept every column of the ring at `level`
/// from `low` to before `high`, made from edits hashing to `edits`
/// ([`EditStamps::edits_hash`]).
pub(crate) fn mark_baked(folder: &Path, level: u32, (low, high): ([i32; 2], [i32; 2]), edits: u64) {
    let path = folder.join(BAKED);
    let mut text: String = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .lines()
        .filter(|line| line.split_whitespace().next() != Some(level.to_string().as_str()))
        .map(|line| format!("{line}\n"))
        .collect();
    text.push_str(&format!("{level} {} {} {} {} {edits:016x}\n", low[0], low[1], high[0], high[1]));
    let _ = std::fs::create_dir_all(folder);
    let writing = folder.join(format!("{BAKED}.{}", std::process::id()));
    if std::fs::write(&writing, text).is_ok() && std::fs::rename(&writing, &path).is_err() {
        let _ = std::fs::remove_file(&writing);
    }
}

/// What a bake kept at `level` in `folder`: the columns it kept all of,
/// least and past the most along X and Z, and the hash of the edits it made
/// them from; none where it baked none there. Read again only when the file
/// changes, so asking every frame costs a look at the file's time.
pub(crate) fn baked(folder: &Path, level: u32) -> Option<([i32; 4], u64)> {
    type Seen = std::sync::Mutex<HashMap<PathBuf, (std::time::SystemTime, Vec<(u32, [i32; 4], u64)>)>>;
    static SEEN: OnceLock<Seen> = OnceLock::new();
    let path = folder.join(BAKED);
    let changed = std::fs::metadata(&path).and_then(|metadata| metadata.modified()).ok()?;
    let mut seen = SEEN.get_or_init(Default::default).lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let fresh = seen.get(&path).is_none_or(|(when, _)| *when != changed);
    if fresh {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let lines = text
            .lines()
            .filter_map(|line| {
                let words: Vec<&str> = line.split_whitespace().collect();
                let number = |k: usize| words.get(k)?.parse::<i32>().ok();
                let edits = words.get(5).and_then(|word| u64::from_str_radix(word, 16).ok()).unwrap_or(0);
                Some((number(0)? as u32, [number(1)?, number(2)?, number(3)?, number(4)?], edits))
            })
            .collect();
        seen.insert(path.clone(), (changed, lines));
    }
    let (_, lines) = seen.get(&path)?;
    lines.iter().find(|(baked, ..)| *baked == level).map(|&(_, columns, edits)| (columns, edits))
}

/// The file in a folder of kept columns that lists the edits a bake made
/// them from: each one's hash and the area it reaches.
const BAKED_EDITS: &str = "baked.edits";

/// Notes in `folder` the edits a bake made its columns from, as
/// [`EditStamps::reached`] gives them.
pub(crate) fn write_baked_edits(folder: &Path, edits: &[(u64, [f32; 4])]) {
    let mut bytes = Vec::with_capacity(edits.len() * 24);
    for (hash, area) in edits {
        bytes.extend(hash.to_le_bytes());
        area.iter().for_each(|a| bytes.extend(a.to_le_bytes()));
    }
    let Ok(packed) = zstd::encode_all(&bytes[..], 3) else { return };
    let writing = folder.join(format!("{BAKED_EDITS}.{}", std::process::id()));
    if std::fs::write(&writing, packed).is_ok() && std::fs::rename(&writing, folder.join(BAKED_EDITS)).is_err() {
        let _ = std::fs::remove_file(&writing);
    }
}

/// The edits a bake in `folder` made its columns from, as
/// [`write_baked_edits`] noted them.
pub(crate) fn read_baked_edits(folder: &Path) -> Option<Vec<(u64, [f32; 4])>> {
    let bytes = zstd::decode_all(&std::fs::read(folder.join(BAKED_EDITS)).ok()?[..]).ok()?;
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four"));
    let edits = bytes
        .chunks_exact(24)
        .enumerate()
        .map(|(k, _)| {
            let at = k * 24;
            let hash = u64::from_le_bytes(bytes[at..at + 8].try_into().expect("eight"));
            (hash, std::array::from_fn(|a| f32::from_bits(word(at + 8 + a * 4))))
        })
        .collect();
    Some(edits)
}

/// The areas, least and most X and Z, where `now`'s edits differ from
/// `baked`'s, each grown by `border` metres: those an edit added, taken
/// away or changed reaches, before and after. Edits only put in another
/// order are not told apart.
pub(crate) fn changed_areas(baked: &[(u64, [f32; 4])], now: &[(u64, [f32; 4])], border: f32) -> Vec<[f32; 4]> {
    let mut count: HashMap<u64, i32> = HashMap::new();
    baked.iter().for_each(|(hash, _)| *count.entry(*hash).or_default() += 1);
    now.iter().for_each(|(hash, _)| *count.entry(*hash).or_default() -= 1);
    let grown = |[x0, z0, x1, z1]: [f32; 4]| [x0 - border, z0 - border, x1 + border, z1 + border];
    let mut areas = Vec::new();
    let mut left = count.clone();
    for (hash, area) in baked {
        if let Some(n) = left.get_mut(hash).filter(|n| **n > 0) {
            *n -= 1;
            areas.push(grown(*area));
        }
    }
    let mut left = count;
    for (hash, area) in now {
        if let Some(n) = left.get_mut(hash).filter(|n| **n < 0) {
            *n += 1;
            areas.push(grown(*area));
        }
    }
    areas
}

/// Whether a bake kept every column of any ring in `folder`: what a game's
/// build takes with it.
pub fn is_baked(folder: &Path) -> bool {
    folder.join(BAKED).is_file()
}

/// How long a folder of columns kept under ground no volume has made since
/// is kept: ground set otherwise and not set back.
const UNUSED_KEPT: std::time::Duration = std::time::Duration::from_secs(14 * 24 * 3600);

/// Lets go of the folders in `kept` that no volume has kept a column in
/// for [`UNUSED_KEPT`]: columns of ground that is no longer made. What a
/// bake kept stays until it is baked again.
pub fn prune_columns(kept: &Path) {
    let Ok(entries) = std::fs::read_dir(kept) else { return };
    let now = std::time::SystemTime::now();
    for path in
        entries.filter_map(|entry| entry.ok()).map(|entry| entry.path()).filter(|path| path.is_dir() && !is_baked(path))
    {
        let newest = std::fs::read_dir(&path)
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok()?.metadata().ok()?.modified().ok())
            .max();
        if newest.is_some_and(|newest| now.duration_since(newest).unwrap_or_default() > UNUSED_KEPT) {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

/// How many words of columns a record of the passes keeps and puts back at
/// most, made in a frame and while a level loads: a column of grass keeps
/// about 10,000, one of a great tree's crown several times that.
const FRAME_WORDS: u64 = 512 * 1024;
const LOADING_WORDS: u64 = 1024 * 1024;
/// How many words a bake's record keeps at most: as many jobs as a frame makes, each with as many bricks and
/// materials as a job has room for, so no column a bake makes is lost for want of room.
const BAKE_WORDS: u64 = 32 * (HEADER_WORDS as u64 + 2 * 256 + 2 * 8192 + 4096 * BRICK_WORDS as u64 + 512 * 1024 / 4);

/// How many words a record's room keeps: a frame's, one while a level
/// loads, or a bake's.
pub(crate) fn room_words(loading: bool, baking: bool) -> u64 {
    match (loading, baking) {
        (_, true) => BAKE_WORDS,
        (true, false) => LOADING_WORDS,
        (false, false) => FRAME_WORDS,
    }
}
/// How many words come before the columns in a record's keeping room: how
/// many are used, and where each job's column starts (`KEEP_FIRST`).
pub(crate) const KEEP_FIRST: usize = 1 + 32;
/// A job's place in the room that is not one.
const NOWHERE: u32 = u32::MAX;

/// What a ring keeps and reads of its columns: where, its ground's hash and
/// its stamps, and for each record of the passes the room the GPU keeps
/// columns in and puts them back from, made as a record is first used, and
/// which of its jobs are to be kept, with their stamps.
pub(crate) struct Keeping {
    pub ground: u64,
    pub level: u32,
    write_to: Option<PathBuf>,
    read_from: Vec<PathBuf>,
    pub stamps: EditStamps,
    rooms: Vec<Option<(Buffer, Buffer)>>,
    asked: Vec<std::sync::Mutex<Vec<(usize, u64)>>>,
    /// Where on the GPU the columns put back are copied to before its passes
    /// read them, as reading them from the CPU's memory is slow; and how many
    /// bytes of each record's are to be copied.
    device: Option<Buffer>,
    used: Vec<std::sync::atomic::AtomicU64>,
    /// Columns read ahead on threads of their own, by place, with the stamp
    /// each was read for: none where it was not kept.
    ahead: Arc<std::sync::Mutex<HashMap<[i32; 2], (u64, Option<KeptColumn>)>>>,
    asked_ahead: std::sync::Mutex<std::collections::HashSet<[i32; 2]>>,
    folders: Arc<Vec<PathBuf>>,
    /// The hash of the palette's first so many colours, as far as asked:
    /// colours are only added after those there, so each stays.
    palettes: std::sync::Mutex<HashMap<u32, u64>>,
}

impl Keeping {
    /// What a ring whose ground hashes to `ground`, of voxels `voxel` metres,
    /// with columns `metres` a side and edits reaching `border` metres past
    /// them, keeps with `records` records: none where nothing is kept.
    pub fn new(
        ground: u64,
        voxel: f32,
        (metres, border): (f32, f32),
        records: usize,
        kept_in: Option<&Path>,
    ) -> Option<Self> {
        let (write_to, read) = match kept_in {
            Some(folder) => (Some(folder.join(format!("{ground:016x}"))), Vec::new()),
            None => places_of(ground),
        };
        if write_to.is_none() && read.is_empty() {
            return None;
        }
        let read_from: Vec<PathBuf> = write_to.iter().cloned().chain(read).collect();
        Some(Self {
            ground,
            level: level_of(voxel),
            write_to,
            read_from: read_from.clone(),
            stamps: EditStamps::new(metres, border),
            rooms: (0..records).map(|_| None).collect(),
            asked: (0..records).map(|_| Default::default()).collect(),
            device: None,
            used: (0..records).map(|_| Default::default()).collect(),
            ahead: Default::default(),
            asked_ahead: Default::default(),
            folders: Arc::new(read_from),
            palettes: Default::default(),
        })
    }

    /// Makes record `record`'s rooms where it has none: the loading
    /// record's larger.
    pub fn make_room(&mut self, gpu: &Gpu, record: usize, words: u64) -> Result<()> {
        if self.rooms[record].is_some() {
            return Ok(());
        }
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        let kept = gpu.create_buffer("voxel world kept", words * 4, usage, MemoryLocation::GpuToCpu)?;
        let unkept = gpu.create_buffer(
            "voxel world unkept",
            words * 4,
            vk::BufferUsageFlags::TRANSFER_SRC,
            MemoryLocation::CpuToGpu,
        )?;
        self.rooms[record] = Some((kept, unkept));
        if self.device.is_none() {
            let usage = usage | vk::BufferUsageFlags::TRANSFER_DST;
            self.device =
                Some(gpu.create_buffer("voxel world unkept", LOADING_WORDS * 4, usage, MemoryLocation::GpuOnly)?);
        }
        Ok(())
    }

    /// How many words of columns put back the smallest room it has holds.
    pub fn unkept_room(&self) -> usize {
        FRAME_WORDS as usize
    }

    /// Column `column` with stamp `stamp` as kept, where it is, and its
    /// palette is still `colours`': as read ahead, where it was.
    pub fn read<'a>(&self, column: [i32; 2], stamp: u64, colours: impl Into<Palette<'a>>) -> Option<KeptColumn> {
        let colours = colours.into();
        let ahead = self.ahead.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(&column);
        self.asked_ahead.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(&column);
        let kept = match ahead {
            Some((read_for, kept)) if read_for == stamp => kept,
            _ => self.read_from.iter().find_map(|folder| {
                let bytes = store::read(folder, store::Kind::Built, self.level, column, stamp)?;
                KeptColumn::from_bytes(&bytes).ok().filter(|kept| kept.column == column)
            }),
        };
        kept.filter(|kept| self.palette_starts(colours, kept.palette))
    }

    /// Whether the palette's first colours, as many as `palette` says, hash
    /// as it says.
    fn palette_starts(&self, colours: Palette<'_>, (used, hash): (u32, u64)) -> bool {
        if used as usize > colours.colours.len() {
            return false;
        }
        self.palette_of(colours, used as usize) == (used, hash)
    }

    /// How many of the palette's first `used` colours there are, and their
    /// hash.
    fn palette_of(&self, colours: Palette<'_>, used: usize) -> (u32, u64) {
        let used = used.min(colours.colours.len()) as u32;
        let mut palettes = self.palettes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        (used, *palettes.entry(used).or_insert_with(|| palette_hash(colours, used as usize).1))
    }

    /// Columns `columns`, each with its stamp where it has one, as
    /// [`Self::read`] reads them: on the threads that read ahead, waited for.
    pub fn read_all(
        &self,
        columns: &[[i32; 2]],
        stamps: &[Option<u64>],
        colours: Palette<'_>,
    ) -> Vec<Option<KeptColumn>> {
        type Read = (std::sync::Mutex<(Vec<Option<KeptColumn>>, usize)>, std::sync::Condvar);
        let read: Arc<Read> =
            Arc::new((std::sync::Mutex::new((vec![None; columns.len()], 0)), std::sync::Condvar::new()));
        let mut asked = 0;
        for (k, (&column, stamp)) in columns.iter().zip(stamps).enumerate() {
            let Some(stamp) = *stamp else { continue };
            // One read ahead already is taken as it is.
            let ahead = self.ahead.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(&column);
            self.asked_ahead.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(&column);
            if let Some((read_for, kept)) = ahead
                && read_for == stamp
            {
                read.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).0[k] = kept;
                continue;
            }
            asked += 1;
            let (read, folders, level) = (read.clone(), self.folders.clone(), self.level);
            read_later(Box::new(move || {
                let kept = folders.iter().find_map(|folder| {
                    let bytes = store::read(folder, store::Kind::Built, level, column, stamp)?;
                    KeptColumn::from_bytes(&bytes).ok().filter(|kept| kept.column == column)
                });
                let mut done = read.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                done.0[k] = kept;
                done.1 += 1;
                read.1.notify_one();
            }));
        }
        let mut done = read.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        while done.1 < asked {
            done = read.1.wait(done).unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        std::mem::take(&mut done.0)
            .into_iter()
            .map(|kept| kept.filter(|kept| self.palette_starts(colours, kept.palette)))
            .collect()
    }

    /// Reads `columns`, each with its stamp, ahead on threads of their own,
    /// for [`Self::read`] to find later: those a ring will most likely make
    /// next, read while the GPU makes this frame's.
    pub fn read_ahead(&self, columns: impl IntoIterator<Item = ([i32; 2], u64)>) {
        let mut asked = self.asked_ahead.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        // Columns read ahead and never taken, as the camera turned away, are let go now and then.
        if asked.len() > 1024 {
            asked.clear();
            self.ahead.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clear();
        }
        for (column, stamp) in columns {
            if asked.insert(column) {
                let (ahead, folders, level) = (self.ahead.clone(), self.folders.clone(), self.level);
                read_later(Box::new(move || {
                    let kept = folders.iter().find_map(|folder| {
                        let bytes = store::read(folder, store::Kind::Built, level, column, stamp)?;
                        KeptColumn::from_bytes(&bytes).ok().filter(|kept| kept.column == column)
                    });
                    ahead.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(column, (stamp, kept));
                }));
            }
        }
    }

    /// Whether a bake kept its ring's columns anywhere it reads them from.
    pub fn baked(&self) -> bool {
        self.read_from.iter().any(|folder| baked(folder, self.level).is_some())
    }

    /// Whether column `column` with stamp `stamp` is kept.
    pub fn has(&self, column: [i32; 2], stamp: u64) -> bool {
        self.read_from.iter().any(|folder| has(folder, self.level, column, stamp))
    }

    /// Whether it writes what it keeps anywhere.
    pub fn writes(&self) -> bool {
        self.write_to.is_some()
    }

    /// The folder it keeps columns in, where it keeps any.
    pub fn write_folder(&self) -> Option<PathBuf> {
        self.write_to.clone()
    }

    /// Record `record`'s rooms' addresses, and how many words the keeping
    /// room has: none where it has none.
    pub fn addresses(&self, record: usize) -> Option<(u64, u64, u32)> {
        let (kept, _) = self.rooms.get(record)?.as_ref()?;
        Some((kept.address, self.device.as_ref()?.address, (kept.size / 4) as u32))
    }

    /// What record `record`'s passes copy to the GPU before they read the
    /// columns put back: from where, to where and how many bytes; none where
    /// it puts none back.
    pub fn upload(&self, record: usize) -> Option<(vk::Buffer, vk::Buffer, u64)> {
        let bytes = self.used.get(record)?.load(std::sync::atomic::Ordering::Relaxed);
        let (_, unkept) = self.rooms.get(record)?.as_ref()?;
        (bytes > 0)
            .then(|| (unkept.handle, self.device.as_ref().map_or(vk::Buffer::null(), |device| device.handle), bytes))
    }

    /// Readies record `record` for this frame's: what its passes kept last
    /// time taken first ([`Self::take_kept`]), its keeping room emptied, the
    /// columns `put_back` written where its passes read them, and `keep`
    /// (each job's place among the jobs and stamp) noted as those it keeps.
    /// Gives where each column put back starts among the words.
    pub fn ready(
        &self,
        record: usize,
        (put_back, keep): (&[KeptColumn], Vec<(usize, u64)>),
        colours: Palette<'_>,
    ) -> Vec<u32> {
        self.take_kept(record, colours);
        let Some((kept, unkept)) = self.rooms.get(record).and_then(Option::as_ref) else { return Vec::new() };
        kept.write(0, &[0u32; KEEP_FIRST]);
        let mut words = Vec::new();
        let mut starts = Vec::with_capacity(put_back.len());
        for column in put_back {
            starts.push(words.len() as u32);
            words.extend(column.to_words());
        }
        let bytes = (words.len() as u64) * 4;
        let room = self.device.as_ref().map_or(0, |device| device.size).min(unkept.size);
        if bytes > room {
            // More than there is room for (`unkept_room` is checked when they are picked): none put back.
            self.used[record].store(0, std::sync::atomic::Ordering::Relaxed);
            return vec![NOWHERE; put_back.len()];
        }
        if !words.is_empty() {
            unkept.write(0, &words);
        }
        self.used[record].store(bytes, std::sync::atomic::Ordering::Relaxed);
        *self.asked[record].lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = keep;
        starts
    }

    /// Takes the columns record `record`'s passes kept, as its last frame
    /// asked, and keeps them on disk on a thread of their own. Once the GPU
    /// has finished with the record.
    /// Gives how many of the columns asked to be kept were not: left out
    /// for want of room, or with bricks left out of them.
    pub fn take_kept(&self, record: usize, colours: Palette<'_>) -> usize {
        let asked = std::mem::take(&mut *self.asked[record].lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
        let (Some(folder), Some((kept, _))) = (&self.write_to, self.rooms.get(record).and_then(Option::as_ref)) else {
            return asked.len();
        };
        if asked.is_empty() {
            return 0;
        }
        let bytes = kept.read();
        let word = |at: usize| {
            bytes.get(at * 4..at * 4 + 4).map_or(NOWHERE, |b| u32::from_le_bytes(b.try_into().expect("four")))
        };
        let mut missed = 0;
        for (job, stamp) in asked {
            let at = word(1 + job) as usize;
            let total = word(at) as usize;
            let words = (at as u32 != NOWHERE && (at + total) * 4 <= bytes.len())
                .then(|| bytemuck::pod_collect_to_vec::<u8, u32>(&bytes[at * 4..(at + total) * 4]));
            match words.as_deref().and_then(KeptColumn::from_words) {
                Some(mut column) => {
                    column.palette = self.palette_of(colours, column.colours_used());
                    keep_later(folder.clone(), self.level, stamp, column);
                }
                None => missed += 1,
            }
        }
        missed
    }

    /// Takes over `old`'s rooms, made for the same records: what it was
    /// about to keep is not kept, as it was made from other ground.
    pub fn take_rooms(&mut self, old: Keeping) {
        self.rooms = old.rooms;
        self.device = old.device;
    }

    /// Lets go of its rooms.
    pub fn into_buffers(self) -> Vec<Buffer> {
        let rooms = self.rooms.into_iter().flatten().flat_map(|(kept, unkept)| [kept, unkept]);
        rooms.chain(self.device).collect()
    }

    /// How many bytes its rooms take, which are the CPU's memory.
    pub fn bytes(&self) -> u64 {
        self.rooms.iter().flatten().map(|(kept, unkept)| kept.size + unkept.size).sum()
    }
}

/// Runs `read` on one of the threads that read columns ahead.
fn read_later(read: Box<dyn FnOnce() + Send>) {
    type Reads = std::sync::Mutex<std::sync::mpsc::Sender<Box<dyn FnOnce() + Send>>>;
    static READERS: OnceLock<Reads> = OnceLock::new();
    let readers = READERS.get_or_init(|| {
        let (send, receive) = std::sync::mpsc::channel::<Box<dyn FnOnce() + Send>>();
        let receive = Arc::new(std::sync::Mutex::new(receive));
        let threads = std::thread::available_parallelism().map_or(4, usize::from).saturating_sub(2).clamp(1, 12);
        for k in 0..threads {
            let receive = receive.clone();
            let _ = std::thread::Builder::new().name(format!("voxel columns read {k}")).spawn(move || {
                loop {
                    let next = receive.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).recv();
                    match next {
                        Ok(read) => read(),
                        Err(_) => break,
                    }
                }
            });
        }
        std::sync::Mutex::new(send)
    });
    let _ = readers.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).send(read);
}

/// How many columns are waiting to be kept on disk.
static WAITING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

type Keep = (PathBuf, u32, u64, KeptColumn);

/// Keeps `column` on disk on a thread of its own, as [`write`] does.
fn keep_later(folder: PathBuf, level: u32, stamp: u64, column: KeptColumn) {
    static KEEPER: OnceLock<std::sync::Mutex<std::sync::mpsc::Sender<Keep>>> = OnceLock::new();
    let keeper = KEEPER.get_or_init(|| {
        let (send, receive) = std::sync::mpsc::channel::<Keep>();
        let receive = Arc::new(std::sync::Mutex::new(receive));
        for k in 0..KEEPERS {
            let receive = receive.clone();
            let _ = std::thread::Builder::new().name(format!("voxel columns kept {k}")).spawn(move || {
                loop {
                    let next = receive.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).recv();
                    let Ok((folder, level, stamp, column)) = next else { break };
                    write(&folder, level, stamp, &column);
                    WAITING.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                }
            });
        }
        std::sync::Mutex::new(send)
    });
    WAITING.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    let sent = keeper.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).send((folder, level, stamp, column));
    if sent.is_err() {
        WAITING.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

/// How many columns are still waiting to be kept on disk.
pub fn columns_waiting() -> usize {
    WAITING.load(std::sync::atomic::Ordering::Acquire)
}

/// Waits until every column taken to be kept is on disk, as before the
/// program ends or a bake is said to be done.
pub fn wait_for_columns() {
    while columns_waiting() > 0 {
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column() -> KeptColumn {
        let mut bricks = Vec::new();
        for b in 0..5u32 {
            let mut brick = [0u32; BRICK_WORDS];
            for (w, word) in brick.iter_mut().enumerate() {
                *word = b * 1000 + w as u32;
            }
            brick[BRICK_LOOK] = (b % 3) << BANK_SHIFT | 0x00_80_60_40;
            bricks.extend(brick);
        }
        KeptColumn {
            column: [-3, 7],
            low: 2,
            own: vec![3, 0, 2],
            trees: vec![0, 1, 0],
            slots: vec![(5, 1), (9, 2), (700, 0x8000_0010), (1030, 3), (1100, 4), (1101, 5)],
            bricks,
            materials: (0..40).map(|v| v * 0x0101_0101).collect(),
            palette: (512, 99),
        }
    }

    #[test]
    fn a_column_kept_comes_back_as_it_was_on_disk_and_on_the_gpu() {
        let kept = column();
        assert_eq!(KeptColumn::from_bytes(&kept.to_bytes()).unwrap(), kept);
        // The GPU's words carry no palette: that is the CPU's.
        let mut words = kept.to_words();
        // Its slots' words in another order, as the GPU's threads write them.
        let at = HEADER_WORDS + 6;
        words[at..at + 4].rotate_left(2);
        let back = KeptColumn::from_words(&words).unwrap();
        assert_eq!(back, KeptColumn { palette: (0, 0), ..kept.clone() });
        assert!(KeptColumn::from_words(&words[..words.len() - 1]).is_none(), "cut short");
        assert!(KeptColumn::from_bytes(&kept.to_bytes()[..40]).is_err(), "cut short");
        let mut other = kept.to_bytes();
        other[4] = 9;
        assert!(KeptColumn::from_bytes(&other).is_err(), "another form");
    }

    #[test]
    fn a_column_uses_the_shared_colours_and_every_bank_up_to_its_last() {
        // Its bricks keep banks 0, 1 and 2.
        assert_eq!(column().colours_used(), 128 + 3 * 128);
        assert_eq!(KeptColumn::default().colours_used(), 128);
        let colours: Vec<[u8; 4]> = (0..600u32).map(|v| [v as u8, (v >> 8) as u8, 0, 255]).collect();
        let mut more = colours.clone();
        more.push([1, 2, 3, 255]);
        // Colours added after those it uses leave it as it was; one changed among them does not.
        assert_eq!(palette_hash(&colours, 512), palette_hash(&more, 512));
        // A palette with no foliage hashes as one kept before there was any; foliage's steps are hashed with it.
        let still = vec![0u8; 600];
        assert_eq!(palette_hash(Palette { colours: &colours, sways: &still }, 512), palette_hash(&colours, 512));
        let mut swaying = still.clone();
        swaying[300] = 0x82;
        assert_ne!(palette_hash(Palette { colours: &colours, sways: &swaying }, 512), palette_hash(&colours, 512));
        assert_eq!(palette_hash(Palette { colours: &colours, sways: &swaying }, 300), palette_hash(&colours, 300));
        more[3] = [9, 9, 9, 255];
        assert_ne!(palette_hash(&colours, 512), palette_hash(&more, 512));
    }

    #[test]
    fn a_column_kept_is_read_back_by_its_stamp_and_palette() {
        let folder = std::env::temp_dir().join(format!("voxear-kept-columns-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let colours: Vec<[u8; 4]> = (0..640u32).map(|v| [v as u8, 1, 2, 255]).collect();
        let mut kept = column();
        kept.palette = palette_hash(&colours, kept.colours_used());
        let level = level_of(0.5);
        write(&folder, level, 11, &kept);
        assert!(has(&folder, level, kept.column, 11));
        assert_eq!(read(&folder, level, kept.column, 11, &colours), Some(kept.clone()));
        assert_eq!(read(&folder, level, kept.column, 12, &colours), None, "made from other edits");
        assert_eq!(read(&folder, level_of(1.0), kept.column, 11, &colours), None, "another ring");
        let mut changed = colours.clone();
        changed[200] = [0, 0, 0, 255];
        assert_eq!(read(&folder, level, kept.column, 11, &changed), None, "its colours moved");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_rebake_takes_the_areas_of_the_edits_added_taken_away_or_changed() {
        let a = (1, [0.0, 0.0, 10.0, 10.0]);
        let b = (2, [100.0, 0.0, 110.0, 10.0]);
        let c = (3, [200.0, 0.0, 210.0, 10.0]);
        let b_moved = (4, [300.0, 0.0, 310.0, 10.0]);
        assert!(changed_areas(&[a, b], &[a, b], 5.0).is_empty(), "the same edits");
        assert_eq!(changed_areas(&[a, b], &[a, b, c], 5.0), vec![[195.0, -5.0, 215.0, 15.0]], "one added");
        assert_eq!(changed_areas(&[a, b], &[a], 0.0), vec![b.1], "one taken away");
        let mut moved = changed_areas(&[a, b], &[a, b_moved], 0.0);
        moved.sort_by(|p, q| p[0].total_cmp(&q[0]));
        assert_eq!(moved, vec![b.1, b_moved.1], "one moved: where it was and where it is");
        let folder = std::env::temp_dir().join(format!("voxear-baked-edits-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        write_baked_edits(&folder, &[a, b, c]);
        assert_eq!(read_baked_edits(&folder), Some(vec![a, b, c]));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn rings_keep_their_columns_apart_by_the_size_of_their_voxels() {
        let levels: Vec<u32> = [0.0625, 0.125, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0].map(level_of).to_vec();
        let mut apart = levels.clone();
        apart.dedup();
        assert_eq!(apart, levels);
    }

    fn ball(x: f32) -> VoxelEdit {
        VoxelEdit::ball(Vec3::new(x, 10.0, 2.0), 1.0, None)
    }

    #[test]
    fn an_edit_changes_the_stamps_of_the_columns_it_reaches_and_no_others() {
        let mut stamps = EditStamps::new(8.0, 2.0);
        let changes = Arc::new(VoxelChanges::default());
        let edits = VoxelEdits::from(vec![ball(4.0), ball(60.0)]);
        stamps.set(&edits, &changes, 0.125);
        let before: Vec<_> = (-2..12).map(|x| stamps.stamp([x, 0]).unwrap()).collect();
        // A ball at 100 m reaches columns 12 (96 to 104 m, with the border).
        let mut more = edits.clone();
        more.push(ball(100.0));
        stamps.set(&more, &changes, 0.125);
        let after: Vec<_> = (-2..12).map(|x| stamps.stamp([x, 0]).unwrap()).collect();
        assert_eq!(before, after, "columns it does not reach");
        let mut fresh = EditStamps::new(8.0, 2.0);
        fresh.set(&more, &changes, 0.125);
        assert_eq!(
            (-2..14).map(|x| fresh.stamp([x, 0])).collect::<Vec<_>>(),
            (-2..14).map(|x| stamps.stamp([x, 0])).collect::<Vec<_>>()
        );
        let mut empty = EditStamps::new(8.0, 2.0);
        empty.set(&VoxelEdits::new(), &changes, 0.125);
        assert_ne!(stamps.stamp([12, 0]), empty.stamp([12, 0]));
        assert_eq!(stamps.stamp([20, 0]), empty.stamp([20, 0]), "no edit there");
        // An edit moved changes the stamps where it was and where it is.
        let mut moved = more.to_vec();
        moved[0] = ball(30.0);
        stamps.set(&moved.into(), &changes, 0.125);
        assert_ne!(stamps.stamp([0, 0]), Some(before[2]));
        assert_ne!(stamps.stamp([3, 0]), Some(before[5]));
        assert_eq!(stamps.stamp([5, 0]), Some(before[7]));
    }

    #[test]
    fn the_same_edits_hash_alike_and_any_change_to_one_otherwise() {
        assert_eq!(edit_hash(&ball(1.0)), edit_hash(&ball(1.0)));
        assert_ne!(edit_hash(&ball(1.0)), edit_hash(&ball(1.5)));
        let filled = VoxelEdit::ball(Vec3::new(1.0, 10.0, 2.0), 1.0, Some(super::super::VoxelMaterial::default()));
        assert_ne!(edit_hash(&ball(1.0)), edit_hash(&filled));
        assert_ne!(edit_hash(&filled), edit_hash(&filled.clone().tinted(Some([1, 2, 3]))));
    }
}
