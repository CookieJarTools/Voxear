//! How what is built in an endless Voxel Volume bears its own weight, and
//! where it gives way under it ([`strain`]).
//!
//! The built voxels near a change are taken as a graph of half-metre
//! bricks, each as heavy as its voxels and made of what most of them are,
//! joined where neighbouring bricks' voxels touch, as strongly as the
//! faces that touch are many, and to what holds them up where they touch
//! it. The loads on every join under gravity are found one of two ways
//! ([`VoxelStrain`]): by solving the joins as stiff springs between bricks
//! that move and turn (a direct sparse solve, its factors made again only
//! from the first brick a broken join touches), or by sending each brick's
//! weight down the shortest way to what holds. Each join's force is split
//! into pull or push along it, shear across it and bending about it, each
//! against what the weaker of its bricks bears. A join breaks where any of
//! them goes over what it bore at rest by more than that, so whatever
//! stands at rest stands. What a break leaves joined to nothing that holds
//! comes loose, and the loads are found again, round after round, until
//! nothing more gives way.

use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};

use voxear_core::math::{IVec3, Vec3};

use super::{
    VoxelPiece,
    collapse::{BUILT, Grid, HOLDS, SIDES, VoxelStuff, piece_of},
};

/// How the loads on what is built are found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoxelStrain {
    /// Not at all: only what is cut off from what holds comes loose.
    Off,
    /// Each brick's weight sent down the shortest way to what holds: fast,
    /// but loads it moves to new ways break more than they would.
    Paths,
    /// Solved as stiff joins between bricks that move and turn: slower, and
    /// true to arches and to loads shared between supports.
    #[default]
    Solved,
}

impl VoxelStrain {
    pub const ALL: [Self; 3] = [Self::Off, Self::Paths, Self::Solved];

    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Paths => "Paths",
            Self::Solved => "Solved",
        }
    }
}

/// What a stuff bears, in pascals: pulled, pushed, sheared and bent.
#[derive(Clone, Copy, Debug)]
struct Bears {
    pull: f64,
    push: f64,
    shear: f64,
    bend: f64,
    /// How stiff it is, against stone.
    stiff: f64,
}

fn bears(stuff: VoxelStuff) -> Bears {
    match stuff {
        VoxelStuff::Earth => Bears { pull: 1.5e3, push: 1.5e5, shear: 6e3, bend: 1.5e3, stiff: 0.05 },
        VoxelStuff::Stone => Bears { pull: 30e3, push: 3e6, shear: 60e3, bend: 30e3, stiff: 1.0 },
        VoxelStuff::Brick => Bears { pull: 12e3, push: 2e6, shear: 30e3, bend: 12e3, stiff: 0.6 },
        VoxelStuff::Wood => Bears { pull: 30e3, push: 80e3, shear: 15e3, bend: 12e3, stiff: 0.3 },
        VoxelStuff::Glass => Bears { pull: 8e3, push: 1e6, shear: 8e3, bend: 8e3, stiff: 0.7 },
    }
}

/// The weaker of two stuffs, by what they bear bent.
fn weaker(a: VoxelStuff, b: VoxelStuff) -> VoxelStuff {
    if bears(a).bend <= bears(b).bend { a } else { b }
}

const GRAVITY: f64 = 9.81;
/// How hard a join pushed together holds against sliding, for each newton
/// it is pushed.
const FRICTION: f64 = 0.6;
/// How stiff stone is, in pascals: only how stiff each join is against the
/// others matters to the loads.
const STIFF: f64 = 1e9;
/// The most bricks a check goes over round a change: past them what is
/// built is taken as holding.
pub const MOST_STRAIN_BRICKS: usize = 4000;
/// The most rounds of loads found again after breaks.
const MOST_ROUNDS: usize = 40;

type D3 = [f64; 3];

fn sub(a: D3, b: D3) -> D3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: D3, b: D3) -> D3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(a: D3, s: f64) -> D3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: D3, b: D3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: D3, b: D3) -> D3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn length(a: D3) -> f64 {
    dot(a, a).sqrt()
}

/// A brick of the graph: how heavy, where its weight's middle is, what it
/// is made of, and whether it has gone (come loose, or never built).
#[derive(Clone, Debug)]
struct Node {
    brick: IVec3,
    mass: f64,
    middle: D3,
    stuff: VoxelStuff,
    gone: bool,
}

/// What tells a join from another: the brick it starts from, which way it
/// goes (a side of [`SIDES`], [`HELD`] for what holds the brick, or past
/// it to built voxels not gone over), and the first of its voxels in that
/// brick, by its place among the brick's, telling apart the joins of parts
/// of a brick whose voxels don't touch.
pub type JoinKey = (IVec3, u8, u16);
const HELD: u8 = 6;

/// A join between two bricks (`b` none where it is to what holds them up):
/// how many voxel faces touch, the middle of where they do, which way it
/// goes from `a`, and what the weaker side is made of.
#[derive(Clone, Debug)]
struct Join {
    key: JoinKey,
    a: usize,
    b: Option<usize>,
    faces: u32,
    point: D3,
    normal: D3,
    stuff: VoxelStuff,
    broken: bool,
    /// What holds its two sides together where that is least, between the
    /// middles of its bricks: the area of the built voxels across there, in
    /// square metres, and how it bears bending, its section modulus, in
    /// cubic metres.
    section: f64,
    modulus: f64,
    /// Its section's second moment, the least about either way across, in
    /// metres to the fourth: how stiffly it bends.
    inertia: f64,
}

/// The loads on a join: pull along it (pushed where less than none),
/// shear across it, and its bending moment about it, in newtons and
/// newton metres.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct JoinLoad {
    pub pull: f32,
    pub shear: [f32; 3],
    pub moment: [f32; 3],
}

/// What is kept of what was built between one change and the next: the
/// loads every join bore at rest, and the joins broken that left both
/// sides held.
#[derive(Clone, Debug, Default)]
pub struct VoxelStrainMemory {
    pub rest: HashMap<JoinKey, JoinLoad>,
    pub cracked: HashSet<JoinKey>,
}

impl VoxelStrainMemory {
    /// What `changes` keep of what was built's joins at rest.
    pub fn of(changes: &super::VoxelChanges) -> Self {
        let mut memory = Self::default();
        for (brick, joins) in changes.strain() {
            let brick = IVec3::from(*brick);
            for join in joins.iter() {
                let key = (brick, join.way, join.tag);
                if let Some(rest) = join.rest {
                    let n = rest.map(from_half);
                    memory
                        .rest
                        .insert(key, JoinLoad { pull: n[0], shear: [n[1], n[2], n[3]], moment: [n[4], n[5], n[6]] });
                }
                if join.cracked {
                    memory.cracked.insert(key);
                }
            }
        }
        memory
    }

    /// Keeps these in `changes`, in place of what they kept: saved with the
    /// region files and sent over the network with the rest of what
    /// changed, each load to about 0.4%.
    pub fn keep_in(&self, changes: &mut super::VoxelChanges) {
        use super::changes::KeptJoin;
        let mut by: std::collections::BTreeMap<[i32; 3], HashMap<(u8, u16), KeptJoin>> =
            std::collections::BTreeMap::new();
        let blank = |key: &JoinKey| KeptJoin { way: key.1, tag: key.2, rest: None, cracked: false };
        for (key, load) in &self.rest {
            let n = [
                load.pull,
                load.shear[0],
                load.shear[1],
                load.shear[2],
                load.moment[0],
                load.moment[1],
                load.moment[2],
            ];
            let join = by.entry(key.0.to_array()).or_default().entry((key.1, key.2)).or_insert_with(|| blank(key));
            join.rest = Some(n.map(to_half));
        }
        for key in &self.cracked {
            let join = by.entry(key.0.to_array()).or_default().entry((key.1, key.2)).or_insert_with(|| blank(key));
            join.cracked = true;
        }
        changes.set_strain(by.into_iter().map(|(brick, joins)| (brick, joins.into_values().collect())).collect());
    }
}

/// The upper half of `f`'s bits, rounded to the nearest: its range, to
/// about 0.4%.
fn to_half(f: f32) -> u16 {
    let bits = f.to_bits();
    ((bits + 0x7FFF + ((bits >> 16) & 1)) >> 16) as u16
}

fn from_half(h: u16) -> f32 {
    f32::from_bits(u32::from(h) << 16)
}

/// What came loose in a round of breaks: the voxels to dig out, the
/// pieces and the crumbs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VoxelRound {
    pub dig: Vec<IVec3>,
    pub pieces: Vec<VoxelPiece>,
    pub crumbs: Vec<Vec3>,
    /// How many joins broke.
    pub broken: usize,
    /// The pieces that stay hinged to what they broke from, bent, not
    /// snapped.
    pub hinges: Vec<VoxelHinge>,
}

/// A piece of what was built that broke from what stands by bending, of
/// what bends (timber): it stays hinged there, bending further while its weight about the hinge is more than
/// it `holds`, and snaps once it has bent too far. Which of a round's
/// pieces it is, and the hinge's middle, in metres from the volume's
/// corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoxelHinge {
    pub piece: usize,
    pub point: Vec3,
    /// How much its weight may turn it about the hinge, in newton metres,
    /// and how much weight may hang from it, in newtons.
    pub holds: f32,
    pub bears: f32,
}

/// How far a join's load may be from what it bore at rest, against what it
/// bears, for that to be let go of: worked out again the same once loaded.
const KEEP_AFTER: f64 = 0.05;

/// What a join of timber broken by bending still holds bent, splintered and
/// nailed, in pascals over its section modulus: much more than what broke
/// it, as its fibres bend before they tear.
const HELD_BENT: f64 = 2.0e5;
/// What such a join holds hanging, in pascals over its section's area.
const HELD_HANGING: f64 = 1.2e4;

/// Whether `stuff` bends before it breaks, as timber does, where stone,
/// brick, earth and glass snap.
fn bends(stuff: VoxelStuff) -> bool {
    stuff == VoxelStuff::Wood
}

/// What finding the loads did: how many bricks and joins, how many rounds
/// and how long the loads took to find, in seconds, all rounds together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VoxelStrainDone {
    pub bricks: usize,
    pub joins: usize,
    pub rounds: usize,
    pub seconds: f32,
    /// How long of that finding the loads took, and how many rows of the
    /// solve's factors were made, all rounds together, against how many a
    /// round has.
    pub solving: f32,
    pub factored: usize,
    pub rows: usize,
    pub broken: usize,
    /// What came loose, a round at a time, the first first.
    pub loose: Vec<VoxelRound>,
    /// How many of those rounds a hit broke loose, the first: what came
    /// loose under its own weight after is the rest.
    pub struck: usize,
    /// How many joules breaking joins took of a hit's.
    pub spent: f32,
}

/// The graph of bricks: a node for each part of a brick whose built voxels
/// touch.
struct Graph {
    nodes: Vec<Node>,
    joins: Vec<Join>,
    /// Each node's joins.
    of: Vec<Vec<usize>>,
    voxel: f64,
    /// For each brick, the node and one of each of its voxels (0 for none).
    labels: HashMap<IVec3, Box<[u32; 512]>>,
}

fn local_at(l: IVec3) -> usize {
    (l.x + 8 * (l.y + 8 * l.z)) as usize
}

impl Graph {
    /// The node voxel `c` belongs to: none where it is no built voxel of the
    /// bricks the graph has.
    fn node_at(&self, c: IVec3) -> Option<usize> {
        let b = c.div_euclid(IVec3::splat(8));
        let label = self.labels.get(&b)?[local_at(c - b * 8)];
        (label > 0).then(|| label as usize - 1)
    }

