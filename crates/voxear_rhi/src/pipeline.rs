use std::{
    ffi::{CStr, CString},
    io::Cursor,
};

use anyhow::{Context, Result};
use ash::vk;

use crate::device::Gpu;

/// A compiled shader file. Slang emits every entry point of a file into one
/// SPIR-V module, so pipelines pick stages by entry point name.
pub struct ShaderModule {
    pub handle: vk::ShaderModule,
    /// What its SPIR-V hashes to, for the keys pipelines are kept under.
    key: u64,
}

impl ShaderModule {
    pub fn new(gpu: &Gpu, name: &str, spirv: &[u8]) -> Result<Self> {
        let words = ash::util::read_spv(&mut Cursor::new(spirv)).with_context(|| format!("{name} is not SPIR-V"))?;
        let info = vk::ShaderModuleCreateInfo::default().code(&words);
        let handle = unsafe { gpu.device.create_shader_module(&info, None)? };
        gpu.set_name(handle, name);
        Ok(Self { handle, key: Key::default().words(&words).0 })
    }

    pub fn destroy(self, gpu: &Gpu) {
        unsafe { gpu.device.destroy_shader_module(self.handle, None) };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Opaque,
    Alpha,
    Additive,
    /// For colours already multiplied by their alpha, such as the UI's.
    Premultiplied,
    /// Light through filters, in the first attachment: the colour multiplies
    /// what is there, and the alpha keeps the least of the two, as the
    /// nearest of what was drawn. Any attachments after it are written over.
    Filter,
    /// The greater of what is drawn and what is there, in each channel.
    Max,
    /// The lesser of what is drawn and what is there, in each channel.
    Min,
    /// Transparency in any order, over two attachments: the first adds up
    /// what is drawn, colour and alpha; the second keeps how much light gets
    /// through, multiplied by one less the red drawn into it each time.
    WeightedSum,
}

pub struct GraphicsPipelineDesc<'a> {
    pub name: &'a str,
    pub module: &'a ShaderModule,
    /// The vertex shader, unless `mesh_entry` is set.
    pub vertex_entry: &'a CStr,
    /// A mesh shader, and the task shader before it if any, in place of the
    /// vertex shader: geometry made on the GPU, with no vertex input. The
    /// task shader may come from a module of its own.
    pub task: Option<(&'a ShaderModule, &'a CStr)>,
    pub mesh_entry: Option<&'a CStr>,
    pub fragment_entry: Option<&'a CStr>,
    pub color_formats: &'a [vk::Format],
    pub depth_format: Option<vk::Format>,
    pub depth_write: bool,
    pub depth_compare: vk::CompareOp,
    pub cull: vk::CullModeFlags,
    pub front_face: vk::FrontFace,
    pub polygon_mode: vk::PolygonMode,
    pub blend: Blend,
    /// Constant and slope-scaled depth bias, for shadow maps.
    pub depth_bias: Option<(f32, f32)>,
    /// Clamp depth instead of clipping, so shadow casters behind the light's
    /// near plane still cast.
    pub depth_clamp: bool,
}

impl<'a> GraphicsPipelineDesc<'a> {
    /// Depth only, with no fragment stage: for shadow maps and depth prepasses.
    pub fn depth_only(name: &'a str, module: &'a ShaderModule, vertex: &'a CStr, depth_format: vk::Format) -> Self {
        Self {
            fragment_entry: None,
            depth_format: Some(depth_format),
            depth_write: true,
            depth_compare: vk::CompareOp::LESS_OR_EQUAL,
            ..Self::new(name, module, vertex, vertex)
        }
    }

    /// As [`new`](Self::new), but with a task and a mesh shader in place of
    /// the vertex shader, and the fragment shader, from `module` with the
    /// mesh shader, only when given.
    pub fn mesh(
        name: &'a str,
        task: (&'a ShaderModule, &'a CStr),
        (module, mesh): (&'a ShaderModule, &'a CStr),
        fragment: Option<&'a CStr>,
    ) -> Self {
        Self {
            task: Some(task),
            mesh_entry: Some(mesh),
            fragment_entry: fragment,
            ..Self::new(name, module, mesh, mesh)
        }
    }

