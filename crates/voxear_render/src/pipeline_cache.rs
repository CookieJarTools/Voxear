//! Pipelines made on an earlier run, kept on disk so the next start finds
//! them made. Compiling them all takes the driver a minute or more, and the
//! driver's own cache is shared with every other program and build, which
//! push out what it held.
//!
//! One file is kept for each GPU and driver: an installed engine's in the
//! user's cache folder, and a build from source's in the checkout's
//! `target` folder, shared by every build folder under it, so builds made
//! while working on the engine never push out an installed one's.
//! `VOXEAR_PIPELINE_CACHE=0` turns it off, and set to a folder keeps the
//! files there.
//!
//! The file holds each pipeline's compiled data on its own, under a key made
//! from its shaders and state (see `voxear_rhi::PipelineStore`). Only its
//! index is read at start: a pipeline is made from its own data, read when
//! it is made, so neither the renderer nor the driver holds the whole file.
//! A shader changed while working on the engine compiles only the pipelines
//! it is in. Pipelines not used for a fortnight are let go, and past
//! [`HELD_AT_MOST`] those used longest ago, so the file stays the size of
//! what is used. Each is numbered in the order they were last used: the day
//! alone does not tell which of a day's pipelines are the older, and one
//! day's work on the shaders can fill the file.
//!
//! The driver's data for one pipeline repeats much of another's: what their
//! stages share, and tables the driver puts in all of it. The data is cut
//! into pieces where its content says, the same wherever it starts, and
//! each piece is kept once, however many pipelines hold it.
//!
//! The first renderer that has to compile a pipeline as it starts makes the
//! others with the same shaders, in this program or another, wait until it
//! has written what it compiled: tests starting together then compile them
//! once, not each. They wait only once they have to compile, whether the
//! file lacks a pipeline or the driver refuses what is kept for it, as it
//! may what another program made.

use std::{
    cmp::Reverse,
    collections::HashMap,
    fs::File,
    io::{BufWriter, Read, Seek, SeekFrom, Write},
    ops::Range,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};

use voxear_rhi::{Gpu, PipelineStore};

use crate::hot_reload::ShaderSet;

/// How many files a folder keeps, the ones used last: one for each GPU and
/// driver.
const KEPT: usize = 4;
/// A file not used for this long is let go.
const UNUSED_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// A pipeline not used for this many days is let go.
const PIPELINE_UNUSED_DAYS: u32 = 14;
/// How much a file holds at most. A whole set of the engine's shaders takes
/// over half of it, and sets a few shaders apart share the rest of theirs.
const HELD_AT_MOST: u64 = 1 << 30;
const EXTENSION: &str = "pipelines";
/// What a file begins with, and the version of how it is laid out.
const MAGIC: &[u8; 8] = b"VOXPIPE2";
/// The magic, and how many shader sets, pieces, pipelines and pieces of pipelines there are. Older builds list the
/// sets they made, 8 bytes each; there are none now.
const HEAD: usize = 24;
/// A piece's hash, length and where it is.
const PIECE: usize = 32;
/// A pipeline's key, a hash of its data, the day it was last used, where its pieces are listed, and its number in the
/// order pipelines were last used, which older builds leave 0.
const ENTRY: usize = 32;
/// Where in an entry the day it was last used is, and its number in the order of use.
const ENTRY_DAY: usize = 16;
const ENTRY_ORDER: usize = 28;
/// The least, usual and most length of a piece.
const PIECE_LENGTHS: (usize, usize, usize) = (8 << 10, 32 << 10, 128 << 10);

/// A [`PipelineCacheFile`] that threads making pipelines save to.
pub(crate) type SharedCacheFile = std::sync::Arc<std::sync::Mutex<PipelineCacheFile>>;

/// The file a renderer's pipelines are kept in.
pub(crate) struct PipelineCacheFile {
    kept: Arc<Kept>,
}

/// The pipelines in a file, and those compiled since it was read: what the
/// GPU makes its pipelines through.
struct Kept {
    path: PathBuf,
    /// How much the file holds at most: [`HELD_AT_MOST`], but in tests.
    most: u64,
    /// The lock of the renderers starting with the same shaders.
    making: PathBuf,
    turn: Mutex<Turn>,
    state: Mutex<State>,
}

