use std::ptr::NonNull;

use anyhow::{Context, Result};
use ash::vk;
use gpu_allocator::{
    MemoryLocation,
    vulkan::{Allocation, AllocationCreateDesc, AllocationScheme},
};

use crate::device::Gpu;

/// A buffer. Every buffer has a device address, so shaders reach buffers
/// through pointers in push constants rather than descriptor sets.
pub struct Buffer {
    pub handle: vk::Buffer,
    pub size: u64,
    pub address: vk::DeviceAddress,
    allocation: Option<Allocation>,
    /// A sparse buffer's memory, bound from its start a piece at a time
    /// ([`Gpu::bind_sparse`]), and how far it reaches.
    pieces: Vec<Allocation>,
    bound: u64,
    /// The device that made it (see `memory::Dropped`).
    gpu: u64,
}

impl Drop for Buffer {
    /// Dropped without [`Gpu::destroy_buffer`], as when a failed path drops
    /// what it made, its memory is let go once the GPU is idle.
    fn drop(&mut self) {
        if self.handle == vk::Buffer::null() {
            return;
        }
        let memory = self.allocation.take().into_iter().chain(self.pieces.drain(..)).collect();
        crate::memory::dropped(crate::memory::Dropped::Buffer { gpu: self.gpu, handle: self.handle, memory });
    }
}

// Mapped pointers are only written from the thread that owns the renderer.
unsafe impl Send for Buffer {}
unsafe impl Sync for Buffer {}

/// An open batch of uploads and builds (see [`Gpu::batch`]).
#[must_use = "a batch is done when it is finished or dropped"]
pub struct GpuBatch<'a> {
    gpu: &'a Gpu,
    open: bool,
}

impl GpuBatch<'_> {
    /// Closes the batch, doing what it gathered when it is the outermost.
    pub fn finish(mut self) -> Result<()> {
        self.open = false;
        self.gpu.end_batch()
    }

    /// Closes the batch as [`finish`](Self::finish) does, but where it is
    /// the outermost keeps what it gathered, staged, for a frame's own
    /// commands to do ([`Gpu::record_kept`]) rather than submitting it and
    /// waiting, as that waits for every frame still being drawn too. What
    /// it writes must not be read before those commands. None where it
    /// gathered nothing, or is not the outermost.
    pub fn keep(mut self) -> Result<Option<KeptBatch>> {
        self.open = false;
        self.gpu.keep_batch()
    }
}

/// What a batch gathered, staged and kept for a frame's commands to do (see
/// [`GpuBatch::keep`]): its copies, the bottom levels to build after them,
/// and the buffers they use, to be let go once the GPU is done with them.
#[must_use = "a kept batch is recorded into a frame or done at once"]
pub struct KeptBatch {
    source: vk::Buffer,
    copies: Vec<(vk::Buffer, vk::BufferCopy)>,
    recorded: Vec<Recorded>,
    builds: Vec<crate::accel::BottomLevelBuild>,
    buffers: Vec<Buffer>,
}

impl KeptBatch {
    /// The buffers its commands use, taken to be let go once the frame that
    /// records them is done.
    pub fn take_buffers(&mut self) -> Vec<Buffer> {
        std::mem::take(&mut self.buffers)
    }
}

impl Drop for GpuBatch<'_> {
    fn drop(&mut self) {
        if self.open
            && let Err(error) = self.gpu.end_batch()
        {
            tracing::error!("a batch of uploads failed: {error:#}");
        }
    }
}

/// Uploads and builds gathered while a batch is open (see [`Gpu::batch`]): how many batches are open, the bytes to upload and
/// where each run of them goes, and the bottom levels to build after.
#[derive(Default)]
pub(crate) struct Batch {
    pub open: u32,
    pub bytes: Vec<u8>,
    pub copies: Vec<(vk::Buffer, vk::BufferCopy)>,
    pub builds: Vec<crate::accel::BottomLevelBuild>,
    /// The builds' scratch space, and the buffers recorded commands use.
    pub scratches: Vec<Buffer>,
    /// Commands recorded whole, as an image's upload, after the copies.
    pub recorded: Vec<Recorded>,
}

/// Commands a batch records whole into whichever command buffer does it
/// (see [`Gpu::record`]).
pub(crate) type Recorded = Box<dyn Fn(&Gpu, vk::CommandBuffer) + Send + Sync>;

impl Buffer {
    /// The CPU-visible mapping, for buffers created in `CpuToGpu` or
    /// `GpuToCpu` memory.
    pub fn mapped(&self) -> Option<NonNull<u8>> {
        self.allocation.as_ref()?.mapped_ptr().map(|p| p.cast())
    }

