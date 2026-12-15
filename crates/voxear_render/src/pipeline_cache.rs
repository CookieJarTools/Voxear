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
//! what is used.
//!
//! The driver's data for one pipeline repeats much of another's: what their
//! stages share, and tables the driver puts in all of it. The data is cut
//! into pieces where its content says, the same wherever it starts, and
//! each piece is kept once, however many pipelines hold it.
//!
//! While the file holds no pipelines from a set of shaders yet, the first
//! renderer to need them makes them and the others, in this program or
//! another, wait for it to write them: tests starting together then compile
//! them once, not each.

use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{BufWriter, Read, Write},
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
/// How much a file holds at most: about two sets of the engine's shaders.
const HELD_AT_MOST: u64 = 1 << 30;
/// How many shader sets a file remembers having made.
const SETS_KEPT: usize = 32;
const EXTENSION: &str = "pipelines";
/// What a file begins with, and the version of how it is laid out.
const MAGIC: &[u8; 8] = b"VOXPIPE2";
/// The magic, and how many shader sets, pieces, pipelines and pieces of pipelines there are.
const HEAD: usize = 24;
/// A piece's hash, length and where it is.
const PIECE: usize = 32;
/// A pipeline's key, a hash of its data, the day it was last used, and where its pieces are listed.
const ENTRY: usize = 32;
/// The least, usual and most length of a piece.
const PIECE_LENGTHS: (usize, usize, usize) = (8 << 10, 32 << 10, 128 << 10);

/// A [`PipelineCacheFile`] that threads making pipelines save to.
pub(crate) type SharedCacheFile = std::sync::Arc<std::sync::Mutex<PipelineCacheFile>>;

/// The file a renderer's pipelines are kept in.
pub(crate) struct PipelineCacheFile {
    kept: Arc<Kept>,
    /// The fingerprint of the renderer's shaders.
    set: u64,
    /// Held while this renderer makes the pipelines no file had yet, so
    /// others wait to read them in place of making them too.
    making: Option<File>,
}

/// The pipelines in a file, and those compiled since it was read: what the
/// GPU makes its pipelines through.
struct Kept {
    path: PathBuf,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    read: Index,
    /// Compiled since the file was read, not written yet.
    made: HashMap<u64, Arc<Vec<u8>>>,
    /// Found in the file and used since it was written.
    used: HashSet<u64>,
    /// Pipelines found, and compiled, since the renderer started.
    counts: (usize, usize),
}

/// A file's index, and the file open to read pipelines from.
#[derive(Default)]
struct Index {
    file: Option<Arc<File>>,
    sets: Vec<u64>,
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
    /// Days since 1970 when it was last used.
    day: u32,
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
        let set = shaders.fingerprint();
        let mut read = Index::read(&path);
        let mut making = None;
        if !read.sets.contains(&set) {
            // Another renderer may be making them now: wait for it, then read what it kept.
            making = lock(&folder.join(format!("{name:016x}-{set:016x}.lock")));
            read = Index::read(&path);
            if read.sets.contains(&set) {
                making = None;
            }
        }
        if read.file.is_some() {
            // Marked used, so the folder keeps it over files not used lately.
            let _ = File::options().write(true).open(&path).and_then(|f| f.set_modified(SystemTime::now()));
            tracing::debug!("{} pipelines kept in {}", read.entries.len(), path.display());
        }
        let kept = Arc::new(Kept { path, state: Mutex::new(State { read, ..State::default() }) });
        gpu.keep_pipelines_in(kept.clone());
        Some(Self { kept, set, making })
    }

    /// Writes the pipelines compiled since the file was read, and marks
    /// those used as used today, letting go of those long unused.
    pub fn save(&mut self) {
        // Others waiting read the file once this is let go, whether or not it was written.
        let _making = self.making.take();
        let kept = &self.kept;
        // What to write, taken so pipelines can go on being made while it is written.
        let (made, used) = {
            let state = kept.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let (found, compiled) = state.counts;
            tracing::debug!("pipelines: {found} found in {}, {compiled} compiled", kept.path.display());
            (state.made.clone(), state.used.clone())
        };
        // Written by one at a time, from what the file holds now: another program may have written it since.
        let Some(folder) = kept.path.parent() else { return };
        let _writing = lock(&kept.path.with_extension("lock"));
        let on_disk = Index::read(&kept.path);
        let read = match write_merged(&kept.path, &on_disk, (&made, &used), self.set) {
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
        state.used.retain(|key| !used.contains(key));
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
        state.made.insert(key, Arc::new(data));
    }

    fn used(&self, key: u64) {
        let mut state = self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        state.counts.0 += 1;
        state.used.insert(key);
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
        let (set_bytes, rest) = rest.split_at(sets * 8);
        let (piece_bytes, rest) = rest.split_at(pieces * PIECE);
        let (entry_bytes, list_bytes) = rest.split_at(entries * ENTRY);
        let sets = set_bytes.chunks_exact(8).map(|set| long(set, 0)).collect();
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
        for entry in entry_bytes.chunks_exact(ENTRY) {
            let (first, count) = (word(entry, 20), word(entry, 24));
            let pieces = first..first.checked_add(count)?;
            if pieces.end as usize > lists.len() {
                return None;
            }
            read.insert(long(entry, 0), Entry { check: long(entry, 8), day: word(entry, 16), pieces });
        }
        Some(Self { file: Some(Arc::new(file)), sets, pieces, entries: read, lists })
    }
}

