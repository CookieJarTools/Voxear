//! What an endless Voxel Volume's voxels are, worked out on the CPU as the
//! GPU makes them (`shaders/voxel_world.slang`), to the voxel: its own
//! ground's hills, or its generator's height, or its generator's Volume
//! with its overhangs and caves; the floor solid; its trees' logs and
//! leaves, placed by the same hashes on the same ground; and its edits over
//! that, in order, the Voxel Prints printed into it with them. Its grass
//! and flowers are left out. Every machine finds the same, as an edit sent
//! over the network wants.
//!
//! Rays ([`super::ray`]) and collision ([`VoxelSolids`]) both ask it.

use std::sync::{Arc, Mutex};

use voxear_core::math::{IVec3, Vec3};
use voxear_terrain::coord_hash::CoordMap;

use super::{
    MOST_VOXELS_A_METRE, VoxelGround, VoxelHeld, VoxelVolume,
    edit::Fixed,
    edit_index::{self, EditIndex},
    growth::{self, Growth},
    rivers::{self, RiverLayer},
    trees::{self, AIR, GROUND, LOG, Tree, Woods},
};

/// What the ground is at a column, as the GPU's tops pass numbers it.
pub(super) const GRASS: u32 = 0;
pub(super) const ROCK: u32 = 1;
pub(super) const SAND: u32 = 2;
pub(super) const SNOW: u32 = 3;
pub(super) const GRAVEL: u32 = 4;

/// How far a ray's step looks for trees, in voxels, and for edits filled, in metres.
const TREE_LOOK: f32 = 96.0;
const FILL_LOOK: f32 = 16.0;

/// A generator's Volume where the GPU runs it: none where it leaves it out,
/// as the ground is then its height made solid.
/// How many voxel columns apart what a Volume's columns read between is made
/// (`SPREAD_APART` in voxel_world.slang, as `Volume::carried_grid` makes it).
const CARRIED_APART: i32 = 4;

fn gpu_volume(generator: &super::VoxelGenerator) -> Option<voxear_terrain::generate::Volume<'_>> {
    generator.world.volume().filter(|_| super::endless::gpu_runs_volume(&generator.world))
}

/// What made a voxel of an endless volume ([`Ground::made_in`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Made {
    Air,
    /// Carved out by an edit, or dug out a voxel at a time.
    Carved,
    /// The ground as it is made.
    Ground,
    /// A tree's log.
    Log,
    /// Filled by the edit at that place in the list, or printed by it.
    Edit(u32, VoxelHeld),
    /// Placed a voxel at a time, by its kind's code.
    Placed(u8),
}

/// What the ground of an endless volume is, voxel by voxel, with what was
/// worked out kept.
pub(super) struct Ground<'a> {
    pub volume: &'a VoxelVolume,
    pub voxel: f32,
    pub tall: i32,
    /// Whether its bottom voxels are solid (see [`has_floor`]).
    pub floor: bool,
    woods: Option<&'a Woods>,
    /// How many voxels tall the GPU's columns are, which a tree's foot must
    /// stand under.
    rows: i32,
    seed: u32,
    heights: CoordMap<(i32, i32), i32>,
    /// What a generator's Volume's columns carry up to their cells.
    columns: CoordMap<(i32, i32), Vec<f32>>,
    /// The tree each cell holds, where it has one.
    cells: CoordMap<(i32, i32), Option<Tree>>,
    /// Trees placed kept between one ground and the next of the same volume.
    shared: Option<&'a Mutex<Cells>>,
    /// Its generator's rivers, where it runs any.
    rivers: Option<Arc<RiverLayer>>,
    /// Each edit asked about, in whole numbers, by its place in the list.
    fixed: CoordMap<usize, Fixed>,
    /// The World Areas its trees keep within or out of, where any does.
    growth: Option<Growth>,
    /// Its edits by where they reach.
    index: Arc<EditIndex>,
}

/// The tree each cell holds, where it has one.
/// Columns are looked up many times a ray, so they are hashed as places are.
type Cells = CoordMap<(i32, i32), Option<Tree>>;

impl<'a> Ground<'a> {
    pub fn new(volume: &'a VoxelVolume, woods: Option<&'a Woods>) -> Self {
        let voxel = 1.0 / volume.voxels_per_metre.clamp(1, MOST_VOXELS_A_METRE) as f32;
        let tall = (volume.size.y / voxel).ceil() as i32;
        let rows = super::endless::sectors_tall(volume) as i32 * 64;
        let seed = volume.ground.map_or(VoxelGround::default().seed, |ground| ground.seed);
        let (heights, columns, cells) = (CoordMap::default(), CoordMap::default(), CoordMap::default());
        Self {
            volume,
            voxel,
            tall,
            floor: has_floor(volume),
            woods,
            rows,
            seed,
            heights,
            columns,
            cells,
            shared: None,
            fixed: CoordMap::default(),
            rivers: volume
                .generator
                .as_ref()
                .and_then(|generator| rivers::layer_of(generator, volume.voxel_metres())),
            growth: growth::growing(&volume.trees)
                .any(|kind| !kind.areas.within.is_empty() || !kind.areas.never.is_empty())
                .then(|| Growth::new(&volume.areas, &volume.trees, &volume.cover, voxel)),
            index: edit_index::index_of(&volume.edits),
        }
    }

    /// The ground's height at voxel column (`x`, `z`), in voxels over the
    /// floor: its top voxel.
    pub fn height(&mut self, x: i32, z: i32) -> i32 {
        if let Some(&h) = self.heights.get(&(x, z)) {
            return h;
        }
        let v = self.voxel;
        let (mx, mz) = ((x as f32 + 0.5) * v, (z as f32 + 0.5) * v);
        let h = match (&self.volume.generator, &self.volume.ground) {
            (Some(generator), _) => {
                let height = self.bare(generator).height_at(mx + generator.at[0], mz + generator.at[1]);
                ((height + self.river(x, z).0 - generator.floor) / v).floor() as i32
            }
            (None, Some(ground)) => (ground.height_at(mx, mz) / v).floor() as i32,
            (None, None) => -1,
        };
        self.heights.insert((x, z), h);
        h
    }

