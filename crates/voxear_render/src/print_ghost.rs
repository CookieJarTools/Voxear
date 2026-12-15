//! Print ghosts: a Voxel Print drawn see-through where it would go, without
//! being printed into any volume, as a building game shows the piece a
//! player is placing, green where it fits and red where it does not. The
//! shaders are in `shaders/print_ghost.slang`.
//!
//! A ghost is the print's skin as faces, each run of voxel faces of one
//! colour in a plane merged into one, made once for each print and kept
//! while it is shown. It is drawn over the finished frame, after the UI
//! panels in the world and before debug draw, in three passes:
//!
//! 1. **Print ghost depth** draws every ghost's faces into a depth image of
//!    its own, with which ghost is nearest in each pixel.
//! 2. **Print ghosts** draws the faces nearest the camera again, each pixel
//!    once, its colour shaded by which way the face looks and tinted, as
//!    see-through as the ghost's opacity, and fainter where the scene is in
//!    front of it, so a ghost sunk in the ground still shows.
//! 3. **Print ghost outlines** draws a line round each ghost's outline, as
//!    wide as it asks, over everything.
//!
//! Ghosts are given by the world's [`PrintGhosts`], which the engine fills
//! from `Voxels.Ghost` and the editor's `voxels.ghost`.

use std::{collections::HashMap, sync::Arc};

use voxear_core::math::{Mat4, Quat, Vec3};
use voxear_rhi::{Bindless, Gpu, ImageDesc, vk};

use crate::{
    VoxelPrint,
    gpu::{GpuGhostFace, GpuPrintGhost, Push},
    graph::{FrameGraph, ImageAccess, ImageId},
    passes::{attachment, begin_rendering_rect, bind, clear_depth},
    pipelines::DEPTH_FORMAT,
};

/// The most ghosts drawn at once: the nearest first where more are asked for.
pub const MAX_PRINT_GHOSTS: usize = 16;
/// The most faces all the ghosts drawn in a frame have together. A print
/// whose skin has more is drawn from a coarser copy of it, half as fine.
pub const MAX_GHOST_FACES: usize = 256 * 1024;
/// The most voxels along a side of the copy of a print a ghost is made
/// from: a larger print is halved until it fits.
const LARGEST_GHOST: u32 = 256;
/// Where the faces start in a view's buffer of ghosts, after room for as
/// many ghosts as are drawn.
pub(crate) const FACES_OFFSET: u64 = (MAX_PRINT_GHOSTS * size_of::<GpuPrintGhost>()) as u64;
/// The widest outline, in pixels.
pub const WIDEST_OUTLINE: f32 = 4.0;
/// The format of the image saying which ghost is nearest in each pixel.
pub(crate) const GHOST_ID_FORMAT: vk::Format = vk::Format::R8_UNORM;

/// How a ghost looks: the colour it is tinted, how see-through it is, and
/// its outline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrintGhostLook {
    /// The colour it is tinted, as it looks (sRGB), from 0 to 1.
    pub tint: [f32; 3],
    /// How much of the tint it takes over its own colours: 0 keeps them, 1
    /// is the tint alone.
    pub tint_amount: f32,
    /// How much it hides what is behind it, from 0 to 1.
    pub opacity: f32,
    /// How much of it shows where the scene is in front of it, times its
    /// opacity: 0 hides that part.
    pub behind: f32,
    /// Its outline's colour, as it looks (sRGB), and how much it covers:
    /// alpha 0 for none.
    pub outline: [f32; 4],
    /// How wide its outline is, in pixels, up to [`WIDEST_OUTLINE`].
    pub outline_width: f32,
}

/// The green of a piece that can be placed.
pub const GHOST_GREEN: [f32; 3] = [0.25, 0.9, 0.4];
/// The red of a piece that cannot.
pub const GHOST_RED: [f32; 3] = [0.95, 0.22, 0.2];

impl Default for PrintGhostLook {
    fn default() -> Self {
        Self::placing(true)
    }
}

impl PrintGhostLook {
    /// The look of a piece being placed: green where it `fits`, else red,
    /// half see-through with its own colours showing a little, and outlined
    /// in the same colour.
    pub fn placing(fits: bool) -> Self {
        let tint = if fits { GHOST_GREEN } else { GHOST_RED };
        Self {
            tint,
            tint_amount: 0.6,
            opacity: 0.5,
            behind: 0.35,
            outline: [tint[0], tint[1], tint[2], 1.0],
            outline_width: 2.0,
        }
    }