    /// Opaque, back-face culled, no depth: change the fields that differ.
    pub fn new(name: &'a str, module: &'a ShaderModule, vertex: &'a CStr, fragment: &'a CStr) -> Self {
        Self {
            name,
            module,
            vertex_entry: vertex,
            task: None,
            mesh_entry: None,
            fragment_entry: Some(fragment),
            color_formats: &[],
            depth_format: None,
            depth_write: false,
            depth_compare: vk::CompareOp::ALWAYS,
            cull: vk::CullModeFlags::BACK,
            // Unity's convention: front faces are clockwise on screen. Verified by
            // rendering the primitives (see `vox render`).
            front_face: vk::FrontFace::CLOCKWISE,
            polygon_mode: vk::PolygonMode::FILL,
            blend: Blend::Opaque,
            depth_bias: None,
            depth_clamp: false,
        }
    }
}

pub fn create_graphics_pipeline(
    gpu: &Gpu,
    layout: vk::PipelineLayout,
    desc: &GraphicsPipelineDesc,
) -> Result<vk::Pipeline> {
    gpu.pipeline_maker().graphics(layout, desc)
}

pub fn create_compute_pipeline(
    gpu: &Gpu,
    layout: vk::PipelineLayout,
    name: &str,
    module: &ShaderModule,
    entry: &CStr,
) -> Result<vk::Pipeline> {
    gpu.pipeline_maker().compute(layout, name, module, entry)
}

/// Where pipelines made on earlier runs are kept, each on its own: the
/// driver's data for one pipeline, found by a key made from its shaders and
/// state. A pipeline is made from its own data alone, so the driver never
/// holds more than the pipeline it is making, and what is kept can be
/// trimmed to the pipelines still used.
pub trait PipelineStore: Send + Sync {
    /// The data kept for the pipeline with `key`, if any.
    fn find(&self, key: u64) -> Option<Vec<u8>>;
    /// Keeps `data`, the driver's for the pipeline with `key`, compiled now.
    fn keep(&self, key: u64, data: Vec<u8>);
    /// The pipeline with `key` was made from what [`find`](Self::find) gave.
    fn used(&self, key: u64);
    /// Waits, before a pipeline is compiled, while another renderer compiles
    /// the same ones. Whether to ask [`find`](Self::find) again after.
    fn wait_to_compile(&self) -> bool;
}

/// What the driver gives back when asked for pipelines.
type Made = std::result::Result<Vec<vk::Pipeline>, (Vec<vk::Pipeline>, vk::Result)>;

/// Where the driver says how it made a pipeline.
type Told<'a> = vk::PipelineCreationFeedbackCreateInfo<'a>;

/// What `make` made through `cache` with `flags` added, and what the driver
/// said of it.
fn asked(
    make: impl Fn(vk::PipelineCache, vk::PipelineCreateFlags, &mut Told) -> Made,
    cache: vk::PipelineCache,
    flags: vk::PipelineCreateFlags,
) -> (Made, vk::PipelineCreationFeedbackFlags) {
    let mut feedback = vk::PipelineCreationFeedback::default();
    let made = make(cache, flags, &mut Told::default().pipeline_creation_feedback(&mut feedback));
    (made, feedback.flags)
}

/// What makes pipelines through a [`Gpu`]'s pipeline store or cache, and
/// keeps nothing borrowed: for a thread that makes them while the renderer
/// goes on. The `Gpu` must outlive it, and its pipeline cache stay the one
/// it was.
#[derive(Clone)]
pub struct PipelineMaker {
    device: ash::Device,
    cache: vk::PipelineCache,
    store: Option<std::sync::Arc<dyn PipelineStore>>,
    names: Option<ash::ext::debug_utils::Device>,
}