/// A renderer's turn to compile, taken by one at a time of those starting
/// with the same shaders.
#[derive(Default)]
enum Turn {
    /// It has not had to compile any yet.
    #[default]
    NotTaken,
    /// It holds the lock, where there is one to be had, until it has written what it compiled.
    Taken { _lock: Option<File> },
    /// It has started: what it compiles from here on, others do not wait for.
    Over,
}

#[derive(Default)]
struct State {
    read: Index,
    /// Compiled since the file was read, not written yet.
    made: HashMap<u64, Arc<Vec<u8>>>,
    /// Every pipeline found or compiled since the renderer started, and how many had been when it last was.
    used: HashMap<u64, usize>,
    /// Pipelines found, and compiled, since the renderer started.
    counts: (usize, usize),
}

impl State {
    /// Notes that the pipeline of `key` is the last used.
    fn note_used(&mut self, key: u64) {
        self.used.insert(key, self.counts.0 + self.counts.1);
    }

    /// Every pipeline used since the renderer started, those used longest ago first.
    fn used_in_order(&self) -> Vec<u64> {
        let mut used: Vec<u64> = self.used.keys().copied().collect();
        used.sort_by_key(|key| self.used[key]);
        used
    }
}

/// A file's index, and the file open to read pipelines from.
#[derive(Default)]
struct Index {
    file: Option<Arc<File>>,
    pieces: Vec<Piece>,
    entries: HashMap<u64, Entry>,
    /// The pieces of every pipeline, in order: each entry's are a range of these.
    lists: Vec<u32>,
}

#[derive(Clone, Copy)]
struct Piece {
    hash: u128,
    len: u32,
    at: u64,
}

#[derive(Clone)]
struct Entry {
    /// Where in the file the entry is.
    at: u64,
    /// Days since 1970 when it was last used.
    day: u32,
    /// Its number in the order pipelines were last used: the higher, the later.
    order: u32,
    pieces: Range<u32>,
    /// What its data hashes to, to tell it was put together right.
    check: u64,
}

impl PipelineCacheFile {
    /// Makes every pipeline of `gpu` through the file kept for it, when
    /// there is one. `None` when caching is turned off.
    pub fn open(gpu: &mut Gpu, shaders: &ShaderSet) -> Option<Self> {
        let folder = folder()?;
        let header = gpu.pipeline_cache_header();
        let name = fnv(header.iter().chain(gpu.info.driver.as_bytes()).copied());
        let path = folder.join(format!("{name:016x}.{EXTENSION}"));
        let making = folder.join(format!("{name:016x}-{:016x}.lock", shaders.fingerprint()));
        let read = Index::read(&path);
        if read.file.is_some() {
            // Marked used, so the folder keeps it over files not used lately.
            let _ = File::options().write(true).open(&path).and_then(|f| f.set_modified(SystemTime::now()));
            tracing::debug!("{} pipelines kept in {}", read.entries.len(), path.display());
        }
        let state = Mutex::new(State { read, ..State::default() });
        let kept = Arc::new(Kept { path, most: HELD_AT_MOST, making, turn: Mutex::default(), state });
        gpu.keep_pipelines_in(kept.clone());
        Some(Self { kept })
    }

    /// Writes the pipelines compiled since the file was read, and marks
    /// every one this renderer used as the last used, letting go of those
    /// long unused and those that no longer fit. Others waiting to compile
    /// then read the file, whether or not it was written.
    pub fn save(&mut self) {
        self.write();
        self.kept.end_turn();
    }

    fn write(&self) {
        let kept = &self.kept;
        // What to write, taken so pipelines can go on being made while it is written.
        let (made, used) = {
            let state = kept.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let (found, compiled) = state.counts;
            tracing::debug!("pipelines: {found} found in {}, {compiled} compiled", kept.path.display());
            (state.made.clone(), state.used_in_order())
        };
        // Written by one at a time, from what the file holds now: another program may have written it since.
        let Some(folder) = kept.path.parent() else { return };
        let _writing = lock(&kept.path.with_extension("lock"));
        let on_disk = Index::read(&kept.path);
        let read = match write_merged(&kept.path, &on_disk, (&made, &used), kept.most) {
            Ok(true) => {
                tidy(folder, KEPT);
                Index::read(&kept.path)
            }
            Ok(false) => on_disk,
            Err(error) => {
                tracing::warn!("could not keep the pipelines in {}: {error}", kept.path.display());
                return;
            }
        };
        let mut state = kept.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        state.read = read;
        state.made.retain(|key, _| !made.contains_key(key));
    }
}

