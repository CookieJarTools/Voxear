//! Profiling a generator node by node: while it is on, every program run
//! adds up how long each node's steps took and over how many places, so a
//! slow node shows among the rest.
//!
//! A step is counted to the node it was compiled for; a step two nodes
//! share is counted to the first. A step's time is its own, not the time of
//! the steps it reads. Times are kept by a generator's graph as its nodes
//! and wires make it (see [`fingerprint`]), so the copy a world streams
//! from and the copy open in an editor read the same times.

use std::{
    cell::RefCell,
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use super::graph::{Graph, NodeId};

static ON: AtomicBool = AtomicBool::new(false);
static TIMES: Mutex<Option<HashMap<(u64, NodeId), NodeTime>>> = Mutex::new(None);

thread_local! {
    /// What a thread's run counted, put into the rest when the run ends.
    static RUN: RefCell<HashMap<(u64, NodeId), NodeTime>> = RefCell::new(HashMap::new());
}

/// How long a node's steps took in all, in seconds, and over how many
/// places they were run.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NodeTime {
    pub seconds: f64,
    pub places: u64,
}

/// Starts counting, from nothing.
pub fn start() {
    *TIMES.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(HashMap::new());
    ON.store(true, Ordering::Relaxed);
}

/// Stops counting, keeping what was counted.
pub fn stop() {
    ON.store(false, Ordering::Relaxed);
}

/// Whether nodes are being counted.
pub fn is_on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// What was counted for `graph`'s nodes, the slowest first.
pub fn times(graph: &Graph) -> Vec<(NodeId, NodeTime)> {
    let key = fingerprint(graph);
    let kept = TIMES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut times: Vec<(NodeId, NodeTime)> = kept
        .iter()
        .flat_map(|times| times.iter())
        .filter(|((graph, _), _)| *graph == key)
        .map(|((_, node), time)| (*node, *time))
        .collect();
    times.sort_by(|a, b| b.1.seconds.total_cmp(&a.1.seconds).then(a.0.cmp(&b.0)));
    times
}

/// What tells one graph from another for its times: its nodes' numbers
/// and kinds and its wires, not where its nodes lie nor their values.
pub(crate) fn fingerprint(graph: &Graph) -> u64 {
    let mut text = String::new();
    for node in &graph.nodes {
        text.push_str(&format!("{} {};", node.id.0, node.kind.title()));
    }
    for link in &graph.links {
        text.push_str(&format!("{}.{}>{}.{};", link.from.0, link.output, link.to.0, link.input));
    }
    crate::layers::stable_hash(text.as_bytes())
}

/// Counts `seconds` over `places` to `node` of the graph `graph`, on this
/// thread until [`flush`].
pub(crate) fn add(graph: u64, node: NodeId, seconds: f64, places: usize) {
    RUN.with(|run| {
        let mut run = run.borrow_mut();
        let time = run.entry((graph, node)).or_default();
        time.seconds += seconds;
        time.places += places as u64;
    });
}

/// Puts what this thread counted into the rest.
pub(crate) fn flush() {
    let counted = RUN.with(|run| std::mem::take(&mut *run.borrow_mut()));
    if counted.is_empty() {
        return;
    }
    let mut kept = TIMES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(times) = kept.as_mut() else { return };
    for (key, time) in counted {
        let all = times.entry(key).or_default();
        all.seconds += time.seconds;
        all.places += time.places;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::Preset;

    #[test]
    fn while_profiling_each_node_a_generators_ground_reads_through_is_counted_and_none_after() {
        let world = Preset::RollingHills.world();
        let graph = world.graph();
        let xs: Vec<f32> = (0..4096).map(|at| (at % 64) as f32 * 7.0).collect();
        let zs: Vec<f32> = (0..4096).map(|at| (at / 64) as f32 * 7.0).collect();
        let mut heights = vec![0.0; xs.len()];
        start();
        world.heights(&xs, &zs, &mut heights);
        stop();
        let times = times(graph);
        assert!(!times.is_empty(), "nodes counted");
        // Every node counted is one of the graph's, and ran over the places asked about at least once.
        for (node, time) in &times {
            assert!(graph.nodes.iter().any(|kept| kept.id == *node), "{node:?} is the graph's");
            assert!(time.places >= 4096 && time.seconds > 0.0, "{node:?}: {time:?}");
        }
        assert!(times.windows(2).all(|pair| pair[0].1.seconds >= pair[1].1.seconds), "slowest first");
        // Stopped, nothing more is counted.
        world.heights(&xs, &zs, &mut heights);
        assert_eq!(super::times(graph), times);
    }
}