    /// Copies `data` into a mapped buffer at `offset`.
    pub fn write<T: bytemuck::Pod>(&self, offset: u64, data: &[T]) {
        let bytes: &[u8] = bytemuck::cast_slice(data);
        assert!(offset + bytes.len() as u64 <= self.size, "write past the end of a buffer");
        let mapped = self.mapped().expect("buffer is not host visible");
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), mapped.as_ptr().add(offset as usize), bytes.len()) };
    }

    /// How much GPU memory it holds: for a sparse buffer, what is bound of it.
    pub fn held(&self) -> u64 {
        self.allocation.as_ref().map_or(self.bound, Allocation::size)
    }

    /// How far from its start a sparse buffer has memory bound: all of a
    /// buffer that is not sparse.
    pub fn bound(&self) -> u64 {
        if self.allocation.is_some() { self.size } else { self.bound }
    }

    /// Reads a mapped buffer.
    pub fn read(&self) -> &[u8] {
        let mapped = self.mapped().expect("buffer is not host visible");
        unsafe { std::slice::from_raw_parts(mapped.as_ptr(), self.size as usize) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ImageDesc {
    pub width: u32,
    pub height: u32,
    pub format: vk::Format,
    pub usage: vk::ImageUsageFlags,
    pub mip_levels: u32,
    /// How many cubes the image holds, six layers each, sampled as an array
    /// of cubes; 0 for a plain 2D image.
    pub cubes: u32,
}

impl ImageDesc {
    pub fn new(width: u32, height: u32, format: vk::Format, usage: vk::ImageUsageFlags) -> Self {
        Self { width, height, format, usage, mip_levels: 1, cubes: 0 }
    }

    /// An array of `cubes` cube maps, each face `size` texels square, with
    /// every mip down to one texel.
    pub fn cube_array(size: u32, cubes: u32, format: vk::Format, usage: vk::ImageUsageFlags) -> Self {
        Self { cubes: cubes.max(1), ..Self::new(size, size, format, usage).with_mips() }
    }

    /// Its array layers: six for each cube, else one.
    pub fn layers(&self) -> u32 {
        if self.cubes > 0 { self.cubes * 6 } else { 1 }
    }

    pub fn with_mips(mut self) -> Self {
        self.mip_levels = full_mip_count(self.width, self.height);
        self
    }

    pub fn extent(&self) -> vk::Extent2D {
        vk::Extent2D { width: self.width, height: self.height }
    }

    pub fn aspect(&self) -> vk::ImageAspectFlags {
        if is_depth(self.format) { vk::ImageAspectFlags::DEPTH } else { vk::ImageAspectFlags::COLOR }
    }
}

pub fn full_mip_count(width: u32, height: u32) -> u32 {
    32 - width.max(height).max(1).leading_zeros()
}

pub fn is_depth(format: vk::Format) -> bool {
    matches!(format, vk::Format::D32_SFLOAT | vk::Format::D24_UNORM_S8_UINT | vk::Format::D16_UNORM)
}

pub struct Image {
    pub handle: vk::Image,
    /// A view of every mip.
    pub view: vk::ImageView,
    /// One view per mip, for compute passes that write mips one at a time.
    pub mip_views: Vec<vk::ImageView>,
    pub desc: ImageDesc,
    allocation: Option<Allocation>,
    /// The device that made it (see `memory::Dropped`).
    gpu: u64,
}

impl Drop for Image {
    /// Dropped without [`Gpu::destroy_image`], its memory is let go once the
    /// GPU is idle.
    fn drop(&mut self) {
        if self.handle == vk::Image::null() {
            return;
        }
        let views = std::iter::once(self.view).chain(self.mip_views.drain(..)).collect();
        let memory = self.allocation.take();
        crate::memory::dropped(crate::memory::Dropped::Image { gpu: self.gpu, handle: self.handle, views, memory });
    }
}

/// A GPU object waiting until the GPU can no longer be using it.
pub enum Retired {
    Buffer(Buffer),
    Image(Image),
    TopLevel(crate::accel::TopLevel),
}

/// GPU memory as the allocator holds it: each live allocation's name and
/// size, and the bytes of the blocks it sub-allocates them from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GpuMemory {
    pub allocations: Vec<(String, u64)>,
    pub capacity: u64,
}

impl GpuMemory {
    /// The allocations added up by name, the largest first: one line a
    /// pool, as `vox render --gpu-memory` lists them.
    pub fn pools(&self) -> Vec<(String, u64)> {
        let mut pools: Vec<(String, u64)> = Vec::new();
        for (name, bytes) in &self.allocations {
            match pools.iter_mut().find(|(pool, _)| pool == name) {
                Some((_, held)) => *held += bytes,
                None => pools.push((name.clone(), *bytes)),
            }
        }
        pools.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        pools
    }
}

impl Gpu {
    /// What the allocator holds now.
    pub fn memory(&self) -> GpuMemory {
        let allocator = self.allocator.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let report = allocator.generate_report();
        let allocations = report.allocations.into_iter().map(|a| (a.name, a.size)).collect();
        GpuMemory { allocations, capacity: report.total_capacity_bytes }
    }

    pub fn create_buffer(
        &self,
        name: &str,
        size: u64,
        usage: vk::BufferUsageFlags,
        location: MemoryLocation,
    ) -> Result<Buffer> {
        let size = size.max(16);
        let usage = usage | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        // Shared by the frames' queue family and the one beside it, where there is one, so either may use it.
        let families = [self.queue_family, self.beside_family];
        let info = vk::BufferCreateInfo::default().size(size).usage(usage);
        let info = match self.beside_family != self.queue_family {
            true => info.sharing_mode(vk::SharingMode::CONCURRENT).queue_family_indices(&families),
            false => info,
        };
        let handle = unsafe { self.device.create_buffer(&info, None)? };
        let requirements = unsafe { self.device.get_buffer_memory_requirements(handle) };
        let desc = AllocationCreateDesc {
            name,
            requirements,
            location,
            linear: true,
            allocation_scheme: AllocationScheme::GpuAllocatorManaged,
        };
        let allocation = match self.allocate(&mut self.allocator.lock().expect("allocator poisoned"), &desc) {
            Ok(allocation) => allocation,
            Err(error) => {
                unsafe { self.device.destroy_buffer(handle, None) };
                return Err(error).with_context(|| format!("allocating {size} bytes for {name}"));
            }
        };
        let (address, gpu) = (0, self.serial);
        let allocation = Some(allocation);
        let mut buffer = Buffer { handle, size, address, allocation, pieces: Vec::new(), bound: 0, gpu };
        let memory = buffer.allocation.as_ref().expect("just allocated");
        unsafe { self.device.bind_buffer_memory(handle, memory.memory(), memory.offset())? };
        buffer.address =
            unsafe { self.device.get_buffer_device_address(&vk::BufferDeviceAddressInfo::default().buffer(handle)) };
        self.set_name(handle, name);
        self.lost.add_buffer(buffer.address, size, name);
        Ok(buffer)
    }

    /// A buffer of GPU memory `size` bytes long with none of it bound yet:
    /// [`Gpu::bind_sparse`] binds memory to it from its start as it fills,
    /// so its address stays the same however much it grows. Only where
    /// [`Gpu::sparse`]; nothing may read or write past what is bound.
    pub fn create_sparse_buffer(&self, name: &str, size: u64, usage: vk::BufferUsageFlags) -> Result<Buffer> {
        let size = size.max(16);
        let usage = usage | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        let families = [self.queue_family, self.beside_family];
        let info = vk::BufferCreateInfo::default()
            .size(size)
            .usage(usage)
            .flags(vk::BufferCreateFlags::SPARSE_BINDING | vk::BufferCreateFlags::SPARSE_RESIDENCY);
        let info = match self.beside_family != self.queue_family {
            true => info.sharing_mode(vk::SharingMode::CONCURRENT).queue_family_indices(&families),
            false => info,
        };
        let handle = unsafe { self.device.create_buffer(&info, None)? };
        let address =
            unsafe { self.device.get_buffer_device_address(&vk::BufferDeviceAddressInfo::default().buffer(handle)) };
        self.set_name(handle, name);
        self.lost.add_buffer(address, size, name);
        Ok(Buffer { handle, size, address, allocation: None, pieces: Vec::new(), bound: 0, gpu: self.serial })
    }

    /// Binds memory to sparse buffer `buffer` from where its bound memory
    /// ends to at least `to` bytes from its start (at most its size), and
    /// waits until it is bound. Nothing may use the buffer meanwhile.
    pub fn bind_sparse(&self, buffer: &mut Buffer, name: &str, to: u64) -> Result<()> {
        self.bind_sparse_piece(buffer, name, to, true)
    }

    /// Binds memory to sparse buffer `buffer` as [`Gpu::bind_sparse`] does,
    /// without waiting: what is submitted to the frames' queue after it
    /// waits until it is bound ([`Gpu::sparse_waits`]). The GPU may use the
    /// memory already bound meanwhile, never the memory being bound.
    pub fn bind_sparse_queued(&self, buffer: &mut Buffer, name: &str, to: u64) -> Result<()> {
        self.bind_sparse_piece(buffer, name, to, false)
    }

    /// What a submit to the frames' queue waits on: the last bind of memory
    /// to a sparse buffer queued, where there was one.
    pub fn sparse_waits(&self) -> Option<vk::SemaphoreSubmitInfo<'static>> {
        let binds = self.sparse_binds.load(std::sync::atomic::Ordering::Acquire);
        (binds > 0).then(|| {
            vk::SemaphoreSubmitInfo::default()
                .semaphore(self.sparse_bound)
                .value(binds)
                .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
        })
    }

    fn bind_sparse_piece(&self, buffer: &mut Buffer, name: &str, to: u64, wait: bool) -> Result<()> {
        let requirements = unsafe { self.device.get_buffer_memory_requirements(buffer.handle) };
        let alignment = requirements.alignment.max(1);
        let to = to.min(requirements.size).next_multiple_of(alignment).min(requirements.size);
        if to <= buffer.bound {
            return Ok(());
        }
        let size = to - buffer.bound;
        let desc = AllocationCreateDesc {
            name,
            requirements: vk::MemoryRequirements { size, alignment, memory_type_bits: requirements.memory_type_bits },
            location: MemoryLocation::GpuOnly,
            linear: true,
            allocation_scheme: AllocationScheme::GpuAllocatorManaged,
        };
        let piece = self
            .allocate(&mut self.allocator.lock().expect("allocator poisoned"), &desc)
            .with_context(|| format!("allocating {size} bytes for {name}"))?;
        let binds = [vk::SparseMemoryBind::default()
            .resource_offset(buffer.bound)
            .size(size)
            .memory(unsafe { piece.memory() })
            .memory_offset(piece.offset())];
        let buffers = [vk::SparseBufferMemoryBindInfo::default().buffer(buffer.handle).binds(&binds)];
        if !wait {
            let binds = self.sparse_binds.load(std::sync::atomic::Ordering::Acquire) + 1;
            let signals = [self.sparse_bound];
            let values = [binds];
            let mut timeline = vk::TimelineSemaphoreSubmitInfo::default().signal_semaphore_values(&values);
            let info = vk::BindSparseInfo::default()
                .buffer_binds(&buffers)
                .signal_semaphores(&signals)
                .push_next(&mut timeline);
            if let Err(error) = unsafe { self.device.queue_bind_sparse(self.queue, &[info], vk::Fence::null()) } {
                self.release(&mut self.allocator.lock().expect("allocator poisoned"), piece);
                return Err(error).with_context(|| format!("binding {size} bytes to {name}"));
            }
            self.sparse_binds.store(binds, std::sync::atomic::Ordering::Release);
            buffer.pieces.push(piece);
            buffer.bound = to;
            return Ok(());
        }
        let info = vk::BindSparseInfo::default().buffer_binds(&buffers);
        unsafe {
            let fence = self.device.create_fence(&vk::FenceCreateInfo::default(), None)?;
            let bound = self.device.queue_bind_sparse(self.queue, &[info], fence);
            let waited = self.check(bound.and_then(|()| self.device.wait_for_fences(&[fence], true, u64::MAX)));
            self.device.destroy_fence(fence, None);
            if let Err(error) = waited {
                self.release(&mut self.allocator.lock().expect("allocator poisoned"), piece);
                return Err(error).with_context(|| format!("binding {size} bytes to {name}"));
            }
        }
        buffer.pieces.push(piece);
        buffer.bound = to;
        Ok(())
    }

    pub fn create_image(&self, name: &str, desc: ImageDesc) -> Result<Image> {
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(desc.format)
            .extent(vk::Extent3D { width: desc.width, height: desc.height, depth: 1 })
            .mip_levels(desc.mip_levels)
            .array_layers(desc.layers())
            .flags(if desc.cubes > 0 { vk::ImageCreateFlags::CUBE_COMPATIBLE } else { vk::ImageCreateFlags::empty() })
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(desc.usage)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        let handle = unsafe { self.device.create_image(&info, None)? };
        let requirements = unsafe { self.device.get_image_memory_requirements(handle) };
        let wanted = AllocationCreateDesc {
            name,
            requirements,
            location: MemoryLocation::GpuOnly,
            linear: false,
            allocation_scheme: AllocationScheme::GpuAllocatorManaged,
        };
        let allocation = match self.allocate(&mut self.allocator.lock().expect("allocator poisoned"), &wanted) {
            Ok(allocation) => allocation,
            Err(error) => {
                unsafe { self.device.destroy_image(handle, None) };
                return Err(error).with_context(|| format!("allocating image {name}"));
            }
        };
        let view = vk::ImageView::null();
        let allocation = Some(allocation);
        let mut image = Image { handle, view, mip_views: Vec::new(), desc, allocation, gpu: self.serial };
        let memory = image.allocation.as_ref().expect("just allocated");
        unsafe { self.device.bind_image_memory(handle, memory.memory(), memory.offset())? };
        self.set_name(handle, name);

        image.view = self.create_view(handle, desc, 0, desc.mip_levels)?;
        if desc.mip_levels > 1 && desc.usage.contains(vk::ImageUsageFlags::STORAGE) {
            for mip in 0..desc.mip_levels {
                image.mip_views.push(self.create_view(handle, desc, mip, 1)?);
            }
        }
        Ok(image)
    }

    /// A view of `mips` mips from `base_mip`: of a cube array, all its cubes
    /// as one to sample, or, one mip at a time, its faces as an array of 2D
    /// layers for compute passes to write.
    fn create_view(&self, image: vk::Image, desc: ImageDesc, base_mip: u32, mips: u32) -> Result<vk::ImageView> {
        let range = vk::ImageSubresourceRange::default()
            .aspect_mask(desc.aspect())
            .base_mip_level(base_mip)
            .level_count(mips)
            .layer_count(desc.layers());
        let view_type = match (desc.cubes > 0, mips == 1 && desc.mip_levels > 1) {
            (false, _) => vk::ImageViewType::TYPE_2D,
            (true, false) => vk::ImageViewType::CUBE_ARRAY,
            (true, true) => vk::ImageViewType::TYPE_2D_ARRAY,
        };
        let info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(view_type)
            .format(desc.format)
            .subresource_range(range);
        Ok(unsafe { self.device.create_image_view(&info, None)? })
    }

    pub fn destroy(&self, resource: Retired) {
        match resource {
            Retired::Buffer(buffer) => self.destroy_buffer(buffer),
            Retired::Image(image) => self.destroy_image(image),
            Retired::TopLevel(level) => level.destroy(self),
        }
    }

    pub fn destroy_buffer(&self, mut buffer: Buffer) {
        self.lost.remove_buffer(buffer.address);
        unsafe { self.device.destroy_buffer(std::mem::take(&mut buffer.handle), None) };
        let mut allocator = self.allocator.lock().expect("allocator poisoned");
        for allocation in buffer.allocation.take().into_iter().chain(buffer.pieces.drain(..)) {
            self.release(&mut allocator, allocation);
        }
    }

    pub fn destroy_image(&self, mut image: Image) {
        unsafe {
            for view in image.mip_views.drain(..) {
                self.device.destroy_image_view(view, None);
            }
            self.device.destroy_image_view(image.view, None);
            self.device.destroy_image(std::mem::take(&mut image.handle), None);
        }
        if let Some(allocation) = image.allocation.take() {
            self.release(&mut self.allocator.lock().expect("allocator poisoned"), allocation);
        }
    }

    pub fn create_sampler(&self, info: &vk::SamplerCreateInfo<'_>) -> Result<vk::Sampler> {
        Ok(unsafe { self.device.create_sampler(info, None)? })
    }

    /// Opens a batch: until it closes, uploads ([`Gpu::upload_buffer`]) and
    /// bottom levels' builds ([`Gpu::build_bottom_level`]) are gathered rather
    /// than each submitted and waited for, and then done in one submission,
    /// the uploads first. What they write must not be read before then.
    /// [`GpuBatch::finish`] closes it, or dropping it; batches nest, and the
    /// outermost one's close does the work. [`GpuBatch::keep`] closes it
    /// and leaves the work to a frame's own commands.
    pub fn batch(&self) -> GpuBatch<'_> {
        self.batch.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).open += 1;
        GpuBatch { gpu: self, open: true }
    }

    /// Closes a batch, and when it is the outermost, submits what it
    /// gathered and waits for it.
    fn end_batch(&self) -> Result<()> {
        match self.keep_batch()? {
            Some(kept) => self.do_kept(kept),
            None => Ok(()),
        }
    }

    /// Closes a batch, and when it is the outermost, stages what it
    /// gathered, if anything, to be done.
    fn keep_batch(&self) -> Result<Option<KeptBatch>> {
        let batch = {
            let mut batch = self.batch.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            batch.open = batch.open.saturating_sub(1);
            if batch.open > 0 {
                return Ok(None);
            }
            std::mem::take(&mut *batch)
        };
        if batch.copies.is_empty() && batch.builds.is_empty() && batch.recorded.is_empty() {
            return Ok(None);
        }
        let mut buffers = batch.scratches;
        let mut source = vk::Buffer::null();
        if !batch.bytes.is_empty() {
            let usage = vk::BufferUsageFlags::TRANSFER_SRC;
            match self.create_buffer("staging", batch.bytes.len() as u64, usage, MemoryLocation::CpuToGpu) {
                Ok(staging) => {
                    staging.write(0, &batch.bytes);
                    source = staging.handle;
                    buffers.push(staging);
                }
                Err(error) => {
                    for buffer in buffers {
                        self.destroy_buffer(buffer);
                    }
                    return Err(error);
                }
            }
        }
        Ok(Some(KeptBatch { source, copies: batch.copies, recorded: batch.recorded, builds: batch.builds, buffers }))
    }

    /// Does a kept batch now, and waits for it: for one no frame records.
    pub fn do_kept(&self, mut kept: KeptBatch) -> Result<()> {
        let done = self.immediate(|cmd| self.record_kept(cmd, &kept));
        for buffer in kept.take_buffers() {
            self.destroy_buffer(buffer);
        }
        done
    }

    /// Records a kept batch's copies, then the commands it recorded whole,
    /// then its bottom levels' builds, into `cmd`, and after them a barrier
    /// for every command after to see what they wrote. Its buffers must live
    /// until the GPU is done with `cmd`.
    pub fn record_kept(&self, cmd: vk::CommandBuffer, kept: &KeptBatch) {
        unsafe {
            if kept.source != vk::Buffer::null() {
                for (dst, region) in &kept.copies {
                    self.device.cmd_copy_buffer(cmd, kept.source, *dst, std::slice::from_ref(region));
                }
            }
            for record in &kept.recorded {
                record(self, cmd);
            }
            if !kept.builds.is_empty() {
                let written = vk::MemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::COPY)
                    .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::ACCELERATION_STRUCTURE_BUILD_KHR)
                    .dst_access_mask(vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::ACCELERATION_STRUCTURE_READ_KHR);
                self.device.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().memory_barriers(&[written]));
                self.record_bottom_levels(cmd, &kept.builds);
            }
            let done = vk::MemoryBarrier2::default()
                .src_stage_mask(
                    vk::PipelineStageFlags2::COPY | vk::PipelineStageFlags2::ACCELERATION_STRUCTURE_BUILD_KHR,
                )
                .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE | vk::AccessFlags2::ACCELERATION_STRUCTURE_WRITE_KHR)
                .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                .dst_access_mask(vk::AccessFlags2::MEMORY_READ | vk::AccessFlags2::MEMORY_WRITE);
            self.device.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().memory_barriers(&[done]));
        }
    }

    /// Records commands, submits them and waits. For load-time uploads; the
    /// streaming path will use the transfer queue instead.
    pub fn immediate(&self, record: impl FnOnce(vk::CommandBuffer)) -> Result<()> {
        unsafe {
            let pool_info = vk::CommandPoolCreateInfo::default()
                .queue_family_index(self.queue_family)
                .flags(vk::CommandPoolCreateFlags::TRANSIENT);
            let pool = self.device.create_command_pool(&pool_info, None)?;
            let alloc = vk::CommandBufferAllocateInfo::default().command_pool(pool).command_buffer_count(1);
            let cmd = self.device.allocate_command_buffers(&alloc)?[0];
            let begin = vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            self.device.begin_command_buffer(cmd, &begin)?;
            record(cmd);
            self.device.end_command_buffer(cmd)?;
            let fence = self.device.create_fence(&vk::FenceCreateInfo::default(), None)?;
            let commands = [vk::CommandBufferSubmitInfo::default().command_buffer(cmd)];
            let waits: Vec<_> = self.sparse_waits().into_iter().collect();
            let submit = vk::SubmitInfo2::default().wait_semaphore_infos(&waits).command_buffer_infos(&commands);
            self.check(self.device.queue_submit2(self.queue, &[submit], fence))?;
            self.check(self.device.wait_for_fences(&[fence], true, u64::MAX))?;
            self.device.destroy_fence(fence, None);
            self.device.destroy_command_pool(pool, None);
        }
        Ok(())
    }

    /// Records commands that use `buffers`, as a copy from a staging buffer:
    /// while a batch is open, for it to do when it closes (see
    /// [`Gpu::batch`]), else submitted now and waited for. `buffers` are let
    /// go once the GPU is done with them.
    pub fn record(
        &self,
        buffers: Vec<Buffer>,
        record: impl Fn(&Gpu, vk::CommandBuffer) + Send + Sync + 'static,
    ) -> Result<()> {
        {
            let mut batch = self.batch.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if batch.open > 0 {
                batch.recorded.push(Box::new(record));
                batch.scratches.extend(buffers);
                return Ok(());
            }
        }
        let done = self.immediate(|cmd| record(self, cmd));
        for buffer in buffers {
            self.destroy_buffer(buffer);
        }
        done
    }

    /// Uploads into a device-local buffer through a temporary staging buffer;
    /// while a batch is open, when it closes (see [`Gpu::batch`]).
    pub fn upload_buffer(&self, dst: &Buffer, offset: u64, data: &[u8]) -> Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        {
            let mut batch = self.batch.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if batch.open > 0 {
                let src_offset = batch.bytes.len() as u64;
                batch.bytes.extend_from_slice(data);
                batch
                    .copies
                    .push((dst.handle, vk::BufferCopy { src_offset, dst_offset: offset, size: data.len() as u64 }));
                return Ok(());
            }
        }
        let staging = self.create_buffer(
            "staging",
            data.len() as u64,
            vk::BufferUsageFlags::TRANSFER_SRC,
            MemoryLocation::CpuToGpu,
        )?;
        staging.write(0, data);
        let region = vk::BufferCopy { src_offset: 0, dst_offset: offset, size: data.len() as u64 };
        self.immediate(|cmd| unsafe { self.device.cmd_copy_buffer(cmd, staging.handle, dst.handle, &[region]) })?;
        self.destroy_buffer(staging);
        Ok(())
    }

    /// Uploads mip 0 of a colour image, generates the rest of the mip chain
    /// with blits, and leaves the image ready for sampling; while a batch is
    /// open, when it closes (see [`Gpu::batch`]).
    pub fn upload_image(&self, image: &Image, pixels: &[u8]) -> Result<()> {
        let staging = self.create_buffer(
            "staging",
            pixels.len() as u64,
            vk::BufferUsageFlags::TRANSFER_SRC,
            MemoryLocation::CpuToGpu,
        )?;
        staging.write(0, pixels);
        let (source, handle, desc) = (staging.handle, image.handle, image.desc);
        self.record(vec![staging], move |gpu, cmd| {
            mip_barrier(gpu, cmd, handle, 0, desc.mip_levels, Transition::UndefinedToTransferDst);
            let region = vk::BufferImageCopy::default().image_subresource(color_layers(0)).image_extent(vk::Extent3D {
                width: desc.width,
                height: desc.height,
                depth: 1,
            });
            unsafe {
                gpu.device.cmd_copy_buffer_to_image(
                    cmd,
                    source,
                    handle,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &[region],
                );
            }
            generate_mips(gpu, cmd, handle, desc);
        })
    }

    /// Uploads every mip of an image whose mips were made ahead of time, such
    /// as a block-compressed texture, and leaves it ready for sampling;
    /// while a batch is open, when it closes (see [`Gpu::batch`]). `mips`
    /// holds level 0 first, in the image's own format.
    pub fn upload_mips(&self, image: &Image, mips: &[Vec<u8>]) -> Result<()> {
        let total: usize = mips.iter().map(Vec::len).sum();
        let staging =
            self.create_buffer("staging", total as u64, vk::BufferUsageFlags::TRANSFER_SRC, MemoryLocation::CpuToGpu)?;
        let mut regions = Vec::with_capacity(mips.len());
        let mut offset = 0;
        for (level, data) in mips.iter().enumerate() {
            staging.write(offset, data);
            let (width, height) = ((image.desc.width >> level).max(1), (image.desc.height >> level).max(1));
            regions.push(
                vk::BufferImageCopy::default()
                    .buffer_offset(offset)
                    .image_subresource(color_layers(level as u32))
                    .image_extent(vk::Extent3D { width, height, depth: 1 }),
            );
            offset += data.len() as u64;
        }
        let count = mips.len() as u32;
        let (source, handle) = (staging.handle, image.handle);
        self.record(vec![staging], move |gpu, cmd| {
            mip_barrier(gpu, cmd, handle, 0, count, Transition::UndefinedToTransferDst);
            unsafe {
                gpu.device.cmd_copy_buffer_to_image(
                    cmd,
                    source,
                    handle,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &regions,
                );
            }
            mip_barrier(gpu, cmd, handle, 0, count, Transition::DstToShaderRead);
        })
    }

    /// Copies an image's first mip into a host-visible buffer and returns its
    /// bytes. For screenshots and tests.
    /// Reads `size` bytes of a buffer made with `TRANSFER_SRC`, from
    /// `offset`, once what was submitted before has written them; waits for
    /// the GPU.
    pub fn read_buffer(&self, buffer: &Buffer, offset: u64, size: u64) -> Result<Vec<u8>> {
        let usage = vk::BufferUsageFlags::TRANSFER_DST;
        let readback = self.create_buffer("readback", size, usage, MemoryLocation::GpuToCpu)?;
        self.immediate(|cmd| unsafe {
            let written = vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COPY)
                .dst_access_mask(vk::AccessFlags2::TRANSFER_READ);
            self.device.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().memory_barriers(&[written]));
            let region = vk::BufferCopy { src_offset: offset, dst_offset: 0, size };
            self.device.cmd_copy_buffer(cmd, buffer.handle, readback.handle, &[region]);
        })?;
        let bytes = readback.read()[..size as usize].to_vec();
        self.destroy_buffer(readback);
        Ok(bytes)
    }

    pub fn read_image(&self, image: vk::Image, desc: ImageDesc, layout: vk::ImageLayout) -> Result<Vec<u8>> {
        let texel = match desc.format {
            vk::Format::R16G16B16A16_SFLOAT => 8,
            vk::Format::R32G32B32A32_SFLOAT => 16,
            _ => 4,
        };
        let bytes = u64::from(desc.width) * u64::from(desc.height) * texel;
        let readback =
            self.create_buffer("readback", bytes, vk::BufferUsageFlags::TRANSFER_DST, MemoryLocation::GpuToCpu)?;
        self.immediate(|cmd| unsafe {
            let to_src = vk::ImageMemoryBarrier2::default()
                .image(image)
                .old_layout(layout)
                .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COPY)
                .dst_access_mask(vk::AccessFlags2::TRANSFER_READ)
                .subresource_range(color_range(0, 1));
            self.device.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&[to_src]));
            let region = vk::BufferImageCopy::default().image_subresource(color_layers(0)).image_extent(vk::Extent3D {
                width: desc.width,
                height: desc.height,
                depth: 1,
            });
            self.device.cmd_copy_image_to_buffer(
                cmd,
                image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                readback.handle,
                &[region],
            );
        })?;
        let pixels = readback.read()[..bytes as usize].to_vec();
        self.destroy_buffer(readback);
        Ok(pixels)
    }
}

