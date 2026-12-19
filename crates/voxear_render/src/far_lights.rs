//! Far lights: every lamp, lit window and torch keeps a small glowing point
//! once it is too far off to light anything round it, so a town at night
//! reads from kilometres away. Each is drawn after the fog as a few pixels
//! of light added over the scene (`shaders/far_lights.slang`): as bright as
//! the light's own colour and intensity make it at that distance, faded in
//! past its range, dimmed by the air between (the sky's aerial perspective
//! and the fog), and hidden behind what stands in front of it.
//!
//! On for every light unless its `far_glow` is off; [`FarLights`] turns
//! them all off or sets how far, how bright and how wide they are drawn.

use voxear_core::math::Vec3;
use voxear_rhi::vk;

use crate::{
    gpu::{GpuFarLight, GpuLight, LIGHT_DISC, LIGHT_RECTANGLE, LIGHT_SPOT, NO_TEXTURE, Push},
    graph::{FrameGraph, ImageAccess, ImageId},
    passes::{attachment, begin_rendering, bind},
    pipelines::Pipelines,
};

/// The most far lights a view draws in a frame; the nearest are kept.
pub const MAX_FAR_LIGHTS: usize = 16384;

/// How the far lights are drawn, for the whole project: a world resource
/// that Project Settings' `[far_lights]` puts in place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FarLights {
    /// Whether any light glows far off.
    pub enabled: bool,
    /// How bright the points are, times what the light would give: 1 as
    /// bright as the light itself, more to make far towns read better than
    /// they would.
    pub strength: f32,
    /// How wide each point is drawn, in pixels across at 1080 rows; it is
    /// as wide whatever the distance, and only its light grows less.
    pub size: f32,
    /// How far off a light still glows, in metres; past it nothing is
    /// drawn, and it fades out over the last fifth.
    pub distance: f32,
}

impl Default for FarLights {
    fn default() -> Self {
        Self { enabled: true, strength: 1.0, size: 2.0, distance: 20_000.0 }
    }
}

/// Where a light's point fades in, as shares of its range: from its range,
/// within which it lights what is round it, and a lamp lighting a room or a
/// light hidden to fill the shade shows no point, to twice as far.
const FADE_IN: (f32, f32) = (1.0, 2.0);

/// How much of a far light shows at `distance` from the camera, for its
/// `range`, as `settings` draw them: nothing within its range, all of it
/// from twice as far, fading out over the last fifth of the
/// settings' distance.
pub fn shown(distance: f32, range: f32, settings: &FarLights) -> f32 {
    let range = range.max(0.0);
    let near = smoothstep(range * FADE_IN.0, range * FADE_IN.1, distance);
    let far = 1.0 - smoothstep(settings.distance * 0.8, settings.distance, distance);
    near * far
}

/// `GpuFarLight::one_way` for a spot light, seen a tenth as bright from behind.
pub const ONE_WAY_SPOT: u32 = 1;
/// `GpuFarLight::one_way` for a rectangle or a disc, seen only from in front.
pub const ONE_WAY_PANEL: u32 = 2;

/// A far light for a local light as the shaders shade it, `None` where it
/// gives no light. Its colour is the light's radiance; `size` is filled in
/// for the view by [`for_view`].
pub fn far_light(light: &GpuLight) -> Option<GpuFarLight> {
    let color = Vec3::from(light.color);
    if color.max_element() <= 0.0 {
        return None;
    }
    // Spot lights shine one way, their lamp still seen dimly from behind; a rectangle or a disc only from in
    // front; the rest all round.
    let one_way = match light.kind {
        LIGHT_SPOT => ONE_WAY_SPOT,
        LIGHT_RECTANGLE | LIGHT_DISC => ONE_WAY_PANEL,
        _ => 0,
    };
    Some(GpuFarLight {
        position: light.position,
        range: light.range,
        color: light.color,
        one_way,
        direction: light.direction,
        size: 0.0,
    })
}

/// A glowing point of no light's own, as a world of blocks' lamps give:
/// light of `color`, as bright as a point light of it would be, all round.
pub fn glow(position: Vec3, color: Vec3, range: f32) -> GpuFarLight {
    GpuFarLight {
        position: position.into(),
        range,
        color: color.into(),
        one_way: 0,
        direction: [0.0, 1.0, 0.0],
        size: 0.0,
    }
}