    /// The graph of `bricks` in `grid`: each brick's built voxels, a node for
    /// each part of them that touches, joined where parts of neighbouring
    /// bricks touch, as stiffly and as strongly as the fewest voxels holding
    /// them together between their middles, the load passing through the
    /// middle of those; and held where they touch what holds or built
    /// voxels of bricks not among them. Joins in `cracked` are left out.
    fn of(grid: &mut Grid, bricks: &[IVec3], cracked: &HashSet<JoinKey>) -> Self {
        let voxel = f64::from(grid.voxel);
        // Each brick's parts that touch.
        let mut labels: HashMap<IVec3, Box<[u32; 512]>> = HashMap::new();
        let mut owners: Vec<IVec3> = Vec::new();
        for &b in bricks {
            let mut label = Box::new([0u32; 512]);
            let built: Vec<bool> =
                (0..512).map(|i| grid.class(b * 8 + IVec3::new(i % 8, (i / 8) % 8, i / 64)) == BUILT).collect();
            for start in 0..512usize {
                if !built[start] || label[start] != 0 {
                    continue;
                }
                owners.push(b);
                let id = owners.len() as u32;
                label[start] = id;
                let mut stack = vec![start];
                while let Some(i) = stack.pop() {
                    let l = IVec3::new(i as i32 % 8, (i as i32 / 8) % 8, i as i32 / 64);
                    for side in SIDES {
                        let n = l + side;
                        if n.cmplt(IVec3::ZERO).any() || n.cmpge(IVec3::splat(8)).any() {
                            continue;
                        }
                        let k = local_at(n);
                        if built[k] && label[k] == 0 {
                            label[k] = id;
                            stack.push(k);
                        }
                    }
                }
            }
            labels.insert(b, label);
        }
        let node_at = |labels: &HashMap<IVec3, Box<[u32; 512]>>, c: IVec3| -> Option<usize> {
            let b = c.div_euclid(IVec3::splat(8));
            let label = labels.get(&b)?[local_at(c - b * 8)];
            (label > 0).then(|| label as usize - 1)
        };
        let mut nodes: Vec<Node> = owners
            .iter()
            .map(|b| Node { brick: *b, mass: 0.0, middle: [0.0; 3], stuff: VoxelStuff::Stone, gone: false })
            .collect();
        let mut votes: Vec<HashMap<VoxelStuff, f64>> = vec![HashMap::new(); nodes.len()];
        let mut joins: Vec<Join> = Vec::new();
        // Each join by the nodes it joins and its way (to what holds, a node of none).
        let mut join_at: HashMap<(usize, usize, u8), usize> = HashMap::new();
        let each = voxel.powi(3);
        for &b in bricks {
            for i in 0..512 {
                let l = IVec3::new(i % 8, (i / 8) % 8, i / 64);
                let c = b * 8 + l;
                let Some(own) = node_at(&labels, c) else { continue };
                let look = grid.look_of(c);
                let stuff = grid.looks.get(usize::from(look)).map_or(VoxelStuff::Stone, |l| l.stuff);
                let m = f64::from(stuff.density()) * each;
                nodes[own].mass += m;
                *votes[own].entry(stuff).or_default() += m;
                let at = scale(add([c.x as f64, c.y as f64, c.z as f64], [0.5; 3]), voxel);
                nodes[own].middle = add(nodes[own].middle, scale(at, m));
                for (s, side) in SIDES.iter().enumerate() {
                    let n = c + *side;
                    let face = scale(
                        add(
                            add([c.x as f64, c.y as f64, c.z as f64], [0.5; 3]),
                            scale([side.x as f64, side.y as f64, side.z as f64], 0.5),
                        ),
                        voxel,
                    );
                    let nb = n.div_euclid(IVec3::splat(8));
                    let (way, to) = match grid.class(n) {
                        HOLDS => (HELD, None),
                        BUILT if nb != b => match node_at(&labels, n) {
                            // Each join once, from the brick on its least side.
                            Some(other) if s % 2 == 0 => (s as u8, Some(other)),
                            Some(_) => continue,
                            // Built past the bricks gone over: taken as holding.
                            None => (HELD + 1 + s as u8, None),
                        },
                        _ => continue,
                    };
                    let at = match join_at.get(&(own, to.map_or(usize::MAX, |t| t), way)) {
                        Some(&at) => at,
                        None => {
                            let key = (b, way, i as u16);
                            if cracked.contains(&key) {
                                continue;
                            }
                            joins.push(Join {
                                key,
                                a: own,
                                b: to,
                                faces: 0,
                                point: [0.0; 3],
                                normal: [0.0; 3],
                                stuff,
                                broken: false,
                                section: 0.0,
                                modulus: 0.0,
                                inertia: 0.0,
                            });
                            join_at.insert((own, to.map_or(usize::MAX, |t| t), way), joins.len() - 1);
                            joins.len() - 1
                        }
                    };
                    let join = &mut joins[at];
                    join.faces += 1;
                    join.point = add(join.point, face);
                    // From what holds toward the brick; else from this brick on.
                    let way = [side.x as f64, side.y as f64, side.z as f64];
                    join.normal = add(join.normal, if to.is_some() { way } else { scale(way, -1.0) });
                    join.stuff = weaker(join.stuff, stuff);
                }
            }
        }
        for (k, node) in nodes.iter_mut().enumerate() {
            node.stuff = std::mem::take(&mut votes[k])
                .into_iter()
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map_or(VoxelStuff::Stone, |(s, _)| s);
            node.middle = if node.mass > 0.0 {
                scale(node.middle, 1.0 / node.mass)
            } else {
                scale(add(node.brick.as_dvec(), [4.0; 3]), voxel)
            };
            node.gone = node.mass <= 0.0;
        }
        for join in &mut joins {
            join.point = scale(join.point, 1.0 / f64::from(join.faces.max(1)));
            let n = length(join.normal);
            join.normal = if n > 1e-9 { scale(join.normal, 1.0 / n) } else { [0.0, 1.0, 0.0] };
            // To what holds: as its faces are. Between parts of bricks: as the fewest voxels holding the two
            // together between their middles are, where a wall or a beam is thinnest, not where the bricks meet;
            // the load passing through the middle of those.
            let face_area = f64::from(join.faces) * voxel * voxel;
            (join.section, join.modulus, join.inertia) =
                (face_area, face_area.powf(1.5) / 6.0, face_area * face_area / 12.0);
            if let Some(b) = join.b {
                join.stuff = weaker(join.stuff, nodes[b].stuff);
                let axis = usize::from(join.key.1 / 2);
                let corner = join.key.0 * 8;
                let face = corner[axis] + 8;
                let (a_node, b_node) = (join.a, b);
                let mine = |c: IVec3| {
                    let k = node_at(&labels, c);
                    k == Some(a_node) || k == Some(b_node)
                };
                if let Some(found) = section_of(&mine, axis, face, corner) {
                    join.section = f64::from(found.pairs) * voxel * voxel;
                    join.modulus = found.modulus * voxel.powi(3);
                    join.inertia = found.inertia * voxel.powi(4);
                    let mut point = found.middle;
                    point[axis] = (face + found.plane) as f64;
                    join.point = scale(point, voxel);
                }
            }
        }
        let mut of = vec![Vec::new(); nodes.len()];
        for (j, join) in joins.iter().enumerate() {
            of[join.a].push(j);
            if let Some(b) = join.b {
                of[b].push(j);
            }
        }
        Self { nodes, joins, of, voxel, labels }
    }

    /// The nodes no longer joined through whole joins to what holds, which
    /// come loose; each set that is joined together.
    fn unheld(&self) -> Vec<Vec<usize>> {
        let n = self.nodes.len();
        let mut held = vec![false; n];
        let mut queue: VecDeque<usize> = VecDeque::new();
        for join in self.joins.iter().filter(|j| !j.broken && j.b.is_none()) {
            if !self.nodes[join.a].gone && !held[join.a] {
                held[join.a] = true;
                queue.push_back(join.a);
            }
        }
        while let Some(i) = queue.pop_front() {
            for &j in &self.of[i] {
                let join = &self.joins[j];
                let Some(b) = join.b.filter(|_| !join.broken) else { continue };
                let other = if join.a == i { b } else { join.a };
                if !held[other] && !self.nodes[other].gone {
                    held[other] = true;
                    queue.push_back(other);
                }
            }
        }
        let mut seen = vec![false; n];
        let mut sets = Vec::new();
        for start in 0..n {
            if held[start] || seen[start] || self.nodes[start].gone {
                continue;
            }
            let mut set = vec![start];
            seen[start] = true;
            let mut at = 0;
            while at < set.len() {
                let i = set[at];
                at += 1;
                for &j in &self.of[i] {
                    let join = &self.joins[j];
                    let Some(b) = join.b.filter(|_| !join.broken) else { continue };
                    let other = if join.a == i { b } else { join.a };
                    if !seen[other] && !self.nodes[other].gone {
                        seen[other] = true;
                        set.push(other);
                    }
                }
            }
            sets.push(set);
        }
        sets
    }

    /// How much each load of `load` on join `j` goes over what it bore at
    /// rest, `rest`, against what it bears: over 1 breaks it. A join that
    /// bears less than it did, as a wall whose roof has fallen, is none
    /// the worse.
    fn over(&self, j: usize, load: JoinLoad, rest: JoinLoad) -> f64 {
        let [axial, shear, bend] = self.over_each(j, load, rest);
        axial.max(shear).max(bend)
    }

    /// As [`over`](Self::over), each of pull or push, shear and bending.
    fn over_each(&self, j: usize, load: JoinLoad, rest: JoinLoad) -> [f64; 3] {
        let join = &self.joins[j];
        let (area, modulus) = (join.section.max(1e-6), join.modulus.max(1e-9));
        let bears = bears(join.stuff);
        let (pull, was) = (f64::from(load.pull), f64::from(rest.pull));
        let axial = if pull > 0.0 {
            (pull - was.max(0.0)) / (bears.pull * area)
        } else {
            (-pull - (-was).max(0.0)) / (bears.push * area)
        };
        let size = |a: [f32; 3]| length(a.map(f64::from));
        // Pushed together, a join holds against sliding by friction, and against bending until what pushes it
        // leaves the middle of its section (its kern), as a wall's stones do.
        let pushed = (-pull).max(0.0);
        let shear = (size(load.shear) - size(rest.shear)) / (bears.shear * area + FRICTION * pushed);
        let bend = (size(load.moment) - size(rest.moment)) / (bears.bend * modulus + pushed * modulus / area);
        [axial, shear, bend]
    }
}

trait AsD {
    fn as_dvec(self) -> D3;
}

impl AsD for IVec3 {
    fn as_dvec(self) -> D3 {
        [self.x as f64 * 8.0, self.y as f64 * 8.0, self.z as f64 * 8.0]
    }
}

/// The springs of a join: its stiffness along and across, and turned
/// about and along it.
fn springs(graph: &Graph, j: usize) -> (D3, f64, f64, f64, f64) {
    let join = &graph.joins[j];
    let area = join.section.max(graph.voxel * graph.voxel);
    let e = STIFF * bears(join.stuff).stiff;
    let g = e * 0.4;
    let a = &graph.nodes[join.a];
    let long = match join.b {
        Some(b) => length(sub(graph.nodes[b].middle, a.middle)),
        None => 2.0 * length(sub(join.point, a.middle)),
    }
    .max(graph.voxel);
    let i = join.inertia.max(graph.voxel.powi(4) / 12.0);
    (join.normal, e * area / long, g * area / long, e * i / long, g * 2.0 * i / long)
}

/// The 3 by 3 matrices of a join's springs: across and along, and about.
fn spring_matrices(n: D3, kn: f64, ks: f64, kb: f64, kt: f64) -> ([[f64; 3]; 3], [[f64; 3]; 3]) {
    let mut d = [[0.0; 3]; 3];
    let mut r = [[0.0; 3]; 3];
    for i in 0..3 {
        for k in 0..3 {
            let nn = n[i] * n[k];
            let id = if i == k { 1.0 } else { 0.0 };
            d[i][k] = kn * nn + ks * (id - nn);
            r[i][k] = kt * nn + kb * (id - nn);
        }
    }
    (d, r)
}