/// Layout changes for uploading into an image, for [`mip_barrier`].
pub enum Transition {
    UndefinedToTransferDst,
    TransferDstToSrc,
    SrcToShaderRead,
    DstToShaderRead,
}

/// Moves mips `mip..mip + count` of an image between the layouts an upload uses.
pub fn mip_barrier(gpu: &Gpu, cmd: vk::CommandBuffer, image: vk::Image, mip: u32, count: u32, transition: Transition) {
    use vk::{AccessFlags2 as A, ImageLayout as L, PipelineStageFlags2 as S};
    let (old, new, src, src_access, dst, dst_access) = match transition {
        Transition::UndefinedToTransferDst => {
            (L::UNDEFINED, L::TRANSFER_DST_OPTIMAL, S::NONE, A::NONE, S::ALL_TRANSFER, A::TRANSFER_WRITE)
        }
        Transition::TransferDstToSrc => (
            L::TRANSFER_DST_OPTIMAL,
            L::TRANSFER_SRC_OPTIMAL,
            S::ALL_TRANSFER,
            A::TRANSFER_WRITE,
            S::ALL_TRANSFER,
            A::TRANSFER_READ,
        ),
        Transition::SrcToShaderRead => (
            L::TRANSFER_SRC_OPTIMAL,
            L::SHADER_READ_ONLY_OPTIMAL,
            S::ALL_TRANSFER,
            A::TRANSFER_READ,
            S::ALL_COMMANDS,
            A::SHADER_READ,
        ),
        Transition::DstToShaderRead => (
            L::TRANSFER_DST_OPTIMAL,
            L::SHADER_READ_ONLY_OPTIMAL,
            S::ALL_TRANSFER,
            A::TRANSFER_WRITE,
            S::ALL_COMMANDS,
            A::SHADER_READ,
        ),
    };
    let barrier = vk::ImageMemoryBarrier2::default()
        .image(image)
        .old_layout(old)
        .new_layout(new)
        .src_stage_mask(src)
        .src_access_mask(src_access)
        .dst_stage_mask(dst)
        .dst_access_mask(dst_access)
        .subresource_range(color_range(mip, count));
    unsafe { gpu.device.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&[barrier])) };
}

