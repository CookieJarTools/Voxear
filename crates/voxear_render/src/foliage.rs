//! Foliage in great numbers, and pushing through it.
//!
//! A **Foliage** component on an Obj holds one plant, its mesh and
//! material, and every place it grows, thousands of them without an Obj
//! each: placed by hand, or scattered over an area by density. The renderer
//! builds each plant's instance once, in chunks `CHUNK` metres across, and
//! each frame adds the chunks within the plants' draw distance to the
//! frame's instances, so the GPU culls them against the view and the depth
//! pyramid, picks their LODs, and moves them in the wind as any mesh. Near
//! their draw distance plants fade out by dithering, and past their shadow
//! distance they cast no shadow.
//!
//! **Pushing through foliage**: characters, vehicles and anything else with
//! a Foliage Interaction bend grass and plants out of their way, and the
//! plants spring back after them, as The Vegetation Engine's interaction
//! does in Unity.
//!
//! Pushes are kept in a grid of cells round the camera, `PUSH_CELLS` each
//! way `PUSH_CELL` metres apart, in a buffer kept from frame to frame. Each
//! frame, **Foliage pushes** (`shaders/foliage_push.slang`) lets every
//! cell's push spring back a little and stamps where each pusher is now, so
//! a trail stays behind something running through a field. Plants read the
//! grid where they stand (`shaders/wind.slang`) and lean away. A world cell
//! keeps its place in the grid as the camera moves, as the GI's probes do;
//! pushes left from far away have sprung back long before the camera comes
//! round to their cells again.

use std::{
    collections::{HashMap, hash_map::Entry},
    ops::Range,
    sync::Arc,
};

use serde::{Deserialize, Serialize};
use voxear_core::math::{I64Vec3, Mat3, Mat4, Vec3, Vec4};
use voxear_ecs::{Component, Entity, World};
use voxear_rhi::{Buffer, FRAMES_IN_FLIGHT, Gpu, MemoryLocation, vk};
pub use voxear_scene::plants::{Plant, PlantSet, Plants, scatter};
use voxear_scene::{Destroying, Transform, WorldTransform};

use crate::{
    MaterialHandle, MeshHandle,
    gpu::{
        GpuInstance, GpuPlant, GpuPlantJob, GpuPlantKind, GpuPushes, INSTANCE_IMPOSTOR, INSTANCE_NEW,
        INSTANCE_NO_SHADOW, MAX_PUSHERS, PUSH_CELL, PUSH_CELLS, Push,
    },
    graph::{BufferAccess, BufferId, FrameGraph},
    passes::bind,
    pipelines::Pipelines,
    scene::{ExtractedFrame, Owner},
};

/// How wide each chunk of plants is, in metres: plants are added to the
/// frame, and cast shadows or not, a chunk at a time.
const CHUNK: f32 = 16.0;

/// How many plants a view draws at once on the GPU, apart from its Objs'
/// instances, and in how many chunks of how many Foliages.
pub const MAX_PLANTS: u32 = 128 * 1024;
pub const MAX_PLANT_JOBS: usize = 16 * 1024;
pub const MAX_PLANT_KINDS: usize = 4096;

/// The most plants of one job of the plants' pass, a workgroup's: a chunk
/// of more is sent as several.
const PLANTS_A_JOB: u32 = 1024;

/// How many plants the pool of them first has room for.
const FIRST_POOL: u32 = 16 * 1024;

/// How far a chunk of plants outside the view can still cast its shadow into
/// it, in metres at the most, however low the sun.
const MOST_SHADOW_REACH: f32 = 200.0;

/// One plant, many times over: a mesh and a material, drawn wherever the
/// Obj's `Plants` grow (see `voxear_scene::plants`), but for those taken
/// away, which are skipped, so nothing is built again. The plants share
/// one LOD, wind and push setting each, from their mesh and material.
#[derive(Clone, Debug, PartialEq)]
pub struct Foliage {
    pub mesh: MeshHandle,
    pub material: MaterialHandle,
    /// How far from the camera plants are drawn, in metres.
    pub draw_distance: f32,
    /// Over how many metres short of the draw distance they fade out.
    pub fade_distance: f32,
    /// How far from the camera they cast shadows, in metres; 0 for none.
    pub shadow_distance: f32,
    /// The colours plants are tinted between, as Unity's grass is, in
    /// sRGB: each plant takes some of each by noise over the level, in
    /// patches `color_spread` metres across. White leaves them as made.
    pub healthy_color: [f32; 3],
    pub dry_color: [f32; 3],
    pub color_spread: f32,
    /// Whether its far plants are drawn as impostors, flat pictures of them
    /// that turn to face the camera (see `impostors`), and from how far, in
    /// metres, when it says so.
    pub impostors: Impostors,
    pub impostor_distance: f32,
    /// Whether plants made of cubes are drawn, from where impostors start,
    /// as their cubes walked by a ray in a box round each (see
    /// `plant_voxels`), and as pictures only from where a cube is smaller
    /// than a pixel. Off, they are pictures from where impostors start.
    pub voxel_impostors: bool,
}

impl Component for Foliage {}

/// When a Foliage's plants are drawn as impostors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Impostors {
    /// As the engine chooses: for plants as large as trees, past a third of
    /// the draw distance, and never for grass.
    #[default]
    Auto,
    /// Never: always the plant's own mesh.
    Off,
    /// From the Foliage's `impostor_distance`.
    From,
}

impl Impostors {
    pub const ALL: [Impostors; 3] = [Impostors::Auto, Impostors::Off, Impostors::From];

    pub fn name(self) -> &'static str {
        match self {
            Impostors::Auto => "Auto",
            Impostors::Off => "Off",
            Impostors::From => "From distance",
        }
    }
}

/// How large a plant must be across, in metres, before the engine gives it
/// impostors of its own accord, and the nearest it draws them from.
const AUTO_IMPOSTOR_SIZE: f32 = 2.0;
const AUTO_IMPOSTOR_DISTANCE: f32 = 40.0;

/// The nearest the engine draws a plant of cubes as its voxel impostor of
/// its own accord, whatever its size: as solid as its mesh, so it can take
/// over nearer than a picture.
const AUTO_VOXEL_DISTANCE: f32 = 30.0;

impl Foliage {
    /// From how far its plants are impostors, if at all: as it says, or
    /// where the engine chooses, plants `AUTO_IMPOSTOR_SIZE` across or more
    /// from `AUTO_IMPOSTOR_DISTANCE` or past a third of the draw distance.
    /// `typical` is its plants' usual scale ([`typical_scale`]).
    fn impostors_from(&self, typical: f32, mesh_radius: f32) -> Option<f32> {
        match self.impostors {
            Impostors::Off => None,
            Impostors::From => Some(self.impostor_distance.max(0.0)),
            Impostors::Auto => (mesh_radius * 2.0 * typical >= AUTO_IMPOSTOR_SIZE)
                .then(|| AUTO_IMPOSTOR_DISTANCE.max(self.draw_distance / 3.0)),
        }
    }

    /// From how far its plants are voxel impostors, if they are made of
    /// cubes and it draws them so: where impostors start, or for the engine
    /// to choose, from `AUTO_VOXEL_DISTANCE` or a quarter of the draw
    /// distance, plants of any size.
    fn voxels_from(&self, typical: f32, mesh_radius: f32, cubes: bool) -> Option<f32> {
        if !cubes || !self.voxel_impostors {
            return None;
        }
        match self.impostors {
            Impostors::Auto => Some(AUTO_VOXEL_DISTANCE.max(self.draw_distance / 4.0)),
            _ => self.impostors_from(typical, mesh_radius),
        }
    }