/// How bright a world of blocks' glowing block is as a point far off,
/// times its world's glow colour and its light over 15, for a block a metre
/// across: about as bright as a lamp lighting as far as its light reaches.
const BLOCK_GLOW: f32 = 4.0;

/// The glowing blocks of every world of blocks as far lights: those of its
/// own chunks and of its coarser rings past them, each cube of them that
/// any gives light in its brightest block's place (see
/// `voxear_terrain::blocks::mesh::glows`), as bright as its world's glow
/// colour and their light make it, lighting as far as a block's light
/// reaches. A coarse chunk over the world's own columns is left out, as
/// those columns' own chunks give its blocks' light.
pub fn block_glows(world: &voxear_ecs::World) -> Vec<GpuFarLight> {
    use voxear_scene::{Destroying, Transform, WorldTransform};
    use voxear_terrain::blocks::{BlockWorld, chunk::CHUNK};
    let mut found = Vec::new();
    let worlds = world
        .query_ref::<(voxear_ecs::Entity, &BlockWorld, &Transform, Option<&WorldTransform>)>()
        .without::<Destroying>();
    for (entity, blocks, local, placed) in worlds {
        let Some(look) = world.get::<crate::BlockLook>(entity) else { continue };
        let color = look.light.glow;
        if color.max_element() <= 0.0 {
            continue;
        }
        let corner = placed.map_or(local.position, |placed| placed.0.w_axis.truncate());
        let size = blocks.block_size;
        let range = 15.0 * size;
        let near = blocks.meshes.iter().map(|(key, mesh)| (0u32, *key, mesh));
        let far = blocks.far.iter().map(|(key, mesh)| (key[0].clamp(0, 16) as u32, [key[1], key[2], key[3]], mesh));
        for (level, key, mesh) in near.chain(far) {
            if mesh.glows.is_empty() {
                continue;
            }
            if level > 0 && blocks.columns.as_ref().is_some_and(|own| own.contains(&[key[0] << level, key[2] << level]))
            {
                continue;
            }
            let block = size * (1u32 << level) as f32;
            let chunk = Vec3::new(key[0] as f32, key[1] as f32, key[2] as f32) * (CHUNK as f32 * block);
            for &[x, y, z, light] in &mesh.glows {
                let at = corner + chunk + (Vec3::new(f32::from(x), f32::from(y), f32::from(z)) + 0.5) * block;
                let bright = color * (f32::from(light) / 15.0 * BLOCK_GLOW * block * block);
                found.push(glow(at, bright, range));
            }
        }
    }
    found
}

/// The far lights a view at `camera` draws, from `found`: those it shows
/// any of, faded and as strong as `settings` say, the nearest
/// `MAX_FAR_LIGHTS`, each as wide as `settings.size`. Nothing when they
/// are off.
pub fn for_view(mut found: Vec<GpuFarLight>, camera: Vec3, settings: &FarLights) -> Vec<GpuFarLight> {
    if !settings.enabled || settings.strength <= 0.0 || settings.size <= 0.0 {
        return Vec::new();
    }
    let mut kept: Vec<(f32, GpuFarLight)> = found
        .drain(..)
        .filter_map(|mut light| {
            let distance = Vec3::from(light.position).distance(camera);
            let shows = shown(distance, light.range, settings) * settings.strength;
            if shows <= 0.0 {
                return None;
            }
            light.color = (Vec3::from(light.color) * shows).into();
            light.size = settings.size;
            Some((distance, light))
        })
        .collect();
    if kept.len() > MAX_FAR_LIGHTS {
        kept.select_nth_unstable_by(MAX_FAR_LIGHTS, |a, b| a.0.total_cmp(&b.0));
        kept.truncate(MAX_FAR_LIGHTS);
    }
    kept.into_iter().map(|(_, light)| light).collect()
}

/// What the far lights' pass draws over: `count` lights, the scene's
/// `depth` they hide behind, the fog's volume when it has one, and the
/// atmosphere's tables, which dim them as they dim what is that far off.
#[derive(Clone, Debug)]
pub struct Draw {
    pub count: u32,
    pub tables: Vec<ImageId>,
}