/// Expects every mip in `TRANSFER_DST_OPTIMAL` with mip 0 filled; leaves every
/// mip in `SHADER_READ_ONLY_OPTIMAL`.
fn generate_mips(gpu: &Gpu, cmd: vk::CommandBuffer, image: vk::Image, desc: ImageDesc) {
    let (mut width, mut height) = (desc.width as i32, desc.height as i32);
    for mip in 1..desc.mip_levels {
        mip_barrier(gpu, cmd, image, mip - 1, 1, Transition::TransferDstToSrc);
        let (next_width, next_height) = ((width / 2).max(1), (height / 2).max(1));
        let blit = vk::ImageBlit::default()
            .src_subresource(color_layers(mip - 1))
            .src_offsets([vk::Offset3D::default(), vk::Offset3D { x: width, y: height, z: 1 }])
            .dst_subresource(color_layers(mip))
            .dst_offsets([vk::Offset3D::default(), vk::Offset3D { x: next_width, y: next_height, z: 1 }]);
        unsafe {
            gpu.device.cmd_blit_image(
                cmd,
                image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[blit],
                vk::Filter::LINEAR,
            );
        }
        mip_barrier(gpu, cmd, image, mip - 1, 1, Transition::SrcToShaderRead);
        (width, height) = (next_width, next_height);
    }
    mip_barrier(gpu, cmd, image, desc.mip_levels - 1, 1, Transition::DstToShaderRead);
}

