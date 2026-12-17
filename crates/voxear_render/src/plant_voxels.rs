//! Voxel impostors: a plant of cubes in the middle distance drawn as a box
//! round it, in whose pixels the ray from the camera is walked through the
//! plant's own cubes (`shaders/plant_voxels.slang`). Its cubes are exact
//! from every side, as its mesh's are, for twelve triangles in place of
//! hundreds, and the cost goes by the pixels it covers rather than by its
//! faces, so it pays from where a plant covers fewer pixels than it has
//! faces: about 40 m for a bush, nearer for a tree. Past where a cube is
//! under a pixel, the flat picture impostors take over (see `impostors`).
//!
//! **The grids.** Each plant's cubes are one grid ([`PlantCubes`]), made
//! when its model is cooked. The first time a model uploads, its grid goes
//! into one buffer every view reads, `GRID_WORDS` words: a header, a bit
//! for each block of 4×4×4 cells that has a cube (the empty space the walk
//! steps over a block at a time), a byte a cell, and each colour's place in
//! the model's texture, which the impostor reads its colour from as the
//! mesh does, so tints, seasons and the material's look all hold.
//!
//! **Drawing.** A Foliage's plants between its voxel impostor distance and
//! its picture impostors' are instances of the frame as any plant is, the
//! plant's own, marked `INSTANCE_VOXEL_IMPOSTOR` and with their grid's
//! place in `lod_screen`; culling passes them over. Each view lists them
//! after its instances are ordered, and draws the list's boxes: as depth,
//! shaded, and into the sun's cascades and virtual shadow pages, the ray
//! walked towards the sun there, so they shadow the ground as the plant
//! would. The box leans as the wind leans a plant of cubes whole (its
//! parts' own sway is left out so far off), and the ray is walked back
//! through the lean.

use std::{collections::HashMap, sync::Arc};

use anyhow::Result;
use voxear_rhi::{Buffer, Gpu, MemoryLocation, vk};

use crate::{
    MeshHandle,
    box_model::PlantCubes,
    gpu::{GpuInstance, INSTANCE_VOXEL_IMPOSTOR, Push},
    graph::{FrameGraph, ImageAccess, ImageId},
    passes::{attachment, begin_rendering, bind, set_viewport},
    pipelines::Pipelines,
    shadows::CASCADES,
};

/// How many words every grid together may take: 4 MB, room for some
/// three hundred trees or a thousand bushes.
pub const GRID_WORDS: u64 = 1 << 20;
/// A grid's header, in words, before its blocks.
const HEADER_WORDS: u32 = 16;
/// How many cells a block has along each side.
const BLOCK: u32 = 4;
/// How many vertices draw one impostor's box: its three faces towards the
/// camera, or the sun, two triangles each.
pub const BOX_VERTICES: u32 = 18;

/// Every plant's grid, as uploaded and as yet to upload.
#[derive(Default)]
pub struct PlantVoxels {
    /// Each plant's grid, by its mesh, kept from its model.
    grids: HashMap<MeshHandle, Arc<PlantCubes>>,
    /// Where each grid's header is in the buffer, once there.
    placed: HashMap<MeshHandle, u32>,
    buffer: Option<Buffer>,
    used: u32,
    /// Whether the buffer filled up, said once.
    full: bool,
}

impl PlantVoxels {
    /// Keeps `mesh`'s plant's grid and puts it on the GPU.
    pub fn add(&mut self, gpu: &Gpu, mesh: MeshHandle, cubes: PlantCubes) -> Result<()> {
        let cubes = Arc::new(cubes);
        self.grids.insert(mesh, cubes.clone());
        self.placed.remove(&mesh);
        let words = gpu_words(&cubes, self.used);
        if u64::from(self.used) + words.len() as u64 > GRID_WORDS {
            if !std::mem::replace(&mut self.full, true) {
                tracing::warn!("plants' voxel impostors are full: the rest draw their meshes");
            }
            return Ok(());
        }
        if self.buffer.is_none() {
            let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST;
            self.buffer = Some(gpu.create_buffer("plant voxels", GRID_WORDS * 4, usage, MemoryLocation::GpuOnly)?);
        }
        let buffer = self.buffer.as_ref().expect("made above");
        gpu.upload_buffer(buffer, u64::from(self.used) * 4, bytemuck::cast_slice(&words))?;
        self.placed.insert(mesh, self.used);
        self.used += words.len() as u32;
        Ok(())
    }