    /// Works out the heights of the voxel columns from (`x`, `z`), `count`
    /// a side, at once: a generator's heights run as one row.
    pub fn heights_for(&mut self, x: i32, z: i32, count: [i32; 2]) {
        let Some(generator) = self.volume.generator.clone() else { return };
        let v = self.voxel;
        let (mut xs, mut zs, mut keys) = (Vec::new(), Vec::new(), Vec::new());
        for j in 0..count[1] {
            for i in 0..count[0] {
                if !self.heights.contains_key(&(x + i, z + j)) {
                    xs.push((x as f32 + i as f32 + 0.5) * v + generator.at[0]);
                    zs.push((z as f32 + j as f32 + 0.5) * v + generator.at[1]);
                    keys.push((x + i, z + j));
                }
            }
        }
        let mut heights = vec![0.0; xs.len()];
        self.bare(&generator).heights(&xs, &zs, &mut heights);
        for (key, height) in keys.into_iter().zip(heights) {
            let height = height + self.river(key.0, key.1).0;
            self.heights.insert(key, ((height - generator.floor) / v).floor() as i32);
        }
    }

    /// What a generator's Volume carries up voxel column (`x`, `z`): none
    /// without one.
    ///
    /// What changes slowly from column to column, as where the ground is
    /// steep, is made at every fourth column each way and read between, as
    /// the GPU's columns read it: so the columns are made four by four.
    fn carried(&mut self, x: i32, z: i32) -> Option<&Vec<f32>> {
        if !self.columns.contains_key(&(x, z)) {
            let generator = self.volume.generator.as_ref()?;
            let volume = gpu_volume(generator)?;
            let v = self.voxel;
            let at = generator.at;
            let place = |axis: usize, column: i32| (column as f32 + 0.5) * v + at[axis];
            // Carried up from the ground without the rivers, as the GPU's columns carry it.
            let bare = self.rivers.as_ref().map_or(&*generator.world, |rivers| rivers.bare());
            let first = [x.div_euclid(CARRIED_APART) * CARRIED_APART, z.div_euclid(CARRIED_APART) * CARRIED_APART];
            let side = CARRIED_APART as usize;
            let heights: Vec<f32> = (0..side * side)
                .map(|at| {
                    let (i, j) = ((at % side) as i32, (at / side) as i32);
                    bare.height_at(place(0, first[0] + i), place(1, first[1] + j))
                })
                .collect();
            let carried = volume.carried_grid(first, [side, side], place, &heights);
            for at in 0..side * side {
                let key = (first[0] + (at % side) as i32, first[1] + (at / side) as i32);
                self.columns.entry(key).or_insert_with(|| carried.rows().iter().map(|row| row[at]).collect());
            }
        }
        self.columns.get(&(x, z))
    }

    /// Whether its generator's Volume may have ground standing apart from
    /// a column's own, as spires and bridges do.
    fn spanned(&self) -> bool {
        self.volume.generator.as_ref().and_then(gpu_volume).is_some_and(|volume| volume.spanned())
    }

    /// The highest voxel of column (`x`, `z`), its ground `h` voxels up,
    /// that its generator's Volume may make solid: `over` metres over its
    /// ground, or the top of what stands over it (a spire, a bridge), as
    /// the GPU's bricks pass reaches up to the spans' tops.
    fn volume_top(&mut self, x: i32, z: i32, h: i32, over: f32) -> i32 {
        let reached = h + (over / self.voxel).ceil() as i32 + 1;
        let Some(carried) = self.carried(x, z).cloned() else { return reached };
        let Some(generator) = self.volume.generator.as_ref() else { return reached };
        let Some(volume) = gpu_volume(generator) else { return reached };
        let (floor, voxel) = (generator.floor, self.voxel);
        volume.spans_of(&carried).map(|[_, top]| ((top - floor) / voxel).ceil() as i32 + 1).fold(reached, i32::max)
    }

    /// How far into a generator's Volume each voxel of column (`x`, `z`)
    /// from `y` up is, `count` of them, in metres (out of it where
    /// negative): none without one.
    pub fn densities(&mut self, x: i32, y: i32, z: i32, count: usize) -> Option<Vec<f32>> {
        let carried = self.carried(x, z)?.clone();
        let generator = self.volume.generator.as_ref()?;
        let volume = gpu_volume(generator)?;
        let v = self.voxel;
        let (gx, gz) = ((x as f32 + 0.5) * v + generator.at[0], (z as f32 + 0.5) * v + generator.at[1]);
        let rows: Vec<&[f32]> = carried.iter().map(std::slice::from_ref).collect();
        let ys: Vec<f32> = (0..count).map(|i| (y as f32 + i as f32 + 0.5) * v + generator.floor).collect();
        let (mut density, mut ground) = (vec![0.0; count], vec![0.0; count]);
        let cells = voxear_terrain::generate::Cells { x: &[gx], y: &ys, z: &[gz], carried: &rows, size: v };
        volume.densities(cells, false, &mut density, &mut ground);
        // The rivers' cut moves the surface by as much, as how far into the ground a voxel is goes by metres.
        let cut = self.river(x, z).0;
        Some(density.into_iter().map(|d| d + cut).collect())
    }

    /// The generator's world without its rivers, which the GPU runs and
    /// lays the rivers' cut over.
    fn bare<'w>(&'w self, generator: &'w super::VoxelGenerator) -> &'w voxear_terrain::generate::WorldGen {
        self.rivers.as_ref().map_or(&*generator.world, |rivers| rivers.bare())
    }

    /// What the rivers make of voxel column (`x`, `z`), as the GPU reads it
    /// (`riverAt`): how many metres they raise its ground, and how high the
    /// water stands round it (`NO_WATER` for none).
    fn river(&self, x: i32, z: i32) -> (f32, f32) {
        let none = (0.0, voxear_terrain::generate::nodes::NO_WATER);
        let Some(layer) = &self.rivers else { return none };
        let column = [x.div_euclid(64), z.div_euclid(64)];
        let grid = layer.grid(column);
        if !grid.laid {
            return none;
        }
        let (lx, lz) = (x - column[0] * 64, z - column[1] * 64);
        (grid.cut_at(lx, lz), grid.water_near(lx, lz))
    }

    /// How far into a generator's Volume voxel `c` is, in metres: none
    /// without one.
    pub fn density(&mut self, c: IVec3) -> Option<f32> {
        self.densities(c.x, c.y, c.z, 1).map(|d| d[0])
    }

    /// Whether voxel `c` is solid as the ground makes it, before its trees
    /// and edits.
    pub fn made(&mut self, c: IVec3) -> bool {
        if c.y <= 0 {
            return self.floor;
        }
        if c.y >= self.tall {
            return false;
        }
        match self.density(c) {
            Some(density) => density > 0.0,
            None => c.y <= self.height(c.x, c.z),
        }
    }