impl Gpu {
    pub fn pipeline_maker(&self) -> PipelineMaker {
        let (device, names) = (self.device.clone(), self.debug_utils.clone());
        PipelineMaker { device, cache: self.pipeline_cache, store: self.pipeline_store.clone(), names }
    }

    /// Makes every pipeline from here on through `store`, in place of the
    /// device's pipeline cache: each from the data kept for it, and those
    /// compiled kept there. Call it before any pipeline is made.
    pub fn keep_pipelines_in(&mut self, store: std::sync::Arc<dyn PipelineStore>) {
        self.pipeline_store = Some(store);
    }
}

/// A 64-bit hash taken a word at a time, as FNV-1a takes a byte, and turned
/// after each: quick, and the same on every run and machine.
#[derive(Clone, Copy)]
struct Key(u64);

impl Default for Key {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Key {
    fn word(self, word: u64) -> Self {
        Self((self.0 ^ word).wrapping_mul(0x0100_0000_01b3).rotate_left(29))
    }

    fn words(self, words: &[u32]) -> Self {
        let pairs = words.chunks(2).map(|pair| u64::from(pair[0]) | u64::from(*pair.get(1).unwrap_or(&0)) << 32);
        pairs.fold(self.word(words.len() as u64), Self::word)
    }

    fn text(self, text: &CStr) -> Self {
        let bytes = text.to_bytes();
        bytes.chunks(8).fold(self.word(bytes.len() as u64), |key, chunk| {
            let mut word = [0; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            key.word(u64::from_le_bytes(word))
        })
    }
}

/// The key a graphics pipeline is kept under: its shaders and the state it
/// is made with. Its layout is left out, as only a handle is known of it:
/// where two pipelines differ only by that, the driver finds the data kept
/// is not for the one asked for, and compiles it.
fn graphics_key(desc: &GraphicsPipelineDesc, flags: vk::PipelineCreateFlags) -> u64 {
    let mut key = Key::default().word(1).word(desc.module.key);
    key = match (desc.task, desc.mesh_entry) {
        (task, Some(mesh)) => {
            let task = task.map_or(key.word(0), |(module, entry)| key.word(module.key).text(entry));
            task.text(mesh)
        }
        (_, None) => key.word(2).text(desc.vertex_entry),
    };
    key = desc.fragment_entry.map_or(key.word(0), |fragment| key.word(3).text(fragment));
    key = desc
        .color_formats
        .iter()
        .fold(key.word(desc.color_formats.len() as u64), |key, format| key.word(format.as_raw() as u64));
    let depth = desc.depth_format.map_or(u64::MAX, |format| format.as_raw() as u64);
    let (bias_constant, bias_slope) = desc.depth_bias.map_or((u32::MAX, u32::MAX), |(c, s)| (c.to_bits(), s.to_bits()));
    let words = [
        depth,
        u64::from(desc.depth_write),
        desc.depth_compare.as_raw() as u64,
        u64::from(desc.cull.as_raw()),
        desc.front_face.as_raw() as u64,
        desc.polygon_mode.as_raw() as u64,
        desc.blend as u64,
        u64::from(bias_constant) | u64::from(bias_slope) << 32,
        u64::from(desc.depth_clamp),
        u64::from(kept_flags(flags)),
    ];
    words.into_iter().fold(key, Key::word).0
}

/// The flags that change what is compiled: asking not to compile does not.
fn kept_flags(flags: vk::PipelineCreateFlags) -> u32 {
    (flags & !vk::PipelineCreateFlags::FAIL_ON_PIPELINE_COMPILE_REQUIRED).as_raw()
}

impl PipelineMaker {
    fn set_name(&self, pipeline: vk::Pipeline, name: &str) {
        let Some(debug) = &self.names else { return };
        let Ok(name) = CString::new(name) else { return };
        let info = vk::DebugUtilsObjectNameInfoEXT::default().object_handle(pipeline).object_name(&name);
        unsafe {
            let _ = debug.set_debug_utils_object_name(&info);
        }
    }

