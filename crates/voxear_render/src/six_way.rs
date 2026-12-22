//! Six-way lighting for flipbook particles: the two pictures a flipbook
//! carries of how bright each of its pixels shows lit from each of six
//! sides, and a baker that makes them from a small simulation of a rolling
//! explosion, a puff of smoke or a fire, so a project ships flipbooks of its
//! own.
//!
//! A six-way flipbook is two pictures of the same frames, laid out alike,
//! left to right and top to bottom:
//!
//! | Picture | Red | Green | Blue | Alpha |
//! |---|---|---|---|---|
//! | First, the system's **Texture** | lit from the right | from above | from behind | opacity |
//! | Second, its **Light Map** | from the left | from below | from in front | temperature |
//!
//! A light value is how bright the smoke there shows lit by a light of 1
//! from that side alone, as a white wall facing it shows 1, written as
//! colours are, in sRGB, so dark folds keep their steps. In front is the
//! camera's side; light from behind is what shines through thin edges.
//! Temperature, in the second picture's alpha, runs from 0, cold, to 1, the
//! hottest the flipbook burns, and is read through the system's Emission
//! ramp; it is linear, as alpha is.

use std::path::Path;

use voxear_core::curve::Gradient;

/// What a bake simulates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SixWayKind {
    /// A fireball that bursts out, rolls upward, cools and leaves a cloud
    /// of smoke that thins away: played once over each particle's life.
    #[default]
    Explosion,
    /// A puff of smoke that swells, billows and thins away, cold.
    Smoke,
    /// Tongues of flame licking up from a bed, hottest in their heart and
    /// cooler at their tips, with no smoke of their own: a loop, its last
    /// frame running on into its first.
    Fire,
}

impl SixWayKind {
    pub const ALL: [Self; 3] = [Self::Explosion, Self::Smoke, Self::Fire];

    /// As the editor shows it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Explosion => "Explosion",
            Self::Smoke => "Smoke",
            Self::Fire => "Fire",
        }
    }

    /// Whether its last frame runs on into its first.
    pub fn loops(self) -> bool {
        self == Self::Fire
    }
}

/// How a six-way flipbook is baked. [`SixWayBake::of`] gives a kind's own
/// settings; each may be changed after.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SixWayBake {
    pub kind: SixWayKind,
    /// How many frames across and down.
    pub tiles: [u32; 2],
    /// How many pixels a side each frame has.
    pub frame_size: u32,
    /// How many cells a side the simulation's grid has, at most the frame's
    /// pixels: more is sharper and slower.
    pub grid: u32,
    /// Which of the kind's many: two bakes alike but for this differ.
    pub seed: u32,
    /// How thick it is: 1 as the kind has it.
    pub density: f32,
    /// How much the swirls break up its edges and fold its billows: 1 as
    /// the kind has it, 0 smooth balls.
    pub detail: f32,
    /// How hot it burns: 1 as the kind has it, 0 cold.
    pub heat: f32,
    /// How many balls of gas it is made of: 0 as the kind has it.
    pub billows: u32,
}

impl Default for SixWayBake {
    fn default() -> Self {
        Self::of(SixWayKind::Explosion)
    }
}

impl SixWayBake {
    /// `kind`'s own settings: eight frames by eight of 128 pixels.
    pub fn of(kind: SixWayKind) -> Self {
        Self {
            kind,
            tiles: [8, 8],
            frame_size: 128,
            grid: 96,
            seed: 1,
            density: 1.0,
            detail: 1.0,
            heat: if kind == SixWayKind::Smoke { 0.0 } else { 1.0 },
            billows: 0,
        }
    }

    /// The same, smaller: as the renderer's built-in flipbooks are baked
    /// while it starts.
    pub fn small(kind: SixWayKind) -> Self {
        Self { frame_size: 64, grid: 48, ..Self::of(kind) }
    }

    /// Bakes it, on as many threads as the machine has.
    pub fn bake(&self) -> SixWayFlipbook {
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        self.bake_on(threads)
    }