    /// What its instances are built from besides its plants and place: its
    /// mesh, material, distances and colours, to tell when to build again.
    fn look(&self) -> (MeshHandle, MaterialHandle, [u32; 10]) {
        let [a, b, c] = self.healthy_color.map(f32::to_bits);
        let [d, e, f] = self.dry_color.map(f32::to_bits);
        let distances = [self.draw_distance, self.fade_distance, self.shadow_distance].map(f32::to_bits);
        let [g, h, i] = distances;
        (self.mesh, self.material, [g, h, i, a, b, c, d, e, f, self.color_spread.to_bits()])
    }

    /// A plant's tint standing at `at` in a world whose middle is `origin`
    /// from the level's, packed as the GPU reads it (RGBA8 in an instance's
    /// `fade.z`), or 0 for none. Its patches are read from the level's middle,
    /// as the shaders' are (`levelPosition`), so they stay where they are as
    /// the world's middle moves.
    fn tint(&self, at: Vec3, origin: I64Vec3) -> u32 {
        if self.healthy_color == [1.0; 3] && self.dry_color == [1.0; 3] {
            return 0;
        }
        let spread = self.color_spread.max(0.1);
        let level = (at.as_dvec3() + origin.as_dvec3()).to_array();
        let wrap = crate::gpu::ORIGIN_WRAP;
        let level = level.map(|metres| (metres - (metres / wrap + 0.5).floor() * wrap) as f32);
        let dry = smooth_noise(level[0] / spread, level[2] / spread);
        let linear = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        let [r, g, b] = std::array::from_fn(|i| {
            let mixed = linear(self.healthy_color[i]) * (1.0 - dry) + linear(self.dry_color[i]) * dry;
            (mixed.clamp(0.0, 1.0) * 255.0).round() as u32
        });
        r | g << 8 | b << 16 | 255 << 24
    }
}

/// The scale plants have on average.
fn typical_scale(plants: &[Plant]) -> f32 {
    plants.iter().map(|plant| plant.scale).sum::<f32>() / plants.len().max(1) as f32
}

/// Smooth value noise from 0 to 1, varying over about one unit.
fn smooth_noise(x: f32, z: f32) -> f32 {
    let hash = |x: f32, z: f32| {
        let n = (x * 127.1 + z * 311.7).sin() * 43_758.547;
        n - n.floor()
    };
    let (cx, cz) = (x.floor(), z.floor());
    let (fx, fz) = (x - cx, z - cz);
    let (ux, uz) = (fx * fx * (3.0 - 2.0 * fx), fz * fz * (3.0 - 2.0 * fz));
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let top = lerp(hash(cx, cz), hash(cx + 1.0, cz), ux);
    let bottom = lerp(hash(cx, cz + 1.0), hash(cx + 1.0, cz + 1.0), ux);
    lerp(top, bottom, uz)
}

/// One chunk of a Foliage's plants: where it is, how far round it they
/// reach, and which of the built instances are in it.
struct Chunk {
    centre: Vec3,
    radius: f32,
    plants: Range<usize>,
    /// Its plants among the Foliage's records, those not taken away.
    records: Range<u32>,
    /// The last gather that sent it, where its instances started then
    /// among the plants' (`u32::MAX` when made on the CPU), and whether its
    /// shadow may be in the sun's kept pages: it cast when last sent, and
    /// has not been noted as stopping since.
    sent: (u64, u32, bool),
}

/// A chunk a gather sent: its Foliage, its place among the Foliage's
/// chunks, whether it cast the frame before, and its jobs, or its plants
/// among the frame's own instances.
struct SentChunk {
    entity: Entity,
    place: usize,
    was: bool,
    jobs: Range<usize>,
    own: Range<usize>,
}

/// A Foliage's instances, built once, kept until it changes.
struct Built {
    /// What it was built from: the plants' list, where the Obj was, its
    /// mesh and material and distances.
    plants: Arc<Vec<Plant>>,
    /// The plants' usual scale, which picks whether they have impostors.
    typical: f32,
    /// Which gather last added it, to let go of those no gather finds.
    gathered: u64,
    model: Mat4,
    look: (MeshHandle, MaterialHandle, [u32; 10]),
    chunks: Vec<Chunk>,
    instances: Vec<GpuInstance>,
    /// Each instance's plant, by its place in the Foliage's list.
    numbers: Vec<u32>,
    /// Each plant's impostor, in the same order, when it has one baked, and
    /// how far from the camera it takes over.
    impostors: Vec<GpuInstance>,
    impostor_from: f32,
    /// The impostor it was built with, to build again once one is baked.
    impostor: Option<crate::Impostor>,
    /// Each plant as its voxel impostor, in the same order, when it is made
    /// of cubes; from how far it takes over; and how wide a cube of the
    /// usual plant is in the world, past which it is smaller than a pixel.
    voxels: Vec<GpuInstance>,
    voxel_from: f32,
    cube: f32,
    /// Its plants as the GPU keeps them, chunk by chunk, but for those taken
    /// away, which are `removed`; made the first time it is drawn on the GPU
    /// and again as plants are taken away. Where they are in the view's pool,
    /// once written there.
    records: Option<(Vec<GpuPlant>, Arc<PlantSet>)>,
    block: Option<Range<u32>>,
    /// The plants taken away as the last gather found them.
    removed: Arc<PlantSet>,
}

impl Built {
    /// Where the shadows of its chunks may be in the sun's kept pages, each a
    /// sphere round where one falls along `sun`, as they no longer are once
    /// noted: for plants taken away, a Foliage built again or gone.
    fn shadows_kept(&mut self, sun: Option<Vec3>) -> impl Iterator<Item = [f32; 4]> + '_ {
        self.chunks.iter_mut().filter(|chunk| chunk.sent.2).map(move |chunk| {
            chunk.sent.2 = false;
            shadow_reach(chunk.centre, chunk.radius, sun).0
        })
    }

    /// How many plants it keeps records of.
    fn record_count(&self) -> u64 {
        self.records.as_ref().map_or(0, |(records, _)| records.len() as u64)
    }

    /// Makes its plants' records again, but for those `removed`.
    fn make_records(&mut self, plants: &[Plant], removed: &Arc<PlantSet>) {
        let mut records = Vec::with_capacity(self.instances.len());
        for chunk in &mut self.chunks {
            let start = records.len() as u32;
            for index in chunk.plants.clone() {
                let number = self.numbers[index];
                if !removed.contains(number) {
                    records.push(GpuPlant::of(&plants[number as usize], self.instances[index].fade[2].to_bits()));
                }
            }
            chunk.records = start..records.len() as u32;
        }
        self.records = Some((records, removed.clone()));
    }
}

impl GpuPlant {
    /// A plant as the GPU keeps it, with its tint.
    pub fn of(plant: &Plant, tint: u32) -> Self {
        let turned = plant.rotation().normalize().to_array();
        let [x, y, z, w] = turned.map(|part| (part.clamp(-1.0, 1.0) * 32_767.0).round() as i16 as u16 as u32);
        GpuPlant { position: plant.position, scale: plant.scale, rotation: [x | y << 16, z | w << 16], tint, _pad: 0 }
    }
}

/// A view's plants as the GPU keeps them, a block of them for each Foliage,
/// in one buffer written only as Foliages change. A block let go is free
/// again only once no frame in flight can read it, and the buffer grown is
/// let go so too.
#[derive(Default)]
struct PlantPool {
    buffer: Option<Buffer>,
    /// Its free blocks, in order, and those let go with the gather that let
    /// them go.
    free: Vec<Range<u32>>,
    retired: Vec<(u64, Range<u32>)>,
    old: Vec<(u64, Buffer)>,
}

impl PlantPool {
    /// The start of a free block of `count`, taken, if there is one.
    fn take(&mut self, count: u32) -> Option<u32> {
        let at = self.free.iter().position(|free| free.len() as u32 >= count)?;
        let start = self.free[at].start;
        self.free[at].start += count;
        if self.free[at].is_empty() {
            self.free.remove(at);
        }
        Some(start)
    }