    /// Lets go of a mesh's grid, as its mesh goes. Its words stay where
    /// they are, as frames in flight may read them.
    pub fn forget(&mut self, mesh: MeshHandle) {
        self.grids.remove(&mesh);
        self.placed.remove(&mesh);
    }

    /// A plant's grid, where it has one on the GPU, and where it is there.
    pub fn grid(&self, mesh: MeshHandle) -> Option<(u32, &PlantCubes)> {
        Some((*self.placed.get(&mesh)?, self.grids.get(&mesh)?))
    }

    /// The buffer's address, 0 while it holds none.
    pub fn address(&self) -> u64 {
        self.buffer.as_ref().map_or(0, |buffer| buffer.address)
    }

    /// How many plants have grids, and how many words they take.
    pub fn stats(&self) -> (usize, u32) {
        (self.placed.len(), self.used)
    }

    pub fn destroy(&mut self, gpu: &Gpu) {
        if let Some(buffer) = self.buffer.take() {
            gpu.destroy_buffer(buffer);
        }
    }
}

/// A grid as `shaders/plant_voxels.slang` reads it, from word `base` of
/// the buffer: its header, then a bit for each block that has a cube, a
/// byte a cell, and each colour's place in the texture as two 16-bit
/// fractions. The header: the size, the cell's width and the least corner
/// in the model's space, where the blocks, cells and colours start, and
/// how many blocks there are each way.
pub fn gpu_words(cubes: &PlantCubes, base: u32) -> Vec<u32> {
    let blocks = cubes.size.map(|side| side.div_ceil(BLOCK));
    let block_count = blocks.iter().product::<u32>();
    let cell_count = cubes.size.iter().product::<u32>();
    let block_at = base + HEADER_WORDS;
    let cell_at = block_at + block_count.div_ceil(32);
    let uv_at = cell_at + cell_count.div_ceil(4);
    let mut words = vec![0u32; (uv_at + cubes.uvs.len() as u32 - base) as usize];
    let header = [
        cubes.size[0],
        cubes.size[1],
        cubes.size[2],
        cubes.cube.to_bits(),
        cubes.corner[0].to_bits(),
        cubes.corner[1].to_bits(),
        cubes.corner[2].to_bits(),
        block_at,
        cell_at,
        uv_at,
        blocks[0],
        blocks[1],
        blocks[2],
    ];
    words[..header.len()].copy_from_slice(&header);
    for z in 0..cubes.size[2] {
        for y in 0..cubes.size[1] {
            for x in 0..cubes.size[0] {
                let cell = cubes.get([x as i32, y as i32, z as i32]);
                if cell == 0 {
                    continue;
                }
                let index = x + cubes.size[0] * (y + cubes.size[1] * z);
                words[(cell_at - base + index / 4) as usize] |= u32::from(cell) << (index % 4 * 8);
                let block = x / BLOCK + blocks[0] * (y / BLOCK + blocks[1] * (z / BLOCK));
                words[(block_at - base + block / 32) as usize] |= 1 << (block % 32);
            }
        }
    }
    for (at, [u, v]) in cubes.uvs.iter().enumerate() {
        let unit = |value: f32| (value.clamp(0.0, 1.0) * 65535.0).round() as u32;
        words[(uv_at - base) as usize + at] = unit(*u) | unit(*v) << 16;
    }
    words
}