/// How a node's six ways of moving move the point `r` from its middle:
/// three by six, its moving and then its turning.
fn moved_by(r: D3) -> [[f64; 6]; 3] {
    // u + θ × r = u - [r]× θ
    [[1.0, 0.0, 0.0, 0.0, r[2], -r[1]], [0.0, 1.0, 0.0, -r[2], 0.0, r[0]], [0.0, 0.0, 1.0, r[1], -r[0], 0.0]]
}

/// Bᵀ D C, six by six, with the turning springs `r` added to the turns.
fn block(b: &[[f64; 6]; 3], d: &[[f64; 3]; 3], c: &[[f64; 6]; 3], r: &[[f64; 3]; 3]) -> [[f64; 6]; 6] {
    let mut dc = [[0.0; 6]; 3];
    for i in 0..3 {
        for k in 0..6 {
            dc[i][k] = (0..3).map(|m| d[i][m] * c[m][k]).sum();
        }
    }
    let mut out = [[0.0; 6]; 6];
    for i in 0..6 {
        for k in 0..6 {
            out[i][k] = (0..3).map(|m| b[m][i] * dc[m][k]).sum();
        }
    }
    for i in 0..3 {
        for k in 0..3 {
            out[3 + i][3 + k] += r[i][k];
        }
    }
    out
}

/// A symmetric matrix kept as an envelope (every row from its first
/// nonzero to its diagonal), factored as L Lᵀ, made again from a row on.
struct Envelope {
    first: Vec<usize>,
    start: Vec<usize>,
    a: Vec<f64>,
    l: Vec<f64>,
}

impl Envelope {
    fn new(first: Vec<usize>) -> Self {
        let mut start = Vec::with_capacity(first.len() + 1);
        let mut total = 0;
        for (r, &f) in first.iter().enumerate() {
            start.push(total);
            total += r - f + 1;
        }
        start.push(total);
        Self { first, start, a: vec![0.0; total], l: vec![0.0; total] }
    }

    fn at(&self, r: usize, c: usize) -> usize {
        self.start[r] + c - self.first[r]
    }

    /// Adds `v` at row `r`, column `c`, `c` at most `r`.
    fn add(&mut self, r: usize, c: usize, v: f64) {
        let at = self.at(r, c);
        self.a[at] += v;
    }

    /// Factors it from row `from` on: the rows before stay as they were.
    fn factor(&mut self, from: usize) {
        let n = self.first.len();
        for r in from..n {
            let fr = self.first[r];
            for c in fr..=r {
                let fc = self.first[c];
                let k0 = fr.max(fc);
                let (ro, co) = (self.start[r] - fr, self.start[c] - fc);
                let mut s = self.a[ro + c];
                for k in k0..c {
                    s -= self.l[ro + k] * self.l[co + k];
                }
                if c < r {
                    let d = self.l[self.start[c] + c - fc];
                    self.l[ro + c] = s / d;
                } else {
                    self.l[ro + c] = s.max(1e-12).sqrt();
                }
            }
        }
    }

    fn solve(&self, b: &mut [f64]) {
        let n = self.first.len();
        for r in 0..n {
            let fr = self.first[r];
            let ro = self.start[r] - fr;
            let mut s = b[r];
            for k in fr..r {
                s -= self.l[ro + k] * b[k];
            }
            b[r] = s / self.l[ro + r];
        }
        for r in (0..n).rev() {
            let fr = self.first[r];
            let ro = self.start[r] - fr;
            b[r] /= self.l[ro + r];
            let v = b[r];
            for k in fr..r {
                b[k] -= self.l[ro + k] * v;
            }
        }
    }
}

/// The direct solve: the graph's nodes in an order that keeps the
/// envelope narrow, the matrix and its factors.
struct Solver {
    place: Vec<usize>,
    matrix: Envelope,
    /// The first row whose factors are out of date.
    stale: usize,
}

impl Solver {
    fn new(graph: &Graph) -> Self {
        let n = graph.nodes.len();
        let neighbours = |i: usize| {
            graph.of[i].iter().filter_map(move |&j| {
                let join = &graph.joins[j];
                join.b.map(|b| if join.a == i { b } else { join.a })
            })
        };
        // Reversed Cuthill and McKee: each part from one of its fewest joined.
        let mut order = Vec::with_capacity(n);
        let mut seen = vec![false; n];
        let mut by_degree: Vec<usize> = (0..n).collect();
        by_degree.sort_by_key(|&i| neighbours(i).count());
        for &start in &by_degree {
            if seen[start] {
                continue;
            }
            seen[start] = true;
            let mut at = order.len();
            order.push(start);
            while at < order.len() {
                let i = order[at];
                at += 1;
                let mut next: Vec<usize> = neighbours(i).filter(|&k| !seen[k]).collect();
                next.sort_by_key(|&k| neighbours(k).count());
                next.dedup();
                for k in next {
                    if !seen[k] {
                        seen[k] = true;
                        order.push(k);
                    }
                }
            }
        }
        order.reverse();
        let mut place = vec![0; n];
        for (p, &i) in order.iter().enumerate() {
            place[i] = p;
        }
        let mut first = vec![0; n * 6];
        for (p, &i) in order.iter().enumerate() {
            let least = neighbours(i).map(|k| place[k]).fold(p, usize::min);
            for k in 0..6 {
                first[p * 6 + k] = least * 6;
            }
        }
        let mut solver = Self { place, matrix: Envelope::new(first), stale: 0 };
        for j in (0..graph.joins.len()).filter(|&j| !graph.joins[j].broken) {
            solver.put(graph, j, 1.0);
        }
        for i in 0..n {
            if graph.nodes[i].gone {
                solver.forget(graph, i);
            } else {
                solver.settle(graph, i);
            }
        }
        solver
    }

    /// Adds join `j`'s springs to the matrix, times `sign`.
    fn put(&mut self, graph: &Graph, j: usize, sign: f64) {
        let join = &graph.joins[j];
        let (n, kn, ks, kb, kt) = springs(graph, j);
        let (d, r) = spring_matrices(n, kn, ks, kb, kt);
        let ba = moved_by(sub(join.point, graph.nodes[join.a].middle));
        let pa = self.place[join.a];
        let aa = block(&ba, &d, &ba, &r);
        self.put_block(pa, pa, &aa, sign);
        if let Some(b) = join.b {
            let bb_ = moved_by(sub(join.point, graph.nodes[b].middle));
            let pb = self.place[b];
            let bb = block(&bb_, &d, &bb_, &r);
            self.put_block(pb, pb, &bb, sign);
            let ab = block(&ba, &d, &bb_, &r);
            // The pair's coupling is less the product.
            let (lo, hi, m) = if pa < pb { (pa, pb, transpose(&ab)) } else { (pb, pa, ab) };
            self.put_block(hi, lo, &m, -sign);
            self.stale = self.stale.min(lo * 6);
        } else {
            self.stale = self.stale.min(pa * 6);
        }
    }

    /// Adds `m` at block row `r`, block column `c`, times `sign`: of a
    /// diagonal block only its lower half.
    fn put_block(&mut self, r: usize, c: usize, m: &[[f64; 6]; 6], sign: f64) {
        for i in 0..6 {
            for k in 0..6 {
                let (row, col) = (r * 6 + i, c * 6 + k);
                if col <= row {
                    self.matrix.add(row, col, m[i][k] * sign);
                }
            }
        }
    }

    /// Keeps a node with no whole join from leaving the matrix without a
    /// solution: it is held still.
    fn settle(&mut self, graph: &Graph, i: usize) {
        let whole = graph.of[i].iter().any(|&j| !graph.joins[j].broken);
        if whole && !graph.nodes[i].gone {
            return;
        }
        let p = self.place[i];
        for k in 0..6 {
            let r = p * 6 + k;
            let at = self.matrix.at(r, r);
            if self.matrix.a[at].abs() < 1e-6 {
                self.matrix.a[at] = 1.0;
                self.stale = self.stale.min(r);
            }
        }
    }

    /// Takes join `j` out, as broken.
    fn take(&mut self, graph: &Graph, j: usize) {
        self.put(graph, j, -1.0);
    }

    /// Takes node `i` out, gone: its joins taken already.
    fn forget(&mut self, graph: &Graph, i: usize) {
        let p = self.place[i];
        for k in 0..6 {
            let r = p * 6 + k;
            let (f, s) = (self.matrix.first[r], self.matrix.start[r]);
            for c in f..=r {
                self.matrix.a[s + c - f] = 0.0;
            }
            let at = self.matrix.at(r, r);
            self.matrix.a[at] = 1.0;
        }
        self.stale = self.stale.min(p * 6);
        let _ = graph;
    }

    /// Each join's loads under the graph's weight, and `pushed`: a force on
    /// each of some nodes, in newtons.
    fn loads(&mut self, graph: &Graph, pushed: &[(usize, D3)]) -> Vec<JoinLoad> {
        if self.stale < self.matrix.first.len() {
            self.matrix.factor(self.stale);
            self.stale = self.matrix.first.len();
        }
        let n = graph.nodes.len();
        let mut q = vec![0.0; n * 6];
        for (i, node) in graph.nodes.iter().enumerate() {
            if !node.gone {
                q[self.place[i] * 6 + 1] = -node.mass * GRAVITY;
            }
        }
        for &(i, force) in pushed {
            if !graph.nodes[i].gone {
                for k in 0..3 {
                    q[self.place[i] * 6 + k] += force[k];
                }
            }
        }
        self.matrix.solve(&mut q);
        let moved = |i: usize| -> [f64; 6] {
            let p = self.place[i] * 6;
            [q[p], q[p + 1], q[p + 2], q[p + 3], q[p + 4], q[p + 5]]
        };
        let at = |b: &[[f64; 6]; 3], u: &[f64; 6]| -> D3 { [0, 1, 2].map(|r| (0..6).map(|k| b[r][k] * u[k]).sum()) };
        graph
            .joins
            .iter()
            .enumerate()
            .map(|(j, join)| {
                if join.broken {
                    return JoinLoad::default();
                }
                let (n, kn, ks, kb, kt) = springs(graph, j);
                let (d, r) = spring_matrices(n, kn, ks, kb, kt);
                let ua = moved(join.a);
                let pa = at(&moved_by(sub(join.point, graph.nodes[join.a].middle)), &ua);
                let (pb, tb) = match join.b {
                    Some(b) => {
                        let ub = moved(b);
                        (at(&moved_by(sub(join.point, graph.nodes[b].middle)), &ub), [ub[3], ub[4], ub[5]])
                    }
                    None => ([0.0; 3], [0.0; 3]),
                };
                // From what holds toward the brick, a held join's way is the other way about.
                let (delta, phi) = match join.b {
                    Some(_) => (sub(pb, pa), sub(tb, [ua[3], ua[4], ua[5]])),
                    None => (sub(pa, pb), sub([ua[3], ua[4], ua[5]], tb)),
                };
                let force: D3 = [0, 1, 2].map(|i| (0..3).map(|k| d[i][k] * delta[k]).sum());
                let moment: D3 = [0, 1, 2].map(|i| (0..3).map(|k| r[i][k] * phi[k]).sum());
                let pull = dot(force, n);
                let shear = sub(force, scale(n, pull));
                JoinLoad { pull: pull as f32, shear: shear.map(|a| a as f32), moment: moment.map(|a| a as f32) }
            })
            .collect()
    }
}

fn transpose(m: &[[f64; 6]; 6]) -> [[f64; 6]; 6] {
    let mut t = [[0.0; 6]; 6];
    for i in 0..6 {
        for k in 0..6 {
            t[i][k] = m[k][i];
        }
    }
    t
}