    /// The same look in another colour: its tint and its outline's.
    pub fn in_colour(self, colour: [f32; 3]) -> Self {
        Self { tint: colour, outline: [colour[0], colour[1], colour[2], self.outline[3]], ..self }
    }
}

/// A print drawn see-through where it would go: its model's origin at `at`,
/// turned by `rotation`, as `Voxels.Print` would print it.
#[derive(Clone, Debug)]
pub struct PrintGhost {
    pub print: Arc<VoxelPrint>,
    pub at: Vec3,
    pub rotation: Quat,
    pub look: PrintGhostLook,
}

/// The ghosts the world shows this frame: a resource the engine keeps.
#[derive(Clone, Debug, Default)]
pub struct PrintGhosts(pub Vec<PrintGhost>);

/// The faces of the prints ghosts were made from, kept while they are shown.
#[derive(Default)]
pub(crate) struct GhostMeshes {
    kept: HashMap<(u64, [u32; 3], u32), Kept>,
    frame: u64,
}

struct Kept {
    placed: Placed,
    used: u64,
}

/// The faces of a copy of a print, with how many of its voxels make a metre
/// and where its model's origin is in them.
#[derive(Clone)]
struct Placed {
    faces: Arc<Vec<GpuGhostFace>>,
    voxels_per_metre: u32,
    origin: Vec3,
}

/// What a frame's ghosts give the GPU: each ghost, then every face.
pub(crate) struct GhostsWritten {
    pub ghosts: Vec<GpuPrintGhost>,
    pub faces: Vec<GpuGhostFace>,
}

impl GhostMeshes {
    /// The ghosts `ghosts` asks for laid out for the GPU, the nearest to
    /// `camera` first; none where none is asked for.
    pub(crate) fn gather(&mut self, ghosts: &[PrintGhost], camera: Vec3) -> Option<GhostsWritten> {
        self.frame += 1;
        let mut shown: Vec<&PrintGhost> = ghosts.iter().filter(|ghost| ghost.print.solid > 0).collect();
        shown.sort_by(|a, b| a.at.distance_squared(camera).total_cmp(&b.at.distance_squared(camera)));
        shown.truncate(MAX_PRINT_GHOSTS);
        if shown.is_empty() {
            self.forget_unused();
            return None;
        }
        let mut written = GhostsWritten { ghosts: Vec::new(), faces: Vec::new() };
        for ghost in shown {
            let room = MAX_GHOST_FACES - written.faces.len();
            let Some(placed) = self.faces_of(&ghost.print, room) else { continue };
            let first = written.faces.len() as u32;
            written.faces.extend_from_slice(&placed.faces);
            written.ghosts.push(gpu_ghost(ghost, &placed, first));
        }
        self.forget_unused();
        (!written.ghosts.is_empty()).then_some(written)
    }

    /// The faces of `print`, from a copy halved until they are no more
    /// than `room`; none where even its coarsest copy has more.
    fn faces_of(&mut self, print: &Arc<VoxelPrint>, room: usize) -> Option<Placed> {
        let largest = print.size.iter().copied().max().unwrap_or(1);
        let mut asked = 0;
        while largest >> asked > LARGEST_GHOST {
            asked += 1;
        }
        loop {
            let halvings = print.halvings(asked);
            let key = (print.id, print.size, halvings);
            let frame = self.frame;
            let kept = self.kept.entry(key).or_insert_with(|| {
                let copy = print.coarser(halvings);
                let faces = Arc::new(skin(&copy));
                Kept {
                    placed: Placed { faces, voxels_per_metre: copy.voxels_per_metre, origin: copy.origin },
                    used: frame,
                }
            });
            kept.used = frame;
            if kept.placed.faces.len() <= room {
                return Some(kept.placed.clone());
            }
            // Halved as far as it goes: a metre a voxel, or an odd number to a metre.
            if print.halvings(asked + 1) == halvings {
                return None;
            }
            asked += 1;
        }
    }

    /// Lets go of the faces of prints no ghost showed this frame or the last.
    fn forget_unused(&mut self) {
        let frame = self.frame;
        self.kept.retain(|_, kept| kept.used + 1 >= frame);
    }
}

