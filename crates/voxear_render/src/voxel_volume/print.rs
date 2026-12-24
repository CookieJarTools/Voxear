//! Voxel Prints: models made into voxels (a `.voxprint`), solid all through,
//! which are printed into an endless Voxel Volume's ground where a person
//! or a script places them, as a ball is carved or filled.
//!
//! A print is a box of voxels at so many a metre, each a place in its own
//! palette of a few colours, and the place in the box its model's own
//! origin is at, which is where it is placed. Its voxels are kept brick by
//! brick, as the GPU reads them: a word for each brick of the box naming
//! the brick's place among those kept, or [`EMPTY`], and for each brick
//! kept, its 512 bits of which voxels are solid and where its materials
//! start, a byte a solid voxel in the order of its bits.
//!
//! Its file is small: a few numbers, its palette and how it was made, then
//! each brick as one byte where it is empty or all of one colour, the rest
//! its bits and bytes, the whole packed with zstd. A box a metre a side of
//! sandbags at 16 voxels a metre is a few kilobytes.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use voxear_core::math::{Quat, Vec3};

/// How many voxels a brick is a side, and the words a kept brick takes.
pub const BRICK: u32 = 8;
pub const BRICK_WORDS: usize = 17;
/// A brick of the box with nothing in it.
pub const EMPTY: u32 = u32::MAX;
/// The most voxels a print is along a side, and the most colours its
/// palette has.
pub const LARGEST_PRINT: u32 = 2048;
pub const MOST_COLOURS: u32 = 128;

const MAGIC: &[u8; 4] = b"VXPR";
const VERSION: u32 = 1;
const BRICK_CELLS: usize = 512;

/// What a print's model leaves inside its skin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoxelPrintFill {
    /// Solid wherever the outside cannot reach: a closed model is solid
    /// all through, so carving into it finds more of it.
    #[default]
    Solid,
    /// Solid too where its skin is round a place on five of its six sides,
    /// for a model whose skin has holes, as a scan open underneath.
    Sealed,
    /// Its skin alone, a voxel thick.
    Shell,
}

impl VoxelPrintFill {
    pub const ALL: [Self; 3] = [Self::Solid, Self::Sealed, Self::Shell];

    pub fn name(self) -> &'static str {
        match self {
            Self::Solid => "Solid",
            Self::Sealed => "Sealed",
            Self::Shell => "Shell",
        }
    }
}

/// A picture a part of a print's model is coloured from, in place of its
/// own, as for a model whose file names none: the part (`material0`), and
/// a picture in the project.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct VoxelPrintPicture {
    pub part: String,
    pub picture: String,
    /// Whether it is see-through where there is nothing, as between feathers
    /// and strands of hair, and no cube is made there. A picture may keep
    /// something else in its alpha, as how it shines, so this is asked for.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gaps: bool,
}

/// How a print is made from its model, kept in its file so it can be made
/// again as the model changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoxelPrintSettings {
    /// The model it is made from, a reference to a `.gltf`, `.glb`, `.fbx`
    /// or `.boxmodel`.
    pub model: String,
    /// How many voxels make a metre: as many as the volumes it is printed
    /// into, for voxels of the same size as theirs.
    pub voxels_per_metre: u32,
    /// Multiplies the model's size.
    pub scale: f32,
    /// The most colours its voxels are in, each the nearest of them.
    pub colours: u32,
    pub fill: VoxelPrintFill,
    /// Pictures its parts are coloured from, in place of their own.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<VoxelPrintPicture>,
    /// Colours of its voxels made glass, seen through, or lights, glowing
    /// as a lantern's flame does and lighting what is round them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub materials: Vec<VoxelPrintMaterial>,
}

/// A colour of a print's voxels made glass, a light or foliage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoxelPrintMaterial {
    /// The colour, red, green and blue as sRGB.
    pub colour: [u8; 3],
    /// How see-through, from 0, solid, to 15, as clear as glass is made:
    /// 14 for a window, less for frosted or coloured glass.
    pub glass: u8,
    /// How brightly it glows, from 0, not at all, to 15, as a block's light:
    /// a step less of it for each metre from it.
    pub light: u8,
    /// How far its voxels sway in the wind and part round what pushes
    /// them, as leaves: 1 as far as a Voxel Volume's own leaves, at most
    /// [`MOST_SWAY`], times the project's Bend; 0 keeps them still. A voxel
    /// of it touching a still one stays where it is, and the further one is
    /// from those the more it moves.
    #[serde(skip_serializing_if = "is_still")]
    pub sway: f32,
}

fn is_still(sway: &f32) -> bool {
    *sway <= 0.0
}

impl Eq for VoxelPrintMaterial {}

impl Hash for VoxelPrintMaterial {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self.colour, self.glass, self.light, self.sway.to_bits()).hash(state);
    }
}

impl VoxelPrintMaterial {
    /// Whether its voxels sway as foliage.
    pub fn sways(&self) -> bool {
        self.sway > 0.0
    }
}

/// The most a colour of a print sways ([`VoxelPrintMaterial::sway`]).
pub const MOST_SWAY: f32 = 2.0;
/// How many steps of sway a print's foliage moves in, from still to as far
/// as [`MOST_SWAY`]: four to a sway of 1.
pub const SWAY_LEVELS: u8 = 8;
/// The sway byte of a place of a volume's palette that is foliage, over the
/// step it moves at (`VOXEL_FOLIAGE_PLACE` in `shaders/voxels.slang`); a
/// still place's is 0.
pub const FOLIAGE: u8 = 0x80;
/// How far from a still voxel, in metres, foliage moves as far as its sway
/// says: nearer, the less the nearer.
const SWAY_REACH: f32 = 0.5;

impl Default for VoxelPrintSettings {
    fn default() -> Self {
        Self {
            model: String::new(),
            voxels_per_metre: 16,
            scale: 1.0,
            colours: 32,
            fill: VoxelPrintFill::Solid,
            pictures: Vec::new(),
            materials: Vec::new(),
        }
    }
}

