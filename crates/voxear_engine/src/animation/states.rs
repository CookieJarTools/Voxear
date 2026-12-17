//! A Motion Set's state made to play on a character: its loops and the
//! clip it stands with, each fitted to the character's skeleton, a loop
//! played backwards reversed, and the database a Motion Matcher searches
//! over them. Made once per set, state and character, and again whenever a
//! clip file, its settings or the set change.
//!
//! As the game plays, a state is made on a thread of its own, so that the
//! first zombie of a horde to walk does not stop the game while its walk is
//! fitted and searched; meanwhile it plays the state it was in, or stands at
//! rest. As a level loads, and outside the game, a state is made at once.

use std::sync::{Arc, Mutex, Weak};

use voxear_assets::{ClipImport, ClipMotion};
use voxear_core::profile_scope;
use voxear_ecs::World;
use voxear_render::{Clip, ModelAnimation};

use super::{
    clips::{ClipSource, Clips},
    motion_database::{MotionDatabase, database_for},
    motion_set::MotionSet,
    retarget::{fit, fitted_already, keep_fitted},
};

/// A state ready to play: its clips on the character's skeleton, the
/// database over them, the one it stands with among them, and how long
/// changing into it takes to settle.
pub struct StatePlay {
    pub animation: Arc<ModelAnimation>,
    pub database: Arc<MotionDatabase>,
    pub idle: Option<usize>,
    pub blend: f32,
}

impl StatePlay {
    /// A model's own clips as one state, for a Motion Matcher with no set:
    /// standing with the first loop of them that stands still.
    pub fn own(animation: Arc<ModelAnimation>, database: Arc<MotionDatabase>) -> Self {
        let idle = database.runs.iter().find(|run| run.stands()).map(|run| run.clip);
        Self { animation, database, idle, blend: 0.25 }
    }
}

/// Why a state has no play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unmade {
    /// It is being made behind the game.
    Making,
    /// It has nothing to play: no such state, or none of its clips found.
    Nothing,
}

/// A state being made, or made, by set, state and character.
type Key = (String, usize, Weak<ModelAnimation>);

/// The state a character without a Motion Set plays: its own clips.
const OWN: usize = usize::MAX;

/// Made states, kept while their character's model is.
#[derive(Default)]
struct StatePlays {
    /// The clips' version they were made at.
    version: u64,
    /// Whether states are made behind the game, as it plays.
    behind: bool,
    made: Vec<(Key, Option<Arc<StatePlay>>)>,
    /// States being made behind the game.
    making: Vec<Key>,
    /// States made behind the game, with the clips fitted for them, at the
    /// clips' version they were asked for at.
    done: Arc<Mutex<Vec<Done>>>,
}

struct Done {
    key: Key,
    version: u64,
    play: Option<StatePlay>,
    fitted: Vec<(ClipSource, Arc<Clip>)>,
}

/// Has states made behind the game, as it plays (see `give_clips_behind`),
/// or at once; returns whether they were made behind it.
pub(crate) fn set_states_behind(world: &mut World, behind: bool) -> bool {
    if world.resource::<StatePlays>().is_none() {
        world.insert_resource(StatePlays::default());
    }
    let Some(plays) = world.resource_mut::<StatePlays>() else { return false };
    std::mem::replace(&mut plays.behind, behind)
}

/// State `state` of the set at `reference` made to play on `target`; with
/// no set, the model's own clips.
pub fn state_play(
    world: &mut World,
    reference: &str,
    set: Option<&MotionSet>,
    state: usize,
    target: &Arc<ModelAnimation>,
) -> Result<Arc<StatePlay>, Unmade> {
    let version = world.resource::<Clips>().map_or(0, Clips::version);
    if world.resource::<StatePlays>().is_none() {
        world.insert_resource(StatePlays::default());
    }
    take_done(world, version);
    let plays = world.resource_mut::<StatePlays>().ok_or(Unmade::Nothing)?;
    let state = if set.is_some() { state } else { OWN };
    let key = (reference.to_string(), state, Arc::downgrade(target));
    let same = |other: &Key| other.0 == key.0 && other.1 == key.1 && Weak::ptr_eq(&other.2, &key.2);
    if let Some((_, play)) = plays.made.iter().find(|(made, _)| same(made)) {
        return play.clone().ok_or(Unmade::Nothing);
    }
    if plays.making.iter().any(same) {
        return Err(Unmade::Making);
    }
    let Some(set) = set else {
        // Kept like a made state, so a character without a set does not
        // start over on a new play every frame.
        let database = database_for(world, target).ok_or(Unmade::Nothing)?;
        let play = Arc::new(StatePlay::own(target.clone(), database));
        let plays = world.resource_mut::<StatePlays>().ok_or(Unmade::Nothing)?;
        plays.made.push((key, Some(play.clone())));
        return Ok(play);
    };
    let behind = plays.behind;
    let job = gather(world, set, state, target).ok_or(Unmade::Nothing)?;
    if behind {
        start(world, key, version, job);
        return Err(Unmade::Making);
    }
    let (play, fitted) = {
        profile_scope!("Make State");
        build(job, target)
    };
    for (source, clip) in fitted {
        keep_fitted(world, &source, target, clip);
    }
    let play = play.map(Arc::new);
    let plays = world.resource_mut::<StatePlays>().ok_or(Unmade::Nothing)?;
    plays.made.push((key, play.clone()));
    play.ok_or(Unmade::Nothing)
}