    /// What the ground is at each voxel column of `feet`, by the rules the
    /// GPU's tops pass has (`groundKind`, numbered as there: grass, rock,
    /// sand, snow, gravel), and how high it is there: none where its top is
    /// out of the volume's columns.
    pub fn kinds_at(&mut self, feet: &[[i32; 2]]) -> Vec<Option<(i32, u32)>> {
        let Some(generator) = self.volume.generator.clone() else {
            return feet
                .iter()
                .map(|&[x, z]| Some(self.height(x, z)).filter(|&h| h >= 0 && h < self.rows - 1).map(|h| (h, GRASS)))
                .collect();
        };
        if feet.is_empty() {
            return Vec::new();
        }
        // Each foot's height and those two voxels each way, at once.
        let v = self.voxel;
        let offsets = [[0, 0], [2, 0], [-2, 0], [0, 2], [0, -2]];
        let place = |x: i32, z: i32| ((x as f32 + 0.5) * v + generator.at[0], (z as f32 + 0.5) * v + generator.at[1]);
        let (mut xs, mut zs) = (Vec::new(), Vec::new());
        for &[x, z] in feet {
            for [dx, dz] in offsets {
                let (gx, gz) = place(x + dx, z + dz);
                xs.push(gx);
                zs.push(gz);
            }
        }
        // The generator's ground without its rivers, as the GPU runs it, their cut laid over it.
        let world = self.bare(&generator);
        let mut heights = vec![0.0; xs.len()];
        world.heights(&xs, &zs, &mut heights);
        let (fx, fz): (Vec<f32>, Vec<f32>) = feet.iter().map(|&[x, z]| place(x, z)).unzip();
        let raw: Vec<f32> = (0..feet.len()).map(|i| heights[i * 5]).collect();
        let (mut warmth, mut wetness) = (vec![0.0; feet.len()], vec![0.0; feet.len()]);
        world.climates(&fx, &fz, &raw, &mut warmth, &mut wetness);
        let rock = world.rock(&fx, &fz, &raw);
        // Where the generator's Biome nodes lay the biomes, the one at each foot.
        let laid = world.biomes(&fx, &fz);
        let sea = world.sea_level();
        let mut found = Vec::with_capacity(feet.len());
        for (i, &[x, z]) in feet.iter().enumerate() {
            let at = |k: usize| {
                let [dx, dz] = offsets[k];
                let height = heights[i * 5 + k] + self.river(x + dx, z + dz).0;
                ((height - generator.floor) / v).floor() as i32
            };
            let h = at(0);
            if h < 0 || h >= self.rows - 1 {
                found.push(None);
                continue;
            }
            let across = (at(1) - at(2)).abs().max((at(3) - at(4)).abs());
            let top = h as f32 * v + generator.floor;
            let (warm, wet) = (warmth[i], wetness[i]);
            let rocky = rock.as_ref().is_some_and(|rock| rock[i]);
            let water = self.river(x, z).1;
            let above = top - sea;
            // Under a river's or a lake's water, or along its edge, is gravel and sand.
            // On a world of blocks' biome's ground, as the GPU's tops pass has it: grass where its own ground's top
            // block grows grass, else rock; a river's or a lake's bed is its sand or gravel all the same.
            let biome = generator.biomes.as_deref().filter(|_| water <= top - 0.1).and_then(|biomes| {
                let laid = laid.as_ref().map(|laid| (laid[i] as usize).checked_sub(1));
                let grows = biomes.laid_or_biome_of(fx[i], fz[i], laid, warm, wet, above)?;
                Some(biomes.grows(grows, rocky, across, above))
            });
            let kind = if let Some(grows) = biome {
                if grows { GRASS } else { ROCK }
            } else if rocky || across as f32 / 4.0 > 1.0 {
                ROCK
            } else if water > top - 0.1 {
                if water > top + 0.3 { GRAVEL } else { SAND }
            } else if above < -0.5 {
                GRAVEL
            } else if above < 1.0 {
                SAND
            } else if warm < 0.0 {
                SNOW
            } else if wet < 0.12 && warm > 18.0 {
                SAND
            } else {
                GRASS
            };
            found.push(Some((h, kind)));
        }
        found
    }

    /// Whether the ground at each voxel column of `feet` grows grass, by
    /// the rules the GPU's tops pass has (`grassAt`), and how high it is
    /// there.
    fn grass_at(&mut self, feet: &[[i32; 2]]) -> Vec<Option<i32>> {
        let kinds = self.kinds_at(feet);
        let mut found = Vec::with_capacity(feet.len());
        for (&[x, z], kind) in feet.iter().zip(kinds) {
            let Some((h, GRASS)) = kind else {
                found.push(None);
                continue;
            };
            // Where the Volume moved the ground, or hollowed it under the foot, nothing is planted.
            found.push(match self.densities(x, h, z, 2) {
                Some(d) => (d[0] > 0.0 && d[1] <= 0.0).then_some(h),
                None => Some(h),
            });
        }
        found
    }

    /// The tree cell `cell` holds: none where it holds none, or where the
    /// ground there grows no grass.
    fn tree_in(&mut self, cell: (i32, i32)) -> Option<Tree> {
        if let Some(&tree) = self.cells.get(&cell) {
            return tree;
        }
        self.place(&[cell]);
        self.cells.get(&cell).copied().flatten()
    }