/// A plant's instance as its voxel impostor: the same plant, marked so
/// culling passes it over and the impostors' passes draw it, with its
/// grid's place, and whether it casts a shadow as its own flag says.
pub fn impostor_instance(plant: &GpuInstance, grid: u32) -> GpuInstance {
    let mut lod_screen = plant.lod_screen;
    lod_screen[0][0] = f32::from_bits(grid);
    GpuInstance { flags: plant.flags | INSTANCE_VOXEL_IMPOSTOR, lod_screen, ..*plant }
}

/// What a view draws of voxel impostors this frame: how many, listed by
/// their places among the frame's instances in its list buffer, and how
/// many of them cast shadows.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ViewPlantVoxels {
    pub count: u32,
    pub casters: u32,
}

/// The places among `instances` of the voxel impostors, those that cast
/// shadows first, and how many of them cast.
pub(crate) fn list(instances: &[GpuInstance]) -> (Vec<u32>, u32) {
    let marked = |instance: &&GpuInstance| instance.flags & INSTANCE_VOXEL_IMPOSTOR != 0;
    let casts = |instance: &GpuInstance| instance.flags & crate::gpu::INSTANCE_NO_SHADOW == 0;
    let mut casting = Vec::new();
    let mut rest = Vec::new();
    for (at, instance) in instances.iter().enumerate().filter(|(_, instance)| marked(instance)) {
        if casts(instance) { casting.push(at as u32) } else { rest.push(at as u32) }
    }
    let casters = casting.len() as u32;
    casting.extend(rest);
    (casting, casters)
}

fn draw(ctx: &crate::graph::PassContext, count: u32) {
    unsafe { ctx.gpu.device.cmd_draw(ctx.cmd, BOX_VERTICES, count, 0, 0) };
}

/// **Depth (voxel impostors)**: the impostors as depth, with each pixel's
/// normal and roughness, over what the depth pass drew.
pub(crate) fn record_depth(
    fg: &mut FrameGraph<'_>,
    (pipelines, push): (Pipelines, Push),
    view: ViewPlantVoxels,
    targets: crate::passes::DepthTargets,
) {
    if view.count == 0 {
        return;
    }
    fg.add_pass("Depth (voxel impostors)", &targets.images(), &[], move |ctx| {
        targets.begin(ctx);
        bind(ctx, pipelines.plant_voxel_depth, vk::PipelineBindPoint::GRAPHICS, &push);
        draw(ctx, view.count);
        unsafe { ctx.gpu.device.cmd_end_rendering(ctx.cmd) };
    });
}

/// **Opaque (voxel impostors)**: the impostors shaded, writing depth or
/// over the depth passes', as `pipeline` does.
pub(crate) fn record_opaque(
    fg: &mut FrameGraph<'_>,
    push: Push,
    pipeline: vk::Pipeline,
    view: ViewPlantVoxels,
    images: Vec<(ImageId, ImageAccess)>,
    (hdr, velocity, depth): (ImageId, ImageId, ImageId),
) {
    if view.count == 0 {
        return;
    }
    fg.add_pass("Opaque (voxel impostors)", &images, &[], move |ctx| {
        let layout = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;
        let color = [attachment(ctx.view(hdr), layout, None), attachment(ctx.view(velocity), layout, None)];
        let target = attachment(ctx.view(depth), vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL, None);
        begin_rendering(ctx, ctx.extent(hdr), &color, Some(&target));
        bind(ctx, pipeline, vk::PipelineBindPoint::GRAPHICS, &push);
        draw(ctx, view.count);
        unsafe { ctx.gpu.device.cmd_end_rendering(ctx.cmd) };
    });
}