/// The load paths: each brick's weight, with what it carries, sent down
/// the shortest way to what holds, shared between the joins that way by
/// how many faces they have; bent by how far what it carries is from the
/// join, across.
fn path_loads(graph: &Graph) -> Vec<JoinLoad> {
    let n = graph.nodes.len();
    // How far each is from what holds, going down cheaper than across, and across cheaper than up.
    let cost = |join: &Join, from: usize| -> u32 {
        let up = if join.a == from { join.normal[1] } else { -join.normal[1] };
        if up < -0.5 {
            2
        } else if up > 0.5 {
            6
        } else {
            3
        }
    };
    let mut far = vec![u32::MAX; n];
    let mut queue: BinaryHeap<std::cmp::Reverse<(u32, usize)>> = BinaryHeap::new();
    for join in graph.joins.iter().filter(|j| !j.broken && j.b.is_none()) {
        if !graph.nodes[join.a].gone && far[join.a] != 0 {
            far[join.a] = 0;
            queue.push(std::cmp::Reverse((0, join.a)));
        }
    }
    while let Some(std::cmp::Reverse((d, i))) = queue.pop() {
        if d > far[i] {
            continue;
        }
        for &j in &graph.of[i] {
            let join = &graph.joins[j];
            let Some(b) = join.b.filter(|_| !join.broken) else { continue };
            let other = if join.a == i { b } else { join.a };
            if graph.nodes[other].gone {
                continue;
            }
            // The cost of going from `other` to `i`.
            let step = cost(join, other);
            if d + step < far[other] {
                far[other] = d + step;
                queue.push(std::cmp::Reverse((d + step, other)));
            }
        }
    }
    let mut order: Vec<usize> = (0..n).filter(|&i| far[i] != u32::MAX && !graph.nodes[i].gone).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(far[i]));
    // Each carries its weight and its middle, what it is given added.
    let mut carried: Vec<(f64, D3)> =
        graph.nodes.iter().map(|node| (node.mass * GRAVITY, scale(node.middle, node.mass * GRAVITY))).collect();
    let mut loads = vec![JoinLoad::default(); graph.joins.len()];
    for i in order {
        let (weight, sum) = carried[i];
        if weight <= 0.0 {
            continue;
        }
        let middle = scale(sum, 1.0 / weight);
        // The joins down its way: to what holds, or to nearer bricks.
        let down: Vec<(usize, Option<usize>)> = graph.of[i]
            .iter()
            .filter_map(|&j| {
                let join = &graph.joins[j];
                if join.broken {
                    return None;
                }
                match join.b {
                    None => Some((j, None)),
                    Some(b) => {
                        let other = if join.a == i { b } else { join.a };
                        (far[other] < far[i] && !graph.nodes[other].gone).then_some((j, Some(other)))
                    }
                }
            })
            .collect();
        let faces: f64 = down.iter().map(|(j, _)| f64::from(graph.joins[*j].faces)).sum();
        for (j, to) in down {
            let join = &graph.joins[j];
            let share = f64::from(join.faces) / faces.max(1.0);
            let w = weight * share;
            // The force the join takes from this brick, down; along its way from `a`.
            let force: D3 = [0.0, -w, 0.0];
            let n = match (join.b, join.a == i) {
                (None, _) => scale(join.normal, -1.0),
                (Some(_), true) => join.normal,
                (Some(_), false) => scale(join.normal, -1.0),
            };
            // Pulled where the force goes the way the join goes from the brick, pushed against it.
            let along = dot(force, n);
            let shear = sub(force, scale(n, along));
            let arm = sub(middle, join.point);
            let moment = cross(arm, force);
            let pull = -along;
            loads[j] = JoinLoad {
                pull: (f64::from(loads[j].pull) + pull) as f32,
                shear: [0, 1, 2].map(|k| loads[j].shear[k] + shear[k] as f32),
                moment: [0, 1, 2].map(|k| loads[j].moment[k] + moment[k] as f32),
            };
            if let Some(to) = to {
                carried[to].0 += w;
                carried[to].1 = add(carried[to].1, scale(middle, w));
            }
        }
    }
    loads
}

/// The loads of `graph` by `strain`'s way, with `solver` for a solve, and
/// `pushed`'s forces on some of its nodes: those always solved, as the
/// load paths carry only weight.
fn loads_by(strain: VoxelStrain, graph: &Graph, solver: &mut Option<Solver>, pushed: &[(usize, D3)]) -> Vec<JoinLoad> {
    match strain {
        _ if !pushed.is_empty() => solver.get_or_insert_with(|| Solver::new(graph)).loads(graph, pushed),
        VoxelStrain::Solved => solver.get_or_insert_with(|| Solver::new(graph)).loads(graph, &[]),
        _ => path_loads(graph),
    }
}

/// What a body that hit what was built pushed on it: the voxels it
/// touched (in voxels from the volume's corner), how hard it pushed them,
/// in newtons, and how much of its moving, in joules, breaking joins may
/// take: while that lasts the force stays on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VoxelStrike {
    pub cells: Vec<IVec3>,
    pub force: Vec3,
    pub budget: f32,
}

/// How much energy a hit has, in joules, for each brick further round
/// where it hit that it may break joins; and how many bricks round at most.
const STRIKE_SPREAD: f32 = 1.0e5;
const STRIKE_FURTHEST: i32 = 6;

/// How many joules breaking a join takes, for each square metre of it.
pub(super) fn fracture(stuff: VoxelStuff) -> f64 {
    match stuff {
        VoxelStuff::Earth => 4.0e3,
        VoxelStuff::Stone => 1.5e4,
        VoxelStuff::Brick => 1.2e4,
        VoxelStuff::Wood => 2.0e4,
        VoxelStuff::Glass => 2.0e3,
    }
}

/// The forces of `strike` on the nodes of `graph` its voxels are in, shared
/// by how many of them each has: none where they have all gone.
fn strike_forces(graph: &Graph, strike: &VoxelStrike) -> Vec<(usize, D3)> {
    let mut counts: HashMap<usize, u32> = HashMap::new();
    for c in &strike.cells {
        if let Some(i) = graph.node_at(*c).filter(|&i| !graph.nodes[i].gone) {
            *counts.entry(i).or_default() += 1;
        }
    }
    let total: u32 = counts.values().sum();
    let force = [f64::from(strike.force.x), f64::from(strike.force.y), f64::from(strike.force.z)];
    let mut pushed: Vec<(usize, D3)> =
        counts.into_iter().map(|(i, n)| (i, scale(force, f64::from(n) / f64::from(total.max(1))))).collect();
    pushed.sort_by_key(|(i, _)| *i);
    pushed
}

/// The bricks of built voxels round `near` (voxels of bricks with built
/// voxels that touch what changed), as many as [`MOST_STRAIN_BRICKS`],
/// nearest first across the bricks.
pub(super) fn bricks_round(grid: &mut Grid, near: &[IVec3]) -> Vec<IVec3> {
    let mut seen: HashSet<IVec3> = HashSet::new();
    let mut order: Vec<IVec3> = Vec::new();
    for c in near {
        for side in SIDES.iter().chain(std::iter::once(&IVec3::ZERO)) {
            let b = (*c + *side).div_euclid(IVec3::splat(8));
            if seen.insert(b) && grid.touch(b).built > 0 {
                order.push(b);
            }
        }
    }
    let mut at = 0;
    while at < order.len() && order.len() < MOST_STRAIN_BRICKS {
        let b = order[at];
        at += 1;
        let touch = grid.touch(b);
        for (s, side) in SIDES.iter().enumerate() {
            if touch.sides[s] > 0 && seen.insert(b + *side) && order.len() < MOST_STRAIN_BRICKS {
                order.push(b + *side);
            }
        }
    }
    order
}

/// Finds the loads on what is built round `near` in `after` (the volume as
/// it is after a change, voxels in `near` changed), against what they were
/// at rest in `before` (or as `memory` keeps them), and what gives way,
/// round after round: given back a round at a time, the voxels to dig out
/// and the pieces they make, each round's taken out of `after_grid` too.
#[cfg(test)]
pub(super) fn strain(
    strain: VoxelStrain,
    before: &mut Grid,
    after: &mut Grid,
    near: &[IVec3],
    memory: &mut VoxelStrainMemory,
) -> VoxelStrainDone {
    struck(strain, before, after, near, memory, None)
}