    pub fn destroy(&self, pipeline: vk::Pipeline) {
        unsafe { self.device.destroy_pipeline(pipeline, None) };
    }

    pub fn graphics(&self, layout: vk::PipelineLayout, desc: &GraphicsPipelineDesc) -> Result<vk::Pipeline> {
        self.graphics_with(layout, desc, vk::PipelineCreateFlags::empty())?.context("the driver made no pipeline")
    }

    pub fn compute(
        &self,
        layout: vk::PipelineLayout,
        name: &str,
        module: &ShaderModule,
        entry: &CStr,
    ) -> Result<vk::Pipeline> {
        self.compute_with(layout, (name, module, entry), vk::PipelineCreateFlags::empty())?
            .context("the driver made no pipeline")
    }

    /// Made with `flags`: `None` where they asked for no compiling and the
    /// pipeline cache did not hold it.
    fn graphics_with(
        &self,
        layout: vk::PipelineLayout,
        desc: &GraphicsPipelineDesc,
        flags: vk::PipelineCreateFlags,
    ) -> Result<Option<vk::Pipeline>> {
        let stage = |stage, name| {
            vk::PipelineShaderStageCreateInfo::default().stage(stage).module(desc.module.handle).name(name)
        };
        let mut stages = match desc.mesh_entry {
            Some(mesh) => {
                let task =
                    desc.task.map(|(module, task)| stage(vk::ShaderStageFlags::TASK_EXT, task).module(module.handle));
                task.into_iter().chain([stage(vk::ShaderStageFlags::MESH_EXT, mesh)]).collect()
            }
            None => vec![stage(vk::ShaderStageFlags::VERTEX, desc.vertex_entry)],
        };
        if let Some(fragment) = desc.fragment_entry {
            stages.push(
                vk::PipelineShaderStageCreateInfo::default()
                    .stage(vk::ShaderStageFlags::FRAGMENT)
                    .module(desc.module.handle)
                    .name(fragment),
            );
        }
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
        let assembly =
            vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
        let (bias_constant, bias_slope) = desc.depth_bias.unwrap_or_default();
        let raster = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(desc.polygon_mode)
            .cull_mode(desc.cull)
            .front_face(desc.front_face)
            .depth_clamp_enable(desc.depth_clamp)
            .depth_bias_enable(desc.depth_bias.is_some())
            .depth_bias_constant_factor(bias_constant)
            .depth_bias_slope_factor(bias_slope)
            .line_width(1.0);
        let multisample =
            vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let depth = vk::PipelineDepthStencilStateCreateInfo::default()
            .depth_test_enable(desc.depth_format.is_some())
            .depth_write_enable(desc.depth_write)
            .depth_compare_op(desc.depth_compare);
        let attachment = blend_state(desc.blend);
        let mut attachments = vec![attachment; desc.color_formats.len()];
        if desc.blend == Blend::Filter {
            attachments.iter_mut().skip(1).for_each(|rest| *rest = blend_state(Blend::Opaque));
        }
        if desc.blend == Blend::WeightedSum {
            attachments.iter_mut().skip(1).for_each(|rest| *rest = let_through());
        }
        let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&attachments);
        let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
        let mut rendering = vk::PipelineRenderingCreateInfo::default()
            .color_attachment_formats(desc.color_formats)
            .depth_attachment_format(desc.depth_format.unwrap_or(vk::Format::UNDEFINED));

        let key = graphics_key(desc, flags);
        let info = vk::GraphicsPipelineCreateInfo::default()
            .flags(flags)
            .stages(&stages)
            .viewport_state(&viewport)
            .rasterization_state(&raster)
            .multisample_state(&multisample)
            .depth_stencil_state(&depth)
            .color_blend_state(&blend)
            .dynamic_state(&dynamic)
            .layout(layout)
            .push_next(&mut rendering);
        // Mesh shaders make their own geometry, with no vertex input to describe.
        let info = match desc.mesh_entry {
            None => info.vertex_input_state(&vertex_input).input_assembly_state(&assembly),
            Some(_) => info,
        };
        let made = self.through_store(key, flags, |cache, more, feedback| unsafe {
            self.device.create_graphics_pipelines(cache, &[info.flags(flags | more).push_next(feedback)], None)
        });
        self.named(made, desc.name).with_context(|| format!("creating pipeline {}", desc.name))
    }