/// A model made into voxels, to be printed into endless Voxel Volumes.
#[derive(Clone, Debug)]
pub struct VoxelPrint {
    /// How many voxels it is along X, Y and Z.
    pub size: [u32; 3],
    pub voxels_per_metre: u32,
    /// Where its model's origin is, in voxels from its least corner: the
    /// point placed where it is printed.
    pub origin: Vec3,
    /// Its colours, as sRGB.
    pub palette: Vec<[u8; 4]>,
    /// How it was made.
    pub settings: VoxelPrintSettings,
    /// For each brick of its box, X fastest then Y then Z, its place among
    /// those kept, or [`EMPTY`].
    pub grid: Vec<u32>,
    /// Each brick kept: its bits, then where its materials start.
    pub bricks: Vec<u32>,
    /// A byte a solid voxel: its place among its places, those of its
    /// palette first, then a place for each step of sway each colour of
    /// foliage moves at in it ([`places`](Self::places)).
    pub materials: Vec<u8>,
    /// Past its palette's places, the palette place and step of sway of
    /// each (see [`SWAY_LEVELS`]).
    swaying: Vec<(u8, u8)>,
    /// How many voxels are solid.
    pub solid: u64,
    /// What tells it from another print: a hash of its voxels and colours.
    pub id: u64,
    /// A bit for each of its columns, set where it stands over the column
    /// ([`footprint`](Self::footprint)).
    stands: Vec<u32>,
}

impl PartialEq for VoxelPrint {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.size == other.size && self.voxels_per_metre == other.voxels_per_metre
    }
}

impl VoxelPrint {
    /// A print of the voxels `at` gives, a palette place and one or 0 for
    /// none, over a box `size` voxels, its model's origin at `origin`.
    pub fn from_voxels(
        size: [u32; 3],
        voxels_per_metre: u32,
        origin: Vec3,
        palette: Vec<[u8; 4]>,
        settings: VoxelPrintSettings,
        at: impl Fn([u32; 3]) -> u8,
    ) -> Self {
        let across = bricks_across(size);
        let mut grid = vec![EMPTY; (across[0] * across[1] * across[2]) as usize];
        let mut bricks = Vec::new();
        let mut materials = Vec::new();
        let mut solid = 0;
        for bz in 0..across[2] {
            for by in 0..across[1] {
                for bx in 0..across[0] {
                    let mut words = [0u32; BRICK_WORDS];
                    words[16] = materials.len() as u32;
                    for index in 0..BRICK_CELLS as u32 {
                        let cell = [bx * BRICK + index % 8, by * BRICK + (index / 8) % 8, bz * BRICK + index / 64];
                        if (0..3).any(|a| cell[a] >= size[a]) {
                            continue;
                        }
                        let material = at(cell);
                        if material != 0 {
                            words[(index >> 5) as usize] |= 1 << (index & 31);
                            materials.push(material - 1);
                            solid += 1;
                        }
                    }
                    if words[..16].iter().any(|&w| w != 0) {
                        grid[(bx + across[0] * (by + across[1] * bz)) as usize] = (bricks.len() / BRICK_WORDS) as u32;
                        bricks.extend_from_slice(&words);
                    }
                }
            }
        }
        let mut print = Self {
            size,
            voxels_per_metre: voxels_per_metre.max(1),
            origin,
            palette,
            settings,
            grid,
            bricks,
            materials,
            solid,
            swaying: Vec::new(),
            id: 0,
            stands: Vec::new(),
        };
        print.place_sways();
        print.id = print.hash_of();
        print.stands = print.columns_stood();
        print
    }

    /// Colour `place` of its palette as a volume's palette keeps it: its
    /// red, green and blue, and over them how see-through it is, by its
    /// alpha or its settings' materials, and how it glows, by those
    /// ([`kind_byte`](super::kind_byte)).
    pub fn volume_colour(&self, place: usize) -> [u8; 4] {
        let [r, g, b, alpha] = self.palette.get(place).copied().unwrap_or([200, 200, 200, 255]);
        let material = self.settings.materials.iter().find(|material| material.colour == [r, g, b]);
        let (glass, light) = material.map_or((0, 0), |material| (material.glass.min(15), material.light));
        let alpha = alpha.min(255 - glass * 17);
        [r, g, b, super::kind_byte(alpha, light)]
    }

    /// How many places its voxels take: its palette's, then one for each
    /// step of sway each colour of foliage moves at in it.
    pub fn places(&self) -> usize {
        self.palette.len() + self.swaying.len()
    }

    /// Place `place` of its voxels ([`places`](Self::places)) as a volume's
    /// palette keeps it: its colour with its kind ([`volume_colour`](Self::volume_colour)),
    /// and its sway byte, [`FOLIAGE`] over the step it moves at for
    /// foliage, else 0.
    pub fn volume_place(&self, place: usize) -> ([u8; 4], u8) {
        match place.checked_sub(self.palette.len()).and_then(|at| self.swaying.get(at)) {
            Some(&(colour, level)) => (self.volume_colour(usize::from(colour)), FOLIAGE | level),
            None => (self.volume_colour(place), 0),
        }
    }

    /// The palette place of place `place` of its voxels.
    fn colour_of(&self, place: u8) -> u8 {
        match usize::from(place).checked_sub(self.palette.len()).and_then(|at| self.swaying.get(at)) {
            Some(&(colour, _)) => colour,
            None => place,
        }
    }

    /// Makes `materials` its colours made glass, lights or foliage, in place
    /// of what they were, telling it from the print it was.
    pub fn set_materials(&mut self, materials: Vec<VoxelPrintMaterial>) {
        for at in 0..self.materials.len() {
            self.materials[at] = self.colour_of(self.materials[at]);
        }
        self.swaying.clear();
        self.settings.materials = materials;
        self.place_sways();
        self.id = self.hash_of();
    }