/// Writes the file at `path` again, when anything has changed: with what
/// `on_disk` holds, and the pipelines made and used since it was read.
/// Whether it was written.
fn write_merged(
    path: &Path,
    on_disk: &Index,
    (made, used): (&HashMap<u64, Arc<Vec<u8>>>, &HashSet<u64>),
    set: u64,
) -> std::io::Result<bool> {
    let today = today();
    let used_today = |key: &u64| used.contains(key) || made.contains_key(key);
    let stale = |day: u32| today.saturating_sub(day) > PIPELINE_UNUSED_DAYS;
    let changed = !made.is_empty()
        || !on_disk.sets.contains(&set)
        || on_disk.entries.iter().any(|(key, entry)| (used_today(key) && entry.day < today) || stale(entry.day));
    if !changed {
        return Ok(false);
    }
    // Each pipeline kept, with the day it was last used and its pieces: from the file, or cut from what was made.
    enum From<'a> {
        Disk(u32),
        Made(&'a [u8]),
    }
    let mut kept: Vec<(u64, u32, u64, Vec<(u128, From)>)> = Vec::new();
    for (key, entry) in &on_disk.entries {
        let day = if used_today(key) { today } else { entry.day };
        if !made.contains_key(key) && !stale(day) {
            let list = &on_disk.lists[entry.pieces.start as usize..entry.pieces.end as usize];
            let pieces = list.iter().map(|at| (on_disk.pieces[*at as usize].hash, From::Disk(*at))).collect();
            kept.push((*key, day, entry.check, pieces));
        }
    }
    for (key, data) in made {
        let pieces = cut(data).map(|piece| (piece_hash(piece), From::Made(piece))).collect();
        kept.push((*key, today, piece_hash(data) as u64, pieces));
    }
    // Newest first, so those used longest ago are let go past the most a file holds.
    kept.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let length = |from: &From| match from {
        From::Disk(at) => on_disk.pieces[*at as usize].len as usize,
        From::Made(data) => data.len(),
    };
    let mut numbered: HashMap<u128, u32> = HashMap::new();
    let mut pieces: Vec<(u128, &From)> = Vec::new();
    let mut lists: Vec<u32> = Vec::new();
    let mut entries: Vec<(u64, u64, u32, Range<u32>)> = Vec::new();
    let mut held = 0u64;
    for (key, day, check, list) in &kept {
        let new: HashMap<u128, &From> =
            list.iter().filter(|(hash, _)| !numbered.contains_key(hash)).map(|(hash, from)| (*hash, from)).collect();
        let adds: u64 = new.values().map(|from| length(from) as u64).sum();
        if held + adds > HELD_AT_MOST {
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
        entries.push((*key, *check, *day, first..lists.len() as u32));
    }
    let mut sets = vec![set];
    sets.extend(on_disk.sets.iter().filter(|other| **other != set).take(SETS_KEPT - 1));

    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // To a file of its own first, then put in its place, so another program reading it never finds half of it.
    let partial = path.with_extension(format!("{EXTENSION}.{}", std::process::id()));
    let written = (|| {
        let mut out = BufWriter::new(File::create(&partial)?);
        out.write_all(MAGIC)?;
        for count in [sets.len(), pieces.len(), entries.len(), lists.len()] {
            out.write_all(&(count as u32).to_le_bytes())?;
        }
        for set in &sets {
            out.write_all(&set.to_le_bytes())?;
        }
        let mut at = (HEAD + sets.len() * 8 + pieces.len() * PIECE + entries.len() * ENTRY + lists.len() * 4) as u64;
        for (hash, from) in &pieces {
            let len = length(from);
            out.write_all(&hash.to_le_bytes())?;
            out.write_all(&(len as u32).to_le_bytes())?;
            out.write_all(&[0; 4])?;
            out.write_all(&at.to_le_bytes())?;
            at += len as u64;
        }
        for (key, check, day, list) in &entries {
            out.write_all(&key.to_le_bytes())?;
            out.write_all(&check.to_le_bytes())?;
            out.write_all(&day.to_le_bytes())?;
            out.write_all(&list.start.to_le_bytes())?;
            out.write_all(&(list.end - list.start).to_le_bytes())?;
            out.write_all(&[0; 4])?;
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
        Kept { path: path.to_path_buf(), state: Mutex::new(State { read: Index::read(path), ..State::default() }) }
    }

    /// Saves what `kept` made and used, as a renderer does.
    fn save(kept: Kept, set: u64) {
        let mut file = PipelineCacheFile { kept: Arc::new(kept), set, making: None };
        file.save();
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
        save(first, 7);

        let second = kept(&path);
        assert_eq!(second.state.lock().unwrap().read.sets, [7], "the set is marked made");
        assert_eq!(second.find(2).as_deref(), Some(&b"two, longer"[..]));
        second.used(1);
        second.keep(3, b"three".to_vec());
        save(second, 8);

        let third = kept(&path);
        let found: Vec<_> = (1..=3).map(|key| third.find(key)).collect();
        let files = std::fs::read_dir(&folder).unwrap().count();
        std::fs::remove_dir_all(&folder).unwrap();
        let expected = [Some(b"one".to_vec()), Some(b"two, longer".to_vec()), Some(b"three".to_vec())];
        assert_eq!(found, expected);
        assert_eq!(third.state.lock().unwrap().read.sets, [8, 7]);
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
        save(first, 7);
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
        save(first, 7);
        // Made as though written three weeks ago.
        let mut aged = Index::read(&path);
        aged.entries.values_mut().for_each(|entry| entry.day -= 21);
        let mut now = State::default();
        now.used.insert(2);
        assert!(write_merged(&path, &aged, (&now.made, &now.used), 7).unwrap());
        drop(aged);

        let read = Index::read(&path);
        let mut keys: Vec<_> = read.entries.keys().copied().collect();
        keys.sort();
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(keys, [2], "the one used now is kept, the one unused for three weeks let go");
    }
}