    /// Gives a block back, joined to the free ones beside it.
    fn give(&mut self, block: Range<u32>) {
        if block.is_empty() {
            return;
        }
        let at = self.free.partition_point(|free| free.start < block.start);
        self.free.insert(at, block);
        if at + 1 < self.free.len() && self.free[at].end == self.free[at + 1].start {
            self.free[at].end = self.free.remove(at + 1).end;
        }
        if at > 0 && self.free[at - 1].end == self.free[at].start {
            self.free[at - 1].end = self.free.remove(at).end;
        }
    }

    /// Frees the blocks and buffers let go long enough before `gather` that
    /// no frame still reads them.
    fn settle(&mut self, gpu: &Gpu, gather: u64) {
        let done = |let_go: u64| let_go + FRAMES_IN_FLIGHT as u64 + 1 <= gather;
        let (ready, waiting): (Vec<_>, Vec<_>) = self.retired.drain(..).partition(|(let_go, _)| done(*let_go));
        self.retired = waiting;
        for (_, block) in ready {
            self.give(block);
        }
        let (ready, waiting): (Vec<_>, Vec<_>) = self.old.drain(..).partition(|(let_go, _)| done(*let_go));
        self.old = waiting;
        for (_, buffer) in ready {
            gpu.destroy_buffer(buffer);
        }
    }
}

/// Every Foliage's instances, built once and added to each frame a chunk
/// at a time.
#[derive(Default)]
pub(crate) struct FoliageCache {
    built: HashMap<Entity, Built>,
    /// How many gathers there have been.
    gathers: u64,
    /// What the last gather found and sent.
    pub counts: PlantCounts,
    /// The plants as the GPU keeps them, and what the last gather sent of
    /// them: its chunks, each chunk's Foliage, and the Obj of each, all on
    /// the GPU when `on_gpu`.
    pool: PlantPool,
    pub jobs: Vec<GpuPlantJob>,
    pub kinds: Vec<GpuPlantKind>,
    kind_owners: Vec<Entity>,
    pub on_gpu: bool,
    /// Where chunks of plants started or stopped casting shadows the last
    /// gather, each a sphere round where their shadows fall, for the sun's
    /// kept pages: one drawn without a chunk lacks its shadow, and one drawn
    /// with it keeps its shadow once it no longer casts, is taken away or
    /// its Foliage goes.
    pub shadows_changed: Vec<[f32; 4]>,
}

/// The plants of every Foliage a view drew in a frame: what the renderer
/// kept and sent to the GPU, what the GPU drew of them, and what it took.
/// `RenderStats::plants` has the main view's, and `foliage.stats` gives
/// them to tools.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct PlantCounts {
    /// The Foliages drawing plants, and the plants in their lists.
    pub foliages: u32,
    pub plants: u32,
    /// Their chunks, and those within reach this frame.
    pub chunks: u32,
    pub chunks_sent: u32,
    /// Plants sent for the GPU to cull, of them those drawn as impostors and
    /// those that cast shadows.
    pub sent: u32,
    pub sent_impostors: u32,
    pub casting: u32,
    /// The most instances a view draws, Objs and plants together.
    pub capacity: u32,
    /// What the GPU drew of them in the main view: plants by LOD, as
    /// impostors, and their shadow draws.
    pub lods: [u32; crate::MAX_LODS],
    pub impostors: u32,
    pub shadow_draws: u32,
    /// The renderer's own time on the CPU gathering them, in milliseconds.
    pub gather_ms: f32,
    /// Whether the GPU made their instances from their records, and the
    /// plants left out as more than it makes at once.
    pub on_gpu: bool,
    pub left_out: u32,
    /// Plants made into instances on the CPU while the GPU makes the rest:
    /// those of chunks reaching where plants of cubes are voxel impostors.
    pub made_on_cpu: u32,
}

impl PlantCounts {
    /// Plants the GPU drew, of every LOD.
    pub fn drawn(&self) -> u32 {
        self.lods.iter().sum()
    }
}

impl FoliageCache {
    /// Moves every Foliage's built plants by `by`, as the world's origin
    /// moves its Obj (see `voxear_scene::WorldOrigin`), so none is built
    /// again for it.
    pub fn shift(&mut self, by: Vec3) {
        let moved = by.extend(0.0);
        for built in self.built.values_mut() {
            built.model.w_axis += moved;
            for chunk in &mut built.chunks {
                chunk.centre += by;
            }
            for instance in built.instances.iter_mut().chain(&mut built.impostors).chain(&mut built.voxels) {
                for model in [&mut instance.model, &mut instance.prev_model] {
                    model[3] = (Vec4::from(model[3]) + moved).to_array();
                }
            }
        }
    }