    /// How far each of its voxels of foliage sways, its materials, their
    /// palette places, given the places of the steps it moves at: still
    /// touching a voxel that is not foliage, or at its foot, where it stands
    /// on the ground; further out the further it is from those, as far as
    /// its colour's sway at [`SWAY_REACH`] and beyond.
    fn place_sways(&mut self) {
        let sways: Vec<f32> = (0..self.palette.len())
            .map(|place| {
                let [r, g, b, _] = self.palette[place];
                let material = self.settings.materials.iter().find(|m| m.colour == [r, g, b] && m.sways());
                material.map_or(0.0, |m| m.sway.min(MOST_SWAY))
            })
            .collect();
        if sways.iter().all(|&sway| sway <= 0.0) {
            return;
        }
        let reach = (SWAY_REACH * self.voxels_per_metre as f32).round().max(2.0) as u32;
        let far = self.still_distances(&sways, reach + 1);
        // Each voxel's step: none touching what is still, else as far out as it is up to the reach, as its sway says.
        let steps: Vec<u8> = far
            .iter()
            .zip(&self.materials)
            .map(|(&d, &m)| {
                let sway = sways[usize::from(m)];
                if sway <= 0.0 || d <= 1 {
                    return 0;
                }
                let out = (f32::from(d - 1) / reach as f32).min(1.0);
                ((sway * out * f32::from(SWAY_LEVELS) / MOST_SWAY).ceil() as u8).clamp(1, SWAY_LEVELS)
            })
            .collect();
        // A place for each colour and step its foliage takes, as many as there is room for past the palette: where
        // there isn't, its steps taken coarser.
        let room = 255usize.saturating_sub(self.palette.len());
        let mut coarse = 1u8;
        let pairs = loop {
            let mut pairs: Vec<(u8, u8)> = Vec::new();
            for (&m, &step) in self.materials.iter().zip(&steps) {
                if sways[usize::from(m)] > 0.0 {
                    let pair = (m, coarsened(step, coarse));
                    if let Err(at) = pairs.binary_search(&pair) {
                        pairs.insert(at, pair);
                    }
                }
            }
            if pairs.len() <= room || coarse >= SWAY_LEVELS {
                break pairs;
            }
            coarse *= 2;
        };
        let pairs = &pairs[..pairs.len().min(room)];
        let first = self.palette.len();
        for (m, &step) in self.materials.iter_mut().zip(&steps) {
            if sways[usize::from(*m)] > 0.0
                && let Ok(at) = pairs.binary_search(&(*m, coarsened(step, coarse)))
            {
                *m = (first + at) as u8;
            }
        }
        self.swaying = pairs.to_vec();
    }

