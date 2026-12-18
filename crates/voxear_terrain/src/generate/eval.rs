//! Running a compiled graph: its steps in order over a batch of places,
//! each filling one row of numbers from the rows before it.
//!
//! Places are taken a block at a time, so the rows stay small enough to
//! sit in a core's cache whatever is asked for. A step works each place
//! out by itself from the same numbers in the same order whichever block
//! it falls in, so one place alone gets the bits it gets among thousands.

use std::{cell::Cell, sync::Arc};

use super::{
    compile::{Kernel, V},
    graph::NodeId,
    profile,
};

/// How many places are worked out at a time.
pub(crate) const BLOCK: usize = 512;

/// The most rows one step reads.
pub(crate) const MOST_INPUTS: usize = 8;

/// What a program is given for every place it is run over: where the place
/// is along each axis, and how high the ground asked about is there. A
/// program run once a cell is also given how large the cells asked about
/// are, in metres, and the rows carried up to each cell from its column
/// (see `compile::Carry`), by their place among them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Given {
    X,
    Y,
    Z,
    Ground,
    Size,
    Carried(u8),
}

impl Given {
    /// What tells it from every other, in a step's key. The first four are
    /// as they were before programs ran once a cell, so the hash of a
    /// generator with no Volume is what it was.
    pub fn code(self) -> Vec<u8> {
        match self {
            Given::X => vec![0],
            Given::Y => vec![1],
            Given::Z => vec![2],
            Given::Ground => vec![3],
            Given::Size => vec![4],
            Given::Carried(row) => vec![5, row],
        }
    }
}

/// One step of a program: a row copied from what it is given, or filled by
/// a kernel from rows before it.
#[derive(Debug)]
pub(crate) enum Step {
    Given(Given),
    Run { kernel: Arc<dyn Kernel>, inputs: Vec<V> },
}

/// What a program is run over: each place's `x`, `y` and `z` and the
/// ground's height there, as many of each as there are places, or none of
/// one the program does not read; one number alone stands for every place,
/// as a column's `x` and `z` do for each cell up it. For cells, also the
/// rows carried up from their columns and the cells' size.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Givens<'a> {
    pub x: &'a [f32],
    pub y: &'a [f32],
    pub z: &'a [f32],
    pub ground: &'a [f32],
    pub carried: &'a [&'a [f32]],
    pub size: f32,
}

/// A compiled graph: its steps in the order they run, the rows that are
/// what it makes, and a hash of all that decides what it makes.
#[derive(Debug)]
pub(crate) struct Program {
    pub steps: Vec<Step>,
    pub outputs: Vec<V>,
    pub hash: u64,
    /// The node each step was compiled for, where one was, and the graph
    /// they are of (see `profile::fingerprint`): what a profile counts.
    pub owners: Vec<Option<NodeId>>,
    pub graph: u64,
}

thread_local! {
    /// The rows a thread runs programs in, kept between runs.
    static ROWS: Cell<Vec<Vec<f32>>> = const { Cell::new(Vec::new()) };
}

impl Program {
    /// Whether any of its steps reads `given`.
    pub fn reads(&self, given: Given) -> bool {
        self.steps.iter().any(|step| matches!(step, Step::Given(read) if *read == given))
    }

    /// The steps `outputs` of its rows are made by and no others, in its
    /// order: a program making those alone.
    pub fn only(&self, outputs: &[V]) -> Program {
        let mut needed = vec![false; self.steps.len()];
        for &output in outputs {
            needed[output as usize] = true;
        }
        for at in (0..self.steps.len()).rev() {
            if let (true, Step::Run { inputs, .. }) = (needed[at], &self.steps[at]) {
                for &input in inputs {
                    needed[input as usize] = true;
                }
            }
        }
        let mut moved = vec![0 as V; self.steps.len()];
        let mut steps = Vec::new();
        let mut owners = Vec::new();
        for (at, step) in self.steps.iter().enumerate().filter(|(at, _)| needed[*at]) {
            moved[at] = steps.len() as V;
            owners.push(self.owners.get(at).copied().flatten());
            steps.push(match step {
                Step::Given(given) => Step::Given(*given),
                Step::Run { kernel, inputs } => Step::Run {
                    kernel: kernel.clone(),
                    inputs: inputs.iter().map(|&input| moved[input as usize]).collect(),
                },
            });
        }
        let outputs = outputs.iter().map(|&output| moved[output as usize]).collect();
        Program { steps, outputs, hash: self.hash, owners, graph: self.graph }
    }