    /// Places the trees of `cells` not placed yet: with a generator, its
    /// heights, climate and rock at all their feet worked out at once.
    fn place(&mut self, cells: &[(i32, i32)]) {
        let Some(woods) = self.woods else { return };
        let mut cells: Vec<(i32, i32)> = cells.iter().filter(|cell| !self.cells.contains_key(cell)).copied().collect();
        if let Some(shared) = self.shared {
            let shared = shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            cells.retain(|cell| match shared.get(cell) {
                Some(&tree) => {
                    self.cells.insert(*cell, tree);
                    false
                }
                None => true,
            });
        }
        if cells.is_empty() {
            return;
        }
        let seed = self.seed + 91;
        let held: Vec<((i32, i32), Option<(usize, [i32; 2])>)> =
            cells.iter().map(|&cell| (cell, woods.in_cell([cell.0, cell.1], seed, self.voxel))).collect();
        let feet: Vec<[i32; 2]> = held.iter().filter_map(|(_, tree)| tree.map(|(_, foot)| foot)).collect();
        let grass = self.grass_at(&feet);
        let mut grass = grass.into_iter();
        let mut placed = Vec::with_capacity(held.len());
        for (cell, tree) in held {
            let tree = tree.and_then(|(model, foot)| {
                let h = grass.next().flatten()?;
                let kind = model / (4 * trees::VARIANTS as usize);
                let allowed = self.growth.as_ref().is_none_or(|growth| growth.tree_allowed(kind, foot, h));
                let felled = self.volume.changes.felled(foot);
                let stood = |mut tree: Tree| {
                    tree.cut = felled.map_or(trees::NOT_CUT, |felled| felled.cut);
                    tree
                };
                (allowed && self.foot_kept(IVec3::new(foot[0], h, foot[1]))).then(|| stood(woods.stood(model, foot, h)))
            });
            placed.push((cell, tree));
        }
        if let Some(shared) = self.shared {
            shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).extend(placed.iter().copied());
        }
        self.cells.extend(placed);
    }

    /// Whether a tree whose foot is on the ground's top voxel `top` grows,
    /// for the edits and the voxels set one at a time over them, as the GPU
    /// finds it (`footKept`): not where a print
    /// stands over it, nor where its top is carved out (and not filled
    /// again after), nor where the voxel over it is filled (and not carved
    /// out again after), as by a street laid over the ground.
    fn foot_kept(&mut self, top: IVec3) -> bool {
        let (mut ground, mut buried) = (true, false);
        for e in self.edits_near(top, top + IVec3::Y) {
            let edit = &self.volume.edits[e];
            if edit.print().is_some() {
                if edit.covers(top + IVec3::Y, self.voxel) {
                    return false;
                }
                continue;
            }
            match edit.held(top, self.voxel, top.y) {
                VoxelHeld::Not => {}
                held => ground = held.solid(),
            }
            match edit.held(top + IVec3::Y, self.voxel, top.y) {
                VoxelHeld::Not => {}
                held => buried = held.solid(),
            }
        }
        // The voxels set one at a time, which go after every edit.
        if let Some(held) = self.volume.changes.get(top) {
            ground = held.solid();
        }
        if let Some(held) = self.volume.changes.get(top + IVec3::Y) {
            buried = held.solid();
        }
        ground && !buried
    }

    /// The trees whose boxes reach the box of voxels from `low` to `high`.
    pub fn trees_near(&mut self, low: IVec3, high: IVec3) -> Vec<Tree> {
        let Some(woods) = self.woods else { return Vec::new() };
        let v = self.voxel;
        let cell = |voxels: i32, by: f32| ((voxels as f32 * v + by) / trees::CELL).floor() as i32;
        let (reach, mut found) = (woods.reach, Vec::new());
        let (xs, zs) = (cell(low.x, -reach)..=cell(high.x + 1, reach), cell(low.z, -reach)..=cell(high.z + 1, reach));
        let all: Vec<(i32, i32)> = zs.clone().flat_map(|cz| xs.clone().map(move |cx| (cx, cz))).collect();
        self.place(&all);
        for cz in cell(low.z, -reach)..=cell(high.z + 1, reach) {
            for cx in cell(low.x, -reach)..=cell(high.x + 1, reach) {
                let Some(tree) = self.tree_in((cx, cz)) else { continue };
                let (least, most) = woods.bounds(&tree);
                if (0..3).all(|a| most[a] >= low[a] && least[a] <= high[a]) {
                    found.push(tree);
                }
            }
        }
        found
    }

    /// What `trees` have at voxel `c`: a log where any has one, else leaves
    /// where any has them. Where trees cross, the GPU draws whichever it
    /// meets first; a log there is still to be bumped into.
    pub fn tree_at(&self, trees: &[Tree], c: IVec3) -> u8 {
        let Some(woods) = self.woods else { return AIR };
        trees.iter().map(|tree| woods.at(tree, c.to_array())).fold(AIR, |most, kind| match (most, kind) {
            (LOG, _) | (_, LOG) => LOG,
            (AIR, kind) => kind,
            (most, _) => most,
        })
    }

    /// What voxel `c` is, `trees` those that may reach it, and `edits` the
    /// indices of the edits that may: the ground as it is made, a tree's
    /// voxel where the ground leaves none, and each edit over it in turn
    /// (a print's solid voxels and a shape filled are ground, a shape carved
    /// out is air).
    pub fn kind(&mut self, c: IVec3, trees: &[Tree], edits: &[usize]) -> u8 {
        let mut kind = if self.made(c) { GROUND } else { self.tree_at(trees, c) };
        // A voxel set one at a time goes over everything.
        if let Some(held) = self.volume.changes.get(c) {
            return if held.solid() { GROUND } else { AIR };
        }
        if edits.is_empty() {
            return kind;
        }
        let h = self.height(c.x, c.z);
        let (volume, voxel) = (self.volume, self.voxel);
        for &e in edits {
            let fixed = self.fixed.entry(e).or_insert_with(|| Fixed::of(&volume.edits[e], voxel));
            match fixed.held(&volume.edits[e], c, h) {
                VoxelHeld::Not => {}
                held => kind = if held.solid() { GROUND } else { AIR },
            }
        }
        kind
    }

    /// What voxel `c` is without its trees, `edits` the indices of the edits
    /// that may reach it: whether it is solid, and whether a voxel set one
    /// at a time or an edit holds it, so no tree's voxel is there.
    pub fn without_trees(&mut self, c: IVec3, edits: &[usize]) -> (bool, bool) {
        if let Some(held) = self.volume.changes.get(c) {
            return (held.solid(), true);
        }
        let mut found = (self.made(c), false);
        if edits.is_empty() {
            return found;
        }
        let h = self.height(c.x, c.z);
        let (volume, voxel) = (self.volume, self.voxel);
        for &e in edits {
            let fixed = self.fixed.entry(e).or_insert_with(|| Fixed::of(&volume.edits[e], voxel));
            match fixed.held(&volume.edits[e], c, h) {
                VoxelHeld::Not => {}
                held => found = (held.solid(), true),
            }
        }
        found
    }

    /// What made each voxel of the box from `low`, `size` voxels a side,
    /// written to `made` along X first, then Y, then Z: solid where and as
    /// [`VoxelSolids::fill`] finds it, and by what.
    pub fn made_in(&mut self, low: IVec3, size: IVec3, made: &mut Vec<Made>) {
        let count = (size.x * size.y * size.z).max(0) as usize;
        made.clear();
        made.resize(count, Made::Air);
        if count == 0 {
            return;
        }
        let high = low + size - 1;
        self.heights_for(low.x, low.z, [size.x, size.z]);
        let trees = self.trees_near(low, high);
        let edits = self.edits_near(low, high);
        let generated = self.volume.generator.as_ref().and_then(gpu_volume);
        let over = generated.as_ref().map_or(0.0, |generated| generated.reach());
        let has_volume = generated.is_some();
        let (tall, voxel) = (self.tall, self.voxel);
        let index = |x: i32, y: i32, z: i32| (x + size.x * (y + size.y * z)) as usize;
        let fixed: Vec<(usize, Fixed)> =
            edits.iter().map(|&e| (e, Fixed::of(&self.volume.edits[e], voxel))).collect();
        for z in 0..size.z {
            for x in 0..size.x {
                let (wx, wz) = (low.x + x, low.z + z);
                let h = self.height(wx, wz);
                let top = match has_volume {
                    true => self.volume_top(wx, wz, h, over).min(high.y).min(tall - 1),
                    false => h.min(high.y).min(tall - 1),
                };
                let from = low.y.max(1);
                let densities = match (has_volume, top >= from) {
                    (true, true) => self.densities(wx, from, wz, (top - from + 1) as usize),
                    _ => None,
                };
                for y in 0..size.y {
                    let wy = low.y + y;
                    let solid = match &densities {
                        _ if wy <= 0 && self.floor => true,
                        _ if wy > top => false,
                        Some(d) => d[(wy - from) as usize] > 0.0,
                        None => !has_volume,
                    };
                    let mut kind = if solid { Made::Ground } else { Made::Air };
                    let c = IVec3::new(wx, wy, wz);
                    for (e, fixed) in &fixed {
                        match fixed.held(&self.volume.edits[*e], c, h) {
                            VoxelHeld::Not => {}
                            VoxelHeld::Air => kind = Made::Carved,
                            held => kind = Made::Edit(*e as u32, held),
                        }
                    }
                    if let Some(held) = self.volume.changes.get(c) {
                        kind = match held.solid() {
                            true => Made::Placed(self.volume.changes.code(c)),
                            false => Made::Carved,
                        };
                    }
                    made[index(x, y, z)] = kind;
                }
            }
        }
        // The trees' logs where the ground leaves none and nothing carved them.
        let Some(woods) = self.woods else { return };
        for tree in &trees {
            woods.logs_in(tree, low.to_array(), high.to_array(), |c| {
                let at = index(c[0] - low.x, c[1] - low.y, c[2] - low.z);
                if made[at] == Made::Air {
                    made[at] = Made::Log;
                }
            });
        }
    }

    /// What voxel `c` is, looking up the trees and edits that reach it.
    pub fn at(&mut self, c: IVec3) -> u8 {
        let trees = if self.woods.is_some() { self.trees_near(c, c) } else { Vec::new() };
        let edits = self.edits_near(c, c);
        self.kind(c, &trees, &edits)
    }

    /// The indices of the edits whose reach meets the box of voxels from
    /// `low` to `high`.
    pub fn edits_near(&self, low: IVec3, high: IVec3) -> Vec<usize> {
        let v = self.voxel;
        self.index.near(low.as_vec3() * v - v, (high + 1).as_vec3() * v + v)
    }

    /// How far point `p` (in voxels) surely is from anything solid, in
    /// voxels: over the ground, out of every ball filled and every print's
    /// reach, and out of every tree's box, by how far.
    pub fn clear(&mut self, p: Vec3) -> f32 {
        let c = p.floor().as_ivec3();
        let ground = match self.density(c) {
            // A spire or a bridge beside the column is not in its density: steps of a metre at most, narrower than
            // any of them, where its Volume has ground standing apart from the columns'.
            Some(density) if self.spanned() => (-density / self.voxel * super::ray::DENSITY_STEP).min(1.0 / self.voxel),
            Some(density) => -density / self.voxel * super::ray::DENSITY_STEP,
            None => (p.y - (self.height(c.x, c.z) + 1) as f32) * super::ray::HEIGHT_STEP,
        };
        // The edits filled are looked for within a few metres: a step goes no further than that.
        let near = self.index.fill_distance(&self.volume.edits, p * self.voxel, FILL_LOOK) / self.voxel;
        // Without a floor or ground, only what was built is anywhere near.
        let mut clear = match self.floor {
            true => ground.min(near - 1.0).min(p.y),
            false => near - 1.0,
        };
        // Voxels placed one at a time, in the columns of bricks round it.
        if !self.volume.changes.is_empty() && clear > 0.0 {
            let brick = c.to_array().map(|a| a.div_euclid(8));
            clear = match self.volume.changes.placed_near(brick[0], brick[2], 4) {
                Some(across) => clear.min(across - 1.0),
                None => clear.min(32.0),
            };
        }
        if let Some(woods) = self.woods
            && clear > 0.0
        {
            // Trees within as far as the step would go, a few metres at most, which the step is held to.
            clear = clear.min(TREE_LOOK);
            let by = clear.ceil() as i32;
            for tree in self.trees_near(c - by, c + by) {
                let (least, most) = woods.bounds(&tree);
                let off =
                    Vec3::from([0, 1, 2].map(|a| (least[a] as f32 - p[a]).max(p[a] - (most[a] + 1) as f32).max(0.0)));
                clear = clear.min(off.length() - 1.0);
            }
        }
        clear
    }
}