/// As [`strain`], with what a body that hit it pushes on it for as long as
/// `strike`'s budget lasts, joins it breaks taking from that, and the
/// first rounds after given back as what the hit broke loose.
pub(super) fn struck(
    strain: VoxelStrain,
    before: &mut Grid,
    after: &mut Grid,
    near: &[IVec3],
    memory: &mut VoxelStrainMemory,
    strike: Option<&VoxelStrike>,
) -> VoxelStrainDone {
    let mut done = VoxelStrainDone::default();
    let all_near: Vec<IVec3>;
    let near = match strike {
        Some(strike) => {
            all_near = near.iter().chain(&strike.cells).copied().collect();
            &all_near[..]
        }
        None => near,
    };
    if strain == VoxelStrain::Off || near.is_empty() {
        return done;
    }
    let started = std::time::Instant::now();
    // Round what was built before the change and after it, as what a change adds bears on what was there.
    let mut bricks = bricks_round(before, near);
    let had: HashSet<IVec3> = bricks.iter().copied().collect();
    for b in bricks_round(after, near) {
        if !had.contains(&b) && bricks.len() < MOST_STRAIN_BRICKS * 2 {
            bricks.push(b);
        }
    }
    if bricks.is_empty() {
        return done;
    }
    // At rest: the loads before the change, for the joins not yet known.
    let at_rest = Graph::of(before, &bricks, &memory.cracked);
    let mut solver = None;
    let rest_loads = loads_by(strain, &at_rest, &mut solver, &[]);
    for (join, load) in at_rest.joins.iter().zip(&rest_loads) {
        memory.rest.entry(join.key).or_insert(*load);
    }
    // A join whose first voxel was dug out since is the one of the same face it was.
    let mut by_face: HashMap<(IVec3, u8), JoinLoad> = HashMap::new();
    for (key, load) in &memory.rest {
        by_face.entry((key.0, key.1)).or_insert(*load);
    }
    let rest_of =
        |key: &JoinKey| memory.rest.get(key).or_else(|| by_face.get(&(key.0, key.1))).copied().unwrap_or_default();
    let mut graph = Graph::of(after, &bricks, &memory.cracked);
    done.bricks = graph.nodes.iter().filter(|n| !n.gone).count();
    done.joins = graph.joins.len();
    let mut solver: Option<Solver> = None;
    let mut round = VoxelRound::default();
    let mut breaks = Breaks::new();
    // How near each join came to breaking, at the last loads found; which broke last, and which of those by bending.
    let mut strained = vec![0.0; graph.joins.len()];
    let mut broke_last = vec![false; graph.joins.len()];
    let mut last_loads: Option<Vec<JoinLoad>> = None;
    let mut bent = vec![false; graph.joins.len()];
    // What the hit still has to break joins with; and whether what it broke has yet to come loose: what comes loose
    // next, however many rounds on, is what the hit broke loose.
    let mut budget = strike.map_or(0.0, |strike| f64::from(strike.budget));
    let mut striking = strike.is_some_and(|strike| strike.force != Vec3::ZERO && strike.budget > 0.0);
    let mut struck_last = false;
    // A hit breaks only the joins round where it hit, a brick on every side of it and one more for each
    // [`STRIKE_SPREAD`] joules it has: what it leaves standing further off then bears its own weight, or gives way
    // under it.
    let spread = strike.map_or(1, |strike| (1 + (strike.budget / STRIKE_SPREAD) as i32).min(STRIKE_FURTHEST));
    let hit_bricks: HashSet<IVec3> = strike
        .into_iter()
        .flat_map(|strike| &strike.cells)
        .map(|c| c.div_euclid(IVec3::splat(8)))
        .collect::<HashSet<_>>()
        .into_iter()
        .flat_map(|b| {
            (-spread..=spread).flat_map(move |z| {
                (-spread..=spread).flat_map(move |y| (-spread..=spread).map(move |x| b + IVec3::new(x, y, z)))
            })
        })
        .collect();
    let by_hit = |graph: &Graph, j: usize| {
        let join = &graph.joins[j];
        hit_bricks.contains(&graph.nodes[join.a].brick) || join.b.is_some_and(|b| hit_bricks.contains(&graph.nodes[b].brick))
    };
    for _ in 0..MOST_ROUNDS {
        done.rounds += 1;
        // What has come loose first, whatever broke it.
        let loose = graph.unheld();
        if !loose.is_empty() {
            for set in loose {
                // What comes loose breaks apart along the joins that were nearly breaking too.
                let parts = split(&graph, &set, &strained);
                for &i in &set {
                    graph.nodes[i].gone = true;
                    for &j in &graph.of[i].clone() {
                        if !graph.joins[j].broken {
                            graph.joins[j].broken = true;
                            if let Some(solver) = solver.as_mut() {
                                solver.take(&graph, j);
                            }
                        }
                    }
                    if let Some(solver) = solver.as_mut() {
                        solver.forget(&graph, i);
                    }
                }
                // Each part's voxels, the crack between it and what it broke from wandering through the voxels
                // either side of their bricks' faces.
                let members: HashSet<usize> = set.iter().copied().collect();
                for part in parts {
                    // What of timber broke from what stands by bending, not by much, stays hinged there.
                    let inside: HashSet<usize> = part.iter().copied().collect();
                    let hinged: Vec<usize> = part
                        .iter()
                        .flat_map(|&i| graph.of[i].iter().copied())
                        .filter(|&j| {
                            let join = &graph.joins[j];
                            let other = if inside.contains(&join.a) { join.b } else { Some(join.a) };
                            let stands = other.is_none_or(|k| !members.contains(&k) && !graph.nodes[k].gone);
                            stands && broke_last[j] && bent[j] && bends(join.stuff)
                        })
                        .collect();
                    let voxels = cracked(after, &graph, &members, &part, &mut breaks);
                    let first = round.pieces.len();
                    take_set(after, voxels, &mut round);
                    let made = (first..round.pieces.len()).max_by_key(|&k| round.pieces[k].voxels.len());
                    if let (Some(piece), false) = (made, hinged.is_empty()) {
                        let mut point = [0.0; 3];
                        let (mut holds, mut bears) = (0.0, 0.0);
                        for &j in &hinged {
                            point = add(point, graph.joins[j].point);
                            holds += HELD_BENT * graph.joins[j].modulus;
                            bears += HELD_HANGING * graph.joins[j].section;
                        }
                        let point = scale(point, 1.0 / hinged.len() as f64);
                        let point = Vec3::new(point[0] as f32, point[1] as f32, point[2] as f32);
                        round.hinges.push(VoxelHinge { piece, point, holds: holds as f32, bears: bears as f32 });
                    }
                }
            }
            // What cracks left in the bricks come loose, this round or before, held to nothing that stands, goes too.
            let gone: HashSet<usize> = (0..graph.nodes.len()).filter(|&i| graph.nodes[i].gone).collect();
            let left = stranded(after, &graph, &gone);
            if !left.is_empty() {
                take_set(after, left, &mut round);
            }
            if !round.dig.is_empty() || round.broken > 0 {
                done.loose.push(std::mem::take(&mut round));
                if struck_last {
                    done.struck = done.loose.len();
                    struck_last = striking;
                }
            }
        }
        let pushed = match strike.filter(|_| striking) {
            Some(strike) => strike_forces(&graph, strike),
            None => Vec::new(),
        };
        striking &= !pushed.is_empty();
        let solving = std::time::Instant::now();
        let stale = solver.as_ref().map_or(0, |solver| solver.stale);
        let loads = loads_by(strain, &graph, &mut solver, &pushed);
        last_loads = Some(loads.clone());
        done.solving += solving.elapsed().as_secs_f32();
        if let Some(solver) = &solver {
            done.rows = solver.matrix.first.len();
            done.factored += done.rows - stale.min(done.rows);
        }
        // The joins over what they bear: the worst, and all nearly as bad.
        for (j, join) in graph.joins.iter().enumerate().filter(|(_, join)| !join.broken) {
            strained[j] = graph.over(j, loads[j], rest_of(&join.key));
        }
        let overs: Vec<(usize, f64)> = (0..graph.joins.len())
            .filter(|&j| !graph.joins[j].broken && strained[j] > 1.0 && (!striking || by_hit(&graph, j)))
            .map(|j| (j, strained[j]))
            .collect();
        let worst = overs.iter().map(|(_, o)| *o).fold(0.0, f64::max);
        if overs.is_empty() {
            if striking {
                // The hit broke nothing more: what is left is found again under its own weight.
                striking = false;
                continue;
            }
            break;
        }
        broke_last.fill(false);
        for (j, over) in overs {
            if over < worst * 0.5 {
                continue;
            }
            let [axial, shear, bend] = graph.over_each(j, loads[j], rest_of(&graph.joins[j].key));
            bent[j] = bend >= axial && bend >= shear;
            broke_last[j] = true;
            graph.joins[j].broken = true;
            memory.cracked.insert(graph.joins[j].key);
            if let Some(solver) = solver.as_mut() {
                solver.take(&graph, j);
            }
            round.broken += 1;
            done.broken += 1;
            if striking {
                let join = &graph.joins[j];
                let cost = fracture(join.stuff) * join.section;
                budget -= cost;
                done.spent += cost as f32;
                struck_last = true;
            }
        }
        if striking && budget <= 0.0 {
            striking = false;
        }
        let ends: Vec<usize> = (0..graph.nodes.len()).collect();
        if let Some(solver) = solver.as_mut() {
            for i in ends {
                solver.settle(&graph, i);
            }
        }
    }
    if !round.dig.is_empty() {
        done.loose.push(round);
        if struck_last {
            done.struck = done.loose.len();
        }
    }
    // Loads found last with the hit's force on are not what the joins bear at rest.
    if strike.is_some() && striking {
        last_loads = Some(loads_by(strain, &graph, &mut solver, &[]));
    }
    // Cracks whose bricks are gone are forgotten.
    let gone: HashSet<IVec3> = graph.nodes.iter().filter(|n| n.gone).map(|n| n.brick).collect();
    memory.cracked.retain(|key| !gone.contains(&key.0));
    memory.rest.retain(|key, _| !gone.contains(&key.0));
    // What a join bears as it did at rest is let go: a world loaded again finds it at rest as it is, the same. Only
    // what was loaded, or unloaded, by what changed is kept, which is what goes into its region files and over the
    // network.
    if let Some(loads) = &last_loads {
        let settled: Vec<JoinKey> = graph
            .joins
            .iter()
            .enumerate()
            .filter(|(_, join)| !join.broken)
            .filter(|(j, join)| {
                let rest = memory.rest.get(&join.key).copied().unwrap_or_default();
                graph.over_each(*j, loads[*j], rest).iter().all(|part| part.abs() < KEEP_AFTER)
            })
            .map(|(_, join)| join.key)
            .collect();
        for key in settled {
            memory.rest.remove(&key);
        }
    }
    done.seconds = started.elapsed().as_secs_f32();
    done
}

/// What share of the joins inside what comes loose, the nearest breaking,
/// it breaks apart along.
const SPLIT: f64 = 0.1;

/// The parts of the set of nodes `set` that hold together by the joins
/// that came no nearer breaking than all but the [`SPLIT`] worst of them,
/// and no nearer than bearing all they bear.
fn split(graph: &Graph, set: &[usize], strained: &[f64]) -> Vec<Vec<usize>> {
    let inside: HashSet<usize> = set.iter().copied().collect();
    let mut within: Vec<f64> = set
        .iter()
        .flat_map(|&i| graph.of[i].iter().copied())
        .filter(|&j| graph.joins[j].b.is_some() && !graph.joins[j].broken)
        .map(|j| strained[j])
        .collect();
    within.sort_by(f64::total_cmp);
    let worst = within.get(((within.len() as f64) * (1.0 - SPLIT)) as usize).copied().unwrap_or(f64::MAX);
    let breaks = worst.max(1.0);
    let mut seen: HashSet<usize> = HashSet::new();
    let mut parts = Vec::new();
    for &start in set {
        if !seen.insert(start) {
            continue;
        }
        let mut part = vec![start];
        let mut at = 0;
        while at < part.len() {
            let i = part[at];
            at += 1;
            for &j in &graph.of[i] {
                let join = &graph.joins[j];
                let Some(b) = join.b.filter(|_| !join.broken && strained[j] < breaks) else { continue };
                let other = if join.a == i { b } else { join.a };
                if inside.contains(&other) && seen.insert(other) {
                    part.push(other);
                }
            }
        }
        parts.push(part);
    }
    parts
}

/// How far a crack wanders from where it goes through, in voxels, each
/// way; and how far from the face between two bricks it may go through,
/// where what holds them together is thinnest.
const CRACK: f32 = 2.5;
const SHIFT: i32 = 5;

/// Where a crack goes through each face it breaks, by the face's axis, its
/// place along it and its bricks' corner across it: so many voxels up the
/// axis from the face.
type Breaks = HashMap<(usize, i32, IVec3), f32>;

/// Where between the bricks either side of the face square to `axis` at
/// `face` voxels, across from `corner` (a brick's least voxel), what holds
/// them together is thinnest: the plane, in voxels up the axis from the
/// face, with fewest pairs of built voxels across it within the face's
/// square, the nearest the face of those.
fn weakest(grid: &mut Grid, axis: usize, face: i32, corner: IVec3) -> f32 {
    weakest_section(grid, axis, face, corner).0 as f32
}

/// The weakest plane between two parts of bricks either side of the face
/// square to `axis` at `face` voxels, across from `corner`, those voxels
/// `mine` says are theirs: the plane, in voxels up the axis from the face;
/// how many pairs of their voxels hold across it; its section modulus and
/// second moment, in voxels, the least about either way across; and the
/// middle of its voxels, in voxels.
struct Found {
    plane: i32,
    pairs: u32,
    modulus: f64,
    inertia: f64,
    middle: D3,
}

fn section_of(mine: &dyn Fn(IVec3) -> bool, axis: usize, face: i32, corner: IVec3) -> Option<Found> {
    let (a, b) = match axis {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    };
    let mut best: Option<(i32, Vec<(i32, i32)>)> = None;
    for k in -SHIFT..=SHIFT {
        let mut held = Vec::new();
        for i in 0..8 {
            for j in 0..8 {
                let mut c = corner;
                c[a] += i;
                c[b] += j;
                c[axis] = face + k;
                let mut under = c;
                under[axis] -= 1;
                if mine(c) && mine(under) {
                    held.push((i, j));
                }
            }
        }
        if held.is_empty() {
            continue;
        }
        let better = best
            .as_ref()
            .is_none_or(|(at, kept)| held.len() < kept.len() || (held.len() == kept.len() && k.abs() < at.abs()));
        if better {
            best = Some((k, held));
        }
    }
    let (plane, held) = best?;
    let n = held.len() as f64;
    let about = |pick: fn(&(i32, i32)) -> i32| {
        let mean = held.iter().map(|p| f64::from(pick(p))).sum::<f64>() / n;
        let second = held.iter().map(|p| (f64::from(pick(p)) - mean).powi(2) + 1.0 / 12.0).sum::<f64>();
        let far = held.iter().map(|p| (f64::from(pick(p)) - mean).abs()).fold(0.0, f64::max) + 0.5;
        (mean, second, second / far)
    };
    let ((mean_a, second_a, modulus_a), (mean_b, second_b, modulus_b)) = (about(|p| p.0), about(|p| p.1));
    let mut middle = [0.0; 3];
    middle[a] = corner[a] as f64 + mean_a + 0.5;
    middle[b] = corner[b] as f64 + mean_b + 0.5;
    Some(Found {
        plane,
        pairs: held.len() as u32,
        modulus: modulus_a.min(modulus_b),
        inertia: second_a.min(second_b),
        middle,
    })
}