    /// Sends the plants within their draw distance of `camera` for the
    /// frame, building the instances of any Foliage that changed. `sphere`
    /// gives a mesh's bounding sphere. A chunk of plants wholly outside
    /// `planes`, the view's frustum in the world's space (inward), is left
    /// out, as the GPU would only cull it again, unless it casts shadows and
    /// its shadow, falling along `sun` (the way the sun's light goes, when
    /// it casts shadows), may reach into the view.
    ///
    /// `on_gpu`, each chunk sent is a job for the plants' pass, which makes
    /// its plants' instances on the GPU from their records (see `upload`);
    /// otherwise its plants' instances are added to the frame's, as the
    /// frames that trace plants on the CPU need them.
    pub fn gather(
        &mut self,
        world: &World,
        (camera, planes, sun): (Vec3, &[[f32; 4]; 6], Option<Vec3>),
        extracted: &mut ExtractedFrame,
        sphere: &dyn Fn(MeshHandle) -> Option<(Vec3, f32)>,
        impostors: &crate::impostors::ImpostorTable,
        on_gpu: bool,
        plant_voxels: &crate::plant_voxels::PlantVoxels,
    ) {
        let started = std::time::Instant::now();
        let capacity = if on_gpu { MAX_PLANTS } else { crate::MAX_INSTANCES as u32 };
        let mut counts = PlantCounts { capacity, on_gpu, ..PlantCounts::default() };
        let origin = voxear_scene::WorldOrigin::of(world).0;
        let first = extracted.instances.len();
        // How far each job's chunk is, squared, for the shadow budget.
        let mut jobs_away = Vec::new();
        // Screen pixels a metre wide makes at one metre, to tell where a cube is smaller than a pixel.
        let pixels_a_metre = extracted.frame.cull.lod_scale.max(1e-6);
        self.gathers += 1;
        let gather = self.gathers;
        self.on_gpu = on_gpu;
        self.jobs.clear();
        self.kinds.clear();
        self.kind_owners.clear();
        self.shadows_changed.clear();
        // Each chunk sent, to tell once the budget has had its say whether it casts.
        let mut sent: Vec<SentChunk> = Vec::new();
        // Each mesh's sphere, and each mesh and material's impostor, looked up once for every Foliage drawing them:
        // a world's grown plants have a Foliage to each column, all of one plant.
        let mut spheres: Vec<(MeshHandle, Option<(Vec3, f32)>)> = Vec::new();
        let mut asked: Vec<((MeshHandle, MaterialHandle), Option<crate::Impostor>)> = Vec::new();
        let found = world
            .query_ref::<(Entity, &Foliage, &Plants, &Transform, Option<&WorldTransform>)>()
            .without::<Destroying>();
        // A Foliage switched off grows nothing, and what it had built goes, as for one taken away. One in another
        // dimension than the view's is not drawn, but what it built is kept for the views of its own.
        let switched = voxear_scene::Switched::of(world);
        let on = |entity: Entity| switched.is_on(world, entity, voxear_scene::Switch::Foliage);
        let found: Vec<_> = found.into_iter().filter(|(entity, ..)| on(*entity)).collect();
        for (entity, ..) in found.iter().filter(|(entity, ..)| !extracted.sees(*entity)) {
            if let Some(built) = self.built.get_mut(entity) {
                built.gathered = gather;
            }
        }
        let found: Vec<_> = found.into_iter().filter(|(entity, ..)| extracted.sees(*entity)).collect();
        // Drawn as many times as far as the machine's plant detail says (see `WorldBudget::plants`).
        let budget = voxear_terrain::WorldBudget::of(world);
        for (entity, foliage, plants, transform, placed) in found {
            let detailed;
            let foliage = match budget.plant_detail == 1.0 {
                true => foliage,
                false => {
                    detailed = Foliage {
                        draw_distance: budget.plants(foliage.draw_distance),
                        fade_distance: budget.plants(foliage.fade_distance),
                        impostor_distance: budget.plants(foliage.impostor_distance),
                        ..foliage.clone()
                    };
                    &detailed
                }
            };
            let model = placed.map_or_else(
                || Mat4::from_scale_rotation_translation(transform.scale, transform.rotation, transform.position),
                |w| w.0,
            );
            let look = foliage.look();
            let bounds = match spheres.iter().find(|(mesh, _)| *mesh == foliage.mesh) {
                Some(&(_, bounds)) => bounds,
                None => {
                    let bounds = sphere(foliage.mesh);
                    spheres.push((foliage.mesh, bounds));
                    bounds
                }
            };
            let Some(bounds) = bounds else { continue };
            let entry = self.built.entry(entity);
            let kept = match &entry {
                Entry::Occupied(kept) => Some(kept.get()),
                Entry::Vacant(_) => None,
            };
            let same_plants = kept.filter(|built| Arc::ptr_eq(&built.plants, &plants.plants));
            let typical = same_plants.map_or_else(|| typical_scale(&plants.plants), |built| built.typical);
            let grid = plant_voxels.grid(foliage.mesh);
            let voxel_from = foliage.voxels_from(typical, bounds.1, grid.is_some());
            let voxels = voxel_from.zip(grid).map(|(from, (grid, cubes))| (grid, cubes.cube, from));
            // Pictures take over from voxels only where a cube is smaller than a pixel, but as far as it says.
            let impostor_from = match voxel_from {
                Some(from) => Some(foliage.impostors_from(typical, bounds.1).unwrap_or(from).max(from)),
                None => foliage.impostors_from(typical, bounds.1),
            };
            let impostor = match (impostor_from, impostors.quad) {
                (Some(_), quad) => {
                    let key = (foliage.mesh, foliage.material);
                    let found = match asked.iter().find(|(asked, _)| *asked == key) {
                        Some(&(_, found)) => found,
                        None => {
                            let found = impostors.get_or_ask(foliage.mesh, foliage.material);
                            asked.push((key, found));
                            found
                        }
                    };
                    found.zip(quad)
                }
                (None, _) => None,
            };
            let fresh = same_plants.is_some_and(|built| {
                built.model == model
                    && built.look == look
                    && built.impostor == impostor.map(|(i, _)| i)
                    && built.impostor_from == impostor_from.unwrap_or(f32::MAX)
                    && built.voxel_from == voxel_from.unwrap_or(f32::MAX)
                    && built.voxels.first().map(|v| v.lod_screen[0][0].to_bits()) == voxels.map(|(grid, ..)| grid)
            });
            let built = match entry {
                Entry::Occupied(kept) if fresh => kept.into_mut(),
                entry => {
                    let from = impostor_from.unwrap_or(f32::MAX);
                    let made = build(foliage, &plants.plants, model, look, bounds, (impostor, from), voxels, origin);
                    match entry {
                        Entry::Occupied(mut kept) => {
                            let mut old = kept.insert(made);
                            self.shadows_changed.extend(old.shadows_kept(sun));
                            if let Some(block) = old.block {
                                self.pool.retired.push((gather, block));
                            }
                            kept.into_mut()
                        }
                        Entry::Vacant(place) => place.insert(made),
                    }
                }
            };
            // On the GPU, its records are made the first time and again as plants are taken away.
            let stale = built
                .records
                .as_ref()
                .is_none_or(|(_, removed)| !Arc::ptr_eq(removed, &plants.removed) && **removed != *plants.removed);
            // Plants taken away since the last gather take their shadows with them.
            let taken = !Arc::ptr_eq(&built.removed, &plants.removed) && *built.removed != *plants.removed;
            if taken {
                built.removed = plants.removed.clone();
                self.shadows_changed.extend(built.shadows_kept(sun));
            }
            if on_gpu && stale {
                built.make_records(&plants.plants, &plants.removed);
                if let Some(block) = built.block.take() {
                    self.pool.retired.push((gather, block));
                }
            }
            built.gathered = gather;
            counts.foliages += 1;
            counts.plants += (built.instances.len() - plants.removed.len().min(built.instances.len())) as u32;
            counts.chunks += built.chunks.len() as u32;
            let draw = foliage.draw_distance.max(0.0);
            // Pictures start no nearer than a cube of the plants' shrinks under a pixel.
            let picture_from = match built.voxels.is_empty() {
                true => built.impostor_from,
                false => built.impostor_from.max(built.cube * pixels_a_metre),
            };
            // Its place among this frame's kinds, once a chunk of it is sent.
            let mut kind = None;
            for (place, chunk) in built.chunks.iter_mut().enumerate() {
                // One not sent, or left out, casts nothing this frame.
                let mut unsent = |chunk: &mut Chunk| {
                    if std::mem::take(&mut chunk.sent.2) {
                        self.shadows_changed.push(shadow_reach(chunk.centre, chunk.radius, sun).0);
                    }
                };
                let near = (chunk.centre.distance(camera) - chunk.radius).max(0.0);
                if near > draw {
                    unsent(chunk);
                    continue;
                }
                let far = chunk.centre.distance(camera) + chunk.radius;
                // A chunk reaching where its plants may be voxel impostors is made on the CPU, plant by plant.
                let voxels = !built.voxels.is_empty() && far > built.voxel_from && near < picture_from;
                let shadowless = near > foliage.shadow_distance;
                let shadow = (!shadowless).then(|| shadow_reach(chunk.centre, chunk.radius, sun));
                let in_view = !outside_planes(planes, chunk.centre, chunk.radius);
                if !in_view && !shadow.is_some_and(|(_, end)| !outside_both(planes, chunk, end)) {
                    unsent(chunk);
                    continue;
                }
                let (last, last_instance, kept) = chunk.sent;
                let sent_before = last + 1 == gather;
                // Whether it cast the last frame, with its shadow kept since; the budget may yet stop it casting.
                let was = sent_before && kept;
                let (jobs_from, own_from) = (self.jobs.len(), extracted.instances.len());
                counts.chunks_sent += 1;
                if on_gpu && !voxels {
                    let count = chunk.records.len() as u32;
                    let pieces = count.div_ceil(PLANTS_A_JOB) as usize;
                    let full = counts.sent + count > MAX_PLANTS || self.jobs.len() + pieces > MAX_PLANT_JOBS;
                    if count == 0 || full || (kind.is_none() && self.kinds.len() >= MAX_PLANT_KINDS) {
                        counts.left_out += count;
                        unsent(chunk);
                        continue;
                    }
                    let kind = *kind.get_or_insert_with(|| {
                        let (quad, sphere) = match impostor {
                            Some((impostor, quad)) => (quad.0, impostor.centre.extend(impostor.radius).to_array()),
                            None => (0, [0.0; 4]),
                        };
                        self.kinds.push(GpuPlantKind {
                            model: built.model.to_cols_array_2d(),
                            mesh: foliage.mesh.0,
                            material: foliage.material.0,
                            fade: [(draw - foliage.fade_distance).max(0.0), draw],
                            impostor_mesh: quad,
                            impostor_material: impostor.map_or(0, |(impostor, _)| impostor.material.0),
                            impostor_from: if quad == 0 { f32::MAX } else { picture_from },
                            _pad: 0,
                            impostor_sphere: sphere,
                        });
                        self.kind_owners.push(entity);
                        self.kinds.len() as u32 - 1
                    });
                    let instance = counts.sent;
                    let mut flags = if shadowless { INSTANCE_NO_SHADOW } else { 0 };
                    // Its plants' places changed, so the LOD each had kept there is not its own.
                    if !(sent_before && last_instance == instance) {
                        flags |= INSTANCE_NEW;
                    }
                    for piece in (0..count).step_by(PLANTS_A_JOB as usize) {
                        let (first, instance) = (chunk.records.start + piece, instance + piece);
                        let count = (count - piece).min(PLANTS_A_JOB);
                        self.jobs.push(GpuPlantJob { first, count, instance, kind, flags, _pad: [0; 3] });
                        jobs_away.push(chunk.centre.distance_squared(camera));
                    }
                    chunk.sent = (gather, instance, kept);
                    counts.sent += count;
                    counts.casting += if shadowless { 0 } else { count };
                    let jobs = jobs_from..self.jobs.len();
                    sent.push(SentChunk { entity, place, was, jobs, own: own_from..own_from });
                    continue;
                }
                chunk.sent = (gather, u32::MAX, kept);
                let pictures = !built.impostors.is_empty() && far > picture_from;
                // Where the whole chunk is nearer than impostors start, no plant needs looking at on its own.
                let mixed = pictures || voxels;
                for index in chunk.plants.clone() {
                    if plants.removed.contains(built.numbers[index]) {
                        continue;
                    }
                    let mut instance = built.instances[index];
                    if mixed {
                        let at = Vec3::new(instance.model[3][0], instance.model[3][1], instance.model[3][2]);
                        let distance = at.distance(camera);
                        if pictures && distance > picture_from {
                            instance = built.impostors[index];
                        } else if voxels && distance > built.voxel_from {
                            instance = built.voxels[index];
                        }
                    }
                    if shadowless {
                        instance.flags |= INSTANCE_NO_SHADOW;
                    }
                    // Among the plants the GPU makes, their count places them; these are the frame's own.
                    match on_gpu {
                        true => counts.made_on_cpu += 1,
                        false => counts.sent += 1,
                    }
                    counts.sent_impostors += u32::from(instance.flags & INSTANCE_IMPOSTOR != 0);
                    counts.casting += u32::from(instance.flags & INSTANCE_NO_SHADOW == 0);
                    extracted.instances.push(instance);
                    let plant = Some(built.numbers[index]);
                    extracted.entities.push(Owner { entity, plant, part: None, far_side: false });
                }
                let own = own_from..extracted.instances.len();
                sent.push(SentChunk { entity, place, was, jobs: jobs_from..jobs_from, own });
            }
        }
        let (pool, changed) = (&mut self.pool, &mut self.shadows_changed);
        self.built.retain(|_, built| {
            let kept = built.gathered == gather;
            if !kept {
                changed.extend(built.shadows_kept(sun));
            }
            if let Some(block) = built.block.take().filter(|_| !kept) {
                pool.retired.push((gather, block));
            }
            kept
        });
        let budget = FoliageMotion::of(world).bounded().shadow_budget;
        let jobs = (self.jobs.as_mut_slice(), jobs_away.as_slice());
        counts.casting -= keep_nearest_casters(&mut extracted.instances[first..], jobs, camera, budget);
        // Where each chunk sent starts or stops casting, the budget's say included, its shadow is drawn again.
        let casts = |flags: u32| flags & INSTANCE_NO_SHADOW == 0;
        for SentChunk { entity, place, was, jobs, own } in sent {
            let casting = self.jobs[jobs].iter().any(|job| casts(job.flags))
                || extracted.instances[own].iter().any(|plant| casts(plant.flags));
            let chunk = &mut self.built.get_mut(&entity).expect("a chunk sent is of a Foliage kept").chunks[place];
            if casting && !was || !casting && chunk.sent.2 {
                self.shadows_changed.push(shadow_reach(chunk.centre, chunk.radius, sun).0);
            }
            chunk.sent.2 = casting;
        }
        counts.gather_ms = started.elapsed().as_secs_f32() * 1000.0;
        self.counts = counts;
    }