    /// For each of its solid voxels, in its materials' order, how many steps
    /// it is from the nearest voxel of a colour that does not sway, each
    /// step one voxel any way, edges and corners too, through the air as
    /// well: 1 touching one, and no more than `most`. Its foot stands on the
    /// ground: a voxel of its lowest layer is 1 from it, of the next 2.
    fn still_distances(&self, sways: &[f32], most: u32) -> Vec<u8> {
        let across = self.bricks_across();
        let at = |b: [i32; 3]| -> Option<usize> {
            ((0..3).all(|a| b[a] >= 0 && b[a] < across[a] as i32))
                .then(|| (b[0] as u32 + across[0] * (b[1] as u32 + across[1] * b[2] as u32)) as usize)
        };
        // Each kept brick's still voxels and foliage, a bit each; and each voxel's distance in the materials' order:
        // the most, or its height over the ground under its foot.
        let most = most.min(255) as u8;
        let mut out = vec![most; self.materials.len()];
        let kept = self.bricks.len() / BRICK_WORDS;
        let mut still = vec![Mask::default(); kept];
        let mut foliage = vec![Mask::default(); kept];
        for (index, &brick) in self.grid.iter().enumerate() {
            if brick == EMPTY {
                continue;
            }
            let y0 = brick_cell(index as u32, across)[1] as u32 * BRICK;
            let words = &self.bricks[brick as usize * BRICK_WORDS..][..BRICK_WORDS];
            let mut rank = words[16] as usize;
            for (w, &word) in words[..16].iter().enumerate() {
                let mut bits = word;
                while bits != 0 {
                    let cell = w * 32 + bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    let swaying = sways[usize::from(self.materials[rank])] > 0.0;
                    if swaying { &mut foliage[brick as usize] } else { &mut still[brick as usize] }.set(cell);
                    out[rank] = out[rank].min((y0 + (cell as u32 / 8) % 8 + 1).min(255) as u8);
                    rank += 1;
                }
            }
        }
        // Each brick with still voxels, and each beside one, has a mask: its still voxels, grown a voxel all round each
        // step. Past them, no foliage is near enough a still voxel to be held by it.
        let mut slot = vec![u32::MAX; self.grid.len()];
        let mut cells: Vec<[i32; 3]> = Vec::new();
        for (index, &brick) in self.grid.iter().enumerate() {
            if brick == EMPTY || still[brick as usize].is_empty() {
                continue;
            }
            let b = brick_cell(index as u32, across);
            for dz in -1..=1 {
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let n = [b[0] + dx, b[1] + dy, b[2] + dz];
                        if let Some(i) = at(n)
                            && slot[i] == u32::MAX
                        {
                            slot[i] = cells.len() as u32;
                            cells.push(n);
                        }
                    }
                }
            }
        }
        if cells.is_empty() {
            return out;
        }
        // Each one's brick kept, where it is one, and its bricks before and after it along X, Y and Z.
        let kept_of: Vec<u32> = cells.iter().map(|&cell| at(cell).map_or(EMPTY, |i| self.grid[i])).collect();
        let beside: Vec<[u32; 6]> = cells
            .iter()
            .map(|cell| {
                std::array::from_fn(|side| {
                    let mut n = *cell;
                    n[side / 2] += if side % 2 == 0 { -1 } else { 1 };
                    at(n).map_or(u32::MAX, |i| slot[i])
                })
            })
            .collect();
        let mut grown: Vec<Mask> =
            kept_of.iter().map(|&brick| if brick == EMPTY { Mask::default() } else { still[brick as usize] }).collect();
        drop(still);
        // Then as the still voxels' masks grow over it, a voxel each way each step, on as many threads as there are.
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(cells.len() / 4096 + 1);
        let mut next = grown.clone();
        let mut before = grown.clone();
        // A voxel as far as the most is no nearer than one past it, so the last step is never taken.
        for step in 1..most {
            before.copy_from_slice(&grown);
            for axis in 0..3 {
                let from = &grown;
                let grow = |first: usize, into: &mut [Mask]| {
                    for (i, mask) in into.iter_mut().enumerate() {
                        let k = first + i;
                        let side = |n: u32| (n != u32::MAX).then(|| &from[n as usize]);
                        *mask = from[k].grown(axis, side(beside[k][axis * 2]), side(beside[k][axis * 2 + 1]));
                    }
                };
                let chunk = cells.len().div_ceil(threads);
                std::thread::scope(|scope| {
                    for (part, into) in next.chunks_mut(chunk).enumerate() {
                        let grow = &grow;
                        if threads == 1 {
                            grow(0, into);
                        } else {
                            scope.spawn(move || grow(part * chunk, into));
                        }
                    }
                });
                std::mem::swap(&mut grown, &mut next);
            }
            for (k, &brick) in kept_of.iter().enumerate() {
                if brick == EMPTY {
                    continue;
                }
                let new = grown[k].and_not(&before[k]).and(&foliage[brick as usize]);
                if new.is_empty() {
                    continue;
                }
                let words = &self.bricks[brick as usize * BRICK_WORDS..][..BRICK_WORDS];
                for index in new.ones() {
                    let before: u32 = words[..index >> 5].iter().map(|w| w.count_ones()).sum::<u32>()
                        + (words[index >> 5] & ((1u32 << (index & 31)) - 1)).count_ones();
                    let rank = (words[16] + before) as usize;
                    out[rank] = out[rank].min(step);
                }
            }
        }
        out
    }

    /// It halved `halvings` times, for a ring of voxels as many times twice
    /// the size of the finest's: as many voxels a metre as the ring's
    /// rather than the finest's, an eighth of the voxels each time. It
    /// stays as it is once its voxels are a metre or more, or an odd number
    /// make a metre. Made anew each time, from its own voxels: a ring holds
    /// the halves only on the GPU.
    pub fn coarser(self: &Arc<Self>, halvings: u32) -> Arc<Self> {
        match self.halvings(halvings) {
            0 => self.clone(),
            n => Arc::new(self.shrunk(1 << n)),
        }
    }

    /// How many of `halvings` [`coarser`](Self::coarser) halves it by: as
    /// many as leave a whole number of its voxels to a metre.
    pub fn halvings(&self, halvings: u32) -> u32 {
        let mut per_metre = self.voxels_per_metre;
        let mut n = 0;
        while n < halvings && per_metre >= 2 && per_metre % 2 == 0 {
            per_metre /= 2;
            n += 1;
        }
        n
    }

    /// It at `f` times fewer voxels a metre, `f` a power of two: each voxel
    /// of it solid where any of the `f`³ it is made of is, so a wall or a
    /// pole a voxel thick stays, in the colour most of them are (the first
    /// of those as many). Its palette, places and number are its own, so its
    /// colour tables are the same.
    fn shrunk(&self, f: u32) -> Self {
        let size = self.size.map(|a| a.div_ceil(f));
        let across = bricks_across(size);
        let from = self.bricks_across();
        let places = 256;
        let mut grid = vec![EMPTY; (across[0] * across[1] * across[2]) as usize];
        let mut bricks = Vec::new();
        let mut materials = Vec::new();
        let mut solid = 0;
        // For each voxel of a brick of it, how many of its voxels are of each place, and the voxels and places met,
        // in the order met.
        let mut counts = vec![0u32; BRICK_CELLS * places];
        let mut met: Vec<(u16, u8)> = Vec::new();
        let mut best = [(0u32, 0u8); BRICK_CELLS];
        for bz in 0..across[2] {
            for by in 0..across[1] {
                for bx in 0..across[0] {
                    let b = [bx, by, bz];
                    for sz in bz * f..((bz + 1) * f).min(from[2]) {
                        for sy in by * f..((by + 1) * f).min(from[1]) {
                            for sx in bx * f..((bx + 1) * f).min(from[0]) {
                                let brick = self.grid[(sx + from[0] * (sy + from[1] * sz)) as usize];
                                if brick == EMPTY {
                                    continue;
                                }
                                let s = [sx, sy, sz];
                                let words = &self.bricks[brick as usize * BRICK_WORDS..][..BRICK_WORDS];
                                let mut rank = words[16] as usize;
                                for (w, &word) in words[..16].iter().enumerate() {
                                    let mut bits = word;
                                    while bits != 0 {
                                        let index = (w as u32) * 32 + bits.trailing_zeros();
                                        bits &= bits - 1;
                                        let l = [index % 8, index / 8 % 8, index / 64];
                                        let h = [0, 1, 2].map(|a| (s[a] * BRICK + l[a]) / f - b[a] * BRICK);
                                        let into = (h[0] + 8 * (h[1] + 8 * h[2])) as usize;
                                        let m = self.materials[rank];
                                        let count = &mut counts[into * places + m as usize];
                                        if *count == 0 {
                                            met.push((into as u16, m));
                                        }
                                        *count += 1;
                                        rank += 1;
                                    }
                                }
                            }
                        }
                    }
                    if met.is_empty() {
                        continue;
                    }
                    // The most of each voxel's places, the first met of those as many.
                    best.fill((0, 0));
                    for &(into, m) in &met {
                        let count = std::mem::take(&mut counts[into as usize * places + m as usize]);
                        if count > best[into as usize].0 {
                            best[into as usize] = (count, m);
                        }
                    }
                    met.clear();
                    let mut words = [0u32; BRICK_WORDS];
                    words[16] = materials.len() as u32;
                    for (index, &(count, m)) in best.iter().enumerate() {
                        if count > 0 {
                            words[index >> 5] |= 1 << (index & 31);
                            materials.push(m);
                            solid += 1;
                        }
                    }
                    grid[(bx + across[0] * (by + across[1] * bz)) as usize] = (bricks.len() / BRICK_WORDS) as u32;
                    bricks.extend_from_slice(&words);
                }
            }
        }
        let mut print = Self {
            size,
            voxels_per_metre: self.voxels_per_metre / f,
            origin: self.origin / f as f32,
            palette: self.palette.clone(),
            settings: self.settings.clone(),
            grid,
            bricks,
            materials,
            solid,
            swaying: self.swaying.clone(),
            id: self.id,
            stands: Vec::new(),
        };
        print.stands = print.columns_stood();
        print
    }

    /// How many bricks its box is along each side.
    pub fn bricks_across(&self) -> [u32; 3] {
        bricks_across(self.size)
    }

    /// The voxel at `cell`: its palette place and one, or 0 for none.
    pub fn get(&self, cell: [i32; 3]) -> u8 {
        if (0..3).any(|a| cell[a] < 0 || cell[a] >= self.size[a] as i32) {
            return 0;
        }
        let across = self.bricks_across();
        let b = cell.map(|a| a as u32 / BRICK);
        let brick = self.grid[(b[0] + across[0] * (b[1] + across[1] * b[2])) as usize];
        if brick == EMPTY {
            return 0;
        }
        let words = &self.bricks[brick as usize * BRICK_WORDS..][..BRICK_WORDS];
        let l = cell.map(|a| a as u32 % BRICK);
        let index = (l[0] + 8 * (l[1] + 8 * l[2])) as usize;
        if words[index >> 5] >> (index & 31) & 1 == 0 {
            return 0;
        }
        let before: u32 = words[..index >> 5].iter().map(|w| w.count_ones()).sum::<u32>()
            + (words[index >> 5] & ((1u32 << (index & 31)) - 1)).count_ones();
        self.colour_of(self.materials[(words[16] + before) as usize]) + 1
    }

    /// How large it is, in metres.
    pub fn metres(&self) -> Vec3 {
        Vec3::new(self.size[0] as f32, self.size[1] as f32, self.size[2] as f32) / self.voxels_per_metre as f32
    }

    /// Its box's least and most corners in metres from its origin, before
    /// it is turned.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let per = self.voxels_per_metre as f32;
        let size = Vec3::new(self.size[0] as f32, self.size[1] as f32, self.size[2] as f32);
        (-self.origin / per, (size - self.origin) / per)
    }

    /// The box a print placed at `at` and turned `rotation` reaches, least
    /// and most corners, in the same space as `at`.
    pub fn placed_bounds(&self, at: Vec3, rotation: Quat) -> (Vec3, Vec3) {
        let (low, high) = self.bounds();
        let mut least = Vec3::splat(f32::MAX);
        let mut most = Vec3::splat(f32::MIN);
        for corner in 0..8 {
            let c = Vec3::new(
                if corner & 1 == 0 { low.x } else { high.x },
                if corner & 2 == 0 { low.y } else { high.y },
                if corner & 4 == 0 { low.z } else { high.z },
            );
            let p = at + rotation * c;
            least = least.min(p);
            most = most.max(p);
        }
        (least, most)
    }

    /// A bit for each of its columns of voxels, X fastest then Z, set where
    /// the column has any solid: what it stands over, where grass and trees
    /// do not grow.
    pub fn footprint(&self) -> Vec<u32> {
        self.stands.clone()
    }

    /// Whether it stands over column (`x`, `z`) of its voxels, as its
    /// footprint says.
    pub fn stands_over(&self, x: i32, z: i32) -> bool {
        self.covers(x, z, &self.stands)
    }

    fn columns_stood(&self) -> Vec<u32> {
        let mut bits = vec![0u32; (self.size[0] * self.size[2]).div_ceil(32) as usize];
        let across = self.bricks_across();
        for bz in 0..across[2] {
            for by in 0..across[1] {
                for bx in 0..across[0] {
                    let brick = self.grid[(bx + across[0] * (by + across[1] * bz)) as usize];
                    if brick == EMPTY {
                        continue;
                    }
                    let words = &self.bricks[brick as usize * BRICK_WORDS..][..16];
                    for index in 0..BRICK_CELLS as u32 {
                        if words[(index >> 5) as usize] >> (index & 31) & 1 == 0 {
                            continue;
                        }
                        let (x, z) = (bx * BRICK + index % 8, bz * BRICK + index / 64);
                        if x < self.size[0] && z < self.size[2] {
                            let column = x + self.size[0] * z;
                            bits[(column >> 5) as usize] |= 1 << (column & 31);
                        }
                    }
                }
            }
        }
        bits
    }

    /// Whether it stands over column (`x`, `z`) of its voxels.
    pub fn covers(&self, x: i32, z: i32, footprint: &[u32]) -> bool {
        if x < 0 || z < 0 || x >= self.size[0] as i32 || z >= self.size[2] as i32 {
            return false;
        }
        let column = (x + self.size[0] as i32 * z) as u32;
        footprint.get((column >> 5) as usize).is_some_and(|word| word >> (column & 31) & 1 != 0)
    }

    /// The bytes its GPU record and voxels take.
    pub fn bytes(&self) -> usize {
        self.grid.len() * 4 + self.bricks.len() * 4 + self.materials.len()
    }

    fn hash_of(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (self.size, self.voxels_per_metre, self.origin.to_array().map(f32::to_bits)).hash(&mut hasher);
        (&self.palette, &self.grid, &self.bricks, &self.materials).hash(&mut hasher);
        // Which colours are glass or lights changes how it is printed.
        self.settings.materials.hash(&mut hasher);
        hasher.finish()
    }

    /// Its file: a few numbers, how it was made and its palette, then its
    /// bricks packed with zstd.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let settings = toml::to_string(&self.settings)?;
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        for word in [VERSION, self.size[0], self.size[1], self.size[2], self.voxels_per_metre] {
            out.extend_from_slice(&word.to_le_bytes());
        }
        for part in self.origin.to_array() {
            out.extend_from_slice(&part.to_le_bytes());
        }
        out.extend_from_slice(&(self.palette.len() as u32).to_le_bytes());
        for colour in &self.palette {
            out.extend_from_slice(colour);
        }
        out.extend_from_slice(&(settings.len() as u32).to_le_bytes());
        out.extend_from_slice(settings.as_bytes());
        // Each brick: none, all one colour, all solid in many, or some solid.
        let mut payload = Vec::new();
        for &brick in &self.grid {
            if brick == EMPTY {
                payload.push(0);
                continue;
            }
            let words = &self.bricks[brick as usize * BRICK_WORDS..][..BRICK_WORDS];
            let count: u32 = words[..16].iter().map(|w| w.count_ones()).sum();
            let own: Vec<u8> = self.materials[words[16] as usize..(words[16] + count) as usize]
                .iter()
                .map(|&m| self.colour_of(m))
                .collect();
            let full = count as usize == BRICK_CELLS;
            if full && own.iter().all(|&m| m == own[0]) {
                payload.extend_from_slice(&[1, own[0]]);
            } else if full {
                payload.push(2);
                payload.extend_from_slice(&own);
            } else {
                payload.push(3);
                for word in &words[..16] {
                    payload.extend_from_slice(&word.to_le_bytes());
                }
                payload.extend_from_slice(&own);
            }
        }
        let packed = zstd::bulk::compress(&payload, 19)?;
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&packed);
        Ok(out)
    }

    /// The print a `.voxprint` file holds.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() >= 4 && &bytes[..4] == MAGIC, "not a voxel print");
        let mut at = 4;
        let mut word = || -> Result<u32> {
            let four = bytes.get(at..at + 4).context("the voxel print ends early")?;
            at += 4;
            Ok(u32::from_le_bytes([four[0], four[1], four[2], four[3]]))
        };
        let version = word()?;
        if version != VERSION {
            bail!("a voxel print of version {version}, which this Voxear cannot read");
        }
        let size = [word()?, word()?, word()?];
        ensure!(size.iter().all(|&a| (1..=LARGEST_PRINT).contains(&a)), "a voxel print of size {size:?}");
        let voxels_per_metre = word()?;
        let origin = Vec3::new(f32::from_bits(word()?), f32::from_bits(word()?), f32::from_bits(word()?));
        let colours = word()? as usize;
        ensure!(colours <= 255, "a voxel print of {colours} colours");
        drop(word);
        let take = |at: &mut usize, n: usize| -> Result<&[u8]> {
            let piece = bytes.get(*at..*at + n).context("the voxel print ends early")?;
            *at += n;
            Ok(piece)
        };
        let palette: Vec<[u8; 4]> = take(&mut at, colours * 4)?.chunks(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
        let length = u32::from_le_bytes(take(&mut at, 4)?.try_into()?) as usize;
        let settings: VoxelPrintSettings = toml::from_str(std::str::from_utf8(take(&mut at, length)?)?)?;
        let unpacked = u32::from_le_bytes(take(&mut at, 4)?.try_into()?) as usize;
        let payload = zstd::bulk::decompress(&bytes[at..], unpacked)?;
        let across = bricks_across(size);
        let count = (across[0] * across[1] * across[2]) as usize;
        let mut grid = vec![EMPTY; count];
        let mut bricks = Vec::new();
        let mut materials = Vec::new();
        let mut solid = 0u64;
        let mut p = 0;
        let mut read = |n: usize| -> Result<&[u8]> {
            let piece = payload.get(p..p + n).context("the voxel print's bricks end early")?;
            p += n;
            Ok(piece)
        };
        for cell in grid.iter_mut() {
            let tag = read(1)?[0];
            if tag == 0 {
                continue;
            }
            let mut words = [0u32; BRICK_WORDS];
            words[16] = materials.len() as u32;
            match tag {
                1 => {
                    words[..16].fill(u32::MAX);
                    materials.extend(std::iter::repeat_n(read(1)?[0], BRICK_CELLS));
                }
                2 => {
                    words[..16].fill(u32::MAX);
                    materials.extend_from_slice(read(BRICK_CELLS)?);
                }
                3 => {
                    for word in words.iter_mut().take(16) {
                        *word = u32::from_le_bytes(read(4)?.try_into()?);
                    }
                    let n: u32 = words[..16].iter().map(|w| w.count_ones()).sum();
                    materials.extend_from_slice(read(n as usize)?);
                }
                _ => bail!("a voxel print's brick of kind {tag}"),
            }
            solid += words[..16].iter().map(|w| u64::from(w.count_ones())).sum::<u64>();
            *cell = (bricks.len() / BRICK_WORDS) as u32;
            bricks.extend_from_slice(&words);
        }
        ensure!(
            materials.iter().all(|&m| usize::from(m) < palette.len().max(1)),
            "a voxel print's colour out of its palette"
        );
        let mut print = Self {
            size,
            voxels_per_metre: voxels_per_metre.max(1),
            origin,
            palette,
            settings,
            grid,
            bricks,
            materials,
            solid,
            swaying: Vec::new(),
            id: 0,
            stands: Vec::new(),
        };
        print.place_sways();
        print.id = print.hash_of();
        print.stands = print.columns_stood();
        Ok(print)
    }
}