fn gpu_ghost(ghost: &PrintGhost, placed: &Placed, first: u32) -> GpuPrintGhost {
    let look = ghost.look;
    let [r, g, b] = look.tint;
    // From the copy's voxels, counted from its least corner, to the world.
    let to_world = Mat4::from_rotation_translation(ghost.rotation, ghost.at)
        * Mat4::from_scale(Vec3::splat(1.0 / placed.voxels_per_metre.max(1) as f32))
        * Mat4::from_translation(-placed.origin);
    GpuPrintGhost {
        to_world: to_world.to_cols_array_2d(),
        tint: [r, g, b, look.tint_amount.clamp(0.0, 1.0)],
        outline: look.outline.map(|c| c.clamp(0.0, 1.0)),
        opacity: look.opacity.clamp(0.0, 1.0),
        behind: look.behind.clamp(0.0, 1.0),
        outline_width: look.outline_width.clamp(0.0, WIDEST_OUTLINE),
        first_face: first,
        face_count: placed.faces.len() as u32,
        _pad: [0; 3],
    }
}

/// The faces of `print`'s skin: each face of a solid voxel with no solid
/// voxel beside it, those in a plane looking the same way and of one colour
/// merged into rectangles, each as large as it can be along the first of
/// the plane's sides and then along the second.
pub(crate) fn skin(print: &VoxelPrint) -> Vec<GpuGhostFace> {
    let size = print.size.map(|s| s as usize);
    let mut voxels = vec![0u8; size[0] * size[1] * size[2]];
    let index = |c: [usize; 3]| c[0] + size[0] * (c[1] + size[1] * c[2]);
    for z in 0..size[2] {
        for y in 0..size[1] {
            for x in 0..size[0] {
                voxels[index([x, y, z])] = print.get([x as i32, y as i32, z as i32]);
            }
        }
    }
    let at = |c: [i64; 3]| -> u8 {
        if (0..3).any(|a| c[a] < 0 || c[a] >= size[a] as i64) {
            return 0;
        }
        voxels[index(c.map(|v| v as usize))]
    };
    let colour = |voxel: u8| -> u32 {
        let [r, g, b, _] = print.palette.get(usize::from(voxel - 1)).copied().unwrap_or([200, 200, 200, 255]);
        u32::from_le_bytes([r, g, b, 255])
    };
    let mut faces = Vec::new();
    let mut mask = Vec::new();
    for axis in 0..3 {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let (across, down) = (size[u], size[v]);
        for side in [0u32, 1] {
            let toward: i64 = if side == 1 { 1 } else { -1 };
            for slice in 0..size[axis] {
                mask.clear();
                mask.resize(across * down, 0u8);
                let mut any = false;
                for j in 0..down {
                    for i in 0..across {
                        let mut c = [0i64; 3];
                        c[axis] = slice as i64;
                        c[u] = i as i64;
                        c[v] = j as i64;
                        let voxel = at(c);
                        if voxel == 0 {
                            continue;
                        }
                        c[axis] += toward;
                        if at(c) == 0 {
                            mask[i + across * j] = voxel;
                            any = true;
                        }
                    }
                }
                if !any {
                    continue;
                }
                // The plane the faces lie in: the voxel's far side looking up the axis, its near side looking down.
                let plane = slice as u32 + side;
                for j in 0..down {
                    let mut i = 0;
                    while i < across {
                        let voxel = mask[i + across * j];
                        if voxel == 0 {
                            i += 1;
                            continue;
                        }
                        let mut wide = 1;
                        while i + wide < across && mask[i + wide + across * j] == voxel {
                            wide += 1;
                        }
                        let mut tall = 1;
                        'grow: while j + tall < down {
                            for k in 0..wide {
                                if mask[i + k + across * (j + tall)] != voxel {
                                    break 'grow;
                                }
                            }
                            tall += 1;
                        }
                        for row in j..j + tall {
                            mask[i + across * row..i + wide + across * row].fill(0);
                        }
                        let mut corner = [0u32; 3];
                        corner[axis] = plane;
                        corner[u] = i as u32;
                        corner[v] = j as u32;
                        faces.push(GpuGhostFace {
                            corner_xy: corner[0] | corner[1] << 16,
                            corner_z_way: corner[2] | (axis as u32 * 2 + side) << 16,
                            size: wide as u32 | (tall as u32) << 16,
                            colour: colour(voxel),
                        });
                        i += wide;
                    }
                }
            }
        }
    }
    faces
}

/// The images the ghosts are drawn with, made the first frame a view shows one.
pub(crate) struct GhostImages {
    depth: ImageId,
    ids: ImageId,
}