    /// Writes the plants of every Foliage the last gather sent on the GPU
    /// into the view's pool, those not there yet, and points its jobs at
    /// them. The pool grows as it must, to hold what this frame sends and
    /// half as much again; what the old one held is written again as it is
    /// next sent. Adds the time to the gather's.
    pub fn upload(&mut self, gpu: &Gpu, prefix: &str) -> anyhow::Result<()> {
        if !self.on_gpu {
            return Ok(());
        }
        let started = std::time::Instant::now();
        self.pool.settle(gpu, self.gathers);
        if !self.place() {
            let wanted: u64 = self.kind_owners.iter().map(|owner| self.built[owner].record_count()).sum();
            let held = self.pool.buffer.as_ref().map_or(0, |buffer| buffer.size / 32);
            let capacity = (wanted + wanted / 2).max(held + held / 2).max(u64::from(FIRST_POOL));
            let usage = vk::BufferUsageFlags::STORAGE_BUFFER;
            let made = gpu.create_buffer(&format!("{prefix}plants"), capacity * 32, usage, MemoryLocation::CpuToGpu)?;
            if let Some(old) = self.pool.buffer.replace(made) {
                self.pool.old.push((self.gathers, old));
            }
            self.pool.free = vec![0..capacity as u32];
            self.pool.retired.clear();
            for built in self.built.values_mut() {
                built.block = None;
            }
            assert!(self.place(), "the pool was grown to hold every Foliage sent");
        }
        let starts: Vec<u32> = self
            .kind_owners
            .iter()
            .map(|owner| self.built[owner].block.as_ref().map_or(0, |block| block.start))
            .collect();
        for job in &mut self.jobs {
            job.first += starts[job.kind as usize];
        }
        self.counts.gather_ms += started.elapsed().as_secs_f32() * 1000.0;
        Ok(())
    }

    /// Writes each Foliage sent that is not in the pool into it, while there
    /// is room: false when one did not fit.
    fn place(&mut self) -> bool {
        for owner in &self.kind_owners {
            let built = self.built.get_mut(owner).expect("a kind's Foliage is built");
            if built.block.is_some() {
                continue;
            }
            let (records, _) = built.records.as_ref().expect("records are made before a Foliage is sent");
            let count = records.len() as u32;
            let Some(start) = self.pool.take(count) else {
                return false;
            };
            let buffer = self.pool.buffer.as_ref().expect("a pool with room has a buffer");
            buffer.write(u64::from(start) * 32, records);
            built.block = Some(start..start + count);
        }
        true
    }

    /// The pool's address on the GPU, once it has one.
    pub fn records_address(&self) -> u64 {
        self.pool.buffer.as_ref().map_or(0, |buffer| buffer.address)
    }

    /// Lets go of the view's pool of plants.
    pub fn into_buffers(self) -> impl Iterator<Item = Buffer> {
        self.pool.buffer.into_iter().chain(self.pool.old.into_iter().map(|(_, buffer)| buffer))
    }
}

/// Whether a sphere is wholly outside one of `planes`.
fn outside_planes(planes: &[[f32; 4]; 6], at: Vec3, radius: f32) -> bool {
    planes.iter().any(|&[x, y, z, d]| Vec3::new(x, y, z).dot(at) + d < -radius)
}

/// Whether a chunk and the far end of its shadow are both wholly outside one
/// of `planes`, so its shadow, falling between them, is outside too.
fn outside_both(planes: &[[f32; 4]; 6], chunk: &Chunk, end: Vec3) -> bool {
    let out = |normal: Vec3, d: f32, at: Vec3| normal.dot(at) + d < -chunk.radius;
    planes.iter().any(|&[x, y, z, d]| out(Vec3::new(x, y, z), d, chunk.centre) && out(Vec3::new(x, y, z), d, end))
}