    fn compute_with(
        &self,
        layout: vk::PipelineLayout,
        (name, module, entry): (&str, &ShaderModule, &CStr),
        flags: vk::PipelineCreateFlags,
    ) -> Result<Option<vk::Pipeline>> {
        let stage = vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::COMPUTE)
            .module(module.handle)
            .name(entry);
        let info = vk::ComputePipelineCreateInfo::default().flags(flags).stage(stage).layout(layout);
        let key = Key::default().word(4).word(module.key).text(entry).word(u64::from(kept_flags(flags))).0;
        let made = self.through_store(key, flags, |cache, more, feedback| unsafe {
            self.device.create_compute_pipelines(cache, &[info.flags(flags | more).push_next(feedback)], None)
        });
        self.named(made, name).with_context(|| format!("creating compute pipeline {name}"))
    }

    /// Makes a pipeline with `make`, given the cache to make it through and
    /// flags to add to its own `flags`. With a store, that is a cache of its
    /// own holding only the data kept for `key`, and what the driver
    /// compiled is kept for the next run.
    fn through_store(
        &self,
        key: u64,
        flags: vk::PipelineCreateFlags,
        make: impl Fn(vk::PipelineCache, vk::PipelineCreateFlags, &mut Told) -> Made,
    ) -> Made {
        let compiling = |cache| asked(&make, cache, vk::PipelineCreateFlags::empty()).0;
        let Some(store) = &self.store else { return compiling(self.cache) };
        let kept = || store.find(key).and_then(|data| self.from_kept(&data, &make));
        let compiles = !flags.contains(vk::PipelineCreateFlags::FAIL_ON_PIPELINE_COMPILE_REQUIRED);
        let asked_again = || (compiles && store.wait_to_compile()).then(kept).flatten();
        if let Some(pipeline) = kept().or_else(asked_again) {
            store.used(key);
            return Ok(vec![pipeline]);
        }
        // Through an empty cache, not one holding data the driver would not have: it leaves that there in place of
        // what it compiles, so the same data would be kept, and refused, on every run after.
        let cache = unsafe { self.device.create_pipeline_cache(&Default::default(), None) };
        let Ok(cache) = cache else { return compiling(self.cache) };
        let made = compiling(cache);
        if made.is_ok()
            && let Ok(data) = unsafe { self.device.get_pipeline_cache_data(cache) }
            && data.len() > CACHE_HEADER
        {
            store.keep(key, data);
        }
        unsafe { self.device.destroy_pipeline_cache(cache, None) };
        made
    }

    /// The pipeline `make` makes from the `data` kept for it, without
    /// compiling; `None` where the driver will not have the data. It may
    /// refuse data whose header is right: one packs each program's with what
    /// it learnt from that program's pipelines, and takes no other's.
    fn from_kept(
        &self,
        data: &[u8],
        make: impl Fn(vk::PipelineCache, vk::PipelineCreateFlags, &mut Told) -> Made,
    ) -> Option<vk::Pipeline> {
        let info = vk::PipelineCacheCreateInfo::default().initial_data(data);
        let cache = unsafe { self.device.create_pipeline_cache(&info, None) }.ok()?;
        let (made, said) = asked(make, cache, vk::PipelineCreateFlags::FAIL_ON_PIPELINE_COMPILE_REQUIRED);
        unsafe { self.device.destroy_pipeline_cache(cache, None) };
        let pipeline = made.ok()?[0];
        // A driver may have it in a cache of its own though it refused the data; one that does not say took it.
        let refused = said.contains(vk::PipelineCreationFeedbackFlags::VALID)
            && !said.contains(vk::PipelineCreationFeedbackFlags::APPLICATION_PIPELINE_CACHE_HIT);
        if refused {
            self.destroy(pipeline);
            return None;
        }
        Some(pipeline)
    }