/// Whether an endless volume's bottom voxels are solid, a floor under
/// everything: unless it has neither a generator nor ground of its own that
/// stands over its floor anywhere, when it is empty but for what edits put
/// there. The GPU has it as `hasFloor` in `shaders/voxel_world.slang`.
pub fn has_floor(volume: &VoxelVolume) -> bool {
    volume.generator.is_some() || volume.ground.is_some_and(|ground| ground.height + ground.hills.max(0.0) >= 0.0)
}

/// What the ground of an endless volume is under (`x`, `z`), in metres from
/// its corner, as its generator or its own ground makes it, before what was
/// changed in it: how high its top is over the volume's floor, in metres,
/// and what it is. None where its top is out of the volume.
pub fn ground_at(volume: &VoxelVolume, x: f32, z: f32) -> Option<(f32, super::VoxelMaterial)> {
    use super::VoxelMaterial;
    let mut ground = Ground::new(volume, None);
    let v = ground.voxel;
    let column = [(x / v).floor() as i32, (z / v).floor() as i32];
    let (h, kind) = ground.kinds_at(&[column]).pop().flatten()?;
    let material = match kind {
        ROCK => VoxelMaterial::Rock,
        SAND => VoxelMaterial::Sand,
        SNOW => VoxelMaterial::Snow,
        GRAVEL => VoxelMaterial::Gravel,
        _ => VoxelMaterial::Grass,
    };
    Some(((h + 1) as f32 * v, material))
}