/// How far a chunk's shadow reaches: a sphere round all of it, and its far
/// end, along `sun`, the way the light goes. A low sun casts long shadows;
/// with no sun a chunk's shadow reaches nowhere past it.
fn shadow_reach(centre: Vec3, radius: f32, sun: Option<Vec3>) -> ([f32; 4], Vec3) {
    let Some(sun) = sun.and_then(|sun| sun.try_normalize()) else {
        return (centre.extend(radius).to_array(), centre);
    };
    let length = (2.0 * radius / (-sun.y).max(0.15)).min(MOST_SHADOW_REACH);
    let end = centre + sun * length;
    (((centre + end) * 0.5).extend(radius + length * 0.5).to_array(), end)
}

/// Leaves only the `budget` plants nearest `camera` of those that would cast
/// shadows casting them, and says how many it stopped: the frame's own
/// instances one by one, and the chunks the GPU makes, `jobs`, each whole by
/// how far its chunk's middle is (squared, beside each).
fn keep_nearest_casters(
    plants: &mut [GpuInstance],
    (jobs, jobs_away): (&mut [GpuPlantJob], &[f32]),
    camera: Vec3,
    budget: u32,
) -> u32 {
    let casts = |flags: u32| flags & INSTANCE_NO_SHADOW == 0;
    let own = plants.iter().filter(|plant| casts(plant.flags)).count() as u32;
    let made: u32 = jobs.iter().filter(|job| casts(job.flags)).map(|job| job.count).sum();
    if own + made <= budget {
        return 0;
    }
    let away = |plant: &GpuInstance| {
        Vec3::new(plant.model[3][0], plant.model[3][1], plant.model[3][2]).distance_squared(camera)
    };
    // Each that casts, how far, how many plants, and which: a plant of the frame's, or a job.
    let mut casters: Vec<(f32, u32, usize, bool)> = plants
        .iter()
        .enumerate()
        .filter(|(_, plant)| casts(plant.flags))
        .map(|(place, plant)| (away(plant), 1, place, false))
        .collect();
    let mut chunks = jobs.iter().zip(jobs_away).enumerate().filter(|(_, (job, _))| casts(job.flags));
    casters.extend(chunks.by_ref().map(|(place, (job, &away))| (away, job.count, place, true)));
    casters.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let (mut kept, mut stopped) = (0, 0);
    for (_, count, place, job) in casters {
        if stopped == 0 && kept + count <= budget {
            kept += count;
            continue;
        }
        stopped += count;
        match job {
            true => jobs[place].flags |= INSTANCE_NO_SHADOW,
            false => plants[place].flags |= INSTANCE_NO_SHADOW,
        }
    }
    stopped
}

/// A Foliage's instances, sorted into chunks.
fn build(
    foliage: &Foliage,
    plants: &Arc<Vec<Plant>>,
    model: Mat4,
    look: (MeshHandle, MaterialHandle, [u32; 10]),
    bounds: (Vec3, f32),
    (impostor, impostor_from): (Option<(crate::Impostor, MeshHandle)>, f32),
    voxels: Option<(u32, f32, f32)>,
    origin: I64Vec3,
) -> Built {
    let (mesh_centre, mesh_radius) = bounds;
    let fade = [(foliage.draw_distance - foliage.fade_distance).max(0.0), foliage.draw_distance.max(0.0), 0.0, 0.0];
    let instance = |plant: &Plant| {
        let placed = plant.matrix(model);
        let normal = Mat3::from_mat4(placed).inverse().transpose();
        let tint = f32::from_bits(foliage.tint(placed.w_axis.truncate(), origin));
        let [near, far, ..] = fade;
        GpuInstance {
            model: placed.to_cols_array_2d(),
            prev_model: placed.to_cols_array_2d(),
            normal: [normal.x_axis, normal.y_axis, normal.z_axis].map(|c| Vec4::from((c, 0.0)).to_array()),
            mesh: foliage.mesh.0,
            material: foliage.material.0,
            flags: 0,
            lod_bias: 0.0,
            lod_screen: [[0.0; 4]; 2],
            fade: [near, far, tint, 0.0],
            ..GpuInstance::default()
        }
    };
    // Each plant's chunk, by where it stands in the world.
    let placed: Vec<(usize, Vec3)> = plants
        .iter()
        .enumerate()
        .map(|(number, plant)| (number, model.transform_point3(Vec3::from(plant.position))))
        .collect();
    let mut keyed: Vec<((i32, i32), usize)> = placed
        .iter()
        .map(|&(number, at)| (((at.x / CHUNK).floor() as i32, (at.z / CHUNK).floor() as i32), number))
        .collect();
    keyed.sort_unstable();
    let scale = model.to_scale_rotation_translation().0.max_element();
    let mut built = Built {
        plants: plants.clone(),
        typical: typical_scale(plants),
        gathered: 0,
        model,
        look,
        chunks: Vec::new(),
        instances: Vec::with_capacity(keyed.len()),
        numbers: Vec::with_capacity(keyed.len()),
        impostors: Vec::new(),
        impostor_from,
        impostor: impostor.map(|(i, _)| i),
        records: None,
        block: None,
        removed: Arc::default(),
        voxels: Vec::new(),
        voxel_from: voxels.map_or(f32::MAX, |(.., from)| from),
        cube: voxels.map_or(0.0, |(_, cube, _)| cube * typical_scale(plants) * scale),
    };
    for group in keyed.chunk_by(|a, b| a.0 == b.0) {
        let start = built.instances.len();
        let mut low = Vec3::splat(f32::MAX);
        let mut high = Vec3::splat(f32::MIN);
        let mut reach: f32 = 0.0;
        for &(_, number) in group {
            let plant = &plants[number];
            let instance = instance(plant);
            let centre = Mat4::from_cols_array_2d(&instance.model).transform_point3(mesh_centre);
            reach = reach.max(mesh_radius * plant.scale * scale);
            low = low.min(centre);
            high = high.max(centre);
            if let Some((impostor, quad)) = impostor {
                built.impostors.push(impostor_instance(&instance, impostor, quad));
            }
            if let Some((grid, ..)) = voxels {
                built.voxels.push(crate::plant_voxels::impostor_instance(&instance, grid));
            }
            built.instances.push(instance);
            built.numbers.push(number as u32);
        }
        let centre = (low + high) * 0.5;
        let radius = (high - low).length() * 0.5 + reach;
        let plants = start..built.instances.len();
        built.chunks.push(Chunk { centre, radius, plants, records: 0..0, sent: (0, u32::MAX, false) });
    }
    built
}

/// A plant's impostor in place of its mesh: the quad, sized to the sphere
/// its atlas pictured it in, there in the world, still turned as the plant
/// is so the impostor shows the side of it that faces the camera, and with
/// no shadow, as impostors are far off.
fn impostor_instance(plant: &GpuInstance, impostor: crate::Impostor, quad: MeshHandle) -> GpuInstance {
    let placed = Mat4::from_cols_array_2d(&plant.model);
    let (scale, rotation, _) = placed.to_scale_rotation_translation();
    let centre = placed.transform_point3(impostor.centre);
    let size = impostor.radius * scale.max_element();
    let model = Mat4::from_scale_rotation_translation(Vec3::splat(size), rotation, centre);
    let normal = Mat3::from_mat4(model).inverse().transpose();
    GpuInstance {
        model: model.to_cols_array_2d(),
        prev_model: model.to_cols_array_2d(),
        normal: [normal.x_axis, normal.y_axis, normal.z_axis].map(|c| Vec4::from((c, 0.0)).to_array()),
        mesh: quad.0,
        material: impostor.material.0,
        flags: plant.flags | INSTANCE_NO_SHADOW | INSTANCE_IMPOSTOR,
        ..*plant
    }
}

/// Something that bends foliage out of its way as it passes through:
/// grass and plants within `radius` of the Obj lean away from it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FoliageInteraction {
    /// How far round the Obj plants are pushed, in metres.
    pub radius: f32,
    /// How hard: 1 bends grass well over, 0.3 just stirs it.
    pub strength: f32,
}