impl Drop for PipelineCacheFile {
    /// A renderer that failed to start saves nothing, and leaves the others to compile.
    fn drop(&mut self) {
        self.kept.end_turn();
    }
}

impl Kept {
    fn end_turn(&self) {
        *self.turn.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Turn::Over;
    }
}

impl PipelineStore for Kept {
    fn find(&self, key: u64) -> Option<Vec<u8>> {
        let (file, pieces) = {
            let state = self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(data) = state.made.get(&key) {
                return Some(data.to_vec());
            }
            let read = &state.read;
            let entry = read.entries.get(&key)?;
            let pieces: Vec<Piece> = read.lists[entry.pieces.start as usize..entry.pieces.end as usize]
                .iter()
                .map(|at| read.pieces[*at as usize])
                .collect();
            (read.file.clone()?, (pieces, entry.check))
        };
        let (pieces, check) = pieces;
        let mut data = vec![0; pieces.iter().map(|piece| piece.len as usize).sum()];
        let mut at = 0;
        for piece in pieces {
            read_at(&file, piece.at, &mut data[at..at + piece.len as usize]).ok()?;
            at += piece.len as usize;
        }
        (piece_hash(&data) as u64 == check).then_some(data)
    }

    fn keep(&self, key: u64, data: Vec<u8>) {
        let mut state = self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        state.counts.1 += 1;
        state.note_used(key);
        state.made.insert(key, Arc::new(data));
    }

    fn used(&self, key: u64) {
        let mut state = self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        state.counts.0 += 1;
        state.note_used(key);
    }

    fn wait_to_compile(&self) -> bool {
        let mut turn = self.turn.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match *turn {
            Turn::Over => return false,
            Turn::Taken { .. } => return true,
            Turn::NotTaken => {}
        }
        *turn = Turn::Taken { _lock: lock(&self.making) };
        // What the renderer waited for kept, if there was one.
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).read = Index::read(&self.path);
        true
    }
}

impl Index {
    /// The index of the file at `path`; empty where there is none, or it is
    /// not one of these.
    fn read(path: &Path) -> Self {
        Self::try_read(path).unwrap_or_default()
    }

    fn try_read(path: &Path) -> Option<Self> {
        let mut file = File::open(path).ok()?;
        let length = file.metadata().ok()?.len();
        let mut head = [0; HEAD];
        file.read_exact(&mut head).ok()?;
        if &head[..8] != MAGIC {
            return None;
        }
        let word = |bytes: &[u8], at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        let long = |bytes: &[u8], at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
        let counts = [8, 12, 16, 20].map(|at| word(&head, at) as usize);
        let [sets, pieces, entries, lists] = counts;
        let mut rest = vec![0; sets * 8 + pieces * PIECE + entries * ENTRY + lists * 4];
        if (HEAD + rest.len()) as u64 > length {
            return None;
        }
        file.read_exact(&mut rest).ok()?;
        let (_older_builds, rest) = rest.split_at(sets * 8);
        let (piece_bytes, rest) = rest.split_at(pieces * PIECE);
        let (entry_bytes, list_bytes) = rest.split_at(entries * ENTRY);
        let pieces: Vec<Piece> = piece_bytes
            .chunks_exact(PIECE)
            .map(|piece| Piece {
                hash: u128::from(long(piece, 0)) | u128::from(long(piece, 8)) << 64,
                len: word(piece, 16),
                at: long(piece, 24),
            })
            .collect();
        if pieces.iter().any(|piece| piece.at + u64::from(piece.len) > length) {
            return None;
        }
        let lists: Vec<u32> = list_bytes.chunks_exact(4).map(|at| word(at, 0)).collect();
        if lists.iter().any(|at| *at as usize >= pieces.len()) {
            return None;
        }
        let mut read = HashMap::with_capacity(entries);
        let first_entry = HEAD + sets * 8 + piece_bytes.len();
        for (at, entry) in entry_bytes.chunks_exact(ENTRY).enumerate() {
            let (first, count) = (word(entry, 20), word(entry, 24));
            let pieces = first..first.checked_add(count)?;
            if pieces.end as usize > lists.len() {
                return None;
            }
            let (day, order) = (word(entry, ENTRY_DAY), word(entry, ENTRY_ORDER));
            let at = (first_entry + at * ENTRY) as u64;
            read.insert(long(entry, 0), Entry { at, day, order, pieces, check: long(entry, 8) });
        }
        Some(Self { file: Some(Arc::new(file)), pieces, entries: read, lists })
    }
}