/// Keeps the states made behind the game since last asked, at the clips'
/// version `version`, and lets go of those made for a version gone or a
/// character no more.
fn take_done(world: &mut World, version: u64) {
    let Some(plays) = world.resource_mut::<StatePlays>() else { return };
    if plays.version != version {
        plays.made.clear();
        plays.making.clear();
        plays.version = version;
    }
    plays.made.retain(|(key, _)| key.2.strong_count() > 0);
    let done = std::mem::take(&mut *plays.done.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
    let mut fitted = Vec::new();
    for done in done {
        let at = plays.making.iter().position(|key| {
            key.0 == done.key.0 && key.1 == done.key.1 && Weak::ptr_eq(&key.2, &done.key.2)
        });
        let Some(at) = at.filter(|_| done.version == version) else { continue };
        plays.making.swap_remove(at);
        let Some(target) = done.key.2.upgrade() else { continue };
        plays.made.push((done.key, done.play.map(Arc::new)));
        fitted.extend(done.fitted.into_iter().map(|(source, clip)| (source, target.clone(), clip)));
    }
    for (source, target, clip) in fitted {
        keep_fitted(world, &source, &target, clip);
    }
}

/// A state's clips, as the character's skeleton is to play them, with
/// those already fitted to it.
struct Job {
    entries: Vec<Entry>,
    idle: Option<Entry>,
    blend: f32,
}

struct Entry {
    source: ClipSource,
    fitted: Option<Arc<Clip>>,
    backwards: bool,
}

/// What making state `state` of `set` on `target` takes from the world.
fn gather(world: &World, set: &MotionSet, state: usize, target: &Arc<ModelAnimation>) -> Option<Job> {
    let state = set.states.get(state)?;
    let clips = world.resource::<Clips>();
    let entry = |reference: &str, backwards: bool| {
        let source = clips.and_then(|clips| clips.get(reference)).cloned()?;
        let fitted = fitted_already(world, &source, target);
        Some(Entry { source, fitted, backwards })
    };
    let entries = state.clips.iter().filter_map(|clip| entry(&clip.clip, clip.backwards)).collect();
    Some(Job { entries, idle: entry(&state.idle, false), blend: state.blend })
}

/// Starts making a state on a thread of its own.
fn start(world: &mut World, key: Key, version: u64, job: Job) {
    let Some(plays) = world.resource_mut::<StatePlays>() else { return };
    let Some(target) = key.2.upgrade() else { return };
    let done = plays.done.clone();
    plays.making.push(key.clone());
    let spawned = std::thread::Builder::new().name("Motion States".into()).spawn(move || {
        voxear_core::profiling::register_thread("Motion States");
        let (play, fitted) = {
            profile_scope!("Make State");
            build(job, &target)
        };
        let made = Done { key, version, play, fitted };
        done.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(made);
    });
    if spawned.is_err() {
        tracing::warn!("A Motion Matcher's state could not be made: no thread to make it on");
    }
}

/// Fits a state's clips to `target` and builds the database over them;
/// returns it with the clips it fitted anew.
fn build(job: Job, target: &Arc<ModelAnimation>) -> (Option<StatePlay>, Vec<(ClipSource, Arc<Clip>)>) {
    let mut made = Vec::new();
    let mut fitted = |entry: &Entry| match &entry.fitted {
        Some(clip) => clip.clone(),
        None => {
            let clip = Arc::new(fit(&entry.source, target));
            made.push((entry.source.clone(), clip.clone()));
            clip
        }
    };
    let mut clips: Vec<Clip> = Vec::new();
    let mut settings: Vec<ClipImport> = Vec::new();
    for entry in &job.entries {
        let clip = fitted(entry);
        let mut setting = entry.source.settings;
        clips.push(match entry.backwards {
            true => {
                // Backwards, a clip set to move goes the other way.
                if setting.motion == ClipMotion::Set {
                    setting.direction += 180.0;
                }
                reversed(&clip)
            }
            false => (*clip).clone(),
        });
        settings.push(setting);
    }
    let idle = job.idle.as_ref().map(|entry| {
        clips.push((*fitted(entry)).clone());
        settings.push(entry.source.settings);
        clips.len() - 1
    });
    let animation = Arc::new(ModelAnimation { skeleton: target.skeleton.clone(), skins: Vec::new(), clips });
    let Some(database) = MotionDatabase::build(&animation, &settings).map(Arc::new) else { return (None, made) };
    let idle = idle.or_else(|| database.runs.iter().find(|run| run.stands()).map(|run| run.clip));
    (Some(StatePlay { animation, database, idle, blend: job.blend }), made)
}

/// A clip played from its end to its start.
fn reversed(clip: &Clip) -> Clip {
    let bones = clip.poses.len() / clip.frames.max(1);
    let poses = (0..clip.frames).rev().flat_map(|frame| clip.frame(frame).iter().copied()).collect();
    debug_assert_eq!(bones * clip.frames, clip.poses.len());
    let glow = clip.glow.iter().rev().copied().collect();
    let backwards = |curve: &voxear_render::ShapeCurve| voxear_render::ShapeCurve {
        name: curve.name.clone(),
        weights: curve.weights.iter().rev().copied().collect(),
    };
    let shapes = clip.shapes.iter().map(backwards).collect();
    Clip { name: format!("{} (backwards)", clip.name), frames: clip.frames, poses, glow, shapes }
}