impl Component for FoliageInteraction {}

impl Default for FoliageInteraction {
    fn default() -> Self {
        Self { radius: 0.6, strength: 1.0 }
    }
}

/// What else pushes through foliage this frame, with no Foliage Interaction
/// of its own: where each is, and how it pushes. The engine notes the
/// level's characters here, so a player bends the grass with nothing set
/// up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Walkers(pub Vec<(Vec3, FoliageInteraction)>);

/// How every plant moves, the game over: how hard a fair day's wind blows
/// over a level with no Wind Zone, how far plants bend, and whether what
/// walks through them pushes them aside. The project sets it in Project
/// Settings ▸ Foliage (`[foliage]` in `voxear.toml`), and a script may
/// change it as the game runs. A world without one, as the renderer's own
/// tests have, has no fair day's wind and is otherwise as the defaults.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FoliageMotion {
    /// How hard the wind blows over plants on a fair day where the level has
    /// no Wind Zone, as a Wind Zone's Strength: 0.5 a light breeze, 1 one
    /// that sways trees. Rain and storms blow harder on top; 0 is still until
    /// the weather turns.
    pub wind: f32,
    /// How far plants bend, in the wind and pushed, as many times as each
    /// plant's own Wind bend says: 0 holds every plant still.
    pub bend: f32,
    /// Whether characters, and Objs with a Foliage Interaction, push plants
    /// aside as they pass.
    pub interaction: bool,
    /// How hard they push, as many times as each says.
    pub push: f32,
    /// How long pushed plants take to spring back, in seconds: a push falls
    /// to a third in this time.
    pub spring: f32,
    /// The most plants that cast shadows at once, the nearest to the camera
    /// first: each Foliage's own shadow distance says which may, and this
    /// how many of them do, so a dense wood costs its shadows no more.
    pub shadow_budget: u32,
}

impl Default for FoliageMotion {
    fn default() -> Self {
        Self { wind: 0.5, bend: 1.0, interaction: true, push: 1.0, spring: 0.8, shadow_budget: Self::SHADOW_BUDGET }
    }
}

impl FoliageMotion {
    /// The most a plant bends, as many times its own bend, and the most a
    /// push or spring back is.
    pub const MOST_BEND: f32 = 3.0;
    pub const MOST_PUSH: f32 = 3.0;
    pub const MOST_SPRING: f32 = 10.0;
    /// How many plants cast shadows at once unless the project says.
    pub const SHADOW_BUDGET: u32 = 4096;

    /// In the world, or what a world with none has: no fair day's wind.
    pub fn of(world: &World) -> Self {
        world.resource::<Self>().copied().unwrap_or(Self { wind: 0.0, ..Self::default() })
    }

    /// Kept within bounds, any number that is not one as its default.
    pub fn bounded(self) -> Self {
        let fair = Self::default();
        let within =
            |value: f32, most: f32, otherwise: f32| if value.is_finite() { value.clamp(0.0, most) } else { otherwise };
        Self {
            wind: within(self.wind, 10.0, fair.wind),
            bend: within(self.bend, Self::MOST_BEND, fair.bend),
            interaction: self.interaction,
            push: within(self.push, Self::MOST_PUSH, fair.push),
            spring: within(self.spring, Self::MOST_SPRING, fair.spring).max(0.05),
            shadow_budget: self.shadow_budget.min(crate::MAX_INSTANCES as u32),
        }
    }
}

/// The pushers as shaders read them, the nearest to the camera first, at
/// most `MAX_PUSHERS`, with the grid placed round the camera: none while
/// `motion` turns interaction off, each as hard as it says it pushes.
pub(crate) fn pushes(camera: Vec3, mut pushers: Vec<(Vec3, FoliageInteraction)>, motion: FoliageMotion) -> GpuPushes {
    let motion = motion.bounded();
    if !motion.interaction {
        pushers.clear();
    }
    pushers.sort_by(|a, b| a.0.distance_squared(camera).total_cmp(&b.0.distance_squared(camera)));
    let mut gpu = GpuPushes::default();
    for (slot, (at, push)) in pushers.iter().take(MAX_PUSHERS).enumerate() {
        gpu.pushers[slot] = [at.x, at.y, at.z, push.radius.max(0.01)];
        gpu.strengths[slot / 4][slot % 4] = push.strength.max(0.0) * motion.push;
    }
    gpu.count = pushers.len().min(MAX_PUSHERS) as u32;
    let half = (PUSH_CELLS / 2) as i32;
    gpu.origin = [(camera.x / PUSH_CELL).floor() as i32 - half, (camera.z / PUSH_CELL).floor() as i32 - half];
    gpu.cell = PUSH_CELL;
    gpu.spring = motion.spring;
    gpu
}

/// Records the pass that makes the plants of `jobs` chunks into instances,
/// for every pass after it. Their instances are in the frame's buffer of
/// them, which the graph does not follow, so the pass waits on its own for
/// the writes to land before anything reads them.
pub(crate) fn record_plants(fg: &mut FrameGraph<'_>, (pipelines, push): (Pipelines, Push), jobs: u32) {
    if jobs == 0 {
        return;
    }
    fg.add_pass("Plants", &[], &[], move |ctx| {
        bind(ctx, pipelines.plant_expand, vk::PipelineBindPoint::COMPUTE, &push);
        let written = vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .src_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
            .dst_access_mask(vk::AccessFlags2::SHADER_STORAGE_READ | vk::AccessFlags2::SHADER_STORAGE_WRITE);
        unsafe {
            ctx.gpu.device.cmd_dispatch(ctx.cmd, jobs, 1, 1);
            ctx.gpu.device.cmd_pipeline_barrier2(ctx.cmd, &vk::DependencyInfo::default().memory_barriers(&[written]));
        }
    });
}