fn bricks_across(size: [u32; 3]) -> [u32; 3] {
    size.map(|a| a.div_ceil(BRICK).max(1))
}

/// Brick `index` of a box `across` bricks a side: its place along X, Y and Z.
fn brick_cell(index: u32, across: [u32; 3]) -> [i32; 3] {
    [(index % across[0]) as i32, (index / across[0] % across[1]) as i32, (index / (across[0] * across[1])) as i32]
}

/// Step `step` of sway taken `coarse` steps at a time: the next it reaches.
fn coarsened(step: u8, coarse: u8) -> u8 {
    step.div_ceil(coarse) * coarse
}

/// A brick's voxels, a bit each: a word for each layer along Z, its bits X
/// fastest then Y, as a brick's own are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Mask([u64; 8]);

/// The bits of a layer at X 0.
const FIRST_COLUMN: u64 = 0x0101_0101_0101_0101;

impl Mask {
    fn set(&mut self, index: usize) {
        self.0[index >> 6] |= 1 << (index & 63);
    }

    fn and(&self, other: &Self) -> Self {
        Self(std::array::from_fn(|z| self.0[z] & other.0[z]))
    }

    fn and_not(&self, other: &Self) -> Self {
        Self(std::array::from_fn(|z| self.0[z] & !other.0[z]))
    }