impl GhostImages {
    /// Images the size of `extent`, the whole output a view is drawn into.
    pub(crate) fn new(
        fg: &mut FrameGraph<'_>,
        gpu: &Gpu,
        bindless: &mut Bindless,
        extent: vk::Extent2D,
    ) -> anyhow::Result<Self> {
        // Every image the frame graph keeps is registered for sampling.
        let depth_usage = vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED;
        let depth = ImageDesc::new(extent.width, extent.height, DEPTH_FORMAT, depth_usage);
        let ids_usage = vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED;
        let ids = ImageDesc::new(extent.width, extent.height, GHOST_ID_FORMAT, ids_usage);
        Ok(Self {
            depth: fg.create_image(gpu, bindless, "print ghost depth", depth)?,
            ids: fg.create_image(gpu, bindless, "print ghost ids", ids)?,
        })
    }
}

/// The pipelines the ghosts are drawn with.
#[derive(Clone, Copy)]
pub(crate) struct GhostPipelines {
    pub depth: vk::Pipeline,
    pub faces: vk::Pipeline,
    pub outlines: vk::Pipeline,
}

/// Adds the passes that draw `ghosts` onto `view` of `output`, the
/// scene's depth in `depth`.
pub(crate) fn record(
    fg: &mut FrameGraph<'_>,
    (pipelines, push): (GhostPipelines, Push),
    (images, ghosts): (GhostImages, &[GpuPrintGhost]),
    (output, view): (ImageId, vk::Rect2D),
    depth: ImageId,
) {
    let (ghost_depth, ids) = (images.depth, images.ids);
    let counts: Vec<u32> = ghosts.iter().map(|ghost| ghost.face_count).collect();
    // A pixel looks as far as the widest outline and one more, for its soft edge.
    let widest = ghosts
        .iter()
        .map(|ghost| ghost.outline_width * f32::from(u8::from(ghost.outline[3] > 0.0)))
        .fold(0.0, f32::max);
    let reach = if widest > 0.0 { widest.ceil() as u32 + 1 } else { 0 };
    let size = fg.image_desc(ids);
    let offset = [view.offset.x as u32, view.offset.y as u32];
    // Each draw's ghost goes in the last of the textures it pushes.
    let scene_depth = fg.texture(depth).0;
    let ids_texture = fg.texture(ids).0;
    let draws = counts.clone();
    let images_depth = [(ghost_depth, ImageAccess::DepthAttachment), (ids, ImageAccess::ColorAttachment)];
    fg.add_pass("Print ghost depth", &images_depth, &[], move |ctx| {
        let layout = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;
        let clear = vk::ClearValue { color: vk::ClearColorValue { float32: [0.0; 4] } };
        let color = [attachment(ctx.view(ids), layout, Some(clear))];
        let target =
            attachment(ctx.view(ghost_depth), vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL, Some(clear_depth(0.0)));
        begin_rendering_rect(ctx, view, &color, Some(&target));
        bind(ctx, pipelines.depth, vk::PipelineBindPoint::GRAPHICS, &push);
        draw_each(ctx, &push, &draws, [0, offset[0], offset[1]]);
        unsafe { ctx.gpu.device.cmd_end_rendering(ctx.cmd) };
    });
    let draws = counts;
    let images_faces =
        [(output, ImageAccess::ColorAttachment), (ghost_depth, ImageAccess::DepthRead), (depth, ImageAccess::Sampled)];
    fg.add_pass("Print ghosts", &images_faces, &[], move |ctx| {
        let color = [attachment(ctx.view(output), vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL, None)];
        let target = vk::RenderingAttachmentInfo::default()
            .image_view(ctx.view(ghost_depth))
            .image_layout(vk::ImageLayout::DEPTH_READ_ONLY_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::LOAD)
            .store_op(vk::AttachmentStoreOp::NONE);
        begin_rendering_rect(ctx, view, &color, Some(&target));
        bind(ctx, pipelines.faces, vk::PipelineBindPoint::GRAPHICS, &push);
        draw_each(ctx, &push, &draws, [scene_depth, offset[0], offset[1]]);
        unsafe { ctx.gpu.device.cmd_end_rendering(ctx.cmd) };
    });
    if reach == 0 {
        return;
    }
    let images_outlines = [(output, ImageAccess::ColorAttachment), (ids, ImageAccess::Sampled)];
    let push = Push { textures: [ids_texture, size.width, size.height, reach], ..push };
    fg.add_pass("Print ghost outlines", &images_outlines, &[], move |ctx| {
        let color = [attachment(ctx.view(output), vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL, None)];
        begin_rendering_rect(ctx, view, &color, None);
        bind(ctx, pipelines.outlines, vk::PipelineBindPoint::GRAPHICS, &push);
        unsafe { ctx.gpu.device.cmd_draw(ctx.cmd, 3, 1, 0, 0) };
        unsafe { ctx.gpu.device.cmd_end_rendering(ctx.cmd) };
    });
}

