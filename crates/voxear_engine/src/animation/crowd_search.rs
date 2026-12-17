//! Motion matching's search for crowds, on the GPU. A Motion Matcher
//! searches its database of clips' frames ten times a second, or a third as
//! often in the middle of a crowd; with hundreds of them, their searches
//! are asked together of the GPU in one dispatch at the end of the frame
//! (see `voxear_render::Renderer::search_motion`), each database uploaded
//! once, and each answer is taken at the start of the next frame and
//! weighed into its clips as the CPU's search would be.
//!
//! The easy way is to do nothing: a Motion Matcher's [`SearchOn::Auto`]
//! searches on the GPU out of the crowd's near tier, and near too once
//! [`CROWD`] or more Motion Matchers play, wherever there is a GPU; on its
//! own, or with no GPU, as headless, on the CPU. The full way is
//! [`SearchOn::Cpu`] or [`SearchOn::Gpu`] on each one. A character's first
//! search, and one as its legs change way, are always on the CPU, at once,
//! so it never waits a frame with nothing to play.

use std::collections::HashMap;
use std::sync::{Arc, Weak};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use voxear_ecs::{Entity, World};
use voxear_render::{MOTION_FEATURES, MotionQuery, MotionRun, Renderer, UNMATCHED};

use super::motion_database::{FEATURES, MotionDatabase};
use crate::crowds::CrowdTier;

/// How many Motion Matchers must play for those near to search on the GPU
/// too, by [`SearchOn::Auto`].
pub const CROWD: usize = 64;
/// How many frames a search asked of the GPU is waited for before it is
/// given up and asked again.
const PATIENCE: u32 = 8;

const _: () = assert!(FEATURES == MOTION_FEATURES, "the GPU's search reads the databases' features as they are");

/// Where a Motion Matcher searches its clips.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SearchOn {
    /// On the GPU out of the near tier, and near once [`CROWD`] or more
    /// Motion Matchers play; on the CPU otherwise, or with no GPU.
    #[default]
    Auto,
    /// Always on the CPU, at once.
    Cpu,
    /// On the GPU wherever there is one, answered a frame later.
    Gpu,
}

impl SearchOn {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Cpu, Self::Gpu];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Cpu => "CPU",
            Self::Gpu => "GPU",
        }
    }

    /// Whether a Motion Matcher searching so, in `tier`, among `playing`
    /// Motion Matchers, searches on the GPU, where there is one.
    pub fn wants_gpu(self, tier: CrowdTier, playing: usize) -> bool {
        match self {
            Self::Auto => tier != CrowdTier::Near || playing >= CROWD,
            Self::Cpu => false,
            Self::Gpu => true,
        }
    }
}

/// A search asked this frame.
struct Asked {
    entity: Entity,
    database: Arc<MotionDatabase>,
    query: [f32; FEATURES],
}

/// A search's answer, waiting for its Motion Matcher's next frame: the best
/// frame's cost of each clip that moves, nearest first, as
/// [`MotionDatabase::search`] gives them.
pub(super) struct Found {
    pub database: Arc<MotionDatabase>,
    pub ranked: Vec<(usize, f32)>,
    /// The frame it came in, counted by [`take`].
    round: u64,
}

/// How the crowd's searches went, for the Inspector, scripts and
/// `vox editor call`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CrowdSearchStats {
    /// Whether a GPU took searches last frame.
    pub gpu: bool,
    /// Whether it searches beside the frames, on a queue for compute alone.
    pub beside: bool,
    /// Searches asked of the GPU last frame, and how many of them the CPU
    /// took instead, as the GPU had no room.
    pub asked: usize,
    pub on_cpu: usize,
    /// Motion databases the GPU holds, and their bytes.
    pub databases: usize,
    pub bytes: u64,
    /// How long the CPU took last frame to ask and take the searches, and
    /// the last search took on the GPU, in milliseconds.
    pub cpu_ms: f32,
    pub gpu_ms: f32,
}