/// The plane [`weakest`] finds, in voxels up the axis from the face; how
/// many pairs of built voxels hold across it; and its section modulus in
/// cubic voxels, the least about either way across it.
fn weakest_section(grid: &mut Grid, axis: usize, face: i32, corner: IVec3) -> (i32, u32, f64) {
    let (a, b) = match axis {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    };
    let mut best: (u32, i32, Vec<(i32, i32)>) = (u32::MAX, 0, Vec::new());
    for k in -SHIFT..=SHIFT {
        let mut held = Vec::new();
        for i in 0..8 {
            for j in 0..8 {
                let mut c = corner;
                c[a] += i;
                c[b] += j;
                c[axis] = face + k;
                let mut under = c;
                under[axis] -= 1;
                if grid.class(c) == BUILT && grid.class(under) == BUILT {
                    held.push((i, j));
                }
            }
        }
        // A plane nothing holds across is not between these two bricks: what joins them goes round it.
        let bond = held.len() as u32;
        if bond > 0 && (bond < best.0 || (bond == best.0 && k.abs() < best.1.abs())) {
            best = (bond, k, held);
        }
    }
    let (bond, k, held) = best;
    if held.is_empty() {
        return (0, 0, 0.0);
    }
    // Bending about each way across: the second moment of its voxels about their middle, over how far the
    // furthest is.
    let n = held.len() as f64;
    let modulus = |pick: fn(&(i32, i32)) -> i32| {
        let mean = held.iter().map(|p| f64::from(pick(p))).sum::<f64>() / n;
        let second = held.iter().map(|p| (f64::from(pick(p)) - mean).powi(2) + 1.0 / 12.0).sum::<f64>();
        let far = held.iter().map(|p| (f64::from(pick(p)) - mean).abs()).fold(0.0, f64::max) + 0.5;
        second / far
    };
    (k, bond, modulus(|p| p.0).min(modulus(|p| p.1)))
}

/// How far the crack through the face of bricks square to axis `axis`, at
/// `face` voxels along it, lies from the face toward the higher side, at
/// (`u`, `w`) along the other two: smooth over a few voxels, rough at
/// each, the same from either side.
fn crack_at(axis: usize, face: i32, u: i32, w: i32) -> f32 {
    const SPAN: i32 = 4;
    let seed = 0xC4AC_u32.wrapping_add(axis as u32 * 977);
    let corner = |a: i32, b: i32| super::ground::hash(a, b, face, seed) as f32 / u32::MAX as f32 * 2.0 - 1.0;
    let (cu, cw) = (u.div_euclid(SPAN), w.div_euclid(SPAN));
    let (fu, fw) = ((u.rem_euclid(SPAN) as f32 + 0.5) / SPAN as f32, (w.rem_euclid(SPAN) as f32 + 0.5) / SPAN as f32);
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (eu, ew) = (ease(fu), ease(fw));
    let low = corner(cu, cw) + (corner(cu + 1, cw) - corner(cu, cw)) * eu;
    let high = corner(cu, cw + 1) + (corner(cu + 1, cw + 1) - corner(cu, cw + 1)) * eu;
    let smooth = low + (high - low) * ew;
    let rough = super::ground::hash(u, w, face, seed ^ 0x5EED) as f32 / u32::MAX as f32 - 0.5;
    (smooth * (CRACK - 0.6) + rough * 1.2).clamp(-CRACK, CRACK)
}

/// Whether node `k` is still among what may be cracked apart: standing,
/// or of the set `members` coming loose.
fn live(graph: &Graph, members: &HashSet<usize>, k: usize) -> bool {
    members.contains(&k) || !graph.nodes[k].gone
}

/// The built voxels that come loose with the nodes of `part`: those of its
/// parts of bricks, and of the parts beside them it broke from, on its side
/// of the crack through each face between them ([`crack_at`], centred
/// where what holds them together is thinnest), not the bricks' faces.
fn cracked(
    grid: &mut Grid,
    graph: &Graph,
    members: &HashSet<usize>,
    part: &[usize],
    breaks: &mut Breaks,
) -> Vec<IVec3> {
    let mine: HashSet<usize> = part.iter().copied().collect();
    let mut near: Vec<IVec3> = Vec::new();
    for &i in part {
        let b = graph.nodes[i].brick;
        for side in SIDES.iter().chain(std::iter::once(&IVec3::ZERO)) {
            let n = b + *side;
            if graph.labels.contains_key(&n) && !near.contains(&n) {
                near.push(n);
            }
        }
    }
    let mut voxels = Vec::new();
    for b in near {
        for i in 0..512 {
            let l = IVec3::new(i % 8, (i / 8) % 8, i / 64);
            let c = b * 8 + l;
            let Some(node) = graph.node_at(c) else { continue };
            if !live(graph, members, node) || grid.class(c) != BUILT {
                continue;
            }
            let own = mine.contains(&node);
            // The nearest face to a part on the other side of the crack, across from this voxel, within its wander.
            let mut nearest: Option<(f32, usize, i32, bool)> = None;
            for axis in 0..3 {
                for high in [false, true] {
                    let far = if high { 8.0 - (l[axis] as f32 + 0.5) } else { l[axis] as f32 + 0.5 };
                    if far > SHIFT as f32 + CRACK + 0.5 || nearest.is_some_and(|(d, ..)| d <= far) {
                        continue;
                    }
                    let face = (b[axis] + i32::from(high)) * 8;
                    let mut across = c;
                    across[axis] = if high { face } else { face - 1 };
                    let Some(other) = graph.node_at(across) else { continue };
                    if !live(graph, members, other) || mine.contains(&other) == own {
                        continue;
                    }
                    nearest = Some((far, axis, face, high));
                }
            }
            let goes = match nearest {
                None => own,
                Some((_, axis, face, high)) => {
                    let (u, w) = match axis {
                        0 => (c.y, c.z),
                        1 => (c.x, c.z),
                        _ => (c.x, c.y),
                    };
                    // How far up the axis from the face, and the crack's place there: the part is the side the crack
                    // leaves it.
                    let up = c[axis] as f32 + 0.5 - face as f32;
                    let mut square = b * 8;
                    square[axis] = 0;
                    let through =
                        *breaks.entry((axis, face, square)).or_insert_with(|| weakest(grid, axis, face, b * 8));
                    let crack = (through + crack_at(axis, face, u, w)).clamp(-7.5, 7.5);
                    let part_is_up = own != high;
                    if part_is_up { up > crack } else { up < crack }
                }
            };
            if goes {
                voxels.push(c);
            }
        }
    }
    voxels
}

/// The built voxels cracks left in the nodes of `members`, which have come
/// loose, that touch nothing that holds or a built voxel of a node still
/// standing, through each other or at once.
fn stranded(grid: &mut Grid, graph: &Graph, members: &HashSet<usize>) -> Vec<IVec3> {
    let mut left: Vec<IVec3> = Vec::new();
    let bricks: HashSet<IVec3> = members.iter().map(|&i| graph.nodes[i].brick).collect();
    for b in bricks {
        for i in 0..512 {
            let c = b * 8 + IVec3::new(i % 8, (i / 8) % 8, i / 64);
            if graph.node_at(c).is_some_and(|k| members.contains(&k)) && grid.class(c) == BUILT {
                left.push(c);
            }
        }
    }
    if left.is_empty() {
        return left;
    }
    let all: HashSet<IVec3> = left.iter().copied().collect();
    let mut held: HashSet<IVec3> = HashSet::new();
    let mut queue: Vec<IVec3> = Vec::new();
    for &c in &left {
        let touches = SIDES.iter().any(|side| {
            let n = c + *side;
            if all.contains(&n) {
                return false;
            }
            match grid.class(n) {
                HOLDS => true,
                // A built voxel of a part still standing, or of no part gone over, which holds as built past them does.
                BUILT => graph.node_at(n).is_none_or(|k| !graph.nodes[k].gone),
                _ => false,
            }
        });
        if touches && held.insert(c) {
            queue.push(c);
        }
    }
    while let Some(c) = queue.pop() {
        for side in SIDES {
            let n = c + side;
            if all.contains(&n) && held.insert(n) {
                queue.push(n);
            }
        }
    }
    left.into_iter().filter(|c| !held.contains(c)).collect()
}

/// Takes `voxels` out of `grid` into `round`: each set of them that touch
/// a piece, or crumbs where too few.
fn take_set(grid: &mut Grid, voxels: Vec<IVec3>, round: &mut VoxelRound) {
    let all: HashSet<IVec3> = voxels.iter().copied().collect();
    let mut seen: HashSet<IVec3> = HashSet::new();
    for &start in &voxels {
        if !seen.insert(start) {
            continue;
        }
        let mut set = vec![start];
        let mut at = 0;
        while at < set.len() {
            let c = set[at];
            at += 1;
            for side in SIDES {
                let n = c + side;
                if all.contains(&n) && seen.insert(n) {
                    set.push(n);
                }
            }
        }
        set.sort_by_key(|c| [c.z, c.y, c.x]);
        if set.len() >= super::collapse::CRUMBS {
            round.pieces.push(piece_of(grid, &set));
        } else {
            let b = set[0].div_euclid(IVec3::splat(8));
            round.crumbs.push(((b * 8).as_vec3() + 4.0) * grid.voxel);
        }
        round.dig.extend(set.iter().copied());
    }
    for c in &voxels {
        grid.take(*c);
    }
}

#[cfg(test)]
mod tests {
    use voxear_core::math::Quat;

    use super::super::collapse::tests::{flat, house};
    use super::*;
    use crate::{VoxelEdit, VoxelMaterial, VoxelVolume};

    fn joins_of(volume: &VoxelVolume, near: &[IVec3]) -> usize {
        let mut grid = Grid::new(volume, None);
        let bricks = bricks_round(&mut grid, near);
        Graph::of(&mut grid, &bricks, &HashSet::new()).joins.len()
    }

    /// The loads of the graph round `near` in `volume`, by both ways.
    fn both(volume: &VoxelVolume, near: &[IVec3]) -> (Vec<JoinLoad>, Vec<JoinLoad>, f32, f32) {
        let mut grid = Grid::new(volume, None);
        let bricks = bricks_round(&mut grid, near);
        let graph = Graph::of(&mut grid, &bricks, &HashSet::new());
        let started = std::time::Instant::now();
        let paths = path_loads(&graph);
        let path_time = started.elapsed().as_secs_f32();
        let started = std::time::Instant::now();
        let solved = Solver::new(&graph).loads(&graph, &[]);
        (paths, solved, path_time, started.elapsed().as_secs_f32())
    }

    #[test]
    fn a_column_bears_its_weight_pushed_and_a_beam_out_of_a_wall_bends() {
        let mut volume = flat();
        // A stone column a quarter metre square and 2 m tall on the ground.
        volume.edits.push(VoxelEdit::boxed(
            Vec3::new(4.0, 1.0, 4.0),
            Vec3::new(0.5, 2.0, 0.5),
            Quat::IDENTITY,
            Some(VoxelMaterial::Ashlar),
        ));
        let near = [IVec3::new(60, 40, 60)];
        let (paths, solved, ..) = both(&volume, &near);
        let mut grid = Grid::new(&volume, None);
        let bricks = bricks_round(&mut grid, &near);
        let graph = Graph::of(&mut grid, &bricks, &HashSet::new());
        let weight: f64 = graph.nodes.iter().map(|n| n.mass * GRAVITY).sum();
        // Held at its foot, pushed by all of it.
        let held: Vec<usize> = (0..graph.joins.len()).filter(|&j| graph.joins[j].b.is_none()).collect();
        for loads in [&paths, &solved] {
            let push: f64 = held
                .iter()
                .map(|&j| -(f64::from(loads[j].pull) * graph.joins[j].normal[1] + f64::from(loads[j].shear[1])))
                .sum();
            assert!((push - weight).abs() < weight * 0.02, "pushed {push} N of {weight}");
        }
        // A beam out of a wall, a metre and a half: bent most where it leaves the wall, by both.
        let mut volume = flat();
        let edits = &mut volume.edits;
        edits.push(VoxelEdit::boxed(
            Vec3::new(4.0, 1.0, 4.0),
            Vec3::new(0.5, 3.0, 2.0),
            Quat::IDENTITY,
            Some(VoxelMaterial::Ashlar),
        ));
        edits.push(VoxelEdit::boxed(
            Vec3::new(5.0, 3.0, 4.0),
            Vec3::new(1.5, 0.5, 0.5),
            Quat::IDENTITY,
            Some(VoxelMaterial::Planks),
        ));
        let near = [IVec3::new(90, 52, 64)];
        let (paths, solved, ..) = both(&volume, &near);
        let mut grid = Grid::new(&volume, None);
        let bricks = bricks_round(&mut grid, &near);
        let graph = Graph::of(&mut grid, &bricks, &HashSet::new());
        // The beam's joins along X, by how far out they are.
        let mut beam: Vec<(f64, usize)> = (0..graph.joins.len())
            .filter(|&j| {
                graph.joins[j].b.is_some() && graph.joins[j].normal[0].abs() > 0.9 && graph.joins[j].point[0] > 4.3
            })
            .map(|j| (graph.joins[j].point[0], j))
            .collect();
        beam.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert!(beam.len() >= 2, "{beam:?}");
        let moment = |loads: &[JoinLoad], j: usize| length(loads[j].moment.map(f64::from));
        for loads in [&paths, &solved] {
            let at_wall = beam.iter().filter(|(x, _)| *x < 4.6).map(|(_, j)| moment(loads, *j)).fold(0.0, f64::max);
            let out = beam.iter().filter(|(x, _)| *x > 5.2).map(|(_, j)| moment(loads, *j)).fold(0.0, f64::max);
            assert!(at_wall > out * 2.0 && at_wall > 100.0, "{at_wall} N m at the wall, {out} out");
        }
    }