/// **Shadows (voxel impostors)**: those that cast, into each of the sun's
/// cascades.
pub(crate) fn record_shadows(
    fg: &mut FrameGraph<'_>,
    (pipelines, push): (Pipelines, Push),
    view: ViewPlantVoxels,
    (atlas, cascade_size): (ImageId, u32),
) {
    if view.casters == 0 {
        return;
    }
    fg.add_pass("Shadows (voxel impostors)", &[(atlas, ImageAccess::DepthAttachment)], &[], move |ctx| {
        let size = cascade_size * 2;
        let depth = attachment(ctx.view(atlas), vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL, None);
        begin_rendering(ctx, vk::Extent2D { width: size, height: size }, &[], Some(&depth));
        bind(ctx, pipelines.plant_voxel_shadow, vk::PipelineBindPoint::GRAPHICS, &push);
        for cascade in 0..CASCADES as u32 {
            let offset =
                vk::Offset2D { x: (cascade % 2 * cascade_size) as i32, y: (cascade / 2 * cascade_size) as i32 };
            set_viewport(ctx, offset, vk::Extent2D { width: cascade_size, height: cascade_size });
            ctx.bindless.push(ctx.gpu, ctx.cmd, &Push { list: crate::gpu::LIST_SHADOW + cascade, ..push });
            draw(ctx, view.casters);
        }
        unsafe { ctx.gpu.device.cmd_end_rendering(ctx.cmd) };
    });
}

/// Those that cast, into a page of the sun's virtual shadow maps, with the
/// impostors' shadow pipeline bound: `level` the page's view.
pub(crate) fn draw_sun_page(ctx: &crate::graph::PassContext, view: ViewPlantVoxels, push: &Push, level: u32) {
    if view.casters == 0 {
        return;
    }
    ctx.bindless.push(ctx.gpu, ctx.cmd, &Push { list: crate::gpu::LIST_SHADOW, level, ..*push });
    draw(ctx, view.casters);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StarterPlant;

    #[test]
    fn a_grids_words_hold_its_cells_blocks_and_colours() {
        let cubes = StarterPlant::Bush.model().plant_cubes().unwrap();
        let base = 100;
        let words = gpu_words(&cubes, base);
        assert_eq!(&words[..3], &cubes.size);
        assert_eq!(f32::from_bits(words[3]), cubes.cube);
        let (blocks, cells, uvs) = (words[7] - base, words[8] - base, words[9] - base);
        let block_size = [words[10], words[11], words[12]];
        assert_eq!(words.len() as u32, uvs + cubes.uvs.len() as u32);
        for z in 0..cubes.size[2] {
            for y in 0..cubes.size[1] {
                for x in 0..cubes.size[0] {
                    let index = x + cubes.size[0] * (y + cubes.size[1] * z);
                    let cell = (words[(cells + index / 4) as usize] >> (index % 4 * 8)) & 0xFF;
                    assert_eq!(cell, u32::from(cubes.get([x as i32, y as i32, z as i32])));
                    let block = x / 4 + block_size[0] * (y / 4 + block_size[1] * (z / 4));
                    let marked = words[(blocks + block / 32) as usize] >> (block % 32) & 1;
                    assert!(cell == 0 || marked == 1, "a cube's block is marked");
                }
            }
        }
        let [u, v] = cubes.uvs[0];
        let packed = words[uvs as usize];
        assert!(
            ((packed & 0xFFFF) as f32 / 65535.0 - u).abs() < 1e-4 && ((packed >> 16) as f32 / 65535.0 - v).abs() < 1e-4
        );
    }

    #[test]
    fn the_list_puts_casters_first() {
        let plant = GpuInstance::default();
        let shadowless = GpuInstance { flags: crate::gpu::INSTANCE_NO_SHADOW, ..plant };
        let instances =
            [impostor_instance(&shadowless, 4), plant, impostor_instance(&plant, 8), impostor_instance(&plant, 8)];
        assert_eq!(list(&instances), (vec![2, 3, 0], 2));
        assert_eq!(instances[0].lod_screen[0][0].to_bits(), 4);
    }
}