fn color_layers(mip: u32) -> vk::ImageSubresourceLayers {
    vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).mip_level(mip).layer_count(1)
}

fn color_range(mip: u32, count: u32) -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .base_mip_level(mip)
        .level_count(count)
        .layer_count(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uploads_in_a_batch_land_together_when_its_outermost_closes_as_one_at_a_time_would() {
        let Ok(gpu) = Gpu::new_headless() else { return };
        let usage = vk::BufferUsageFlags::TRANSFER_DST | vk::BufferUsageFlags::TRANSFER_SRC;
        let buffer = gpu.create_buffer("batched", 64, usage, MemoryLocation::GpuOnly).unwrap();
        gpu.upload_buffer(&buffer, 0, &[0; 64]).unwrap();
        let outer = gpu.batch();
        gpu.upload_buffer(&buffer, 0, &[1; 16]).unwrap();
        let inner = gpu.batch();
        gpu.upload_buffer(&buffer, 32, &[2; 16]).unwrap();
        inner.finish().unwrap();
        assert_eq!(gpu.batch.lock().unwrap().copies.len(), 2, "an inner batch's close leaves its work to the outer's");
        outer.finish().unwrap();
        let read = gpu.read_buffer(&buffer, 0, 64).unwrap();
        assert_eq!((&read[..16], &read[16..32], &read[32..48]), (&[1; 16][..], &[0; 16][..], &[2; 16][..]));
        // A batch left on the way out of an error still does its work.
        {
            let _left = gpu.batch();
            gpu.upload_buffer(&buffer, 48, &[3; 16]).unwrap();
        }
        assert_eq!(gpu.read_buffer(&buffer, 48, 16).unwrap(), [3; 16]);
        assert_eq!(gpu.batch.lock().unwrap().open, 0);
        gpu.destroy_buffer(buffer);
    }

    #[test]
    fn a_kept_batch_lands_only_once_commands_of_its_own_do_it() {
        let Ok(gpu) = Gpu::new_headless() else { return };
        let usage = vk::BufferUsageFlags::TRANSFER_DST | vk::BufferUsageFlags::TRANSFER_SRC;
        let buffer = gpu.create_buffer("kept", 32, usage, MemoryLocation::GpuOnly).unwrap();
        gpu.upload_buffer(&buffer, 0, &[0; 32]).unwrap();
        let outer = gpu.batch();
        let inner = gpu.batch();
        gpu.upload_buffer(&buffer, 0, &[4; 16]).unwrap();
        assert!(inner.keep().unwrap().is_none(), "an inner batch leaves its work to the outer's");
        gpu.upload_buffer(&buffer, 16, &[5; 16]).unwrap();
        let mut kept = outer.keep().unwrap().expect("the outermost keeps what it gathered");
        assert_eq!(gpu.batch.lock().unwrap().open, 0);
        assert_eq!(gpu.read_buffer(&buffer, 0, 32).unwrap(), [0; 32], "nothing lands while it is kept");
        gpu.immediate(|cmd| gpu.record_kept(cmd, &kept)).unwrap();
        for staging in kept.take_buffers() {
            gpu.destroy_buffer(staging);
        }
        let read = gpu.read_buffer(&buffer, 0, 32).unwrap();
        assert_eq!((&read[..16], &read[16..]), (&[4; 16][..], &[5; 16][..]));
        // One no frame records is done at once.
        let batch = gpu.batch();
        gpu.upload_buffer(&buffer, 8, &[6; 8]).unwrap();
        gpu.do_kept(batch.keep().unwrap().unwrap()).unwrap();
        assert_eq!(gpu.read_buffer(&buffer, 8, 8).unwrap(), [6; 8]);
        assert!(gpu.batch().keep().unwrap().is_none(), "nothing gathered, nothing kept");
        gpu.destroy_buffer(buffer);
    }

    #[test]
    fn a_picture_uploaded_in_a_kept_batch_lands_with_its_commands() {
        let Ok(gpu) = Gpu::new_headless() else { return };
        let usage =
            vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::TRANSFER_SRC;
        let desc = ImageDesc::new(4, 4, vk::Format::R8G8B8A8_UNORM, usage);
        let image = gpu.create_image("kept picture", desc).unwrap();
        let batch = gpu.batch();
        gpu.upload_mips(&image, &[vec![7; 64]]).unwrap();
        let mut kept = batch.keep().unwrap().expect("an upload of a picture is kept too");
        gpu.immediate(|cmd| gpu.record_kept(cmd, &kept)).unwrap();
        for staging in kept.take_buffers() {
            gpu.destroy_buffer(staging);
        }
        let read = gpu.read_image(image.handle, desc, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL).unwrap();
        assert_eq!(read, [7; 64]);
        gpu.destroy_image(image);
    }
}