    #[test]
    fn a_house_at_rest_stands_and_its_corner_blown_out_brings_its_roof_down_by_either_way() {
        for way in [VoxelStrain::Paths, VoxelStrain::Solved] {
            let mut volume = flat();
            house(&mut volume, Vec3::new(4.0, 1.0, 4.0), 5.0, 4.0, 2.5);
            volume.strain = way;
            // At rest nothing gives way.
            let near = [IVec3::new(64, 40, 64)];
            let mut memory = VoxelStrainMemory::default();
            let (mut a, mut b) = (Grid::new(&volume, None), Grid::new(&volume, None));
            let done = strain(way, &mut a, &mut b, &near, &mut memory);
            assert!(done.loose.is_empty() && done.broken == 0, "{way:?} at rest: {done:?}");
            // The corner blown out, a ball 3.6 m across, high on the wall.
            let mut memory = VoxelStrainMemory::default();
            let blast = super::super::collapse::VoxelBlast { at: Vec3::new(4.0, 2.5, 4.0), radius: 1.8 };
            let (_, blasted) = super::super::collapse::blast(&volume, blast, &mut memory);
            eprintln!("{way:?}: {} dug, {} loose at once", blasted.dug, blasted.settled.loosened.loose);
            let done = blasted.settled.strain;
            let loose: usize = done.loose.iter().map(|r| r.dig.len()).sum();
            eprintln!(
                "{way:?}: {} bricks, {} joins, {} rounds, {} broken, {} voxels loose in {} release rounds, {:.1} ms, solving {:.1} ms, {} of {} rows a round factored",
                done.bricks,
                done.joins,
                done.rounds,
                done.broken,
                loose,
                done.loose.len(),
                done.seconds * 1000.0,
                done.solving * 1000.0,
                done.factored / done.rounds.max(1),
                done.rows
            );
            assert!(done.broken > 0 && loose > 3000, "{way:?}: the roof over the corner comes down: {loose}");
            // Not the whole house.
            let all = joins_of(&volume, &near);
            assert!(all > 0);
        }
    }

    #[test]
    fn what_gives_way_cracks_through_the_voxels_not_along_its_bricks_faces() {
        let mut volume = flat();
        house(&mut volume, Vec3::new(4.0, 1.0, 4.0), 5.0, 4.0, 2.5);
        let blast = super::super::collapse::VoxelBlast { at: Vec3::new(4.0, 2.5, 4.0), radius: 1.8 };
        let (_, dug, _) = super::super::collapse::blast_dig(&volume, blast);
        let dug: HashSet<IVec3> = dug.into_iter().collect();
        let mut memory = VoxelStrainMemory::default();
        let (_, done) = super::super::collapse::blast(&volume, blast, &mut memory);
        let loose: HashSet<IVec3> =
            done.settled.strain.loose.iter().flat_map(|round| round.dig.iter().copied()).collect();
        assert!(loose.len() > 3000, "{}", loose.len());
        // Where what came loose meets what stands, the faces between them: on the bricks' faces, or through them.
        let mut was = Grid::new(&volume, None);
        let (mut on_faces, mut through) = (0, 0);
        for c in &loose {
            for side in SIDES {
                let n = *c + side;
                if loose.contains(&n) || dug.contains(&n) || was.class(n) != BUILT {
                    continue;
                }
                let across = if side.cmplt(IVec3::ZERO).any() { *c } else { n };
                let axis = (0..3).find(|&a| side[a] != 0).unwrap();
                if across[axis].rem_euclid(8) == 0 { on_faces += 1 } else { through += 1 }
            }
        }
        eprintln!("cracks: {through} faces through bricks, {on_faces} on their faces");
        assert!(through > on_faces, "the crack wanders through the voxels: {through} through, {on_faces} on faces");
        // Nothing left floating: every built voxel left in the bricks that came loose still touches what stands.
        let mut after = (*volume.changes).clone();
        for c in dug.iter().chain(&loose) {
            after.set(*c, None);
        }
        let left = VoxelVolume { changes: std::sync::Arc::new(after), ..volume.clone() };
        let (_, again) = super::super::collapse::loosen(&left, &loose.iter().copied().collect::<Vec<_>>());
        assert_eq!(again.loose, 0, "nothing hangs from nothing after the cracks");
    }

    #[test]
    fn a_beam_overloaded_breaks_where_it_is_thinnest_not_at_its_bricks_faces() {
        use crate::{VoxelKind, VoxelMaterial};
        let mut volume = flat();
        let edits = &mut volume.edits;
        // A wall, and a beam of planks two metres out of it, half a metre square.
        edits.push(VoxelEdit::boxed(
            Vec3::new(4.0, 1.0, 4.0),
            Vec3::new(0.5, 4.0, 2.0),
            Quat::IDENTITY,
            Some(VoxelMaterial::Ashlar),
        ));
        edits.push(VoxelEdit::boxed(
            Vec3::new(5.25, 3.0, 4.25),
            Vec3::new(2.0, 0.5, 0.5),
            Quat::IDENTITY,
            Some(VoxelMaterial::Planks),
        ));
        // Notched three voxels into a brick, x 75 of the brick from 72 to 79: two rows of eight left across it.
        let mut changes = (*volume.changes).clone();
        for y in 48..54 {
            for z in 64..72 {
                changes.set(IVec3::new(75, y, z), None);
            }
        }
        volume.changes = std::sync::Arc::new(changes);
        // A stone laid on its end, which it bears no more.
        let mut loaded = (*volume.changes).clone();
        let stone = VoxelKind { material: VoxelMaterial::Ashlar, tint: None, anchored: false };
        let mut placed = Vec::new();
        for x in 92..100 {
            for y in 56..104 {
                for z in 64..72 {
                    loaded.set(IVec3::new(x, y, z), Some(stone));
                    placed.push(IVec3::new(x, y, z));
                }
            }
        }
        let after = VoxelVolume { changes: std::sync::Arc::new(loaded), ..volume.clone() };
        let (mut a, mut b) = (Grid::new(&volume, None), Grid::new(&after, None));
        let mut memory = VoxelStrainMemory::default();
        let done = strain(VoxelStrain::Solved, &mut a, &mut b, &placed, &mut memory);
        let loose: Vec<IVec3> = done.loose.iter().flat_map(|round| round.dig.iter().copied()).collect();
        assert!(done.broken > 0 && !loose.is_empty(), "{done:?}");
        // What fell breaks off at the notch, its crack wandering a little about it, not at the bricks' faces at 72
        // or 80: of the three layers of the beam before the notch, a few voxels at most go with it.
        let beam: Vec<&IVec3> = loose.iter().filter(|c| c.y < 56).collect();
        let from = beam.iter().map(|c| c.x).min().unwrap();
        let before = beam.iter().filter(|c| c.x < 75).count();
        eprintln!("the beam broke at x {from}, {} voxels of it fell, {before} of them before the notch", beam.len());
        assert!(from > 72 && before < 24, "broke at {from}, {before} before the notch");
        assert!(beam.iter().any(|c| c.x == 76) && beam.len() > 1000, "the beam past the notch fell");
    }

    /// A beam of planks two metres out of a wall, notched `notch` rows deep three voxels into a brick, a stone
    /// `wide` voxels square and `tall` voxels laid on its end: how many joins broke and what fell.
    fn loaded_beam(notch: i32, wide: i32, tall: i32) -> (usize, Vec<IVec3>) {
        use crate::{VoxelKind, VoxelMaterial};
        let mut volume = flat();
        let edits = &mut volume.edits;
        edits.push(VoxelEdit::boxed(
            Vec3::new(4.0, 1.0, 4.0),
            Vec3::new(0.5, 4.0, 2.0),
            Quat::IDENTITY,
            Some(VoxelMaterial::Ashlar),
        ));
        edits.push(VoxelEdit::boxed(
            Vec3::new(5.25, 3.0, 4.25),
            Vec3::new(2.0, 0.5, 0.5),
            Quat::IDENTITY,
            Some(VoxelMaterial::Planks),
        ));
        let mut changes = (*volume.changes).clone();
        for y in 48..48 + notch {
            for z in 64..72 {
                changes.set(IVec3::new(75, y, z), None);
            }
        }
        volume.changes = std::sync::Arc::new(changes);
        let mut loaded = (*volume.changes).clone();
        let stone = VoxelKind { material: VoxelMaterial::Ashlar, tint: None, anchored: false };
        let mut placed = Vec::new();
        for x in 100 - wide..100 {
            for y in 56..56 + tall {
                for z in 68 - wide / 2..68 + (wide + 1) / 2 {
                    loaded.set(IVec3::new(x, y, z), Some(stone));
                    placed.push(IVec3::new(x, y, z));
                }
            }
        }
        let after = VoxelVolume { changes: std::sync::Arc::new(loaded), ..volume.clone() };
        let (mut a, mut b) = (Grid::new(&volume, None), Grid::new(&after, None));
        let mut memory = VoxelStrainMemory::default();
        let done = strain(VoxelStrain::Solved, &mut a, &mut b, &placed, &mut memory);
        (done.broken, done.loose.iter().flat_map(|round| round.dig.iter().copied()).collect())
    }

    #[test]
    fn which_join_breaks_is_where_the_voxels_holding_it_are_fewest() {
        // A stone the whole beam bears, which the notched one does not: its join through the notch is held by a
        // quarter of the voxels, and bears bending a sixteenth as well.
        let (whole, fell) = loaded_beam(0, 4, 1);
        eprintln!("whole: {whole} broken, {} fell", fell.len());
        assert!(fell.is_empty(), "the whole beam bears it: {whole} broken");
        let (notched, fell) = loaded_beam(6, 4, 1);
        eprintln!("notched: {notched} broken, {} fell", fell.len());
        let beam: Vec<&IVec3> = fell.iter().filter(|c| c.y < 56).collect();
        assert!(notched > 0 && beam.len() > 1000, "the notched beam breaks: {notched} broken, {} fell", beam.len());
        let from = beam.iter().map(|c| c.x).min().unwrap();
        assert!(from > 72, "at its notch: {from}");
    }