/// Writes the file at `path` again, when what it holds changes: with what
/// `on_disk` holds, and the pipelines `made` since it was read, holding
/// `most` bytes. Those `used` by the renderer, the last used last, are
/// marked as used after every other. Whether it was written again.
fn write_merged(
    path: &Path,
    on_disk: &Index,
    (made, used): (&HashMap<u64, Arc<Vec<u8>>>, &[u64]),
    most: u64,
) -> std::io::Result<bool> {
    let today = today();
    let last = on_disk.entries.values().map(|entry| entry.order).max().unwrap_or(0);
    let orders: HashMap<u64, u32> = used.iter().copied().zip((1..).map(|after| last.saturating_add(after))).collect();
    let stale = |(key, entry): (&u64, &Entry)| {
        !orders.contains_key(key) && today.saturating_sub(entry.day) > PIPELINE_UNUSED_DAYS
    };
    if made.is_empty() && !on_disk.entries.iter().any(stale) {
        mark_used(path, on_disk, &orders, today)?;
        return Ok(false);
    }
    // Each pipeline kept, with its number in the order of use, the day it was last used, and its pieces: from the
    // file, or cut from what was made.
    enum From<'a> {
        Disk(u32),
        Made(&'a [u8]),
    }
    let mut kept: Vec<(u64, (u32, u32), u64, Vec<(u128, From)>)> = Vec::new();
    for (key, entry) in &on_disk.entries {
        let used = orders.get(key).map_or((entry.order, entry.day), |order| (*order, today));
        if !made.contains_key(key) && !stale((key, entry)) {
            let list = &on_disk.lists[entry.pieces.start as usize..entry.pieces.end as usize];
            let pieces = list.iter().map(|at| (on_disk.pieces[*at as usize].hash, From::Disk(*at))).collect();
            kept.push((*key, used, entry.check, pieces));
        }
    }
    for (key, data) in made {
        let pieces = cut(data).map(|piece| (piece_hash(piece), From::Made(piece))).collect();
        kept.push((*key, (orders[key], today), piece_hash(data) as u64, pieces));
    }
    // The last used first, so those used longest ago are let go past the most a file holds. Those an older build
    // wrote have no number, only a day.
    kept.sort_by_key(|(key, used, ..)| (Reverse(*used), *key));
    let length = |from: &From| match from {
        From::Disk(at) => on_disk.pieces[*at as usize].len as usize,
        From::Made(data) => data.len(),
    };
    let mut numbered: HashMap<u128, u32> = HashMap::new();
    let mut pieces: Vec<(u128, &From)> = Vec::new();
    let mut lists: Vec<u32> = Vec::new();
    let mut entries: Vec<(u64, u64, (u32, u32), Range<u32>)> = Vec::new();
    let mut held = 0u64;
    for (key, used, check, list) in &kept {
        let new: HashMap<u128, &From> =
            list.iter().filter(|(hash, _)| !numbered.contains_key(hash)).map(|(hash, from)| (*hash, from)).collect();
        let adds: u64 = new.values().map(|from| length(from) as u64).sum();
        if held + adds > most {
            break;
        }
        held += adds;
        let first = lists.len() as u32;
        for (hash, from) in list {
            let at = *numbered.entry(*hash).or_insert_with(|| {
                pieces.push((*hash, from));
                pieces.len() as u32 - 1
            });
            lists.push(at);
        }
        entries.push((*key, *check, *used, first..lists.len() as u32));
    }

    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // To a file of its own first, then put in its place, so another program reading it never finds half of it.
    let partial = path.with_extension(format!("{EXTENSION}.{}", std::process::id()));
    let written = (|| {
        let mut out = BufWriter::new(File::create(&partial)?);
        out.write_all(MAGIC)?;
        for count in [0, pieces.len(), entries.len(), lists.len()] {
            out.write_all(&(count as u32).to_le_bytes())?;
        }
        let mut at = (HEAD + pieces.len() * PIECE + entries.len() * ENTRY + lists.len() * 4) as u64;
        for (hash, from) in &pieces {
            let len = length(from);
            out.write_all(&hash.to_le_bytes())?;
            out.write_all(&(len as u32).to_le_bytes())?;
            out.write_all(&[0; 4])?;
            out.write_all(&at.to_le_bytes())?;
            at += len as u64;
        }
        for (key, check, (order, day), list) in &entries {
            out.write_all(&key.to_le_bytes())?;
            out.write_all(&check.to_le_bytes())?;
            out.write_all(&day.to_le_bytes())?;
            out.write_all(&list.start.to_le_bytes())?;
            out.write_all(&(list.end - list.start).to_le_bytes())?;
            out.write_all(&order.to_le_bytes())?;
        }
        for at in &lists {
            out.write_all(&at.to_le_bytes())?;
        }
        let mut data = Vec::new();
        for (_, from) in &pieces {
            match from {
                From::Made(made) => out.write_all(made)?,
                From::Disk(at) => {
                    let piece = on_disk.pieces[*at as usize];
                    let file = on_disk.file.as_ref().expect("pieces come from a file");
                    data.resize(piece.len as usize, 0);
                    read_at(file, piece.at, &mut data)?;
                    out.write_all(&data)?;
                }
            }
        }
        out.into_inner().map_err(|error| error.into_error())?.sync_data()
    })();
    written.and_then(|()| std::fs::rename(&partial, path)).inspect_err(|_| drop(std::fs::remove_file(&partial)))?;
    Ok(true)
}

