//! Clips as assets: a clip is a part of the model file that holds it,
//! referenced as `Models/Walks.glb#clip:Walk_Loop`, as meshes and materials
//! are. The world's Animators name the clips they play, and its Motion
//! Matchers the Motion Sets they play, Animation Graphs the clips of their
//! states, and gun actions the clips they are
//! based on; before each tick the game resolves
//! those it has not yet (`give_clips`), and the animation code reads them
//! from [`Clips`], made to fit each character's own skeleton by
//! [`retarget`](super::retarget).

use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
};

use voxear_assets::ClipImport;
use voxear_ecs::World;
use voxear_render::{Clip, ModelAnimation};

use super::{AnimationGraph, Animator, MotionMatcher, MotionSet};
use crate::content::Content;

/// What a clip reference's part starts with.
pub const CLIP_PART: &str = "clip:";

/// A clip, from whichever model file holds it, and how its settings there
/// say it moves and loops.
#[derive(Clone)]
pub struct ClipSource {
    /// The file's skeleton, skins and clips.
    pub animation: Arc<ModelAnimation>,
    pub index: usize,
    pub settings: ClipImport,
}

impl ClipSource {
    pub fn clip(&self) -> &Clip {
        &self.animation.clips[self.index]
    }
}

/// Every clip the world's Objs play, by reference, as the game resolved
/// them; none for one that could not be, as a file without that clip.
#[derive(Default)]
pub struct Clips {
    /// The content's clips' version these were resolved at: when a file or
    /// its clip settings change, they are resolved again.
    version: u64,
    found: HashMap<String, Option<ClipSource>>,
    /// Motion Sets, by reference.
    sets: HashMap<String, Option<Arc<MotionSet>>>,
    /// Animation Graphs, by reference.
    graphs: HashMap<String, Option<Arc<AnimationGraph>>>,
}

impl Clips {
    pub fn get(&self, reference: &str) -> Option<&ClipSource> {
        self.found.get(reference)?.as_ref()
    }

    /// Whether a clip by this reference has been looked for, found or not.
    pub fn tried(&self, reference: &str) -> bool {
        self.found.contains_key(reference)
    }

    pub fn set(&self, reference: &str) -> Option<&Arc<MotionSet>> {
        self.sets.get(reference)?.as_ref()
    }

    pub fn graph(&self, reference: &str) -> Option<&Arc<AnimationGraph>> {
        if reference.is_empty() {
            return None;
        }
        self.graphs.get(reference)?.as_ref()
    }

    /// Gives a graph by a reference without a file, as tests do with
    /// graphs they make: it stays until the content's clips change.
    pub fn put_graph(&mut self, reference: &str, graph: AnimationGraph) {
        self.graphs.insert(reference.to_string(), Some(Arc::new(graph)));
    }

    /// Gives a clip by a reference without a file, as tests do with clips
    /// they make: it stays until the content's clips change.
    pub fn put(&mut self, reference: &str, source: ClipSource) {
        self.found.insert(reference.to_string(), Some(source));
    }

    /// Goes up as the content's clips' version does: what is made from
    /// clips is made again when it changes.
    pub fn version(&self) -> u64 {
        self.version
    }
}

/// Whether a clip scripts asked about before it was found has been looked
/// for since, found or not, as each tick does in the editor too: so what
/// read it while it was being found, as a drawer's `ClipFrame`, can read it
/// again. Each such clip says so once.
pub fn clips_found_for_scripts(world: &mut World) -> bool {
    let Some(waiting) = world.resource::<super::pose_ops::WaitingClips>() else { return false };
    let clips = world.resource::<Clips>();
    let looked: Vec<String> = waiting.0.iter().filter(|r| clips.is_some_and(|c| c.tried(r))).cloned().collect();
    let Some(waiting) = world.resource_mut::<super::pose_ops::WaitingClips>() else { return false };
    for reference in &looked {
        waiting.0.remove(reference);
    }
    !looked.is_empty()
}

/// Resolves the clips and Motion Sets the world's Objs play that it has
/// not yet, and every one again after a clip file, its settings or a set
/// changed. The files of those the world's Objs play are read together,
/// on threads, and waited for, as a level does as it loads; those scripts
/// ask for are read behind the game, and scripts told they are being found
/// meanwhile.
pub fn give_clips(world: &mut World, content: &mut Content) {
    give(world, content, true);
    super::motion_matching::make_states_now(world);
}

/// As [`give_clips`], without waiting for files as the game plays: those
/// not read yet are read behind the game, and an Obj made from a prefab
/// whose clips were never read stands at rest until they are, rather than
/// the game stopping while dozens of files are read. A Motion Set is given
/// once all its clips are, so its states are made from every clip of them;
/// from then on, a Motion Matcher's state is made behind the game too.
pub fn give_clips_behind(world: &mut World, content: &mut Content) {
    give(world, content, false);
    super::states::set_states_behind(world, true);
}