    /// Bakes it on `threads` threads.
    pub fn bake_on(&self, threads: usize) -> SixWayFlipbook {
        let tiles = self.tiles.map(|n| n.clamp(1, 16));
        let side = self.frame_size.clamp(8, 1024);
        let grid = self.grid.clamp(8, side.min(256));
        let frames = tiles[0] * tiles[1];
        let sim = Simulation::new(self);
        let (width, height) = (tiles[0] * side, tiles[1] * side);
        let mut maps = [vec![0u8; (width * height * 4) as usize], vec![0u8; (width * height * 4) as usize]];
        let threads = threads.clamp(1, frames as usize);
        let made: Vec<(u32, Frame)> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..threads)
                .map(|worker| {
                    let sim = &sim;
                    scope.spawn(move || {
                        let mut cells = Cells::new(grid);
                        (worker as u32..frames)
                            .step_by(threads)
                            .map(|frame| {
                                let t = if self.kind.loops() {
                                    frame as f32 / frames as f32
                                } else {
                                    frame as f32 / (frames - 1).max(1) as f32
                                };
                                sim.fill(&mut cells, t);
                                cells.light();
                                (frame, cells.view(side))
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            workers.into_iter().flat_map(|worker| worker.join().expect("a bake thread panicked")).collect()
        });
        for (frame, pixels) in made {
            let (fx, fy) = (frame % tiles[0] * side, frame / tiles[0] * side);
            for y in 0..side {
                for x in 0..side {
                    let from = ((y * side + x) * 4) as usize;
                    let to = (((fy + y) * width + fx + x) * 4) as usize;
                    maps[0][to..to + 4].copy_from_slice(&pixels[0][from..from + 4]);
                    maps[1][to..to + 4].copy_from_slice(&pixels[1][from..from + 4]);
                }
            }
        }
        SixWayFlipbook { width, height, tiles, maps, motion: std::sync::OnceLock::new() }
    }
}

/// A baked six-way flipbook: its two pictures' pixels, laid out as the
/// module's table says.
#[derive(Clone, Debug, PartialEq)]
pub struct SixWayFlipbook {
    pub width: u32,
    pub height: u32,
    /// How many frames across and down.
    pub tiles: [u32; 2],
    pub maps: [Vec<u8>; 2],
    /// Its motion vectors, once worked out.
    pub motion: std::sync::OnceLock<(Vec<u8>, u32, u32)>,
}

impl SixWayFlipbook {
    /// A picture of it for drawing without its maps: each pixel as bright
    /// as its six sides on average, its opacity in alpha.
    pub fn picture(&self) -> Vec<u8> {
        let mut pixels = self.maps[0].clone();
        for (out, (a, b)) in
            pixels.chunks_exact_mut(4).zip(self.maps[0].chunks_exact(4).zip(self.maps[1].chunks_exact(4)))
        {
            let sum: u32 = a[..3].iter().chain(&b[..3]).map(|&v| u32::from(v)).sum();
            let grey = (sum / 6) as u8;
            out[..3].copy_from_slice(&[grey; 3]);
        }
        pixels
    }

    /// Its motion vectors, worked out from [`Self::picture`] the first time
    /// they are asked for, and their size (see [`crate::flipbook_motion`]).
    pub fn motion(&self) -> &(Vec<u8>, u32, u32) {
        self.motion.get_or_init(|| {
            crate::flipbook_motion::motion_vectors(&self.picture(), self.width, self.height, self.tiles)
        })
    }

    /// Writes its two pictures as PNG files.
    pub fn save(&self, first: &Path, second: &Path) -> anyhow::Result<()> {
        for (path, pixels) in [(first, &self.maps[0]), (second, &self.maps[1])] {
            let picture = image::RgbaImage::from_raw(self.width, self.height, pixels.clone())
                .ok_or_else(|| anyhow::anyhow!("a six-way flipbook's pixels do not fill it"))?;
            picture.save(path).map_err(|error| anyhow::anyhow!("writing {}: {error}", path.display()))?;
        }
        Ok(())
    }
}

/// The colour the Emission ramp gives each temperature when a system has
/// none of its own: dark red embers, orange flame and a yellow-white core,
/// brighter as it is hotter, linear; the system's Emission says how bright
/// its hottest is.
pub fn fire_ramp() -> Gradient {
    Gradient::new(&[
        [0.0, 0.0, 0.0, 0.0],
        [0.08, 0.025, 0.001, 0.0],
        [0.3, 0.22, 0.02, 0.0],
        [0.6, 0.6, 0.12, 0.01],
        [1.0, 1.0, 0.55, 0.2],
    ])
}

/// A ball of gas in a bake: where it sets out and how fast, how big it is,
/// how big it grows, when in the bake it starts, how hot it is, and its
/// own number.
#[derive(Clone, Copy, Debug)]
struct Billow {
    from: [f32; 3],
    going: [f32; 3],
    size: f32,
    grows: f32,
    born: f32,
    heat: f32,
    cools: f32,
}

/// How far an explosion has burst out by `t` of its bake, from 0 to 1:
/// nearly all of it in the first few frames.
fn burst_out(t: f32) -> f32 {
    1.0 - (-28.0 * t).exp()
}

/// A bake's balls of gas, and the noise that folds them.
struct Simulation {
    kind: SixWayKind,
    billows: Vec<Billow>,
    noise: Noise,
    density: f32,
    detail: f32,
    /// How hot it burns, as the bake says.
    heat: f32,
    /// The middle of the grid and half its width, in the simulation's
    /// metres: the whole bake fits in it, at one scale for every frame.
    middle: [f32; 3],
    reach: f32,
}

/// A number from 0 to 1 for `n` and `salt`.
fn hash(n: u32, salt: u32) -> f32 {
    let mut h = n.wrapping_mul(0x9E37_79B9) ^ salt.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7FEB_352D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846C_A68B);
    h ^= h >> 16;
    h as f32 / u32::MAX as f32
}

fn smooth(from: f32, to: f32, value: f32) -> f32 {
    let t = ((value - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Simulation {
    fn new(bake: &SixWayBake) -> Self {
        let kind = bake.kind;
        let count = match (bake.billows, kind) {
            (0, SixWayKind::Explosion) => 72,
            (0, SixWayKind::Smoke) => 24,
            (0, SixWayKind::Fire) => 44,
            (n, _) => n.min(256),
        };
        let salt = bake.seed.wrapping_mul(7919);
        let random = |i: u32, k: u32| hash(i * 16 + k, salt);
        let heat = bake.heat.max(0.0);
        let billows = (0..count)
            .map(|i| {
                // Which way it sets out: anywhere on a ball, leaning up.
                let (u, v) = (random(i, 0) * 2.0 - 1.0, random(i, 1) * std::f32::consts::TAU);
                let across = (1.0 - u * u).max(0.0).sqrt();
                let way = [across * v.cos(), u, across * v.sin()];
                match kind {
                    SixWayKind::Explosion => {
                        let up = [way[0], way[1] * 0.7 + 0.25, way[2]];
                        let long = (up[0] * up[0] + up[1] * up[1] + up[2] * up[2]).sqrt().max(1e-4);
                        let speed = 0.5 + random(i, 2) * 1.3;
                        // The slowest are the core, the hottest and the longest to cool.
                        let core = 1.0 - (speed - 0.5) / 1.3;
                        Billow {
                            from: way.map(|w| w * 0.08),
                            going: up.map(|w| w / long * speed),
                            size: 0.1 + random(i, 3) * 0.1,
                            grows: 0.7 + random(i, 4) * 0.7,
                            born: 0.0,
                            heat: heat * (0.8 + 0.2 * core),
                            // How long it burns, against the others: some go to soot at once, some burn on.
                            cools: random(i, 6) - core * 0.35,
                        }
                    }
                    SixWayKind::Smoke => Billow {
                        from: way.map(|w| w * 0.1),
                        going: [way[0] * 0.35, way[1] * 0.25 + 0.2, way[2] * 0.35],
                        size: 0.11 + random(i, 3) * 0.08,
                        grows: 1.3 + random(i, 4) * 0.8,
                        born: random(i, 5) * 0.12,
                        heat: heat * 0.3,
                        cools: 6.0,
                    },
                    SixWayKind::Fire => {
                        let (r, a) = (random(i, 0).sqrt() * 0.3, random(i, 1) * std::f32::consts::TAU);
                        Billow {
                            from: [r * a.cos(), -0.85, r * a.sin()],
                            going: [(random(i, 2) - 0.5) * 0.3, 1.45 + random(i, 3) * 0.5, (random(i, 4) - 0.5) * 0.3],
                            size: 0.15 + random(i, 6) * 0.08,
                            grows: 0.0,
                            born: (i as f32 + random(i, 5)) / count as f32,
                            heat: heat * (0.8 + 0.2 * random(i, 7)),
                            cools: 0.6 + random(i, 8) * 0.4,
                        }
                    }
                }
            })
            .collect();
        let mut sim = Self {
            kind,
            billows,
            noise: Noise::new(bake.seed),
            density: bake.density.max(0.0),
            detail: bake.detail.max(0.0),
            heat,
            middle: [0.0; 3],
            reach: 1.0,
        };
        sim.fit();
        sim.refit();
        if kind == SixWayKind::Explosion {
            // Its swirls reach less far once the grid is smaller, so it fits closer still.
            sim.refit();
        }
        sim
    }

    /// Fits the grid again round what shows, as a coarse bake of a few
    /// frames finds it: a ball's falloff reaches well past its smoke.
    fn refit(&mut self) {
        let n = 32usize;
        let mut cells = Cells::new(n as u32);
        let (mut wide, mut low, mut high) = (0.0f32, f32::MAX, f32::MIN);
        for step in 0..=8 {
            self.fill(&mut cells, step as f32 / 8.0);
            for z in 0..n {
                for y in 0..n {
                    for x in 0..n {
                        if cells.density[(z * n + y) * n + x] < 0.05 {
                            continue;
                        }
                        let at = |c: usize| (c as f32 + 0.5) / n as f32 * 2.0 - 1.0;
                        wide = wide.max(at(x).abs()).max(at(z).abs());
                        low = low.min(at(y));
                        high = high.max(at(y));
                    }
                }
            }
        }
        if low > high {
            return;
        }
        // In the grid's own units, from -1 to 1: shrink it round what showed, with a cell or two to spare.
        let half = ((high - low) * 0.5).max(wide) + 2.0 / n as f32;
        self.middle[1] += (low + high) * 0.5 * self.reach;
        self.reach *= (half / 0.9).min(1.0);
    }

    /// The billow's age at `t`, from 0 as it sets out to 1, or none before
    /// it does: in a loop, every billow is out all the time, coming round.
    fn age(&self, billow: &Billow, t: f32) -> Option<f32> {
        match self.kind.loops() {
            true => Some((t - billow.born).rem_euclid(1.0)),
            false => (t >= billow.born).then(|| (t - billow.born) / (1.0 - billow.born).max(1e-3)),
        }
    }

    /// Where a billow is at its age, how big, how hot and how much of it
    /// shows, from 0 to 1.
    fn state(&self, billow: &Billow, age: f32) -> ([f32; 3], f32, f32, f32) {
        let a = age;
        match self.kind {
            SixWayKind::Explosion => {
                // Flung out at once and stopped by the air, then swelling slowly and rising as hot gas does.
                let flung = 0.3 * burst_out(a) + 0.1 * a;
                let risen = 0.25 * a * a;
                let at = [0, 1, 2].map(|k| billow.from[k] + billow.going[k] * flung + if k == 1 { risen } else { 0.0 });
                let size = billow.size * (0.3 + 0.7 * burst_out(a)) * (1.0 + billow.grows * (1.0 - (-2.5 * a).exp()));
                (at, size, billow.heat * (1.0 - 0.3 * billow.cools), 1.0)
            }
            SixWayKind::Smoke => {
                let flung = (1.0 - (-3.0 * a).exp()) / 3.0 * 1.5;
                let at =
                    [0, 1, 2].map(|k| billow.from[k] + billow.going[k] * flung + if k == 1 { 0.2 * a } else { 0.0 });
                let size = billow.size * (0.5 + 0.5 * smooth(0.0, 0.1, a)) * (1.0 + billow.grows * a.sqrt());
                (at, size, billow.heat * (-billow.cools * a).exp(), 1.0)
            }
            SixWayKind::Fire => {
                // Up from the bed, swaying, narrowing to its tip, fading in and out so the loop is seamless.
                let sway = (a * 9.0 + billow.born * 40.0).sin() * 0.06 * a;
                let at = [
                    billow.from[0] + billow.going[0] * a + sway,
                    billow.from[1] + billow.going[1] * a,
                    billow.from[2] + billow.going[2] * a,
                ];
                let size = billow.size * (1.0 - 0.55 * a) * (0.6 + 0.4 * smooth(0.0, 0.15, a));
                let shows = smooth(0.0, 0.08, a) * smooth(1.0, 0.7, a);
                (at, size, billow.heat * (-billow.cools * a).exp(), shows)
            }
        }
    }

    /// How far it has thinned away at `t`: its threshold raised.
    fn thinned(&self, t: f32) -> f32 {
        match self.kind {
            SixWayKind::Explosion => smooth(0.5, 1.0, t) * 0.55,
            SixWayKind::Smoke => smooth(0.45, 1.0, t) * 0.75,
            SixWayKind::Fire => 0.0,
        }
    }

    /// Fits the grid round the whole bake, every frame at one scale, with
    /// room left at its edges for the swirls.
    fn fit(&mut self) {
        let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
        for step in 0..=32 {
            let t = step as f32 / 32.0;
            for billow in &self.billows {
                let Some(age) = self.age(billow, t) else { continue };
                let (at, size, _, _) = self.state(billow, age);
                for k in 0..3 {
                    // What shows of a ball is well inside its falloff.
                    low[k] = low[k].min(at[k] - size * 0.8);
                    high[k] = high[k].max(at[k] + size * 0.8);
                }
            }
        }
        // Across it stays in the middle, so a particle turned about its middle is turned about the bake's.
        let half = [0, 1, 2].map(|k| (high[k] - low[k]) * 0.5);
        self.middle = [0.0, (low[1] + high[1]) * 0.5, 0.0];
        let wide = low[0].abs().max(high[0].abs()).max(low[2].abs()).max(high[2].abs());
        self.reach = wide.max(half[1]).max(0.1) * (1.0 + 0.2 * self.detail.min(2.0)) / 0.92;
    }

    /// Fills `cells` with the bake at `t`: how thick and how hot each is.
    fn fill(&self, cells: &mut Cells, t: f32) {
        if self.kind == SixWayKind::Fire {
            return self.fill_flame(cells, t);
        }
        let n = cells.side as usize;
        let cell = 2.0 * self.reach / n as f32;
        // The billows, laid into a grid of their own first.
        let (mut mass, mut warmth) = (vec![0.0f32; n * n * n], vec![0.0f32; n * n * n]);
        for billow in &self.billows {
            let Some(age) = self.age(billow, t) else { continue };
            let (at, size, heat, shows) = self.state(billow, age);
            if shows <= 0.0 || size <= 0.0 {
                continue;
            }
            let to_cell = |k: usize, v: f32| (v - self.middle[k] + self.reach) / cell;
            let lo = [0, 1, 2].map(|k| (to_cell(k, at[k] - size).floor().max(0.0)) as usize);
            let hi = [0, 1, 2].map(|k| (to_cell(k, at[k] + size).ceil().max(0.0) as usize).min(n));
            for z in lo[2]..hi[2] {
                for y in lo[1]..hi[1] {
                    for x in lo[0]..hi[0] {
                        let p = [x, y, z].map(|c| c as f32 + 0.5);
                        let d = [0, 1, 2].map(|k| (p[k] * cell - self.reach + self.middle[k]) - at[k]);
                        let u = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) / (size * size);
                        if u >= 1.0 {
                            continue;
                        }
                        let w = (1.0 - u).powi(2) * shows;
                        let i = (z * n + y) * n + x;
                        mass[i] += w;
                        warmth[i] += w * heat;
                    }
                }
            }
        }
        // Each cell reads them through swirls, then its edges are eaten into and folded by smaller noise. The noise
        // flows up as time goes on; in a loop it is read twice, a loop apart, and blended, so the end meets the start.
        if self.kind == SixWayKind::Explosion {
            return self.fill_blast(cells, t, &mass, &warmth);
        }
        let thinned = self.thinned(t);
        let warp = 0.2 * self.detail / self.reach;
        let shaped = |p: [f32; 3], flow: f32| -> (f32, f32) {
            let swirl = [0u32, 1, 2].map(|k| {
                let q = [p[0] * 2.0 + k as f32 * 7.3, p[1] * 2.0 - flow * 1.5, p[2] * 2.0 + k as f32 * 3.1];
                self.noise.at(q) - 0.5
            });
            let at = [0, 1, 2].map(|k| (p[k] + swirl[k] * warp) * n as f32 - 0.5);
            let mass_here = sample(&mass, n, at);
            if mass_here <= 0.0 {
                return (0.0, 0.0);
            }
            // However many balls overlap, from 0 to 1, so the edges and the thinning away read alike everywhere.
            let f = 1.0 - (-1.5 * mass_here).exp();
            let q = [p[0] * 7.0 + 11.0, p[1] * 7.0 - flow * 3.0, p[2] * 7.0 + 5.0];
            // Billowed: rounded lobes with sharp creases between them, as rolling smoke has.
            let lobes = |v: f32| 1.0 - (v * 2.0 - 1.0).abs();
            let folds = lobes(self.noise.at(q)) * 0.6 + lobes(self.noise.at(q.map(|v| v * 2.03 + 17.0))) * 0.4;
            let thick = ((f - 0.3 - thinned + (folds - 0.5) * 1.0 * self.detail) * 3.0).clamp(0.0, 1.0);
            let hot = sample(&warmth, n, at) / mass_here.max(1e-4);
            // The heart of a billow is hotter than its skin.
            (thick * self.density, (hot * smooth(0.0, 0.45, f)).clamp(0.0, 1.0))
        };
        for z in 0..n {
            for y in 0..n {
                for x in 0..n {
                    let p = [x, y, z].map(|c| (c as f32 + 0.5) / n as f32);
                    let (thick, heat) = match self.kind.loops() {
                        false => shaped(p, t * 0.6),
                        true => {
                            let (now, later) = (shaped(p, t), shaped(p, t - 1.0));
                            (now.0 + (later.0 - now.0) * t, now.1 + (later.1 - now.1) * t)
                        }
                    };
                    let i = (z * n + y) * n + x;
                    cells.density[i] = thick;
                    cells.heat[i] = heat;
                }
            }
        }
    }

    /// Fills `cells` with an explosion at `t`, its billows laid into `mass`
    /// and `warmth`: curled by swirls within swirls and folded into lobes.
    /// Its fire does not dim evenly: it burns bright or not at all, and
    /// goes out from its lobes inward, so soot opens in it as holes, then
    /// leaves curls and at last cracks of fire between black billows.
    fn fill_blast(&self, cells: &mut Cells, t: f32, mass: &[f32], warmth: &[f32]) {
        let n = cells.side as usize;
        let thinned = self.thinned(t);
        let detail = self.detail;
        // The noise is flung out with the gas it folds.
        let spread = 0.3 + 0.7 * burst_out(t) + 0.3 * t;
        let lobes = |v: f32| 1.0 - (v * 2.0 - 1.0).abs();
        let warped = |p: [f32; 3], scale: f32, by: f32, flow: f32| {
            let swirl = [0u32, 1, 2].map(|k| {
                let q = [p[0] * scale + k as f32 * 7.3, p[1] * scale - flow, p[2] * scale + k as f32 * 3.1];
                self.noise.at(q) - 0.5
            });
            [0, 1, 2].map(|k| p[k] + swirl[k] * by)
        };
        // Which blocks of the grid hold any gas, or have some next to them that a swirl could bring in: the rest are
        // passed over.
        let block = (n as f32 * 0.09 * detail.max(1.0)).ceil() as usize;
        let blocks = n.div_ceil(block);
        let mut holds = vec![false; blocks * blocks * blocks];
        for z in 0..n {
            for y in 0..n {
                let row = (z * n + y) * n;
                let to = (z / block * blocks + y / block) * blocks;
                (0..n).filter(|x| mass[row + x] > 0.0).for_each(|x| holds[to + x / block] = true);
            }
        }
        let mut near = vec![false; holds.len()];
        for i in (0..holds.len()).filter(|&i| holds[i]) {
            let [xs, ys, zs] = [i % blocks, i / blocks % blocks, i / (blocks * blocks)]
                .map(|c| c.saturating_sub(1)..(c + 2).min(blocks));
            for (z, y) in zs.flat_map(|z| ys.clone().map(move |y| (z, y))) {
                xs.clone().for_each(|x| near[(z * blocks + y) * blocks + x] = true);
            }
        }
        // How much of it has gone to soot.
        let sooted = smooth(-0.04, 0.45, t) * 1.05 + 0.3 * t;
        for z in 0..n {
            for y in 0..n {
                for x in 0..n {
                    let i = (z * n + y) * n + x;
                    if !near[(z / block * blocks + y / block) * blocks + x / block] {
                        (cells.density[i], cells.heat[i]) = (0.0, 0.0);
                        continue;
                    }
                    let p = [x, y, z].map(|c| (c as f32 + 0.5) / n as f32);
                    let blown = warped(p, 2.5, 0.16 * detail, t * 0.8);
                    let at = blown.map(|v| v * n as f32 - 0.5);
                    let mass_here = sample(mass, n, at);
                    if mass_here <= 0.0 {
                        (cells.density[i], cells.heat[i]) = (0.0, 0.0);
                        continue;
                    }
                    // Where the gas here was before it was flung out, curled.
                    let from = p.map(|v| (v - 0.5) / spread + 0.5);
                    let curled = warped(warped(from, 3.5, 0.22 * detail, t * 1.2), 9.0, 0.06 * detail, t * 1.6);
                    let fold = |scale: f32, by: f32| {
                        lobes(self.noise.at([
                            curled[0] * scale + by,
                            curled[1] * scale - t + by,
                            curled[2] * scale + by,
                        ]))
                    };
                    let folds = fold(6.0, 11.0) * 0.5 + fold(12.5, 17.0) * 0.32 + fold(26.0, 5.0) * 0.18;
                    let f = 1.0 - (-1.5 * mass_here).exp();
                    let thick = ((f - 0.34 - thinned + (folds - 0.5) * 1.1 * detail) * 5.0).clamp(0.0, 1.0);
                    // Broad patches that burn out early or late, and finer ones within them.
                    let patch = self.noise.at(curled.map(|v| v * 4.0 + 23.0));
                    let fine = 1.0 - (self.noise.at(curled.map(|v| v * 10.0 + 41.0)) * 2.0 - 1.0).abs();
                    let warm = sample(warmth, n, at) / mass_here.max(1e-4);
                    let left = patch * 0.75 + fine * 0.45 + (f - 0.6) * 0.35 - sooted + 0.12;
                    let burning = smooth(0.0, 0.42, left);
                    let heat = warm * burning * (0.7 + 0.3 * fine) * (1.0 - 0.4 * smooth(0.05, 0.5, t));
                    (cells.density[i], cells.heat[i]) = (thick * self.density, heat.clamp(0.0, 1.0));
                }
            }
        }
    }

    /// Fills `cells` with a fire at `t`: a column of flame from a bed
    /// across the grid's foot, narrowing to its tip, its sides pushed about
    /// by noise flowing up, more the higher it is, so it licks from side to
    /// side; torn by noise drawn out upward, deeper the higher it is, so the
    /// base burns whole and the top breaks into tongues. Only gas hot
    /// enough to glow shows, as a flame has no smoke of its own. The noise
    /// is read a loop apart and blended, so the end meets the start.
    fn fill_flame(&self, cells: &mut Cells, t: f32) {
        let n = cells.side as usize;
        for z in 0..n {
            for y in 0..n {
                for x in 0..n {
                    let p = [x, y, z].map(|c| (c as f32 + 0.5) / n as f32);
                    let (now, later) = (self.flame(p, t), self.flame(p, t - 1.0));
                    let i = (z * n + y) * n + x;
                    cells.density[i] = now.0 + (later.0 - now.0) * t;
                    cells.heat[i] = now.1 + (later.1 - now.1) * t;
                }
            }
        }
    }

    /// How thick and how hot a fire is at `p`, from 0 to 1 across the
    /// grid, with its noise moved up by `flow`.
    fn flame(&self, p: [f32; 3], flow: f32) -> (f32, f32) {
        let height = (p[1] - 0.06) / 0.9;
        if !(0.0..1.0).contains(&height) {
            return (0.0, 0.0);
        }
        let detail = self.detail;
        // Pushed aside, the more the higher, by broad slow noise and finer quicker noise.
        let broad = [p[0] * 2.5, p[1] * 1.6 - flow * 3.0, p[2] * 2.5];
        let fine = [p[0] * 6.0 + 9.0, p[1] * 3.5 - flow * 6.0, p[2] * 6.0 + 4.0];
        let push = [0.0f32, 13.0].map(|o| {
            let broad = self.noise.at([broad[0] + o, broad[1], broad[2] + o]) - 0.5;
            let fine = self.noise.at([fine[0] + o, fine[1], fine[2] + o]) - 0.5;
            (broad * 0.5 + fine * 0.2) * height.powf(1.3) * detail
        });
        let (dx, dz) = (p[0] - 0.5 + push[0], p[2] - 0.5 + push[1]);
        let off = (dx * dx + dz * dz).sqrt();
        // Its width: rounded at the bed, narrowing to a point.
        let wide = 0.2 * (1.0 - height).powf(0.65) * (0.75 + 0.25 * smooth(0.0, 0.12, height));
        // Torn by noise drawn out upward, moving up faster than the flame sways.
        let tear = [p[0] * 11.0 + 21.0, p[1] * 3.0 - flow * 5.0, p[2] * 11.0 + 7.0];
        let torn = self.noise.at(tear) * 0.7 + self.noise.at(tear.map(|v| v * 2.1 + 5.0)) * 0.3;
        let inside = (wide - off) / 0.2 + (torn - 0.5) * (0.4 + 1.4 * height) * detail - 0.25 * height;
        // Faded in over the bed, so no line shows where it burns from.
        let thick = (inside * 5.0).clamp(0.0, 1.0) * smooth(0.0, 0.08, height);
        // Hottest low in its heart, cooler at its edges and its tips, so it reads as flame round a bright core.
        let heat = (1.05 - 0.5 * (off / wide.max(1e-3)).min(1.0) - 0.5 * height) * self.heat;
        let heat = (heat * smooth(0.0, 0.5, thick)).clamp(0.0, 1.0);
        let glows = smooth(0.06, 0.25, heat);
        (thick * glows * self.density * 0.8, heat)
    }
}

/// The eight cells round a place in a grid, and each one's share of it.
struct Near {
    cells: [usize; 8],
    shares: [f32; 8],
}

impl Near {
    /// Round `at`, in cells, in a grid `n` a side.
    fn new(n: usize, at: [f32; 3]) -> Self {
        let c = at.map(|v| v.clamp(0.0, (n - 1) as f32));
        let base = c.map(|v| (v as usize).min(n - 2));
        let f = [0, 1, 2].map(|k| c[k] - base[k] as f32);
        let side = |k: usize, far: usize| if far == 1 { f[k] } else { 1.0 - f[k] };
        let first = (base[2] * n + base[1]) * n + base[0];
        Self {
            cells: std::array::from_fn(|i| first + (i & 1) + (i >> 1 & 1) * n + (i >> 2) * n * n),
            shares: std::array::from_fn(|i| side(0, i & 1) * side(1, i >> 1 & 1) * side(2, i >> 2)),
        }
    }

    /// The value there of `grid`, blended between the eight.
    fn of(&self, grid: &[f32]) -> f32 {
        self.cells.iter().zip(&self.shares).map(|(&cell, share)| grid[cell] * share).sum()
    }
}

/// A grid's value at `at`, in cells, blended between the eight round it.
fn sample(grid: &[f32], n: usize, at: [f32; 3]) -> f32 {
    Near::new(n, at).of(grid)
}

/// Smooth noise from 0 to 1 that repeats every 32 units each way.
struct Noise {
    lattice: Vec<f32>,
}

const NOISE_SIDE: usize = 32;

impl Noise {
    fn new(seed: u32) -> Self {
        let count = NOISE_SIDE * NOISE_SIDE * NOISE_SIDE;
        Self { lattice: (0..count as u32).map(|i| hash(i, seed ^ 0xA511_E9B3)).collect() }
    }

    fn at(&self, p: [f32; 3]) -> f32 {
        let base = p.map(|v| v.floor());
        let f = [0, 1, 2].map(|k| {
            let t = p[k] - base[k];
            t * t * (3.0 - 2.0 * t)
        });
        let b = base.map(|v| v.rem_euclid(NOISE_SIDE as f32) as usize);
        let get = |dx: usize, dy: usize, dz: usize| {
            let [x, y, z] = [(b[0] + dx) % NOISE_SIDE, (b[1] + dy) % NOISE_SIDE, (b[2] + dz) % NOISE_SIDE];
            self.lattice[(z * NOISE_SIDE + y) * NOISE_SIDE + x]
        };
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let x00 = lerp(get(0, 0, 0), get(1, 0, 0), f[0]);
        let x10 = lerp(get(0, 1, 0), get(1, 1, 0), f[0]);
        let x01 = lerp(get(0, 0, 1), get(1, 0, 1), f[0]);
        let x11 = lerp(get(0, 1, 1), get(1, 1, 1), f[0]);
        lerp(lerp(x00, x10, f[1]), lerp(x01, x11, f[1]), f[2])
    }
}

/// One frame's grid: how thick and how hot each cell is, and how much of a
/// light from each of six sides reaches it, in the order the maps keep them
/// (right, left, above, below, in front, behind).
struct Cells {
    side: u32,
    density: Vec<f32>,
    heat: Vec<f32>,
    lit: [Vec<f32>; 6],
}

/// How much light a cell of thickness 1 stops, for a grid 1 wide: so a bake
/// is as opaque at any grid size.
const OPACITY: f32 = 22.0;

/// What share of a light scattered on toward the camera comes from each
/// side: forward through the smoke from behind the most, back from in
/// front the least, by the smoke's leaning forward.
const PHASE: [f32; 6] = [1.0, 1.0, 1.0, 1.0, 0.75, 1.2];

/// How much of the light that reaches it the smoke sends on.
const ALBEDO: f32 = 0.85;

/// A frame's two maps' pixels.
type Frame = [Vec<u8>; 2];

impl Cells {
    fn new(side: u32) -> Self {
        let count = (side * side * side) as usize;
        Self { side, density: vec![0.0; count], heat: vec![0.0; count], lit: std::array::from_fn(|_| vec![0.0; count]) }
    }

    /// Sweeps a light in from each side, through the smoke before it. Some
    /// of the light that is stopped comes round again, scattered, softer:
    /// so the far side of a thick cloud is dim, not black.
    fn light(&mut self) {
        let n = self.side as usize;
        let step = OPACITY / n as f32;
        // Each side: the axis it lies along, and whether it is at that axis's far end.
        let sides = [(0, true), (0, false), (1, true), (1, false), (2, true), (2, false)];
        for (which, (axis, far)) in sides.into_iter().enumerate() {
            let lit = &mut self.lit[which];
            for a in 0..n {
                for b in 0..n {
                    let mut depth = 0.0f32;
                    for k in 0..n {
                        let c = if far { n - 1 - k } else { k };
                        let [x, y, z] = match axis {
                            0 => [c, a, b],
                            1 => [a, c, b],
                            _ => [a, b, c],
                        };
                        let i = (z * n + y) * n + x;
                        let half = self.density[i] * step * 0.5;
                        depth += half;
                        lit[i] = 0.8 * (-depth).exp() + 0.2 * (-depth * 0.2).exp();
                        depth += half;
                    }
                }
            }
        }
    }

    /// The frame as the camera sees it, from in front, `side` pixels a
    /// side: each pixel's light from each side, its opacity and its
    /// temperature, as the module's table lays them out.
    fn view(&self, side: u32) -> Frame {
        let n = self.side as usize;
        let step = OPACITY / n as f32;
        let mut maps = [vec![0u8; (side * side * 4) as usize], vec![0u8; (side * side * 4) as usize]];
        let to_srgb = |v: f32| {
            let v = v.clamp(0.0, 1.0);
            let s = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
            (s * 255.0 + 0.5) as u8
        };
        for py in 0..side {
            for px in 0..side {
                // Where in the grid, up being up and in front its far end of z.
                let gx = (px as f32 + 0.5) / side as f32 * n as f32 - 0.5;
                let gy = (1.0 - (py as f32 + 0.5) / side as f32) * n as f32 - 0.5;
                let (mut through, mut light, mut warm) = (1.0f32, [0.0f32; 6], 0.0f32);
                for k in (0..n).rev() {
                    let at = [gx, gy, k as f32];
                    // Read once for all of its grids: the eight cells round it and each one's share.
                    let near = Near::new(n, at);
                    let d = near.of(&self.density);
                    if d <= 0.0 {
                        continue;
                    }
                    let taken = 1.0 - (-d * step).exp();
                    let share = through * taken;
                    for (which, total) in light.iter_mut().enumerate() {
                        *total += share * near.of(&self.lit[which]) * PHASE[which];
                    }
                    warm += share * near.of(&self.heat);
                    through *= 1.0 - taken;
                    if through < 1e-3 {
                        break;
                    }
                }
                let opacity = 1.0 - through;
                // Nothing at a frame's edge, so one frame never shows in the next.
                let edge = (px.min(side - 1 - px).min(py).min(side - 1 - py)) as f32;
                let opacity = opacity * ((edge - 0.5) / 2.0).clamp(0.0, 1.0);
                if opacity < 0.5 / 255.0 {
                    continue;
                }
                let shown = |v: f32| to_srgb(v / (1.0 - through).max(1e-4) * ALBEDO);
                let i = ((py * side + px) * 4) as usize;
                let alpha = (opacity * 255.0 + 0.5) as u8;
                let heat = ((warm / (1.0 - through).max(1e-4)).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                maps[0][i..i + 4].copy_from_slice(&[shown(light[0]), shown(light[2]), shown(light[5]), alpha]);
                maps[1][i..i + 4].copy_from_slice(&[shown(light[1]), shown(light[3]), shown(light[4]), heat]);
            }
        }
        maps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny(kind: SixWayKind) -> SixWayFlipbook {
        SixWayBake { tiles: [4, 4], frame_size: 32, grid: 32, ..SixWayBake::of(kind) }.bake_on(4)
    }

    /// The pixels of frame `frame`, `map` 0 or 1, channel `channel`, as numbers from 0 to 1.
    fn channel(book: &SixWayFlipbook, map: usize, frame: u32, channel: usize) -> Vec<f32> {
        let side = book.width / book.tiles[0];
        let (fx, fy) = (frame % book.tiles[0] * side, frame / book.tiles[0] * side);
        let mut values = Vec::new();
        for y in 0..side {
            for x in 0..side {
                let i = (((fy + y) * book.width + fx + x) * 4) as usize + channel;
                values.push(book.maps[map][i] as f32 / 255.0);
            }
        }
        values
    }

    fn mean_where_opaque(
        book: &SixWayFlipbook,
        map: usize,
        frame: u32,
        which: usize,
        side_of: impl Fn(u32, u32) -> bool,
    ) -> f32 {
        let side = book.width / book.tiles[0];
        let alpha = channel(book, 0, frame, 3);
        let values = channel(book, map, frame, which);
        let picked: Vec<f32> = (0..side * side)
            .filter(|&i| alpha[i as usize] > 0.8 && side_of(i % side, i / side))
            .map(|i| values[i as usize])
            .collect();
        picked.iter().sum::<f32>() / picked.len().max(1) as f32
    }

    #[test]
    fn a_side_is_brighter_where_its_light_comes_from() {
        let book = tiny(SixWayKind::Smoke);
        let frame = 6;
        let half = book.width / book.tiles[0] / 2;
        // Lit from the right (first map's red): its right half brighter than its left.
        let right = mean_where_opaque(&book, 0, frame, 0, |x, _| x >= half);
        let left = mean_where_opaque(&book, 0, frame, 0, |x, _| x < half);
        assert!(right > left + 0.05, "lit from the right: right half {right}, left half {left}");
        // Lit from below (second map's green): its lower half brighter.
        let low = mean_where_opaque(&book, 1, frame, 1, |_, y| y >= half);
        let high = mean_where_opaque(&book, 1, frame, 1, |_, y| y < half);
        assert!(low > high + 0.05, "lit from below: lower half {low}, upper half {high}");
    }

    #[test]
    fn an_explosion_burns_hot_then_cools() {
        let book = tiny(SixWayKind::Explosion);
        let heat = |frame| channel(&book, 1, frame, 3).into_iter().fold(0.0f32, f32::max);
        assert!(heat(1) > 0.6, "its first frames burn: {}", heat(1));
        assert!(heat(15) < heat(1) * 0.5, "its last have cooled: {} after {}", heat(15), heat(1));
        let cold = tiny(SixWayKind::Smoke);
        let smoke_heat = (0..16).flat_map(|f| channel(&cold, 1, f, 3)).fold(0.0f32, f32::max);
        assert!(smoke_heat < 0.35, "smoke barely warms: {smoke_heat}");
    }

    #[test]
    fn an_explosion_goes_to_soot_in_patches_not_evenly() {
        let book =
            SixWayBake { tiles: [8, 8], frame_size: 48, grid: 48, ..SixWayBake::of(SixWayKind::Explosion) }.bake_on(4);
        // What share of what shows is bright fire, and what share is all but out.
        let shares = |frame| {
            let (alpha, heat) = (channel(&book, 0, frame, 3), channel(&book, 1, frame, 3));
            let shown: Vec<f32> = alpha.iter().zip(&heat).filter(|&(&a, _)| a > 0.8).map(|(_, &h)| h).collect();
            let share =
                |of: &dyn Fn(f32) -> bool| shown.iter().filter(|&&h| of(h)).count() as f32 / shown.len().max(1) as f32;
            (share(&|h| h > 0.4), share(&|h| h < 0.15))
        };
        let (burst, out) = (shares(4), shares(30));
        let half = (5..30).map(shares).find(|half| half.0 > 0.2 && half.1 > 0.2);
        assert!(burst.0 > 0.9, "it bursts out burning all over: {burst:?}");
        assert!(half.is_some(), "on its way there, bright fire beside black soot");
        assert!(out.1 > 0.9, "then it is soot: {out:?}");
    }

    #[test]
    fn an_explosion_grows_then_thins_away() {
        let book = tiny(SixWayKind::Explosion);
        let covered = |frame| channel(&book, 0, frame, 3).iter().filter(|&&a| a > 0.1).count();
        assert!(covered(6) > covered(0), "it swells: {} then {}", covered(0), covered(6));
        assert!(covered(15) < covered(9), "and thins away: {} then {}", covered(9), covered(15));
    }

    #[test]
    fn a_fire_burns_whole_at_its_base_and_licks_apart_in_tongues() {
        let book =
            SixWayBake { tiles: [4, 4], frame_size: 64, grid: 64, ..SixWayBake::of(SixWayKind::Fire) }.bake_on(4);
        let side = book.width / book.tiles[0];
        // How many separate runs of flame a row crosses: one at the base, several where it is torn into tongues.
        let runs = |alpha: &[f32], y: u32| {
            let row = &alpha[(y * side) as usize..((y + 1) * side) as usize];
            row.windows(2).filter(|pair| pair[0] <= 0.15 && pair[1] > 0.15).count()
        };
        if let Ok(dir) = std::env::var("VOXEAR_TEST_OUTPUT") {
            let first = std::path::Path::new(&dir).join("blaze first.png");
            book.save(&first, &std::path::Path::new(&dir).join("blaze second.png")).unwrap();
        }
        let (mut low, mut high, mut cold, mut shown) = (0, 0, 0, 0);
        for frame in 0..16 {
            let (alpha, heat) = (channel(&book, 0, frame, 3), channel(&book, 1, frame, 3));
            let rows: Vec<u32> = (0..side)
                .filter(|&y| alpha[(y * side) as usize..((y + 1) * side) as usize].iter().any(|&a| a > 0.15))
                .collect();
            let (top, bottom) = (rows[0], rows[rows.len() - 1]);
            let tall = bottom - top;
            low += (bottom - tall / 6..=bottom).map(|y| runs(&alpha, y)).max().unwrap_or(0);
            high += (top..top + tall / 3).map(|y| runs(&alpha, y)).max().unwrap_or(0);
            cold += alpha.iter().zip(&heat).filter(|&(&a, &h)| a > 0.3 && h < 0.1).count();
            shown += alpha.iter().filter(|&&a| a > 0.3).count();
        }
        assert!(high > low + 8, "tongues at the top ({high} runs over 16 frames) against its base ({low})");
        assert!(cold * 100 < shown, "a flame shows only what glows: {cold} cold pixels of {shown}");
    }

    #[test]
    fn nothing_shows_at_a_frames_edge() {
        let book = tiny(SixWayKind::Fire);
        let side = book.width / book.tiles[0];
        for frame in 0..16 {
            let alpha = channel(&book, 0, frame, 3);
            for i in 0..side {
                for at in [i, (side - 1) * side + i, i * side, i * side + side - 1] {
                    assert_eq!(alpha[at as usize], 0.0, "frame {frame}'s edge at {at}");
                }
            }
        }
    }

    #[test]
    fn a_fire_loops() {
        let bake = SixWayBake { tiles: [4, 4], frame_size: 32, grid: 32, ..SixWayBake::of(SixWayKind::Fire) };
        let sim = Simulation::new(&bake);
        let (mut first, mut after) = (Cells::new(16), Cells::new(16));
        sim.fill(&mut first, 0.0);
        sim.fill(&mut after, 1.0);
        let apart: f32 = first.density.iter().zip(&after.density).map(|(a, b)| (a - b).abs()).sum();
        assert!(apart < 1e-3, "its end runs on into its start: {apart} apart");
    }

    #[test]
    fn the_same_bake_is_the_same_on_any_number_of_threads() {
        let bake = SixWayBake { tiles: [2, 2], frame_size: 24, grid: 24, ..SixWayBake::of(SixWayKind::Explosion) };
        assert_eq!(bake.bake_on(1), bake.bake_on(3));
        let other = SixWayBake { seed: 2, ..bake };
        assert_ne!(bake.bake_on(2).maps, other.bake_on(2).maps, "another seed, another bake");
    }

    #[test]
    fn the_fire_ramp_runs_from_black_to_bright() {
        let ramp = fire_ramp();
        assert_eq!(ramp.at(0.0), Some([0.0, 0.0, 0.0]));
        let (warm, hot) = (ramp.at(0.3).unwrap(), ramp.at(1.0).unwrap());
        assert!(hot[0] == 1.0 && hot[1] > 0.5 && hot[2] > 0.15, "its hottest is a yellow-white: {hot:?}");
        assert!(warm[0] < hot[0] * 0.3 && warm[2] < warm[0] * 0.1, "flame is a deep orange, darker: {warm:?}");
    }
}