/// Marks the pipelines numbered in `orders` as used `today`, after every
/// other, in the index of the file at `path`: nothing else in it changes,
/// so programs reading it go on finding what they did. Does nothing when
/// they are marked so already, as after a run of the same tests.
fn mark_used(path: &Path, on_disk: &Index, orders: &HashMap<u64, u32>, today: u32) -> std::io::Result<()> {
    let (used, others): (Vec<_>, Vec<_>) = on_disk.entries.iter().partition(|(key, _)| orders.contains_key(key));
    let last_other = others.iter().map(|(_, entry)| entry.order).max();
    if used.iter().all(|(_, entry)| entry.day >= today && Some(entry.order) > last_other) {
        return Ok(());
    }
    let mut file = File::options().write(true).open(path)?;
    for (key, entry) in used {
        file.seek(SeekFrom::Start(entry.at + ENTRY_DAY as u64))?;
        file.write_all(&today.to_le_bytes())?;
        file.seek(SeekFrom::Start(entry.at + ENTRY_ORDER as u64))?;
        file.write_all(&orders[key].to_le_bytes())?;
    }
    Ok(())
}

/// Cuts `data` into pieces where its content says, so the same bytes are
/// cut the same wherever they start: a rolling hash of the last 64 bytes
/// ends a piece where its low bits are all 0.
fn cut(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let (least, usual, most) = PIECE_LENGTHS;
    let mask = (usual as u64).next_power_of_two() - 1;
    let mut rest = data;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let mut end = rest.len().min(most);
        let mut rolled = 0u64;
        for (at, byte) in rest.iter().enumerate().take(most).skip(least.min(rest.len())) {
            rolled = (rolled << 1).wrapping_add(GEAR[*byte as usize]);
            if rolled & mask == 0 {
                end = at + 1;
                break;
            }
        }
        let (piece, after) = rest.split_at(end);
        rest = after;
        Some(piece)
    })
}