    /// Runs it over `count` places, filling each of `outs` with one of what
    /// it makes, in the order of its outputs.
    ///
    /// A block of places at a time, each row made only as what is asked for
    /// needs it: where a kernel passes one input or another through by a
    /// third (see `Kernel::passes`), and the third says the same one at
    /// every place of the block, the other is not made, nor anything only
    /// that reads. A biome's land, worked out for
    /// the places that biome is and passed over elsewhere, costs where it
    /// lies alone.
    pub fn run(&self, count: usize, given: Givens, outs: &mut [&mut [f32]]) {
        let mut rows = ROWS.take();
        if rows.len() < self.steps.len() {
            rows.resize_with(self.steps.len(), || vec![0.0; BLOCK]);
        }
        let mut made = vec![false; self.steps.len()];
        let profiling = profile::is_on();
        let mut start = 0;
        while start < count {
            let len = (count - start).min(BLOCK);
            made.fill(false);
            let block = Block { given: &given, start, len };
            for &row in &self.outputs {
                self.make(row as usize, &mut rows, &mut made, &block, profiling);
            }
            for (out, &row) in outs.iter_mut().zip(&self.outputs) {
                out[start..start + len].copy_from_slice(&rows[row as usize][..len]);
            }
            start += len;
        }
        ROWS.set(rows);
        if profiling {
            profile::flush();
        }
    }

    /// Makes row `at` for `block`, and first each row it reads that is not
    /// made yet.
    fn make(&self, at: usize, rows: &mut [Vec<f32>], made: &mut [bool], block: &Block, profiling: bool) {
        if made[at] {
            return;
        }
        made[at] = true;
        let len = block.len;
        let (kernel, inputs) = match &self.steps[at] {
            Step::Given(which) => {
                let given = block.given;
                let all = match *which {
                    Given::X => given.x,
                    Given::Y => given.y,
                    Given::Z => given.z,
                    Given::Ground => given.ground,
                    Given::Size => std::slice::from_ref(&given.size),
                    Given::Carried(row) => given.carried.get(usize::from(row)).copied().unwrap_or(&[]),
                };
                let out = &mut rows[at][..len];
                match (all, all.get(block.start..block.start + len)) {
                    ([one], _) => out.fill(*one),
                    (_, Some(part)) => out.copy_from_slice(part),
                    (_, None) => out.fill(0.0),
                }
                return;
            }
            Step::Run { kernel, inputs } => (kernel, inputs),
        };
        if let Some(pass) = kernel.passes()
            && let (Some(&low), Some(&high), Some(&by)) = (inputs.get(pass.low), inputs.get(pass.high), inputs.get(pass.by))
        {
            self.make(by as usize, rows, made, block, profiling);
            let by = &rows[by as usize][..len];
            let through = if by.iter().all(|&value| value <= 0.0) {
                Some(low as usize)
            } else if by.iter().all(|&value| value >= 1.0) {
                Some(high as usize)
            } else {
                None
            };
            if let Some(through) = through {
                self.make(through, rows, made, block, profiling);
                let row = std::mem::take(&mut rows[through]);
                rows[at][..len].copy_from_slice(&row[..len]);
                rows[through] = row;
                return;
            }
        }
        for &input in inputs {
            self.make(input as usize, rows, made, block, profiling);
        }
        let mut out = std::mem::take(&mut rows[at]);
        let mut read: [&[f32]; MOST_INPUTS] = [&[]; MOST_INPUTS];
        for (slot, &input) in read.iter_mut().zip(inputs) {
            *slot = &rows[input as usize][..len];
        }
        let owner = self.owners.get(at).copied().flatten().filter(|_| profiling);
        let started = owner.map(|_| std::time::Instant::now());
        kernel.run(&read[..inputs.len().min(MOST_INPUTS)], &mut out[..len]);
        if let (Some(node), Some(started)) = (owner, started) {
            profile::add(self.graph, node, started.elapsed().as_secs_f64(), len);
        }
        rows[at] = out;
    }
}

/// The block of places a program is being run over: what is given, and
/// which of the places.
struct Block<'a, 'b> {
    given: &'b Givens<'a>,
    start: usize,
    len: usize,
}