    fn is_empty(&self) -> bool {
        self.0.iter().all(|&w| w == 0)
    }

    fn ones(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().enumerate().flat_map(|(z, &w)| {
            let mut bits = w;
            std::iter::from_fn(move || {
                (bits != 0).then(|| {
                    let b = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    z * 64 + b
                })
            })
        })
    }

    /// Grown a voxel each way along `axis`, from the bricks before and after
    /// it along it too, where there are any.
    fn grown(&self, axis: usize, low: Option<&Self>, high: Option<&Self>) -> Self {
        let mut out = *self;
        match axis {
            0 => {
                let last = FIRST_COLUMN << 7;
                for z in 0..8 {
                    let w = self.0[z];
                    out.0[z] |= (w << 1 & !FIRST_COLUMN) | (w >> 1 & !last);
                    out.0[z] |= low.map_or(0, |l| l.0[z] >> 7 & FIRST_COLUMN);
                    out.0[z] |= high.map_or(0, |h| (h.0[z] & FIRST_COLUMN) << 7);
                }
            }
            1 => {
                for z in 0..8 {
                    let w = self.0[z];
                    out.0[z] |= w << 8 | w >> 8;
                    out.0[z] |= low.map_or(0, |l| l.0[z] >> 56);
                    out.0[z] |= high.map_or(0, |h| (h.0[z] & 0xFF) << 56);
                }
            }
            _ => {
                for z in 0..8 {
                    let below = if z > 0 { self.0[z - 1] } else { low.map_or(0, |l| l.0[7]) };
                    let above = if z < 7 { self.0[z + 1] } else { high.map_or(0, |h| h.0[0]) };
                    out.0[z] |= below | above;
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_half_is_solid_where_any_of_its_eight_are_in_the_colour_most_are() {
        // A post a voxel thick, which a half keeps; a block of three reds and five greens, which halves to green; and a
        // block of four of each, which halves to the colour of the first of them, red.
        let palette = vec![[200, 40, 40, 255], [40, 200, 40, 255]];
        let print = Arc::new(VoxelPrint::from_voxels(
            [20, 18, 6],
            16,
            Vec3::new(10.0, 0.0, 3.0),
            palette,
            VoxelPrintSettings::default(),
            |c| match c {
                [1, _, 1] => 1,
                [x @ 10..=11, y @ 0..=1, z @ 4..=5] => {
                    let i = (x - 10) + 2 * (y + 2 * (z - 4));
                    if i < 3 { 1 } else { 2 }
                }
                [x @ 16..=17, y @ 0..=1, z @ 4..=5] => 1 + u8::from((x - 16) + 2 * (y + 2 * (z - 4)) >= 4),
                _ => 0,
            },
        ));
        let half = print.coarser(1);
        assert_eq!((half.size, half.voxels_per_metre, half.id), ([10, 9, 3], 8, print.id));
        assert_eq!(half.origin, Vec3::new(5.0, 0.0, 1.5));
        assert!((0..9).all(|y| half.get([0, y, 0]) == 1), "the post stays, a voxel of the half thick");
        assert_eq!(half.get([5, 0, 2]), 2, "five greens of eight");
        assert_eq!(half.get([8, 0, 2]), 1, "four of each: the first's, red");
        assert_eq!(half.solid, 9 + 2);
        assert!(half.stands_over(0, 0) && half.stands_over(5, 2) && !half.stands_over(3, 1));
        // Halved twice, the post still stands; never to fewer than a voxel a metre.
        let quarter = print.coarser(2);
        assert_eq!(quarter.size, [5, 5, 2]);
        assert!((0..5).all(|y| quarter.get([0, y, 0]) == 1));
        assert_eq!(print.coarser(9).voxels_per_metre, 1);
        assert_eq!(print.halvings(9), 4);
    }

    fn ball() -> VoxelPrint {
        let palette = vec![[200, 40, 40, 255], [40, 200, 40, 255]];
        VoxelPrint::from_voxels(
            [20, 12, 9],
            16,
            Vec3::new(10.0, 0.0, 4.5),
            palette,
            VoxelPrintSettings::default(),
            |c| {
                let d = [c[0] as f32 - 9.5, c[1] as f32 - 5.5, c[2] as f32 - 4.0];
                if d[0] * d[0] / 81.0 + d[1] * d[1] / 30.0 + d[2] * d[2] / 16.0 <= 1.0 {
                    1 + u8::from(c[1] > 6)
                } else {
                    0
                }
            },
        )
    }

    #[test]
    fn a_prints_voxels_are_found_again_and_come_back_from_its_file_as_they_were() {
        let print = ball();
        assert_eq!(print.get([9, 5, 4]), 1);
        assert_eq!(print.get([9, 8, 4]), 2);
        assert_eq!(print.get([0, 0, 0]), 0);
        assert_eq!(print.get([30, 0, 0]), 0, "outside its box");
        assert!(print.solid > 500);
        let bytes = print.to_bytes().unwrap();
        let back = VoxelPrint::from_bytes(&bytes).unwrap();
        assert_eq!(back, print);
        assert_eq!(back.id, print.id);
        assert_eq!(back.origin, print.origin);
        assert_eq!(back.palette, print.palette);
        assert_eq!(back.solid, print.solid);
        for z in 0..9 {
            for y in 0..12 {
                for x in 0..20 {
                    assert_eq!(back.get([x, y, z]), print.get([x, y, z]), "{x} {y} {z}");
                }
            }
        }
        assert!(VoxelPrint::from_bytes(&bytes[..bytes.len() - 3]).is_err(), "a file cut short");
    }

    #[test]
    fn a_full_block_of_one_colour_takes_a_couple_of_bytes() {
        let solid =
            VoxelPrint::from_voxels([64, 64, 64], 16, Vec3::ZERO, vec![[90; 4]], VoxelPrintSettings::default(), |_| 1);
        let bytes = solid.to_bytes().unwrap();
        // 512 bricks of 512 voxels each.
        assert_eq!(solid.solid, 64 * 64 * 64);
        assert!(bytes.len() < 400, "{} bytes", bytes.len());
        assert_eq!(VoxelPrint::from_bytes(&bytes).unwrap().get([63, 63, 63]), 1);
    }

    const WOOD: [u8; 4] = [90, 60, 30, 255];
    const LEAF: [u8; 4] = [40, 140, 40, 255];

    /// A trunk of wood at X 2 standing up from the foot, and a spray of
    /// leaves reaching out from its top along X, a voxel thick, at
    /// `per_metre` voxels a metre.
    fn twig(per_metre: u32, sway: f32) -> VoxelPrint {
        let mut settings = VoxelPrintSettings::default();
        settings.materials =
            vec![VoxelPrintMaterial { colour: [LEAF[0], LEAF[1], LEAF[2]], sway, ..Default::default() }];
        VoxelPrint::from_voxels([40, 24, 3], per_metre, Vec3::ZERO, vec![WOOD, LEAF], settings, |c| {
            if c[2] != 1 {
                0
            } else if c[0] == 2 && c[1] <= 20 {
                1
            } else if c[1] == 20 && c[0] > 2 {
                2
            } else {
                0
            }
        })
    }

    /// The step of sway the voxel at `cell` moves at, none for a still one.
    fn step(print: &VoxelPrint, cell: [i32; 3]) -> Option<u8> {
        let across = print.bricks_across();
        let b = cell.map(|a| a as u32 / BRICK);
        let brick = print.grid[(b[0] + across[0] * (b[1] + across[1] * b[2])) as usize];
        let words = &print.bricks[brick as usize * BRICK_WORDS..][..BRICK_WORDS];
        let index = (cell[0] as u32 % 8 + 8 * (cell[1] as u32 % 8 + 8 * (cell[2] as u32 % 8))) as usize;
        assert!(words[index >> 5] >> (index & 31) & 1 != 0, "{cell:?} is set");
        let before: u32 = words[..index >> 5].iter().map(|w| w.count_ones()).sum::<u32>()
            + (words[index >> 5] & ((1u32 << (index & 31)) - 1)).count_ones();
        let (_, sway) = print.volume_place(usize::from(print.materials[(words[16] + before) as usize]));
        (sway & FOLIAGE != 0).then_some(sway & !FOLIAGE)
    }

    #[test]
    fn a_colours_sway_is_kept_in_its_file_only_where_it_sways() {
        let print = twig(16, 1.0);
        let text = toml::to_string(&print.settings).unwrap();
        assert!(text.contains("sway = 1.0"), "{text}");
        let back = VoxelPrint::from_bytes(&print.to_bytes().unwrap()).unwrap();
        assert_eq!(back.settings.materials, print.settings.materials);
        assert_eq!(back.id, print.id);
        // Its file names each voxel by its colour alone: its steps are worked out again as it is read.
        let still = twig(16, 0.0);
        assert!(!toml::to_string(&still.settings).unwrap().contains("sway"));
        let (with, without) = (print.to_bytes().unwrap(), still.to_bytes().unwrap());
        assert!(with.len() <= without.len() + 32, "{} against {} bytes", with.len(), without.len());
        assert_ne!(print.id, still.id, "a print that sways is printed otherwise");
        for (x, y) in [(2, 5), (3, 20), (30, 20)] {
            assert_eq!(back.get([x, y, 1]), still.get([x, y, 1]), "the colour at {x} {y}");
        }
        // As written by hand.
        let written: VoxelPrintSettings =
            toml::from_str("model = \"Tree.glb\"\n[[materials]]\ncolour = [40, 140, 40]\nsway = 0.5\n").unwrap();
        assert_eq!(written.materials[0].sway, 0.5);
        assert_eq!(written.materials[0].glass, 0);
    }

    #[test]
    fn foliage_touching_wood_keeps_still_and_sways_the_more_the_further_out_it_is() {
        let print = twig(16, 1.0);
        assert!(print.places() > print.palette.len());
        // The wood keeps still; the leaf beside it is foliage that does not move; out along the spray, more and more.
        assert_eq!(step(&print, [2, 10, 1]), None, "wood");
        assert_eq!(step(&print, [3, 20, 1]), Some(0), "touching the wood");
        let steps: Vec<u8> = (3..40).map(|x| step(&print, [x, 20, 1]).unwrap()).collect();
        assert!(steps.windows(2).all(|two| two[0] <= two[1]), "{steps:?}");
        // As far as a sway of 1 goes half a metre out, and no further past it.
        assert_eq!(steps[9], 4, "{steps:?}");
        assert_eq!(*steps.last().unwrap(), 4, "{steps:?}");
        assert!(steps[2] > 0 && steps[2] < 4, "{steps:?}");
        // A sway of a half goes half as far.
        let half = twig(16, 0.5);
        assert_eq!(step(&half, [39, 20, 1]), Some(2));
        // Its colours are as they were, its places named by them.
        assert_eq!(print.get([30, 20, 1]), 2);
        assert_eq!(print.get([2, 0, 1]), 1);
        // Made solid again, every voxel takes its colour's place.
        let mut again = print.clone();
        again.set_materials(Vec::new());
        assert_eq!(again.places(), again.palette.len());
        assert_eq!(again.materials, twig(16, 0.0).materials);
    }

    #[test]
    fn a_tuft_of_foliage_alone_keeps_still_at_its_foot_and_leans_from_it() {
        let mut settings = VoxelPrintSettings::default();
        settings.materials =
            vec![VoxelPrintMaterial { colour: [LEAF[0], LEAF[1], LEAF[2]], sway: 1.0, ..Default::default() }];
        // A blade twelve voxels tall.
        let tuft = VoxelPrint::from_voxels([1, 12, 1], 16, Vec3::ZERO, vec![LEAF], settings, |_| 1);
        let steps: Vec<u8> = (0..12).map(|y| step(&tuft, [0, y, 0]).unwrap()).collect();
        assert_eq!(steps[0], 0, "at its foot: {steps:?}");
        assert!(steps.windows(2).all(|two| two[0] <= two[1]), "{steps:?}");
        assert_eq!(steps[11], 4, "{steps:?}");
    }

    #[test]
    fn a_print_of_many_colours_of_foliage_takes_its_steps_coarser_to_fit_its_places() {
        let palette: Vec<[u8; 4]> = (0..120u8).map(|k| [k, 200, k, 255]).collect();
        let mut settings = VoxelPrintSettings::default();
        settings.materials = palette
            .iter()
            .map(|c| VoxelPrintMaterial { colour: [c[0], c[1], c[2]], sway: 2.0, ..Default::default() })
            .collect();
        let print = VoxelPrint::from_voxels([120, 16, 1], 16, Vec3::ZERO, palette, settings, |c| c[0] as u8 + 1);
        assert!(print.places() <= 255, "{} places", print.places());
        assert!(print.swaying.iter().any(|&(_, step)| step > 0));
        for x in 0..120 {
            assert_eq!(print.get([x, 15, 0]), x as u8 + 1);
        }
    }

    #[test]
    fn a_print_turned_a_quarter_reaches_the_box_turned_with_it() {
        let print = ball();
        let (low, high) = print.bounds();
        assert_eq!(low, Vec3::new(-10.0, 0.0, -4.5) / 16.0);
        assert_eq!(high, Vec3::new(10.0, 12.0, 4.5) / 16.0);
        let at = Vec3::new(5.0, 1.0, 2.0);
        let (least, most) = print.placed_bounds(at, Quat::from_rotation_y(std::f32::consts::FRAC_PI_2));
        // A quarter turn about Y takes X to -Z and Z to X.
        assert!((least - (at + Vec3::new(-4.5, 0.0, -10.0) / 16.0)).abs().max_element() < 1e-5, "{least}");
        assert!((most - (at + Vec3::new(4.5, 12.0, 10.0) / 16.0)).abs().max_element() < 1e-5, "{most}");
    }
}