/// **Far lights**: each of `draw.count` lights added over `hdr` as a small
/// glowing point, after the fog and before the smoke and the particles.
pub(crate) fn record(
    fg: &mut FrameGraph<'_>,
    (pipelines, push): (Pipelines, Push),
    draw: &Draw,
    (hdr, depth, fog): (ImageId, ImageId, Option<ImageId>),
    extent: vk::Extent2D,
) {
    if draw.count == 0 {
        return;
    }
    let mut images = vec![(hdr, ImageAccess::ColorAttachment), (depth, ImageAccess::Sampled)];
    images.extend(fog.map(|fog| (fog, ImageAccess::Sampled)));
    images.extend(draw.tables.iter().map(|&table| (table, ImageAccess::Sampled)));
    let fog = fog.map_or(NO_TEXTURE, |fog| fg.texture(fog).0);
    let push = Push { textures: [fg.texture(depth).0, fog, 0, 0], max_draws: draw.count, ..push };
    let count = draw.count;
    fg.add_pass("Far lights", &images, &[], move |ctx| {
        let color = [attachment(ctx.view(hdr), vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL, None)];
        begin_rendering(ctx, extent, &color, None);
        bind(ctx, pipelines.far_lights, vk::PipelineBindPoint::GRAPHICS, &push);
        unsafe {
            ctx.gpu.device.cmd_draw(ctx.cmd, 6, count, 0, 0);
            ctx.gpu.device.cmd_end_rendering(ctx.cmd);
        }
    });
}

fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    if to <= from {
        return if x >= to { 1.0 } else { 0.0 };
    }
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lamp(at: Vec3, range: f32) -> GpuFarLight {
        glow(at, Vec3::new(4.0, 3.0, 1.0), range)
    }

    #[test]
    fn a_light_glows_only_past_where_it_lights_and_within_the_distance() {
        let settings = FarLights::default();
        assert_eq!(shown(4.0, 10.0, &settings), 0.0, "near, what it lights shows it");
        assert_eq!(shown(10.0, 10.0, &settings), 0.0, "none within its range");
        assert!(shown(15.0, 10.0, &settings) > 0.0 && shown(15.0, 10.0, &settings) < 1.0, "fading in past it");
        assert_eq!(shown(500.0, 10.0, &settings), 1.0);
        assert!(shown(18_000.0, 10.0, &settings) < 1.0, "fading out near the distance");
        assert_eq!(shown(25_000.0, 10.0, &settings), 0.0);
    }

    #[test]
    fn a_view_keeps_the_nearest_lights_faded_and_sized_and_none_when_off() {
        let settings = FarLights { strength: 2.0, size: 3.0, ..FarLights::default() };
        let lights = vec![lamp(Vec3::new(1_000.0, 0.0, 0.0), 10.0), lamp(Vec3::new(2.0, 0.0, 0.0), 10.0)];
        let kept = for_view(lights.clone(), Vec3::ZERO, &settings);
        assert_eq!(kept.len(), 1, "the near one lights its own surroundings");
        assert_eq!(kept[0].color, [8.0, 6.0, 2.0]);
        assert_eq!(kept[0].size, 3.0);
        let off = FarLights { enabled: false, ..settings };
        assert!(for_view(lights, Vec3::ZERO, &off).is_empty());
        let many = (0..MAX_FAR_LIGHTS + 10).map(|at| lamp(Vec3::new(100.0 + at as f32, 0.0, 0.0), 10.0)).collect();
        let kept = for_view(many, Vec3::ZERO, &settings);
        assert_eq!(kept.len(), MAX_FAR_LIGHTS);
        assert!(kept.iter().all(|light| light.position[0] < 100.0 + MAX_FAR_LIGHTS as f32), "the farthest go");
    }

    #[test]
    fn a_dark_light_has_no_far_light_and_spot_and_area_lights_shine_one_way() {
        let light = GpuLight { color: [1.0, 1.0, 1.0], kind: LIGHT_SPOT, ..GpuLight::default() };
        assert_eq!(far_light(&light).unwrap().one_way, ONE_WAY_SPOT);
        let panel = GpuLight { kind: LIGHT_RECTANGLE, ..light };
        assert_eq!(far_light(&panel).unwrap().one_way, ONE_WAY_PANEL);
        assert_eq!(far_light(&GpuLight { color: [1.0; 3], ..GpuLight::default() }).unwrap().one_way, 0);
        assert!(far_light(&GpuLight::default()).is_none());
    }
}