/// What an endless Voxel Volume's voxels are, as the CPU finds them, for
/// collision: its ground and its trees' logs solid, their leaves, its grass
/// and flowers open. Made from the volume, which it keeps; cheap to make
/// again after an edit, its trees' voxels kept for all volumes alike.
#[derive(Clone)]
pub struct VoxelSolids {
    volume: VoxelVolume,
    woods: Option<Arc<Woods>>,
    /// The trees placed so far, kept for the next volume alike but for its edits.
    placed: Arc<Mutex<Cells>>,
}

impl std::fmt::Debug for VoxelSolids {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VoxelSolids").field("voxels_per_metre", &self.volume.voxels_per_metre).finish_non_exhaustive()
    }
}

impl VoxelSolids {
    /// Those of `volume`: none but for an endless one.
    pub fn of(volume: &VoxelVolume) -> Option<Self> {
        if !volume.endless {
            return None;
        }
        let block = volume.voxels_per_metre.clamp(1, MOST_VOXELS_A_METRE);
        Some(Self { volume: volume.clone(), woods: trees::woods(&volume.trees, block), placed: Arc::default() })
    }

    /// The volume they are of.
    pub fn volume(&self) -> &VoxelVolume {
        &self.volume
    }

    /// The ground's height in each voxel column of the box from `low`,
    /// `size` columns a side, X fastest: its top voxel, as the GPU's columns
    /// have it, before the edits.
    pub fn heights(&self, low: [i32; 2], size: [i32; 2]) -> Vec<i32> {
        let mut ground = Ground::new(&self.volume, self.woods.as_deref());
        ground.heights_for(low[0], low[1], size);
        (0..size[1]).flat_map(|z| (0..size[0]).map(move |x| (x, z))).map(|(x, z)| ground.height(low[0] + x, low[1] + z)).collect()
    }

    /// How large a voxel is, in metres.
    pub fn voxel(&self) -> f32 {
        1.0 / self.volume.voxels_per_metre.clamp(1, MOST_VOXELS_A_METRE) as f32
    }

    /// Whether each voxel of the box from `low`, `size` voxels a side (in
    /// voxels from the volume's corner), is solid: written to `solid`
    /// along X first, then Y, then Z.
    pub fn fill(&self, low: [i32; 3], size: [i32; 3], solid: &mut [bool]) {
        let (low, size) = (IVec3::from(low), IVec3::from(size).max(IVec3::ZERO));
        let count = (size.x * size.y * size.z) as usize;
        let solid = &mut solid[..count];
        solid.fill(false);
        if count == 0 {
            return;
        }
        let high = low + size - 1;
        let mut ground = Ground::new(&self.volume, self.woods.as_deref());
        ground.shared = Some(&self.placed);
        ground.heights_for(low.x, low.z, [size.x, size.z]);
        let trees = ground.trees_near(low, high);
        let edits = ground.edits_near(low, high);
        let volume = self.volume.generator.as_ref().and_then(gpu_volume);
        let over = volume.as_ref().map_or(0.0, |volume| volume.reach());
        let (tall, voxel) = (ground.tall, ground.voxel);
        let index = |x: i32, y: i32, z: i32| (x + size.x * (y + size.y * z)) as usize;
        // Which voxels an edit carved out, which no log fills; and the edits in whole numbers.
        let mut edited = vec![false; count];
        let fixed: Vec<(&super::VoxelEdit, Fixed)> =
            edits.iter().map(|&e| (&self.volume.edits[e], Fixed::of(&self.volume.edits[e], voxel))).collect();
        // A voxel an edit carved, for the logs to leave out.
        const EDITED: u8 = 255;
        for z in 0..size.z {
            for x in 0..size.x {
                let (wx, wz) = (low.x + x, low.z + z);
                let h = ground.height(wx, wz);
                // The column's ground as made: by its height, or by the Volume within its reach over that.
                let top = match volume {
                    Some(_) => ground.volume_top(wx, wz, h, over).min(high.y).min(tall - 1),
                    None => h.min(high.y).min(tall - 1),
                };
                let from = low.y.max(1);
                let densities = match (&volume, top >= from) {
                    (Some(_), true) => ground.densities(wx, from, wz, (top - from + 1) as usize),
                    _ => None,
                };
                for y in 0..size.y {
                    let wy = low.y + y;
                    let made = match &densities {
                        _ if wy <= 0 && ground.floor => true,
                        _ if wy > top => false,
                        Some(d) => d[(wy - from) as usize] > 0.0,
                        None => volume.is_none(),
                    };
                    let mut kind = if made { GROUND } else { AIR };
                    for (edit, fixed) in &fixed {
                        match fixed.held(edit, IVec3::new(wx, wy, wz), h) {
                            VoxelHeld::Not => {}
                            held => kind = if held.solid() { GROUND } else { EDITED },
                        }
                    }
                    if let Some(held) = self.volume.changes.get(IVec3::new(wx, wy, wz)) {
                        kind = if held.solid() { GROUND } else { EDITED };
                    }
                    solid[index(x, y, z)] = kind == GROUND;
                    edited[index(x, y, z)] = kind == EDITED;
                }
            }
        }
        // The trees' logs where the ground leaves none and no edit carved them.
        let Some(woods) = self.woods.as_deref() else { return };
        let (least, most) = (low.to_array(), high.to_array());
        for tree in &trees {
            woods.logs_in(tree, least, most, |c| {
                let at = index(c[0] - low.x, c[1] - low.y, c[2] - low.z);
                if !edited[at] {
                    solid[at] = true;
                }
            });
        }
    }

    /// These, keeping the trees `older` placed where its ground and trees
    /// are these', as after an edit: all but those whose feet the edits
    /// changed may stand near.
    pub fn keeping(mut self, older: &Self) -> Self {
        let Some(boxes) = self.changed_from(older) else { return self };
        let v = self.voxel();
        let cells = older.placed.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let near = |cell: &(i32, i32)| {
            let (low, high) = (
                [cell.0, cell.1].map(|c| c as f32 * trees::CELL),
                [cell.0, cell.1].map(|c| (c + 1) as f32 * trees::CELL),
            );
            boxes.iter().any(|(least, most)| {
                let (least, most) =
                    ([least[0], least[2]].map(|a| a as f32 * v), [most[0], most[2]].map(|a| (a + 1) as f32 * v));
                (0..2).all(|a| least[a] <= high[a] && most[a] >= low[a])
            })
        };
        let kept: Cells = cells.iter().filter(|(cell, _)| !near(cell)).map(|(cell, tree)| (*cell, *tree)).collect();
        self.placed = Arc::new(Mutex::new(kept));
        self
    }