    #[test]
    fn walls_through_the_same_bricks_that_dont_touch_are_parts_of_their_own() {
        use crate::VoxelMaterial;
        let mut volume = flat();
        // Two walls two voxels thick and two voxels apart, through the same row of bricks along X.
        let edits = &mut volume.edits;
        for z in [4.0 + 2.0 / 16.0, 4.0 + 6.0 / 16.0] {
            let wall = VoxelEdit::boxed(
                Vec3::new(5.0, 1.0, z),
                Vec3::new(2.0, 1.0, 2.0 / 16.0),
                Quat::IDENTITY,
                Some(VoxelMaterial::Ashlar),
            );
            edits.push(wall);
        }
        let mut grid = Grid::new(&volume, None);
        let near = [IVec3::new(80, 20, 66)];
        let bricks = bricks_round(&mut grid, &near);
        let graph = Graph::of(&mut grid, &bricks, &HashSet::new());
        let parts_per_brick = graph.nodes.len() as f32 / bricks.len() as f32;
        assert!(parts_per_brick > 1.9, "two parts a brick: {} in {} bricks", graph.nodes.len(), bricks.len());
        // No join between the walls' parts: each joins its own wall's alone.
        let wall_of = |k: usize| graph.node_at(IVec3::new(80, 20, 66)) == Some(k);
        let first = (0..graph.nodes.len()).find(|&k| wall_of(k)).unwrap();
        let other = graph.node_at(IVec3::new(80, 20, 70)).unwrap();
        assert_ne!(first, other);
        let joined = graph
            .joins
            .iter()
            .any(|j| j.b.is_some() && ((j.a == first && j.b == Some(other)) || (j.a == other && j.b == Some(first))));
        assert!(!joined);
    }

    #[test]
    fn a_thinner_post_takes_less_of_what_it_holds_up_with_its_neighbours() {
        use crate::VoxelMaterial;
        // A slab of stone on three posts of timber; the middle one whole, then notched to a quarter of its section.
        let pushed = |notch: bool| {
            let mut volume = flat();
            let edits = &mut volume.edits;
            for x in [3.0, 6.0, 9.0] {
                edits.push(VoxelEdit::boxed(
                    Vec3::new(x, 1.0, 4.0),
                    Vec3::new(0.5, 2.0, 0.5),
                    Quat::IDENTITY,
                    Some(VoxelMaterial::Planks),
                ));
            }
            edits.push(VoxelEdit::boxed(
                Vec3::new(6.0, 3.0, 4.0),
                Vec3::new(7.0, 0.5, 1.0),
                Quat::IDENTITY,
                Some(VoxelMaterial::Ashlar),
            ));
            if notch {
                // Half a metre up, three voxels into a brick: a ring cut out, leaving four voxels by four.
                let mut changes = (*volume.changes).clone();
                for x in 92..100 {
                    for z in 60..68 {
                        if !(94..98).contains(&x) || !(62..66).contains(&z) {
                            changes.set(IVec3::new(x, 27, z), None);
                        }
                    }
                }
                volume.changes = std::sync::Arc::new(changes);
            }
            let mut grid = Grid::new(&volume, None);
            let bricks = bricks_round(&mut grid, &[IVec3::new(96, 50, 64)]);
            let graph = Graph::of(&mut grid, &bricks, &HashSet::new());
            let loads = Solver::new(&graph).loads(&graph, &[]);
            // What each post's foot pushes on the ground with, by post.
            let mut feet = [0.0f64; 3];
            for (j, join) in graph.joins.iter().enumerate() {
                if join.b.is_none() && join.normal[1] > 0.9 && join.point[1] < 1.2 {
                    let post = ((join.point[0] - 1.5) / 3.0).floor().clamp(0.0, 2.0) as usize;
                    feet[post] += -f64::from(loads[j].pull);
                }
            }
            feet
        };
        let (whole, notched) = (pushed(false), pushed(true));
        eprintln!("posts' feet pushed, whole {whole:?}, notched {notched:?}");
        assert!(
            notched[1] < whole[1] * 0.97,
            "the notched middle post bears less: {} against {}",
            notched[1],
            whole[1]
        );
        assert!(notched[0] + notched[2] > whole[0] + whole[2], "and its neighbours more");
    }

    /// A floor `long` metres out from a wall to a post, of `floor`, the post blown out: what came loose and how.
    fn floor_on_a_post(long: f32, floor: crate::VoxelMaterial) -> VoxelStrainDone {
        use crate::VoxelMaterial;
        let mut volume = flat();
        let edits = &mut volume.edits;
        edits.push(VoxelEdit::boxed(
            Vec3::new(4.0, 1.0, 4.0),
            Vec3::new(0.5, 3.5, 3.0),
            Quat::IDENTITY,
            Some(VoxelMaterial::Ashlar),
        ));
        let far = 4.25 + long;
        edits.push(VoxelEdit::boxed(
            Vec3::new(far - 0.25, 1.0, 4.0),
            Vec3::new(0.5, 2.5, 0.5),
            Quat::IDENTITY,
            Some(VoxelMaterial::Ashlar),
        ));
        edits.push(VoxelEdit::boxed(
            Vec3::new(4.25 + long * 0.5, 3.5, 4.0),
            Vec3::new(long, 0.25, 2.0),
            Quat::IDENTITY,
            Some(floor),
        ));
        let mut memory = VoxelStrainMemory::default();
        let blast = super::super::collapse::VoxelBlast { at: Vec3::new(far - 0.25, 2.0, 4.0), radius: 0.7 };
        let (_, done) = super::super::collapse::blast(&volume, blast, &mut memory);
        done.settled.strain
    }

    #[test]
    fn a_timber_floor_whose_post_is_blown_out_stays_hinged_to_its_wall_and_stone_snaps() {
        let done = floor_on_a_post(1.5, crate::VoxelMaterial::Planks);
        let hinges: Vec<&VoxelHinge> = done.loose.iter().flat_map(|round| round.hinges.iter()).collect();
        assert_eq!(hinges.len(), 1, "{hinges:?}");
        let hinge = hinges[0];
        // At the wall's face, the floor's middle across, and holding a few kilonewton metres bent; the floor beside
        // the wall hinged, the end the post held falling with what is left of the post.
        assert!((hinge.point.x - 4.5).abs() < 0.3 && (hinge.point.z - 4.0).abs() < 0.1, "{hinge:?}");
        assert!(hinge.holds > 1000.0 && hinge.holds < 50_000.0 && hinge.bears > 1000.0, "{hinge:?}");
        let round = done.loose.iter().find(|round| !round.hinges.is_empty()).unwrap();
        let sizes: Vec<(usize, IVec3)> = round.pieces.iter().map(|p| (p.voxels.len(), p.low)).collect();
        let piece = &round.pieces[hinge.piece];
        assert!(
            piece.voxels.len() > 800 && piece.low.x < 72,
            "the floor by the wall is the hinged piece: {} of {sizes:?}",
            hinge.piece
        );
        // Stone snaps clean.
        let done = floor_on_a_post(1.5, crate::VoxelMaterial::Flagstones);
        assert!(done.loose.iter().all(|round| round.hinges.is_empty()) && !done.loose.is_empty());
    }

    #[test]
    fn what_joins_bore_at_rest_is_kept_with_the_changes_through_region_files_and_deltas() {
        let mut memory = VoxelStrainMemory::default();
        let load = JoinLoad { pull: -12_345.6, shear: [1.5, -2.25, 1.0e6], moment: [0.0, 77.7, -3.3e-3] };
        memory.rest.insert((IVec3::new(3, 5, -7), 2, 9), load);
        memory.rest.insert((IVec3::new(-300, 2, 40), HELD, 0), JoinLoad { pull: 5.0, ..JoinLoad::default() });
        memory.cracked.insert((IVec3::new(3, 5, -7), 4, 9));
        let mut changes = crate::VoxelChanges::default();
        memory.keep_in(&mut changes);
        // Through region files.
        let regions = changes.regions();
        let back = crate::VoxelChanges::from_regions(regions.iter().map(|(_, bytes)| bytes.as_slice())).unwrap();
        assert_eq!(back, changes);
        let read = VoxelStrainMemory::of(&back);
        assert_eq!(read.cracked, memory.cracked);
        assert_eq!(read.rest.len(), 2);
        let kept = read.rest[&(IVec3::new(3, 5, -7), 2, 9)];
        let near = |a: f32, b: f32| (a - b).abs() <= b.abs() * 0.004 + 1e-6;
        let numbers = |l: JoinLoad| [l.pull, l.shear[0], l.shear[1], l.shear[2], l.moment[0], l.moment[1], l.moment[2]];
        assert!(numbers(kept).iter().zip(numbers(load)).all(|(a, b)| near(*a, b)), "{kept:?} against {load:?}");
        // Through a delta, as the network sends it: another machine's changes become these.
        let mut theirs = crate::VoxelChanges::default();
        let delta = changes.delta_from(&theirs);
        assert!(!delta.is_empty());
        let sent = crate::VoxelDelta::from_bytes(&delta.to_bytes()).unwrap();
        theirs.apply_delta(&sent);
        assert_eq!(theirs, changes);
        let bytes: usize = regions.iter().map(|(_, b)| b.len()).sum();
        eprintln!("three joins kept in {bytes} bytes of region files, {} of delta", delta.to_bytes().len());
    }

    #[test]
    fn a_house_loaded_again_between_two_blasts_gives_way_as_one_never_saved() {
        let mut volume = flat();
        house(&mut volume, Vec3::new(4.0, 1.0, 4.0), 5.0, 4.0, 2.5);
        let first = super::super::collapse::VoxelBlast { at: Vec3::new(4.0, 2.0, 4.0), radius: 1.3 };
        let second = super::super::collapse::VoxelBlast { at: Vec3::new(5.6, 3.2, 4.0), radius: 0.9 };
        // As the engine does: what the joins bore at rest read from the changes and kept back in them.
        let blast = |volume: &VoxelVolume, blast| {
            let mut memory = VoxelStrainMemory::of(&volume.changes);
            let (mut changes, done) = super::super::collapse::blast(volume, blast, &mut memory);
            for round in &done.settled.strain.loose {
                round.dig.iter().for_each(|c| drop(changes.set(*c, None)));
            }
            memory.keep_in(&mut changes);
            let loose: usize = done.settled.strain.loose.iter().map(|round| round.dig.len()).sum();
            (VoxelVolume { changes: std::sync::Arc::new(changes), ..volume.clone() }, loose)
        };
        let (damaged, _) = blast(&volume, first);
        assert!(damaged.changes.strain().count() > 50, "what its joins bore at rest is kept");
        let (_, kept) = blast(&damaged, second);
        // Saved and loaded again between them.
        let regions = damaged.changes.regions();
        let loaded = crate::VoxelChanges::from_regions(regions.iter().map(|(_, b)| b.as_slice())).unwrap();
        let reloaded = VoxelVolume { changes: std::sync::Arc::new(loaded), ..damaged.clone() };
        let (_, again) = blast(&reloaded, second);
        // Forgotten, as before it was kept: the damaged house taken as at rest.
        let mut forgot = (*damaged.changes).clone();
        VoxelStrainMemory::default().keep_in(&mut forgot);
        let (_, forgotten) = blast(&VoxelVolume { changes: std::sync::Arc::new(forgot), ..damaged.clone() }, second);
        eprintln!("the second blast lets {kept} voxels go, loaded again {again}, its rest forgotten {forgotten}");
        assert_eq!(kept, again, "loaded again, it gives way as it would have");
    }

    #[test]
    fn measure_the_two_ways_on_a_large_house() {
        let mut volume = flat();
        house(&mut volume, Vec3::new(2.0, 1.0, 2.0), 10.0, 8.0, 5.0);
        let near = [IVec3::new(32, 40, 32)];
        let (paths, solved, path_time, solve_time) = both(&volume, &near);
        let mut grid = Grid::new(&volume, None);
        let bricks = bricks_round(&mut grid, &near);
        eprintln!(
            "{} bricks, {} joins: paths {:.2} ms, solved {:.1} ms",
            bricks.len(),
            paths.len(),
            path_time * 1000.0,
            solve_time * 1000.0
        );
        assert_eq!(paths.len(), solved.len());
    }
}