/// Records the pass that springs the pushes back and stamps this frame's.
pub(crate) fn record(fg: &mut FrameGraph<'_>, (pipelines, push): (Pipelines, Push), cells: BufferId) {
    fg.add_pass("Foliage pushes", &[], &[(cells, BufferAccess::ComputeWrite)], move |ctx| {
        bind(ctx, pipelines.foliage_push, vk::PipelineBindPoint::COMPUTE, &push);
        unsafe { ctx.gpu.device.cmd_dispatch(ctx.cmd, (PUSH_CELLS * PUSH_CELLS).div_ceil(64), 1, 1) };
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plants_record_holds_its_place_size_turn_and_tint() {
        use voxear_core::math::Quat;
        let mut plant = Plant::new([1.5, -2.0, 30.25], 2.3, 1.7);
        plant.lean = [0.3, -0.2];
        let record = GpuPlant::of(&plant, 0xFF80_4020);
        assert_eq!((record.position, record.scale, record.tint), (plant.position, plant.scale, 0xFF80_4020));
        // The turn, read back as plants.slang reads it, is the plant's to within a few hundred thousandths.
        let part =
            |word: u32, high: bool| f32::from(if high { (word >> 16) as u16 as i16 } else { word as u16 as i16 });
        let [a, b] = record.rotation;
        let read = Quat::from_xyzw(part(a, false), part(a, true), part(b, false), part(b, true)).normalize();
        assert!(read.dot(plant.rotation()).abs() > 0.999_99, "{read:?} {:?}", plant.rotation());
        assert_eq!(size_of::<GpuPlant>(), 32, "a ninth of an instance's 288 bytes");
    }

    #[test]
    fn the_pool_hands_out_blocks_and_joins_those_given_back() {
        let mut pool = PlantPool { free: vec![0..100], ..PlantPool::default() };
        let (a, b, c) = (pool.take(30).unwrap(), pool.take(30).unwrap(), pool.take(30).unwrap());
        assert_eq!((a, b, c), (0, 30, 60));
        assert_eq!(pool.take(20), None, "ten are left");
        pool.give(30..60);
        assert_eq!(pool.take(31), None, "the gap is thirty");
        pool.give(0..30);
        pool.give(60..90);
        assert_eq!(pool.free, vec![0..100], "joined back into one block");
        assert_eq!(pool.take(100), Some(0));
        assert!(pool.free.is_empty());
    }

    #[test]
    fn a_chunk_behind_the_camera_is_kept_only_while_its_shadow_falls_into_view() {
        // Looking down +z from the origin with a quarter turn's view: planes facing inwards.
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let planes = [
            [h, 0.0, h, 0.0],
            [-h, 0.0, h, 0.0],
            [0.0, h, h, 0.0],
            [0.0, -h, h, 0.0],
            [0.0, 0.0, 1.0, -0.1],
            [0.0, 0.0, -1.0, 1000.0],
        ];
        let chunk =
            Chunk { centre: Vec3::new(0.0, 0.0, -20.0), radius: 8.0, plants: 0..0, records: 0..0, sent: (0, 0, false) };
        assert!(outside_planes(&planes, chunk.centre, chunk.radius), "behind the camera");
        // A low sun behind the camera throws its shadow forward into the view; one ahead of it throws it away.
        let low_behind = Vec3::new(0.0, -0.3, 1.0).normalize();
        let (sphere, end) = shadow_reach(chunk.centre, chunk.radius, Some(low_behind));
        assert!(!outside_both(&planes, &chunk, end), "{end:?}");
        assert!(sphere[3] > chunk.radius && sphere[3] <= chunk.radius + MOST_SHADOW_REACH * 0.5 + 1e-3);
        let (_, end) = shadow_reach(chunk.centre, chunk.radius, Some(Vec3::new(0.0, -0.3, -1.0).normalize()));
        assert!(outside_both(&planes, &chunk, end), "{end:?}");
        // With no sun its shadow is nowhere.
        let (_, end) = shadow_reach(chunk.centre, chunk.radius, None);
        assert_eq!(end, chunk.centre);
    }

    #[test]
    fn only_the_nearest_plants_cast_shadows_within_the_budget() {
        let plant = |x: f32, flags: u32| {
            let mut model = Mat4::from_translation(Vec3::new(x, 0.0, 0.0)).to_cols_array_2d();
            model[3][1] = 0.0;
            GpuInstance { model, flags, ..GpuInstance::default() }
        };
        // Six that would cast, at 1 to 6 metres, out of order, and one already without a shadow nearest of all.
        let mut plants: Vec<GpuInstance> = [5.0, 1.0, 6.0, 3.0, 2.0, 4.0].iter().map(|&x| plant(x, 0)).collect();
        plants.push(plant(0.5, INSTANCE_NO_SHADOW));
        // And a chunk of ten the GPU makes, 2.5 metres off, and one of ten 100 metres off.
        let job = |count: u32| GpuPlantJob { count, ..GpuPlantJob::default() };
        let mut jobs = [job(10), job(10)];
        let away = [2.5f32 * 2.5, 100.0 * 100.0];
        let stopped = keep_nearest_casters(&mut plants, (&mut jobs, &away), Vec3::ZERO, 12);
        let casting: Vec<f32> =
            plants.iter().filter(|p| p.flags & INSTANCE_NO_SHADOW == 0).map(|p| p.model[3][0]).collect();
        assert_eq!(casting, vec![1.0, 2.0], "the nearest two, then the near chunk: {casting:?}");
        assert_eq!((jobs[0].flags & INSTANCE_NO_SHADOW, jobs[1].flags & INSTANCE_NO_SHADOW), (0, INSTANCE_NO_SHADOW));
        assert_eq!(stopped, 4 + 10, "the plants from 3 metres on and the far chunk");
        keep_nearest_casters(&mut plants, (&mut jobs, &away), Vec3::ZERO, 0);
        assert!(plants.iter().all(|p| p.flags & INSTANCE_NO_SHADOW != 0), "none with no budget");
        assert!(jobs.iter().all(|job| job.flags & INSTANCE_NO_SHADOW != 0));
        let motion = FoliageMotion { shadow_budget: u32::MAX, ..FoliageMotion::default() }.bounded();
        assert_eq!(motion.shadow_budget, crate::MAX_INSTANCES as u32, "never more than a view draws");
    }

    #[test]
    fn contact_shadows_are_on_unless_a_scene_says() {
        // Worlds of blocks are lit with them as everything else: small shadows under grass and at the foot of walls.
        assert!(crate::PostProcess::default().contact_shadows.enabled);
    }

    #[test]
    fn scattering_covers_the_area_evenly_and_the_same_way_each_time() {
        let plants = scatter([10.0, 20.0], 2.0, 7, [0.8, 1.2]);
        assert!((plants.len() as f32 - 400.0).abs() < 40.0, "about two to a square metre: {}", plants.len());
        assert!(plants.iter().all(|p| p.position[0].abs() <= 5.0 && p.position[2].abs() <= 10.0), "inside the area");
        assert!(plants.iter().all(|p| (0.8..=1.2).contains(&p.scale)));
        let left = plants.iter().filter(|p| p.position[0] < 0.0).count() as f32;
        assert!((left / plants.len() as f32 - 0.5).abs() < 0.1, "spread across it, not bunched");
        assert_eq!(plants, scatter([10.0, 20.0], 2.0, 7, [0.8, 1.2]), "the same seed, the same plants");
        assert_ne!(plants, scatter([10.0, 20.0], 2.0, 8, [0.8, 1.2]));
    }

    #[test]
    fn the_nearest_pushers_are_kept_and_the_grid_centres_on_the_camera() {
        let push = FoliageInteraction::default();
        let far: Vec<_> = (0..MAX_PUSHERS + 4).map(|i| (Vec3::new(100.0 + i as f32, 0.0, 0.0), push)).collect();
        let near = (Vec3::new(1.0, 0.0, 1.0), FoliageInteraction { radius: 2.0, strength: 0.5 });
        let all: Vec<_> = far.into_iter().chain([near]).collect();
        let gpu = pushes(Vec3::new(10.2, 3.0, -4.9), all.clone(), FoliageMotion::default());
        assert_eq!(gpu.count as usize, MAX_PUSHERS);
        assert_eq!(gpu.pushers[0], [1.0, 0.0, 1.0, 2.0], "the nearest first");
        assert_eq!(gpu.strengths[0][0], 0.5);
        let half = (PUSH_CELLS / 2) as i32;
        assert_eq!(gpu.origin, [20 - half, -10 - half]);
        assert_eq!(gpu.spring, 0.8);

        let harder = FoliageMotion { push: 2.0, spring: 1.5, ..FoliageMotion::default() };
        let gpu = pushes(Vec3::ZERO, all.clone(), harder);
        assert_eq!((gpu.strengths[0][0], gpu.spring), (1.0, 1.5));
        let off = FoliageMotion { interaction: false, ..FoliageMotion::default() };
        let gpu = pushes(Vec3::new(10.2, 3.0, -4.9), all, off);
        assert_eq!(gpu.count, 0, "nothing pushes with interaction off");
        assert_eq!(gpu.origin, [20 - half, -10 - half], "the grid still lies round the camera, to spring back");
    }

    #[test]
    fn foliage_motion_is_kept_within_bounds_and_a_world_without_one_has_no_fair_days_wind() {
        let wild =
            FoliageMotion { wind: f32::NAN, bend: 9.0, push: -1.0, spring: 0.0, interaction: false, shadow_budget: 7 };
        let kept = wild.bounded();
        assert_eq!((kept.wind, kept.bend, kept.push, kept.spring), (0.5, FoliageMotion::MOST_BEND, 0.0, 0.05));
        assert_eq!(kept.shadow_budget, 7);
        let mut world = World::new();
        assert_eq!(FoliageMotion::of(&world).wind, 0.0);
        world.insert_resource(FoliageMotion::default());
        assert_eq!(FoliageMotion::of(&world), FoliageMotion::default());
    }
}