    /// The boxes of voxels, least and most corners, where these voxels may
    /// differ from `older`'s: none where any may, as when anything but its
    /// edits changed.
    pub fn changed_from(&self, older: &Self) -> Option<Vec<([i32; 3], [i32; 3])>> {
        let (new, old) = (&self.volume, &older.volume);
        let same_trees = match (&self.woods, &older.woods) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let same = new.voxels_per_metre == old.voxels_per_metre
            && new.size.y == old.size.y
            && new.ground == old.ground
            && new.generator == old.generator
            && (Arc::ptr_eq(&new.areas, &old.areas) || new.areas == old.areas)
            && same_trees;
        if !same {
            return None;
        }
        let changes = new.changes.changed_from(&old.changes);
        if new.edits == old.edits {
            return Some(changes);
        }
        // An edit added or taken away at the end, as a brush and its undo do; anything else changes all.
        let shared = new.edits.alike(&old.edits);
        let v = self.voxel();
        let changed = new.edits[shared..].iter().chain(&old.edits[shared..]);
        let boxes = changed.map(|edit| {
            let (least, most) = edit.reach();
            (
                (least / v).floor().as_ivec3().to_array().map(|a| a - 1),
                (most / v).ceil().as_ivec3().to_array().map(|a| a + 1),
            )
        });
        Some(boxes.chain(changes).collect())
    }
}

#[cfg(test)]
mod tests {
    use voxear_terrain::{
        blocks::plant::PlantDef,
        generate::{NodeKind, OwnVoxels, WorldGen, starters},
    };

    use super::super::trees::LEAF;
    use super::*;
    use crate::{VoxelEdit, VoxelGenerator, VoxelMaterial, VoxelTrees};

    fn wood() -> Vec<VoxelTrees> {
        let oak = PlantDef { height: [8.0, 12.0], crown_width: [7.0, 10.0], ..PlantDef::default() };
        vec![VoxelTrees { plant: Arc::new(oak), per_hectare: 120.0, wood: [100, 70, 50], leaves: [70, 120, 40], areas: Default::default() }]
    }

    fn hills() -> VoxelVolume {
        let ground = VoxelGround { height: 3.0, hills: 2.0, ..VoxelGround::default() };
        VoxelVolume {
            endless: true,
            size: Vec3::new(16.0, 24.0, 16.0),
            ground: Some(ground),
            trees: wood(),
            ..VoxelVolume::default()
        }
    }

    /// Alpine with a world of blocks' overhangs, tunnels and chambers in its Volume, its great halls taken out.
    fn caved_alpine() -> WorldGen {
        let found = starters().into_iter().find(|starter| starter.name == "Alpine").expect("Alpine");
        let world = found.world(7, 1.0);
        let mut graph = world.graph().clone();
        assert!(graph.add_voxels(OwnVoxels { overhangs: 4.0, caves: 0.8, roof: 0.0 }, false));
        let halls: Vec<_> = graph
            .nodes
            .iter()
            .filter(|node| matches!(node.kind, NodeKind::CaveNetwork(_)))
            .map(|node| node.id)
            .collect();
        for node in halls {
            graph.remove(node);
        }
        WorldGen::new(world.seed(), world.scale(), world.sea_level(), graph)
    }

    /// Whether `fill` finds each voxel of the box from `low` as `at` does, one by one.
    fn fill_matches_each(volume: &VoxelVolume, low: [i32; 3], size: [i32; 3]) -> usize {
        let solids = VoxelSolids::of(volume).expect("endless");
        let mut solid = vec![false; (size[0] * size[1] * size[2]) as usize];
        solids.fill(low, size, &mut solid);
        let mut ground = Ground::new(volume, solids.woods.as_deref());
        let mut count = 0;
        for z in 0..size[2] {
            for y in 0..size[1] {
                for x in 0..size[0] {
                    let c = IVec3::new(low[0] + x, low[1] + y, low[2] + z);
                    let kind = ground.at(c);
                    let filled = solid[(x + size[0] * (y + size[1] * z)) as usize];
                    assert_eq!(filled, kind == GROUND || kind == LOG, "at {c}: {kind}");
                    count += usize::from(filled);
                }
            }
        }
        count
    }

    #[test]
    fn a_box_filled_at_once_is_solid_where_each_voxel_is_and_carves_and_fills_change_it() {
        let mut volume = hills();
        let low = [10, 40, -20];
        let solid = fill_matches_each(&volume, low, [34, 34, 34]);
        assert!(solid > 0 && solid < 34 * 34 * 34, "the ground's top crosses the box: {solid}");
        volume.edits = crate::VoxelEdits::from(vec![
            VoxelEdit::ball(Vec3::new(1.5, 3.0, -0.5), 0.8, None),
            VoxelEdit::ball(Vec3::new(2.0, 4.0, 0.0), 0.5, Some(VoxelMaterial::Rock)),
        ]);
        assert_ne!(fill_matches_each(&volume, low, [34, 34, 34]), solid, "edited");
        // In the mountains, through the generator's Volume.
        let alpine = Arc::new(caved_alpine());
        let floor = alpine.height_at(40.0, 40.0) - 20.0;
        let generated = VoxelVolume {
            size: Vec3::new(16.0, 48.0, 16.0),
            generator: Some(VoxelGenerator { world: alpine, floor, at: [0.0, 0.0], biomes: None }),
            ..hills()
        };
        let low = [40 * 16 - 17, 20 * 16 - 17, 40 * 16 - 17];
        let solid = fill_matches_each(&generated, low, [34, 34, 34]);
        assert!(solid > 0 && solid < 34 * 34 * 34, "the mountain's ground crosses the box: {solid}");
    }