/// A random number for each byte, for [`cut`]'s rolling hash.
const GEAR: [u64; 256] = {
    let mut gear = [0; 256];
    let mut at = 0;
    while at < 256 {
        gear[at] = scramble((at as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        at += 1;
    }
    gear
};

/// A 128-bit hash of `bytes`: two 64-bit hashes, each of every word
/// scrambled its own way. Pieces that hash the same are taken as the same.
fn piece_hash(bytes: &[u8]) -> u128 {
    let (mut low, mut high) = (0x243f_6a88_85a3_08d3u64 ^ bytes.len() as u64, 0x1319_8a2e_0370_7344u64);
    for chunk in bytes.chunks(8) {
        let mut word = [0; 8];
        word[..chunk.len()].copy_from_slice(chunk);
        let word = u64::from_le_bytes(word);
        low = scramble(low ^ word).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        high = scramble(high.rotate_left(23) ^ word ^ 0xa409_3822_299f_31d0).wrapping_add(low);
    }
    u128::from(scramble(low)) | u128::from(scramble(high ^ low.rotate_left(32))) << 64
}

/// Spreads every bit of `value` over all of them.
const fn scramble(value: u64) -> u64 {
    let value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

/// Reads `data.len()` bytes of `file` from `at`.
fn read_at(file: &File, at: u64, data: &mut [u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    return std::os::unix::fs::FileExt::read_exact_at(file, data, at);
    #[cfg(windows)]
    {
        let mut done = 0;
        while done < data.len() {
            match std::os::windows::fs::FileExt::seek_read(file, &mut data[done..], at + done as u64)? {
                0 => return Err(std::io::ErrorKind::UnexpectedEof.into()),
                read => done += read,
            }
        }
        Ok(())
    }
}

/// Days since 1970.
fn today() -> u32 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    (since.as_secs() / (24 * 60 * 60)) as u32
}

/// Waits until no other renderer holds the lock file at `path`, and holds
/// it; `None` when there is no lock to be had.
fn lock(path: &Path) -> Option<File> {
    let folder = path.parent()?;
    std::fs::create_dir_all(folder).ok()?;
    let file = File::options().create(true).truncate(false).write(true).open(path).ok()?;
    file.lock().ok()?;
    Some(file)
}

/// Where the files are kept; `None` when caching is turned off.
fn folder() -> Option<PathBuf> {
    match std::env::var_os("VOXEAR_PIPELINE_CACHE") {
        Some(set) if set == "0" || set == "off" => return None,
        Some(set) if !set.is_empty() => return Some(PathBuf::from(set)),
        _ => {}
    }
    // A build from source keeps them in the `target` folder its build is in, shared by the build folders there.
    let build = Path::new(env!("OUT_DIR"));
    if build.is_dir() {
        let shared = build.ancestors().find(|folder| folder.file_name().is_some_and(|name| name == "target"));
        return Some(shared.unwrap_or(build).join("pipelines"));
    }
    if cfg!(windows) {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from)?;
        return Some(local.join("Voxear").join("Pipelines"));
    }
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
    Some(cache.join("voxear").join("pipelines"))
}

/// Lets go of the files used longest ago past the `kept` most recent, any
/// not used for [`UNUSED_FOR`], and any left half written, or laid out as
/// older builds wrote them, not used for a day.
fn tidy(folder: &Path, kept_files: usize) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let now = SystemTime::now();
    let mut kept: Vec<(SystemTime, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(modified) = entry.metadata().and_then(|metadata| metadata.modified()) else { continue };
        let age = now.duration_since(modified).unwrap_or_default();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let day = Duration::from_secs(24 * 60 * 60);
        if path.extension().is_some_and(|extension| extension == EXTENSION) {
            let mut magic = [0; MAGIC.len()];
            let ours = File::open(&path).and_then(|mut file| file.read_exact(&mut magic)).is_ok() && &magic == MAGIC;
            match (ours, age) {
                (true, age) if age <= UNUSED_FOR => kept.push((modified, path)),
                // Laid out as older builds wrote them: they held every pipeline the driver had, and grew with each.
                (false, age) if age <= day => {}
                _ => drop(std::fs::remove_file(&path)),
            }
        } else if path.extension().is_some_and(|extension| extension == "lock") && age > UNUSED_FOR {
            let _ = std::fs::remove_file(&path);
        } else if name.contains(&format!(".{EXTENSION}.")) && age > day {
            // Part written by a program stopped while it wrote.
            let _ = std::fs::remove_file(&path);
        }
    }
    kept.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, path) in kept.into_iter().skip(kept_files) {
        let _ = std::fs::remove_file(path);
    }
}