/// Draws each ghost's faces, six corners a face, its number pushed with
/// `textures`' first three.
fn draw_each(ctx: &crate::graph::PassContext, push: &Push, counts: &[u32], textures: [u32; 3]) {
    for (ghost, &count) in counts.iter().enumerate() {
        if count == 0 {
            continue;
        }
        let push = Push { textures: [textures[0], textures[1], textures[2], ghost as u32], ..*push };
        ctx.bindless.push(ctx.gpu, ctx.cmd, &push);
        unsafe { ctx.gpu.device.cmd_draw(ctx.cmd, count * 6, 1, 0, 0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VoxelPrintSettings;

    fn print_of(size: [u32; 3], solid: impl Fn([u32; 3]) -> u8) -> VoxelPrint {
        let palette = vec![[200, 40, 40, 255], [40, 200, 40, 255]];
        VoxelPrint::from_voxels(size, 16, Vec3::ZERO, palette, VoxelPrintSettings::default(), solid)
    }

    #[test]
    fn a_box_of_one_colour_is_six_faces() {
        let faces = skin(&print_of([4, 3, 2], |_| 1));
        assert_eq!(faces.len(), 6);
        // Each face covers its side whole: 3 × 2, 2 × 4 and 4 × 3 voxels.
        let mut areas: Vec<u32> = faces.iter().map(|f| (f.size & 0xFFFF) * (f.size >> 16)).collect();
        areas.sort();
        assert_eq!(areas, vec![6, 6, 8, 8, 12, 12]);
    }

    #[test]
    fn colours_and_hollows_are_kept_apart() {
        // Two colours side by side along X: each side looking along Y or Z is two faces, and the colours meet
        // inside, where no face is.
        let faces = skin(&print_of([2, 1, 1], |c| if c[0] == 0 { 1 } else { 2 }));
        assert_eq!(faces.len(), 10);
        // An L of three voxels: its skin is as many faces as its outline needs, none inside.
        let l = skin(&print_of([2, 2, 1], |c| u8::from(!(c[0] == 1 && c[1] == 1))));
        let area: u32 = l.iter().map(|f| (f.size & 0xFFFF) * (f.size >> 16)).sum();
        assert_eq!(area, 3 * 6 - 2 * 2, "three cubes' faces less the two pairs that touch");
    }

    #[test]
    fn a_print_too_large_for_the_room_is_drawn_halved() {
        let print = Arc::new(print_of([16, 16, 16], |c| u8::from((c[0] + c[1] + c[2]) % 2 == 0)));
        let mut meshes = GhostMeshes::default();
        let ghost =
            PrintGhost { print: print.clone(), at: Vec3::ZERO, rotation: Quat::IDENTITY, look: Default::default() };
        let whole = meshes.gather(std::slice::from_ref(&ghost), Vec3::ZERO).unwrap();
        let halved = meshes.faces_of(&print, whole.faces.len() / 4).unwrap();
        assert_eq!(halved.voxels_per_metre, 8, "half as many voxels a metre");
        assert_eq!(meshes.kept.len(), 2, "the whole and the half kept while shown");
        assert_eq!(whole.ghosts[0].face_count as usize, whole.faces.len());
    }

    #[test]
    fn faces_not_shown_are_let_go() {
        let print = Arc::new(print_of([2, 2, 2], |_| 1));
        let mut meshes = GhostMeshes::default();
        let ghost = PrintGhost { print, at: Vec3::ZERO, rotation: Quat::IDENTITY, look: Default::default() };
        assert!(meshes.gather(std::slice::from_ref(&ghost), Vec3::ZERO).is_some());
        assert_eq!(meshes.kept.len(), 1);
        assert!(meshes.gather(&[], Vec3::ZERO).is_none());
        assert!(meshes.gather(&[], Vec3::ZERO).is_none());
        assert!(meshes.kept.is_empty());
    }
}