    /// The pipeline the driver made, named; `None` where it needed
    /// compiling and was asked not to.
    fn named(
        &self,
        made: std::result::Result<Vec<vk::Pipeline>, (Vec<vk::Pipeline>, vk::Result)>,
        name: &str,
    ) -> Result<Option<vk::Pipeline>> {
        let pipeline = match made {
            Ok(made) => made[0],
            Err((_, vk::Result::PIPELINE_COMPILE_REQUIRED)) => return Ok(None),
            Err((_, error)) => return Err(error.into()),
        };
        self.set_name(pipeline, name);
        Ok(Some(pipeline))
    }
}

fn blend_state(blend: Blend) -> vk::PipelineColorBlendAttachmentState {
    let state = vk::PipelineColorBlendAttachmentState::default().color_write_mask(vk::ColorComponentFlags::RGBA);
    match blend {
        Blend::Opaque => state,
        Blend::Alpha => state
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
            .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::ONE)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .alpha_blend_op(vk::BlendOp::ADD),
        Blend::Premultiplied => state
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::ONE)
            .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::ONE)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .alpha_blend_op(vk::BlendOp::ADD),
        Blend::Filter => state
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::ZERO)
            .dst_color_blend_factor(vk::BlendFactor::SRC_COLOR)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::ONE)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE)
            .alpha_blend_op(vk::BlendOp::MIN),
        Blend::Additive => state
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::ONE)
            .dst_color_blend_factor(vk::BlendFactor::ONE)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::ONE)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE)
            .alpha_blend_op(vk::BlendOp::ADD),
        Blend::Max => state
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::ONE)
            .dst_color_blend_factor(vk::BlendFactor::ONE)
            .color_blend_op(vk::BlendOp::MAX)
            .src_alpha_blend_factor(vk::BlendFactor::ONE)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE)
            .alpha_blend_op(vk::BlendOp::MAX),
        Blend::Min => state
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::ONE)
            .dst_color_blend_factor(vk::BlendFactor::ONE)
            .color_blend_op(vk::BlendOp::MIN)
            .src_alpha_blend_factor(vk::BlendFactor::ONE)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE)
            .alpha_blend_op(vk::BlendOp::MIN),
        Blend::WeightedSum => blend_state(Blend::Additive),
    }
}

/// [`Blend::WeightedSum`]'s second attachment: what is there times one less
/// what is drawn.
fn let_through() -> vk::PipelineColorBlendAttachmentState {
    vk::PipelineColorBlendAttachmentState::default()
        .color_write_mask(vk::ColorComponentFlags::RGBA)
        .blend_enable(true)
        .src_color_blend_factor(vk::BlendFactor::ZERO)
        .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_COLOR)
        .color_blend_op(vk::BlendOp::ADD)
        .src_alpha_blend_factor(vk::BlendFactor::ZERO)
        .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        .alpha_blend_op(vk::BlendOp::ADD)
}

/// The size of a pipeline cache's header: its size, its version, the
/// vendor's and device's numbers and the driver's cache UUID.
const CACHE_HEADER: usize = 32;