/// A 64-bit FNV-1a hash: quick, and the same on every run and machine.
pub(crate) fn fnv(bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes.into_iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("voxear-pipeline-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn kept(path: &Path) -> Kept {
        holding(path, HELD_AT_MOST)
    }

    /// What a renderer makes its pipelines through, the file holding `most` bytes.
    fn holding(path: &Path, most: u64) -> Kept {
        let state = Mutex::new(State { read: Index::read(path), ..State::default() });
        Kept { path: path.to_path_buf(), most, making: path.with_extension("making"), turn: Mutex::default(), state }
    }

    /// Makes the pipelines of `keys`, in order, as a renderer does: taken from the file, or compiled and kept, each
    /// 100 KB that no other shares. Then saves them. How many it compiled.
    fn run(kept: Kept, keys: std::ops::RangeInclusive<u64>) -> usize {
        for key in keys {
            match kept.find(key).or_else(|| kept.wait_to_compile().then(|| kept.find(key)).flatten()) {
                Some(_) => kept.used(key),
                None => kept.keep(key, (0..12_500).flat_map(|at| scramble(key << 32 | at).to_le_bytes()).collect()),
            }
        }
        let compiled = kept.state.lock().unwrap().counts.1;
        save(kept);
        compiled
    }

    /// The keys of the pipelines a file holds.
    fn held(path: &Path) -> Vec<u64> {
        let mut keys: Vec<u64> = Index::read(path).entries.keys().copied().collect();
        keys.sort();
        keys
    }

    /// Room for ten of the pipelines [`run`] makes.
    const TEN: u64 = 1_000_000;

    /// Saves what `kept` made and used, as a renderer does.
    fn save(kept: Kept) {
        PipelineCacheFile { kept: Arc::new(kept) }.save();
    }

    #[test]
    fn a_folder_keeps_the_files_used_last_and_none_long_unused() {
        let folder = folder("tidy");
        let day = Duration::from_secs(24 * 60 * 60);
        let now = SystemTime::now();
        let made = |name: &str, ago: Duration, data: &[u8]| {
            let path = folder.join(name);
            std::fs::write(&path, data).unwrap();
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(now - ago).unwrap();
        };
        for (at, name) in ["a", "b", "c", "d", "e"].into_iter().enumerate() {
            made(&format!("{name}.{EXTENSION}"), day * at as u32, MAGIC);
        }
        made(&format!("old.{EXTENSION}"), day * 40, MAGIC);
        made(&format!("a.{EXTENSION}.4242"), day * 2, b"part");
        made(&format!("b.{EXTENSION}.4243"), Duration::from_secs(60), b"part");
        made(&format!("older-layout.{EXTENSION}"), day * 2, b"every pipeline");
        made(&format!("older-layout-in-use.{EXTENSION}"), Duration::from_secs(60), b"every pipeline");
        tidy(&folder, KEPT);
        let mut left: Vec<String> =
            std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        std::fs::remove_dir_all(&folder).unwrap();
        let expected = [
            "a.pipelines",
            "b.pipelines",
            "b.pipelines.4243",
            "c.pipelines",
            "d.pipelines",
            "older-layout-in-use.pipelines",
        ];
        assert_eq!(left, expected, "the four used last, a file being written now and one an older build uses");
    }

    #[test]
    fn pipelines_are_found_after_a_save_and_the_file_is_written_whole() {
        let folder = folder("write");
        let path = folder.join(format!("x.{EXTENSION}"));
        let first = kept(&path);
        assert_eq!(first.find(1), None, "nothing kept yet");
        first.keep(1, b"one".to_vec());
        first.keep(2, b"two, longer".to_vec());
        assert_eq!(first.find(1).as_deref(), Some(&b"one"[..]), "found before it is written");
        save(first);

        let second = kept(&path);
        assert_eq!(second.find(2).as_deref(), Some(&b"two, longer"[..]));
        second.used(1);
        second.keep(3, b"three".to_vec());
        save(second);

        let third = kept(&path);
        let found: Vec<_> = (1..=3).map(|key| third.find(key)).collect();
        let files = std::fs::read_dir(&folder).unwrap().count();
        std::fs::remove_dir_all(&folder).unwrap();
        let expected = [Some(b"one".to_vec()), Some(b"two, longer".to_vec()), Some(b"three".to_vec())];
        assert_eq!(found, expected);
        assert_eq!(files, 2, "the file and its lock, with no part-written file left over");
    }

    #[test]
    fn what_pipelines_share_is_kept_once() {
        let folder = folder("share");
        let path = folder.join(format!("x.{EXTENSION}"));
        let shared: Vec<u8> = (0..1_000_000u64).map(|at| scramble(at) as u8).collect();
        let one = [b"the first's own".as_slice(), &shared].concat();
        let two = [b"the second's own, of another length".as_slice(), &shared, b"and an end"].concat();
        let first = kept(&path);
        first.keep(1, one.clone());
        first.keep(2, two.clone());
        save(first);
        let size = path.metadata().unwrap().len();
        let second = kept(&path);
        let found = (second.find(1), second.find(2));
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(found, (Some(one), Some(two)), "each put together whole");
        assert!(size < 1_300_000, "what both hold kept once: {size} bytes for two of a million each");
    }

    #[test]
    fn pipelines_long_unused_are_let_go() {
        let folder = folder("trim");
        let path = folder.join(format!("x.{EXTENSION}"));
        let first = kept(&path);
        first.keep(1, b"old".to_vec());
        first.keep(2, b"used".to_vec());
        save(first);
        // Made as though written three weeks ago.
        let mut aged = Index::read(&path);
        aged.entries.values_mut().for_each(|entry| entry.day -= 21);
        assert!(write_merged(&path, &aged, (&HashMap::new(), &[2]), HELD_AT_MOST).unwrap());
        drop(aged);

        let keys = held(&path);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(keys, [2], "the one used now is kept, the one unused for three weeks let go");
    }

    #[test]
    fn a_full_file_keeps_the_pipelines_made_last() {
        let folder = folder("full");
        let path = folder.join(format!("x.{EXTENSION}"));
        // All on one day, the later ones with the higher keys, then with the lower.
        run(holding(&path, TEN), 101..=108);
        let made_after = run(holding(&path, TEN), 201..=206);
        let after = held(&path);
        let made_again = run(holding(&path, TEN), 201..=206);
        run(holding(&path, TEN), 1..=6);
        let last = held(&path);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!((made_after, made_again), (6, 0), "compiled once, and found by the next to need them");
        assert_eq!(after, [105, 106, 107, 108, 201, 202, 203, 204, 205, 206], "those made first let go");
        assert_eq!(last, [1, 2, 3, 4, 5, 6, 203, 204, 205, 206]);
    }

    #[test]
    fn a_full_file_keeps_what_is_still_used_over_what_was_made_later() {
        let folder = folder("still-used");
        let path = folder.join(format!("x.{EXTENSION}"));
        run(holding(&path, TEN), 1..=5);
        run(holding(&path, TEN), 11..=15);
        let written = |path: &Path| std::fs::read(path).unwrap();
        let before = written(&path);
        // Found, not made: only when they were used is marked, in the file as it is.
        let compiled = run(holding(&path, TEN), 1..=5);
        let marked = written(&path);
        run(holding(&path, TEN), 1..=5);
        let marked_again = written(&path);
        run(holding(&path, TEN), 21..=23);
        let keys = held(&path);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(compiled, 0);
        assert!(before != marked && before.len() == marked.len(), "marked in place");
        assert!(marked == marked_again, "nothing to write when they were the last used already");
        assert_eq!(keys, [1, 2, 3, 4, 5, 14, 15, 21, 22, 23]);
    }

    #[test]
    fn renderers_starting_together_compile_each_pipeline_once() {
        let folder = folder("together");
        let path = folder.join(format!("x.{EXTENSION}"));
        // Both opened before either has compiled, as tests starting together are.
        let (first, second) = (kept(&path), kept(&path));
        assert!(first.wait_to_compile(), "its turn, with nothing to wait for");
        let (done, waiting) = std::sync::mpsc::channel();
        let running = std::thread::spawn(move || done.send(run(second, 1..=5)));
        let early = waiting.recv_timeout(Duration::from_millis(200));
        let compiled = (run(first, 1..=5), waiting.recv());
        running.join().unwrap().unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(early.is_err(), "the second waits for the first");
        assert_eq!(compiled, (5, Ok(0)), "and finds what it kept");
    }

    #[test]
    fn a_renderer_that_has_started_or_failed_keeps_no_other_waiting() {
        let folder = folder("waiting");
        let path = folder.join(format!("x.{EXTENSION}"));
        let failed = PipelineCacheFile { kept: Arc::new(kept(&path)) };
        assert!(failed.kept.wait_to_compile(), "its turn, with nothing to wait for");
        drop(failed);
        let mut started = PipelineCacheFile { kept: Arc::new(kept(&path)) };
        assert!(started.kept.wait_to_compile());
        started.save();
        assert!(!started.kept.wait_to_compile(), "a project's own shaders compile without taking a turn");
        // Would wait for ever if either still had the turn.
        let compiled = run(kept(&path), 1..=2);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(compiled, 2);
    }
}
