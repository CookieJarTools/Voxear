//! Clip files read on threads. A clip file is read whole, every bone
//! sampled at every frame of every clip, which takes up to a couple of
//! seconds for a long clip of a large skeleton: too long for a frame. The
//! clips a level's Objs play are read together as it loads, a thread to a
//! file ([`read_all`]); those scripts ask for as the game plays are read
//! behind it ([`ClipReads`]), while scripts are told they are being found.

use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, Sender, channel},
    },
};

use anyhow::Result;
use voxear_assets::{AssetGuid, AssetReader};
use voxear_render::{BoneRole, CookedModel, ModelAnimation};

use crate::import_cache::{ImportCache, Kept};

/// How many threads read clip files at once.
const THREADS: usize = 4;

/// What a clip file gives: its skeleton, skins and clips, none for a file
/// without any, and its bones' roles.
pub(crate) struct ClipFile {
    pub animation: Option<Arc<ModelAnimation>>,
    pub roles: Arc<[BoneRole]>,
}

/// A file to read: its path, whether it was cooked, and the cache of clip
/// files read before.
#[derive(Clone)]
pub(crate) struct ClipJob {
    pub guid: AssetGuid,
    pub path: String,
    pub cooked: bool,
    pub cache: ImportCache,
}

/// Reads a clip file with `reader`: cooked, kept from when it was read
/// before, or read and kept.
pub(crate) fn read(job: &ClipJob, reader: &mut dyn AssetReader) -> Result<ClipFile> {
    let cooked = |cooked: CookedModel| {
        let animation = cooked.animation().cloned().map(Arc::new);
        ClipFile { animation, roles: cooked.roles().into() }
    };
    if job.cooked {
        return Ok(cooked(CookedModel::from_bytes(&job.path, &reader.read(&job.path)?)?));
    }
    let key = job.cache.key(&job.path, Kept::Clips, &mut |file| reader.read(file));
    if let Some(kept) = key.as_deref().and_then(|key| job.cache.get(key, &job.path)) {
        return Ok(cooked(kept));
    }
    let model = voxear_render::prepare_model(&job.path, &mut |file| reader.read(file))?;
    let file = ClipFile { animation: model.animation().cloned().map(Arc::new), roles: model.roles().into() };
    job.cache.keep(key, Kept::Clips, model);
    Ok(file)
}

/// Reads every file in `jobs` at once, on up to [`THREADS`] threads, each
/// with a reader `reader` makes, and waits for them all.
pub(crate) fn read_all(
    jobs: Vec<ClipJob>,
    mut reader: impl FnMut() -> Box<dyn AssetReader>,
) -> Vec<(ClipJob, Result<ClipFile>)> {
    if jobs.len() <= 1 {
        return jobs.into_iter().map(|job| (job.clone(), read(&job, reader().as_mut()))).collect();
    }
    let readers: Vec<_> = (0..THREADS.min(jobs.len())).map(|_| reader()).collect();
    let queue = Mutex::new(jobs.into_iter().collect::<VecDeque<_>>());
    let read_some = |mut reader: Box<dyn AssetReader>| {
        let mut done = Vec::new();
        while let Some(job) = queue.lock().ok().and_then(|mut queue| queue.pop_front()) {
            let file = read(&job, reader.as_mut());
            done.push((job, file));
        }
        done
    };
    std::thread::scope(|scope| {
        let workers: Vec<_> = readers.into_iter().map(|reader| scope.spawn(|| read_some(reader))).collect();
        workers.into_iter().flat_map(|worker| worker.join().unwrap_or_default()).collect()
    })
}

/// Clip files being read behind the game, each to be taken once read.
pub(crate) struct ClipReads {
    queue: Arc<Mutex<VecDeque<(u64, ClipJob)>>>,
    /// Each file asked for and not yet taken, by the number of its read: a
    /// file forgotten and asked for again is read again, and what the
    /// first read gives is let go.
    pending: HashMap<AssetGuid, u64>,
    next: u64,
    /// Threads reading, and what they read.
    reading: Arc<Mutex<usize>>,
    sender: Sender<(u64, AssetGuid, Result<ClipFile>)>,
    done: Receiver<(u64, AssetGuid, Result<ClipFile>)>,
}

impl Default for ClipReads {
    fn default() -> Self {
        let (sender, done) = channel();
        Self { queue: Arc::default(), pending: HashMap::new(), next: 0, reading: Arc::default(), sender, done }
    }
}

impl ClipReads {
    pub fn is_reading(&self, guid: AssetGuid) -> bool {
        self.pending.contains_key(&guid)
    }

    pub fn any(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Starts reading a file behind the game, with readers `reader` makes.
    pub fn start(&mut self, job: ClipJob, reader: impl FnOnce() -> Box<dyn AssetReader>) {
        if self.pending.contains_key(&job.guid) {
            return;
        }
        self.next += 1;
        self.pending.insert(job.guid, self.next);
        if let Ok(mut queue) = self.queue.lock() {
            queue.push_back((self.next, job));
        }
        let Ok(mut reading) = self.reading.lock() else { return };
        if *reading >= THREADS {
            return;
        }
        let (queue, count, sender, mut reader) =
            (self.queue.clone(), self.reading.clone(), self.sender.clone(), reader());
        let spawned = std::thread::Builder::new().name("Clip reads".into()).spawn(move || {
            voxear_core::profiling::register_thread("Clip Reads");
            loop {
                // Ends with the queue, counted out under the queue's lock, so a job queued meanwhile finds a thread.
                let job = {
                    let Ok(mut queue) = queue.lock() else { return };
                    let job = queue.pop_front();
                    if job.is_none() {
                        *count.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) -= 1;
                    }
                    job
                };
                let Some((number, job)) = job else { return };
                voxear_core::profile_scope!("Clip File");
                let file = read(&job, reader.as_mut());
                if sender.send((number, job.guid, file)).is_err() {
                    return;
                }
            }
        });
        if spawned.is_ok() {
            *reading += 1;
        }
    }

    /// Lets go of a file's read, as after it changed.
    pub fn forget(&mut self, guid: AssetGuid) {
        self.pending.remove(&guid);
        if let Ok(mut queue) = self.queue.lock() {
            queue.retain(|(_, job)| job.guid != guid);
        }
    }

    /// Takes a file's read off the queue when no thread has begun it, to
    /// be read by whoever cannot wait for it.
    pub fn take_unstarted(&mut self, guid: AssetGuid) -> Option<ClipJob> {
        let mut queue = self.queue.lock().ok()?;
        let at = queue.iter().position(|(_, job)| job.guid == guid)?;
        self.pending.remove(&guid);
        queue.remove(at).map(|(_, job)| job)
    }

    /// The files read since last asked, with `wait` until `guid`'s is
    /// among them.
    pub fn finished(&mut self, wait: Option<AssetGuid>) -> Vec<(AssetGuid, Result<ClipFile>)> {
        let mut found = Vec::new();
        let mut waiting = wait.filter(|guid| self.pending.contains_key(guid));
        loop {
            let next = match waiting {
                Some(_) => self.done.recv().ok(),
                None => self.done.try_recv().ok(),
            };
            let Some((number, guid, file)) = next else { break };
            if self.pending.get(&guid) != Some(&number) {
                continue;
            }
            self.pending.remove(&guid);
            if waiting == Some(guid) {
                waiting = None;
            }
            found.push((guid, file));
        }
        found
    }
}