    #[test]
    fn a_trees_logs_are_solid_and_its_leaves_are_not() {
        let volume = hills();
        let solids = VoxelSolids::of(&volume).expect("endless");
        let woods = solids.woods.as_deref().expect("trees");
        let mut ground = Ground::new(&volume, Some(woods));
        let trees = ground.trees_near(IVec3::new(-160, 0, -160), IVec3::new(160, 380, 160));
        assert!(trees.len() > 4, "{} trees in 20 m square", trees.len());
        let tree = trees[0];
        let (least, most) = woods.bounds(&tree);
        let (mut logs, mut leaves) = (Vec::new(), Vec::new());
        for z in least[2]..=most[2] {
            for y in least[1]..=most[1] {
                for x in least[0]..=most[0] {
                    match woods.at(&tree, [x, y, z]) {
                        LOG => logs.push([x, y, z]),
                        LEAF => leaves.push([x, y, z]),
                        _ => {}
                    }
                }
            }
        }
        assert!(logs.len() > 100 && leaves.len() > 1000, "{} logs, {} leaves", logs.len(), leaves.len());
        // Each found as the walk finds it, a log solid to collide with and leaves not, but where the ground is.
        let mut solid = [false];
        for &c in logs.iter().step_by(37) {
            if ground.made(IVec3::from(c)) {
                continue;
            }
            solids.fill(c, [1, 1, 1], &mut solid);
            assert!(solid[0], "a log at {c:?}");
        }
        let mut open = 0;
        for &c in leaves.iter().step_by(97) {
            // Where the ground is, or another tree's log, is solid.
            if ground.made(IVec3::from(c)) || ground.at(IVec3::from(c)) != LEAF {
                continue;
            }
            open += 1;
            solids.fill(c, [1, 1, 1], &mut solid);
            assert!(!solid[0], "leaves at {c:?}");
        }
        assert!(open > 5, "{open} leaves looked at");
        // A ray down onto a crown meets its leaves, where the ground without trees is further.
        let top = leaves.iter().max_by_key(|c| c[1]).copied().unwrap();
        let from = (IVec3::from(top).as_vec3() + Vec3::new(0.5, 40.0, 0.5)) / 16.0;
        let hit = super::super::raycast(&volume, Vec3::ZERO, from, -Vec3::Y, 100.0).expect("the crown");
        let bare = VoxelVolume { trees: Vec::new(), ..volume.clone() };
        let under = super::super::raycast(&bare, Vec3::ZERO, from, -Vec3::Y, 100.0).expect("the ground");
        assert!((hit.distance - 40.0 / 16.0).abs() < 0.07 && under.distance > hit.distance + 1.0, "{hit:?} {under:?}");
    }

    #[test]
    fn a_tree_whose_foot_is_carved_out_grows_not_and_keeping_forgets_only_the_trees_near_the_carve() {
        let volume = hills();
        let solids = VoxelSolids::of(&volume).expect("endless");
        let woods = solids.woods.as_deref().expect("trees");
        let mut ground = Ground::new(&volume, Some(woods));
        let (low, high) = (IVec3::new(-320, 0, -320), IVec3::new(320, 380, 320));
        let trees = ground.trees_near(low, high);
        let tree = trees[0];
        // Its foot: the middle of its lowest logs.
        let (least, most) = woods.bounds(&tree);
        let lowest = (least[1]..=most[1])
            .find(|&y| (least[2]..=most[2]).any(|z| (least[0]..=most[0]).any(|x| woods.at(&tree, [x, y, z]) == LOG)))
            .expect("a log");
        let logs: Vec<Vec3> = (least[2]..=most[2])
            .flat_map(|z| (least[0]..=most[0]).map(move |x| (x, z)))
            .filter(|&(x, z)| woods.at(&tree, [x, lowest, z]) == LOG)
            .map(|(x, z)| Vec3::new(x as f32 + 0.5, lowest as f32 + 0.5, z as f32 + 0.5))
            .collect();
        let trunk = logs.iter().sum::<Vec3>() / logs.len() as f32 / 16.0;
        // Where the ground's top is under it, without the trees.
        let bare = VoxelVolume { trees: Vec::new(), ..volume.clone() };
        let down =
            super::super::raycast(&bare, Vec3::ZERO, trunk + Vec3::Y * 20.0, -Vec3::Y, 40.0).expect("the ground");
        let foot = down.point - Vec3::Y * 0.03;
        let mut carved = volume.clone();
        carved.edits = crate::VoxelEdits::from(vec![VoxelEdit::ball(foot, 0.5, None)]);
        let mut fresh = Ground::new(&carved, Some(woods));
        let left = fresh.trees_near(low, high);
        assert_eq!(left.len(), trees.len() - 1, "only the tree carved under goes");
        assert!(!left.contains(&tree));
        // Kept across the carve, the trees far from it are kept, the one under it forgotten.
        let at = (foot * 16.0).as_ivec3() - 17;
        solids.fill(at.to_array(), [34, 34, 34], &mut vec![false; 34 * 34 * 34]);
        let placed = solids.placed.lock().unwrap().len();
        let after = VoxelSolids::of(&carved).unwrap().keeping(&solids);
        let kept = after.placed.lock().unwrap().len();
        assert!(kept > 0 && kept < placed, "{kept} of {placed} kept");
    }

    /// How long a navigation chunk's voxels take to fill: 8 m a side at 16 voxels a metre.
    #[test]
    #[ignore = "a measure, not a check"]
    fn measure_filling_a_navigation_chunk() {
        let rolling = starters().into_iter().find(|starter| starter.name == "Rolling Hills").expect("Rolling Hills");
        let rolling = Arc::new(rolling.world(7, 1.0));
        let alpine = Arc::new(caved_alpine());
        let with = |world: Arc<WorldGen>| {
            let floor = world.height_at(40.0, 40.0) - 20.0;
            VoxelVolume {
                size: Vec3::new(16.0, 48.0, 16.0),
                generator: Some(VoxelGenerator { world, floor, at: [0.0, 0.0], biomes: None }),
                ..hills()
            }
        };
        for (name, volume) in [("own hills", hills()), ("rolling hills", with(rolling)), ("caved alpine", with(alpine))] {
            let solids = VoxelSolids::of(&volume).unwrap();
            let mut solid = vec![false; 128 * 128 * 128];
            let low = [40 * 16, 0, 40 * 16];
            let started = std::time::Instant::now();
            let heights = solids.heights([low[0], low[2]], [128, 128]);
            let heights_took = started.elapsed();
            let (least, most) = (heights.iter().min().unwrap(), heights.iter().max().unwrap());
            let low = [low[0], least - 32, low[2]];
            let started = std::time::Instant::now();
            solids.fill(low, [128, 128, 128], &mut solid);
            let fill_took = started.elapsed();
            let started = std::time::Instant::now();
            solids.fill(low, [128, 128, 128], &mut solid);
            let again = started.elapsed();
            println!("{name}: heights {heights_took:?}, fill {fill_took:?}, again {again:?}, ground {least}..{most}");
        }
    }
}