impl Gpu {
    /// The header this GPU's driver writes at the start of its pipeline
    /// cache's data: data with any other is for another GPU or driver.
    pub fn pipeline_cache_header(&self) -> [u8; CACHE_HEADER] {
        let properties = unsafe { self.instance.get_physical_device_properties(self.physical) };
        let mut header = [0; CACHE_HEADER];
        let words = [CACHE_HEADER as u32, vk::PipelineCacheHeaderVersion::ONE.as_raw() as u32];
        let words = words.into_iter().chain([properties.vendor_id, properties.device_id]);
        for (at, word) in words.enumerate() {
            header[at * 4..at * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
        header[16..].copy_from_slice(&properties.pipeline_cache_uuid);
        header
    }
}

/// A pipeline to make later, perhaps on another thread: what
/// [`create_graphics_pipeline`] or [`create_compute_pipeline`] is given,
/// kept so that many can be made at once (see [`make_pipelines`]).
pub enum PipelineJob {
    Graphics { layout: vk::PipelineLayout, desc: Box<KeptGraphicsDesc> },
    Compute { layout: vk::PipelineLayout, name: String, module: ShaderModule, entry: CString },
}

/// A [`GraphicsPipelineDesc`] that keeps its own names and formats.
pub struct KeptGraphicsDesc {
    name: String,
    module: ShaderModule,
    vertex_entry: CString,
    task: Option<(ShaderModule, CString)>,
    mesh_entry: Option<CString>,
    fragment_entry: Option<CString>,
    color_formats: Vec<vk::Format>,
    depth_format: Option<vk::Format>,
    depth_write: bool,
    depth_compare: vk::CompareOp,
    cull: vk::CullModeFlags,
    front_face: vk::FrontFace,
    polygon_mode: vk::PolygonMode,
    blend: Blend,
    depth_bias: Option<(f32, f32)>,
    depth_clamp: bool,
}

impl PipelineJob {
    pub fn graphics(layout: vk::PipelineLayout, desc: &GraphicsPipelineDesc) -> Self {
        let module = |module: &ShaderModule| ShaderModule { handle: module.handle, key: module.key };
        let desc = KeptGraphicsDesc {
            name: desc.name.to_string(),
            module: module(desc.module),
            vertex_entry: desc.vertex_entry.to_owned(),
            task: desc.task.map(|(task, entry)| (module(task), entry.to_owned())),
            mesh_entry: desc.mesh_entry.map(CStr::to_owned),
            fragment_entry: desc.fragment_entry.map(CStr::to_owned),
            color_formats: desc.color_formats.to_vec(),
            depth_format: desc.depth_format,
            depth_write: desc.depth_write,
            depth_compare: desc.depth_compare,
            cull: desc.cull,
            front_face: desc.front_face,
            polygon_mode: desc.polygon_mode,
            blend: desc.blend,
            depth_bias: desc.depth_bias,
            depth_clamp: desc.depth_clamp,
        };
        Self::Graphics { layout, desc: Box::new(desc) }
    }

    pub fn compute(layout: vk::PipelineLayout, name: &str, module: &ShaderModule, entry: &CStr) -> Self {
        let module = ShaderModule { handle: module.handle, key: module.key };
        Self::Compute { layout, name: name.to_string(), module, entry: entry.to_owned() }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Graphics { desc, .. } => &desc.name,
            Self::Compute { name, .. } => name,
        }
    }

    /// The module its stages are in (the mesh or vertex shader's, for a
    /// graphics pipeline).
    pub fn module(&self) -> vk::ShaderModule {
        match self {
            Self::Graphics { desc, .. } => desc.module.handle,
            Self::Compute { module, .. } => module.handle,
        }
    }

    /// Makes it, now, on this thread.
    pub fn make(&self, maker: &PipelineMaker) -> Result<vk::Pipeline> {
        self.make_with(maker, vk::PipelineCreateFlags::empty())?.context("the driver made no pipeline")
    }

    /// Makes it only if the pipeline cache holds it, as a driver gives it
    /// back at once: `None` where it would have to be compiled.
    pub fn make_if_kept(&self, maker: &PipelineMaker) -> Result<Option<vk::Pipeline>> {
        self.make_with(maker, vk::PipelineCreateFlags::FAIL_ON_PIPELINE_COMPILE_REQUIRED)
    }

    fn make_with(&self, maker: &PipelineMaker, flags: vk::PipelineCreateFlags) -> Result<Option<vk::Pipeline>> {
        match self {
            Self::Graphics { layout, desc: kept } => {
                let desc = GraphicsPipelineDesc {
                    name: &kept.name,
                    module: &kept.module,
                    vertex_entry: &kept.vertex_entry,
                    task: kept.task.as_ref().map(|(module, entry)| (module, entry.as_c_str())),
                    mesh_entry: kept.mesh_entry.as_deref(),
                    fragment_entry: kept.fragment_entry.as_deref(),
                    color_formats: &kept.color_formats,
                    depth_format: kept.depth_format,
                    depth_write: kept.depth_write,
                    depth_compare: kept.depth_compare,
                    cull: kept.cull,
                    front_face: kept.front_face,
                    polygon_mode: kept.polygon_mode,
                    blend: kept.blend,
                    depth_bias: kept.depth_bias,
                    depth_clamp: kept.depth_clamp,
                };
                maker.graphics_with(*layout, &desc, flags)
            }
            Self::Compute { layout, name, module, entry } => maker.compute_with(*layout, (name, module, entry), flags),
        }
    }
}

/// Makes `jobs` on up to `threads` threads at once, as compiling each takes
/// the driver a while, and gives them back in the order asked for.
/// `progress` hears how many are made, of how many, now and then while
/// they are made, on the calling thread, and answers whether to go on: once
/// it says no, no more are begun, and those being made are waited for. On
/// an error, or when stopped, the pipelines made are destroyed and the first
/// error is returned.
pub fn make_pipelines(
    maker: &PipelineMaker,
    jobs: &[&PipelineJob],
    threads: usize,
    progress: &mut dyn FnMut(usize, usize) -> bool,
) -> Result<Vec<vk::Pipeline>> {
    use std::sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };
    if !progress(0, jobs.len()) {
        anyhow::bail!("stopped before the pipelines were made");
    }
    let (next, made, stopped) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicBool::new(false));
    let threads = threads.clamp(1, jobs.len().max(1));
    let working = AtomicUsize::new(threads);
    let results: Vec<Mutex<Option<Result<(vk::Pipeline, std::time::Duration)>>>> =
        jobs.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some(job) = jobs.get(at).filter(|_| !stopped.load(Ordering::Relaxed)) else { break };
                    let started = std::time::Instant::now();
                    let result = job.make(maker).map(|pipeline| (pipeline, started.elapsed()));
                    *results[at].lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(result);
                    made.fetch_add(1, Ordering::Release);
                }
                working.fetch_sub(1, Ordering::Release);
            });
        }
        loop {
            let done = made.load(Ordering::Acquire);
            if !progress(done, jobs.len()) {
                stopped.store(true, Ordering::Relaxed);
            }
            if done >= jobs.len() || working.load(Ordering::Acquire) == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
    });
    let results: Vec<Result<(vk::Pipeline, std::time::Duration)>> = results
        .into_iter()
        .map(|slot| {
            let made = slot.into_inner().unwrap_or_else(|poisoned| poisoned.into_inner());
            made.unwrap_or_else(|| Err(anyhow::anyhow!("stopped before the pipelines were all made")))
        })
        .collect();
    if results.iter().any(Result::is_err) {
        for (pipeline, _) in results.iter().filter_map(|result| result.as_ref().ok()) {
            maker.destroy(*pipeline);
        }
        return Err(results.into_iter().find_map(Result::err).expect("one failed"));
    }
    let made: Vec<_> = results.into_iter().map(|result| result.expect("all made")).collect();
    // The slowest are what a first start waits for, however many threads there are.
    let mut slowest: Vec<(&str, f32)> =
        jobs.iter().zip(&made).map(|(job, (_, took))| (job.name(), took.as_secs_f32())).collect();
    slowest.sort_by(|a, b| b.1.total_cmp(&a.1));
    let slowest: Vec<String> = slowest.iter().take(4).map(|(name, took)| format!("{name} {took:.1} s")).collect();
    tracing::debug!("slowest pipelines to make: {}", slowest.join(", "));
    for (job, (_, took)) in jobs.iter().zip(&made) {
        tracing::trace!("pipeline {} made in {:.2} s", job.name(), took.as_secs_f32());
    }
    Ok(made.into_iter().map(|(pipeline, _)| pipeline).collect())
}