/// The crowd's searches: those asked this frame, those out on the GPU, and
/// the answers waiting for their Motion Matchers.
#[derive(Default)]
pub struct CrowdSearch {
    gpu: bool,
    asked: Vec<Asked>,
    out: HashMap<u64, Vec<(Entity, Arc<MotionDatabase>)>>,
    found: HashMap<Entity, Found>,
    /// The databases the GPU holds, by the key it knows each by.
    databases: Vec<(Weak<MotionDatabase>, u64)>,
    next: u64,
    round: u64,
    stats: CrowdSearchStats,
}

impl CrowdSearch {
    /// Whether a GPU takes searches this frame.
    pub fn gpu(&self) -> bool {
        self.gpu
    }

    pub fn stats(&self) -> CrowdSearchStats {
        self.stats
    }

    /// Asks a search of the GPU, for the end of the frame.
    pub(super) fn ask(&mut self, entity: Entity, database: &Arc<MotionDatabase>, query: [f32; FEATURES]) {
        self.asked.push(Asked { entity, database: database.clone(), query });
    }

    /// The answer waiting for `entity`, once.
    pub(super) fn answer(&mut self, entity: Entity) -> Option<Found> {
        self.found.remove(&entity)
    }
}

/// How the crowd's searches went last frame.
pub fn stats(world: &World) -> CrowdSearchStats {
    world.resource::<CrowdSearch>().map(CrowdSearch::stats).unwrap_or_default()
}

/// What a Motion Matcher's search does this frame: its answer from the GPU,
/// if one came, and whether to ask the GPU for the next.
#[derive(Default)]
pub(super) struct SearchTurn {
    pub on_gpu: bool,
    pub answer: Option<Vec<(usize, f32)>>,
    pub ask: Option<[f32; FEATURES]>,
}

/// Before the frame's Motion Matchers: takes what the GPU found since last
/// frame, each answer kept for its Motion Matcher.
pub fn take(world: &mut World, renderer: Option<&mut Renderer>) {
    let started = Instant::now();
    if world.resource::<CrowdSearch>().is_none() {
        world.insert_resource(CrowdSearch::default());
    }
    let Some(search) = world.resource_mut::<CrowdSearch>() else { return };
    search.gpu = renderer.is_some();
    // Answers no Motion Matcher took last frame are for Objs gone, or searching on the CPU now.
    search.round += 1;
    let round = search.round;
    search.found.retain(|_, found| found.round + 1 >= round);
    let Some(renderer) = renderer else {
        search.out.clear();
        return;
    };
    let found = renderer.motion_found().unwrap_or_else(|error| {
        tracing::warn!("the crowd's search on the GPU failed: {error:#}");
        Vec::new()
    });
    for found in found {
        let Some(batch) = search.out.remove(&found.id) else { continue };
        if let Some(ms) = found.gpu_ms {
            search.stats.gpu_ms = ms;
        }
        for (at, (entity, database)) in batch.into_iter().enumerate() {
            let Some(costs) = found.costs(at) else { continue };
            let ranked = ranked(&database, costs);
            search.found.insert(entity, Found { database, ranked, round });
        }
    }
    search.stats.cpu_ms = started.elapsed().as_secs_f32() * 1000.0;
}