fn give(world: &mut World, content: &mut Content, wait: bool) {
    // Each clip and set once, however many Objs play it: a crowd plays the same few.
    let (mut wanted, sets, graphs) = {
        let clips: BTreeSet<&str> =
            world.query_ref::<&Animator>().into_iter().map(|animator| animator.clip.as_str()).collect();
        let graphs: BTreeSet<&str> =
            world.query_ref::<&Animator>().into_iter().map(|animator| animator.graph.as_str()).collect();
        let sets: BTreeSet<&str> =
            world.query_ref::<&MotionMatcher>().into_iter().map(|matcher| matcher.motion_set.as_str()).collect();
        let owned = |names: BTreeSet<&str>| -> Vec<String> {
            names.into_iter().filter(|name| !name.is_empty()).map(str::to_string).collect()
        };
        (owned(clips), owned(sets), owned(graphs))
    };
    wanted.extend(crate::guns::handling::clips_wanted(world));
    let asked: Vec<String> = world
        .resource::<super::pose_ops::ScriptClips>()
        .map(|asked| asked.0.iter().cloned().collect())
        .unwrap_or_default();
    if world.resource::<Clips>().is_none() {
        world.insert_resource(Clips::default());
    }
    let Some(clips) = world.resource_mut::<Clips>() else { return };
    if clips.version != content.clips_version() {
        clips.found.clear();
        clips.sets.clear();
        clips.graphs.clear();
        clips.version = content.clips_version();
    }
    let mut ungraphed = Vec::new();
    for reference in graphs {
        let graph = match clips.graphs.get(&reference) {
            Some(graph) => graph.clone(),
            None => {
                let guid = content.parse(&reference).ok().and_then(|parsed| parsed.guid());
                let graph = guid.and_then(|guid| content.animation_graph(guid));
                ungraphed.push((reference, graph.clone()));
                graph
            }
        };
        let unfound = graph.iter().flat_map(|graph| graph.clips()).filter(|clip| !clips.found.contains_key(*clip));
        wanted.extend(unfound.map(str::to_string));
    }
    let mut unset = Vec::new();
    for reference in sets {
        let set = match clips.sets.get(&reference) {
            Some(set) => set.clone(),
            None => {
                let guid = content.parse(&reference).ok().and_then(|parsed| parsed.guid());
                let set = guid.and_then(|guid| content.motion_set(guid));
                unset.push((reference, set.clone()));
                set
            }
        };
        let unfound = set.iter().flat_map(|set| set.clips()).filter(|clip| !clips.found.contains_key(*clip));
        wanted.extend(unfound.map(str::to_string));
    }
    wanted.retain(|reference| !clips.found.contains_key(reference));
    if wait {
        let files: Vec<_> = wanted
            .iter()
            .filter_map(|reference| content.parse(reference).ok().and_then(|parsed| parsed.guid()))
            .collect();
        content.read_clip_files(&files);
    }
    for reference in wanted {
        if clips.found.contains_key(&reference) {
            continue;
        }
        let source = match (content.parse(&reference), wait) {
            (Ok(parsed), true) => Some(content.clip(&parsed)),
            (Ok(parsed), false) => content.ask_clip(&parsed),
            (Err(_), _) => Some(None),
        };
        if let Some(source) = source {
            clips.found.insert(reference, source);
        }
    }
    for (reference, set) in unset {
        let read = set.iter().flat_map(|set| set.clips()).all(|clip| clips.found.contains_key(clip));
        if read {
            clips.sets.insert(reference, set);
        }
    }
    for (reference, graph) in ungraphed {
        let read = graph.iter().flat_map(|graph| graph.clips()).all(|clip| clips.found.contains_key(clip));
        if read {
            clips.graphs.insert(reference, graph);
        }
    }
    for reference in asked {
        if clips.found.contains_key(&reference) {
            continue;
        }
        let source = match content.parse(&reference) {
            Ok(parsed) => content.ask_clip(&parsed),
            Err(_) => Some(None),
        };
        if let Some(source) = source {
            clips.found.insert(reference, source);
        }
    }
}

/// Starts reading, behind the game, the clip files that `objs`' Animators and
/// Motion Matchers play, as a prefab loads: an Obj made from it later finds
/// them read, or being read, rather than stopping the game while dozens of
/// files are read at once.
pub fn read_ahead(content: &mut Content, objs: &[crate::prefab::FlatObj]) {
    let mut wanted: Vec<String> = Vec::new();
    for obj in objs {
        if let Some(animator) = obj.data.animator.as_ref().filter(|animator| !animator.clip.is_empty()) {
            wanted.push(animator.clip.clone());
        }
        if let Some(animator) = obj.data.animator.as_ref().filter(|animator| !animator.graph.is_empty()) {
            let guid = content.parse(&animator.graph).ok().and_then(|parsed| parsed.guid());
            let graph = guid.and_then(|guid| content.animation_graph(guid));
            wanted.extend(graph.iter().flat_map(|graph| graph.clips()).map(str::to_string));
        }
        let Some(matcher) = obj.data.motion_matcher.as_ref().filter(|matcher| !matcher.motion_set.is_empty()) else {
            continue;
        };
        let guid = content.parse(&matcher.motion_set).ok().and_then(|parsed| parsed.guid());
        let set = guid.and_then(|guid| content.motion_set(guid));
        wanted.extend(set.iter().flat_map(|set| set.clips()).map(str::to_string));
    }
    let mut files: Vec<_> =
        wanted.iter().filter_map(|reference| content.parse(reference).ok().and_then(|parsed| parsed.guid())).collect();
    files.sort_unstable();
    files.dedup();
    for guid in files {
        content.ask_clip_file(guid);
    }
}