/// After the frame's Motion Matchers: asks the GPU the searches they asked,
/// in one dispatch, uploading the databases it does not hold yet. Where it
/// cannot take them now, the CPU answers them, for the next frame as the
/// GPU would.
pub fn send(world: &mut World, renderer: Option<&mut Renderer>) {
    let started = Instant::now();
    let Some(search) = world.resource_mut::<CrowdSearch>() else { return };
    let asked = std::mem::take(&mut search.asked);
    search.stats.asked = asked.len();
    search.stats.on_cpu = 0;
    let Some(renderer) = renderer else {
        search.stats.cpu_ms += started.elapsed().as_secs_f32() * 1000.0;
        return answer_on_cpu(search, asked);
    };
    // Databases no Motion Set plays any longer are let go.
    search.databases.retain(|(database, key)| {
        let alive = database.strong_count() > 0;
        if !alive {
            renderer.forget_motion_database(*key);
        }
        alive
    });
    let mut queries = Vec::with_capacity(asked.len());
    let mut batch = Vec::with_capacity(asked.len());
    let mut uploaded = true;
    for ask in &asked {
        let known =
            search.databases.iter().find(|(database, _)| Weak::ptr_eq(database, &Arc::downgrade(&ask.database)));
        let key = match known {
            Some(&(_, key)) => key,
            None => {
                search.next += 1;
                let key = search.next;
                let (features, runs) = laid_out(&ask.database);
                if let Err(error) = renderer.add_motion_database(key, &features, &runs) {
                    tracing::warn!("the crowd's search could not take a motion database: {error:#}");
                    uploaded = false;
                    break;
                }
                search.databases.push((Arc::downgrade(&ask.database), key));
                key
            }
        };
        queries.push(MotionQuery { database: key, features: ask.query });
        batch.push((ask.entity, ask.database.clone()));
    }
    search.next += 1;
    let id = search.next;
    let sent = uploaded
        && renderer.search_motion(id, &queries).unwrap_or_else(|error| {
            tracing::warn!("the crowd's search on the GPU failed: {error:#}");
            false
        });
    (search.stats.databases, search.stats.bytes) = renderer.motion_databases_held();
    search.stats.beside = renderer.motion_search_beside();
    search.stats.gpu = true;
    match sent {
        true => {
            search.out.insert(id, batch);
        }
        false => {
            drop(batch);
            answer_on_cpu(search, asked);
        }
    }
    search.stats.cpu_ms += started.elapsed().as_secs_f32() * 1000.0;
}

/// Answers `asked` on the CPU, for the next frame.
fn answer_on_cpu(search: &mut CrowdSearch, asked: Vec<Asked>) {
    search.stats.on_cpu += asked.len();
    for ask in asked {
        let ranked = ask.database.search(&ask.query);
        search.found.insert(ask.entity, Found { database: ask.database, ranked, round: search.round });
    }
}

/// A database's features and runs as the GPU's search reads them.
pub fn laid_out(database: &MotionDatabase) -> (Vec<f32>, Vec<MotionRun>) {
    let frames = database.runs.iter().map(|run| run.start + run.frames).max().unwrap_or(0);
    let features = (0..frames).flat_map(|frame| database.features(frame).iter().copied()).collect();
    let runs = database
        .runs
        .iter()
        .map(|run| MotionRun { start: run.start as u32, frames: run.frames as u32, moves: run.moves() })
        .collect();
    (features, runs)
}

/// The GPU's costs, one for each of `database`'s runs, as the CPU's search
/// gives them: each clip that moves, nearest first.
pub fn ranked(database: &MotionDatabase, costs: &[f32]) -> Vec<(usize, f32)> {
    let mut ranked: Vec<(usize, f32)> = database
        .runs
        .iter()
        .zip(costs)
        .enumerate()
        .filter(|(_, (run, cost))| run.moves() && **cost < UNMATCHED)
        .map(|(index, (_, cost))| (index, *cost))
        .collect();
    ranked.sort_by(|a, b| a.1.total_cmp(&b.1));
    ranked
}

/// The search kept waiting too long for the GPU's answer: given up, so the
/// Motion Matcher asks again.
pub(super) fn given_up(waited: u32) -> bool {
    waited > PATIENCE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_searches_on_the_gpu_out_of_the_near_tier_or_in_a_crowd() {
        assert!(!SearchOn::Auto.wants_gpu(CrowdTier::Near, 1), "one character near searches on the CPU");
        assert!(SearchOn::Auto.wants_gpu(CrowdTier::Near, CROWD), "a crowd near searches on the GPU");
        assert!(SearchOn::Auto.wants_gpu(CrowdTier::Middle, 1));
        assert!(!SearchOn::Cpu.wants_gpu(CrowdTier::Far, 5000));
        assert!(SearchOn::Gpu.wants_gpu(CrowdTier::Near, 1));
    }
}
