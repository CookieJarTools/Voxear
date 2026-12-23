//! Rendering components on Objs, and extraction of what to draw from the
//! world each frame.

use voxear_core::math::{Mat3, Mat4, Quat, Vec3, Vec4};
use voxear_ecs::{Component, Entity, World};
use voxear_rhi::TextureId;
use voxear_scene::{Destroying, Hidden, Parent, Switch, Switched, Transform, WorldTransform};

use crate::{
    assets::{MaterialHandle, MeshHandle},
    lod_group::{LodCamera, LodChoices},
    gpu::{
        CLUSTER_FAR, CLUSTER_GRID, DEBUG_VIEW_AMBIENT_OCCLUSION, DEBUG_VIEW_GLOBAL_ILLUMINATION, DEBUG_VIEW_NONE, GpuFrame,
        GpuInstance, GpuLight, GpuLighting, LIGHT_DISC, LIGHT_POINT, LIGHT_RECTANGLE, LIGHT_SPOT, LIGHT_TUBE,
        LOCAL_SHADOW_LIGHTS, MAX_CLUSTER_LIGHTS, NO_SHADOW, NO_TEXTURE, SKY_ATMOSPHERE, SKY_GRADIENT, cols, vec3,
    },
    post::{AmbientOcclusion, AntiAliasingMode, GlobalIllumination, PostProcess, taa_jitter},
    shadows::{self, CASCADES},
};

/// Renders the scene from this Obj, looking along its +Z like Unity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// With a perspective projection, how much it sees up and down.
    pub fov_y_degrees: f32,
    pub near: f32,
    pub exposure: f32,
    /// Perspective, further off smaller, or orthographic, every ray
    /// parallel (see `lens`).
    pub projection: crate::Projection,
    /// With an orthographic projection, half the height it sees, in metres.
    pub size: f32,
    /// Which way `fov_y_degrees` is measured: up and down, or across.
    pub fov_axis: crate::FovAxis,
    /// A physical camera's lens and sensor, which then make its field of
    /// view, and its lens shift (see `camera`).
    pub physical: Option<crate::PhysicalLens>,
    /// How far it sees, in metres; none for as far as there is anything.
    pub far: Option<f32>,
    /// Where on the screen it draws: left, bottom, width and height, as
    /// shares of the screen from 0 to 1.
    pub viewport: [f32; 4],
    /// Which camera draws first: the lowest first, the highest on top.
    pub priority: i32,
    /// The layers whose Objs it sees, a bit each: layer 0 the lowest.
    pub layers: u32,
    /// The display it draws to, or a picture of its own.
    pub target: crate::CameraTarget,
    /// What fills where it sees nothing.
    pub background: crate::Background,
    /// Its own post-processing, anti-aliasing, HDR and occlusion culling.
    pub finish: crate::CameraFinish,
    /// A projection of its own in place of the one its settings make, for
    /// effects that need one; reverse depth, as `lens` makes them.
    pub custom_projection: Option<Mat4>,
    /// A plane in the world, `dot(n, p) + d >= 0` kept, nearer than which
    /// nothing is drawn: an oblique near plane, as a mirror's or water's
    /// reflection needs.
    pub clip_plane: Option<[f32; 4]>,
}
impl Component for Camera {}

impl Default for Camera {
    fn default() -> Self {
        Self {
            fov_y_degrees: 60.0,
            near: 0.1,
            exposure: 1.0,
            projection: crate::Projection::Perspective,
            size: 5.0,
            fov_axis: crate::FovAxis::Vertical,
            physical: None,
            far: None,
            viewport: [0.0, 0.0, 1.0, 1.0],
            priority: 0,
            layers: crate::camera::EVERY_LAYER,
            target: crate::CameraTarget::Display { display: 0 },
            background: crate::Background::Sky,
            finish: crate::CameraFinish::default(),
            custom_projection: None,
            clip_plane: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightKind {
    /// Shines along the Obj's +Z, like a sun.
    Directional,
    Point,
    /// Shines along the Obj's +Z.
    Spot,
    /// A rectangle that shines from its face along the Obj's +Z, as a window
    /// or a panel light does: `width` along +X and `height` along +Y.
    Rectangle,
    /// A disc of `radius` that shines from its face along the Obj's +Z.
    Disc,
    /// A glowing capsule, as a fluorescent tube is: `length` along the Obj's
    /// +X, and `radius` round it.
    Tube,
}

impl LightKind {
    /// Whether it shines from a shape rather than a point.
    pub fn has_shape(self) -> bool {
        matches!(self, Self::Rectangle | Self::Disc | Self::Tube)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub kind: LightKind,
    /// Linear. With a `temperature`, a filter over the colour of that
    /// temperature: white leaves it as it is.
    pub color: Vec3,
    /// The colour of a light this hot, in kelvin, as Unity's Filter and
    /// Temperature: 1900 a candle, 2700 a household bulb, 4000 moonlight's
    /// look, 5500 the midday sun, 6500 daylight, 10000 a clear blue sky.
    /// Its brightness stays the same as it changes. `None` lights in `color`
    /// alone.
    pub temperature: Option<f32>,
    /// For a shape, what a point light of this intensity would give straight
    /// ahead of it from far away, so changing its size does not change how
    /// much light it gives.
    pub intensity: f32,
    /// How far it reaches, from the nearest point of its shape.
    pub range: f32,
    pub spot_inner_degrees: f32,
    pub spot_outer_degrees: f32,
    /// A rectangle's size, in metres.
    pub width: f32,
    pub height: f32,
    /// A disc's or a tube's radius, in metres; for a point or spot light,
    /// its bulb's or flame's, which softens its shadow (see `soft_shadows`),
    /// 0 by default for hard edges.
    pub radius: f32,
    /// A tube's length, end to end, in metres.
    pub length: f32,
    /// A picture the light shines through, as Unity's cookies: projected
    /// over a spot light's cone, or tiled over the world by a directional
    /// light every `cookie_size` metres. Its colours tint the light.
    pub cookie: Option<TextureId>,
    pub cookie_size: f32,
    /// How wide across, in degrees, the sun's disc looks from what it
    /// shines on, which softens its shadow's edges the farther they fall
    /// from what casts them; 0 for hard edges. The sun is about half a
    /// degree. A rectangle, disc or tube softens its shadow by its own size
    /// (see `soft_shadows`).
    pub softness: f32,
    /// Whether a local light's shadow softens as wide as the light is: a
    /// rectangle, disc or tube by its shape, a point or spot light by its
    /// `radius`; from hard where things touch to softer the farther it falls
    /// from them, and along a tube or a long rectangle more than across it.
    /// On by default. Off, its edges are hard, and cost less to shade.
    pub soft_shadows: bool,
    /// Whether a point, spot, area or tube light casts shadows, as Unity's
    /// Shadow Type; on by default. Each that does draws what is round it
    /// again (six times over for any but a spot light), so the nearest
    /// `LOCAL_SHADOW_LIGHTS` to the camera cast them in a frame. The sun
    /// always casts its own.
    pub shadows: bool,
    /// Linear: the colour the sun's shadows take, as a share of its light,
    /// as light through a canopy or off warm ground fills them; black, the
    /// default, leaves them as they are.
    pub shadow_tint: Vec3,
    /// An IES profile (see `Renderer::add_light_profile`): how bright a real
    /// fitting is in each direction, for a point or spot light.
    pub profile: Option<TextureId>,
    /// What a directional light is in the sky: the sun, or the moon, which
    /// the sky draws as its disc, and under which the sky is a night sky.
    pub body: SkyBody,
    /// What of it a lighting bake keeps (see `lightmaps`): nothing, its
    /// bounce, or its bounce and its direct light on lightmapped surfaces.
    pub mode: crate::LightMode,
    /// Whether a point, spot, area or tube light glows as a small point
    /// once it is too far off to light anything round it, so a town's
    /// lamps read from far away (see `far_lights`); on by default.
    pub far_glow: bool,
}

/// What a directional light shows as in the sky.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SkyBody {
    /// Daylight: the sun's disc, and the sky lit as by day.
    #[default]
    Sun,
    /// Moonlight: the moon's disc, and the sky as dark as at night, so the
    /// stars show, however bright the light is made to show the scene.
    Moon,
}
impl Component for Light {}

impl Light {
    /// The colour it lights in, linear: its colour, filtering its
    /// temperature's when it has one.
    pub fn light_color(&self) -> Vec3 {
        self.temperature.map_or(self.color, |kelvin| self.color * temperature_color(kelvin))
    }

    pub fn directional(color: Vec3, intensity: f32) -> Self {
        Self { kind: LightKind::Directional, ..Self::shaped(color, intensity, 0.0) }
    }

    pub fn point(color: Vec3, intensity: f32, range: f32) -> Self {
        Self::shaped(color, intensity, range)
    }

    pub fn spot(color: Vec3, intensity: f32, range: f32, inner_degrees: f32, outer_degrees: f32) -> Self {
        Self {
            kind: LightKind::Spot,
            spot_inner_degrees: inner_degrees,
            spot_outer_degrees: outer_degrees,
            ..Self::shaped(color, intensity, range)
        }
    }

    pub fn rectangle(color: Vec3, intensity: f32, range: f32, width: f32, height: f32) -> Self {
        Self { kind: LightKind::Rectangle, width, height, ..Self::shaped(color, intensity, range) }
    }

    pub fn disc(color: Vec3, intensity: f32, range: f32, radius: f32) -> Self {
        Self { kind: LightKind::Disc, radius, ..Self::shaped(color, intensity, range) }
    }

    pub fn tube(color: Vec3, intensity: f32, range: f32, length: f32, radius: f32) -> Self {
        Self { kind: LightKind::Tube, length, radius, ..Self::shaped(color, intensity, range) }
    }

    /// A point light with every other setting at nothing, to build the
    /// others from.
    fn shaped(color: Vec3, intensity: f32, range: f32) -> Self {
        Self {
            kind: LightKind::Point,
            color,
            temperature: None,
            intensity,
            range,
            spot_inner_degrees: 0.0,
            spot_outer_degrees: 0.0,
            width: 0.0,
            height: 0.0,
            radius: 0.0,
            length: 0.0,
            cookie: None,
            cookie_size: 10.0,
            softness: 0.5,
            soft_shadows: true,
            shadows: true,
            shadow_tint: Vec3::ZERO,
            profile: None,
            body: SkyBody::Sun,
            mode: crate::LightMode::Mixed,
            far_glow: true,
        }
    }
}

/// The linear colour of a black body at `kelvin`, as lights of that
/// temperature shine, scaled to a luminance of 1 so only its colour
/// changes: orange at 1900, about white at 6500, blue past it. From Kim et
/// al.'s fit of the Planckian locus, held to 1667 to 25000 kelvin.
pub fn temperature_color(kelvin: f32) -> Vec3 {
    let t = f64::from(kelvin.clamp(1667.0, 25000.0));
    let (t2, t3) = (t * t, t * t * t);
    let x = match t {
        t if t <= 4000.0 => -0.2661239e9 / t3 - 0.2343589e6 / t2 + 0.8776956e3 / t + 0.179910,
        _ => -3.0258469e9 / t3 + 2.1070379e6 / t2 + 0.2226347e3 / t + 0.240390,
    };
    let (x2, x3) = (x * x, x * x * x);
    let y = match t {
        t if t <= 2222.0 => -1.1063814 * x3 - 1.34811020 * x2 + 2.18555832 * x - 0.20219683,
        t if t <= 4000.0 => -0.9549476 * x3 - 1.37418593 * x2 + 2.09137015 * x - 0.16748867,
        _ => 3.0817580 * x3 - 5.87338670 * x2 + 3.75112997 * x - 0.37001483,
    };
    // CIE XYZ at a luminance of 1, into linear sRGB.
    let (big_x, big_z) = (x / y, (1.0 - x - y) / y);
    let r = 3.2406 * big_x - 1.5372 - 0.4986 * big_z;
    let g = -0.9689 * big_x + 1.8758 + 0.0415 * big_z;
    let b = 0.0557 * big_x - 0.2040 + 1.0570 * big_z;
    Vec3::new(r as f32, g as f32, b as f32).max(Vec3::ZERO)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshRenderer {
    pub mesh: MeshHandle,
    pub material: MaterialHandle,
    /// Shifts which LOD of its mesh is drawn, as Unity's LOD Selection Bias
    /// does: 1 allows twice the error, so simpler LODs come sooner, and -1
    /// half, so they come later. 0 draws them as the engine picks.
    pub lod_bias: f32,
    /// A LOD of its mesh drawn at every distance, as Unity's Forced LOD.
    pub forced_lod: Option<u8>,
    /// Where each LOD of its mesh ends, as a LOD Group's levels do: the
    /// share of the screen's height, from 0 to 1, each shows down to, the
    /// next showing below it. `None` leaves it to the engine, which switches
    /// by how much detail would show (and `lod_bias`).
    pub lod_transitions: Option<[f32; MAX_TRANSITIONS]>,
    /// Four numbers of this Obj's own that its material's custom shader
    /// reads, as a Model Renderer's (`ModelRenderer::custom`). 0 for none.
    pub custom: [f32; 4],
}
impl Component for MeshRenderer {}

/// How many LODs a renderer can say the end of: every one but the last.
pub const MAX_TRANSITIONS: usize = crate::lod::MAX_LODS - 1;

impl MeshRenderer {
    /// A mesh drawn with a material, its LODs picked by distance.
    pub fn new(mesh: MeshHandle, material: MaterialHandle) -> Self {
        Self { mesh, material, lod_bias: 0.0, forced_lod: None, lod_transitions: None, custom: [0.0; 4] }
    }

    /// Its LOD settings as the GPU reads them: flags with the forced LOD in,
    /// the bias, and where each LOD ends when it says.
    pub(crate) fn lod_bits(&self) -> (u32, f32, [[f32; 4]; 2]) {
        let forced = self.forced_lod.map_or(0, |lod| u32::from(lod) + 1) << crate::gpu::INSTANCE_LOD_SHIFT;
        let Some(ends) = self.lod_transitions else { return (forced, self.lod_bias, [[0.0; 4]; 2]) };
        let mut screen = [[0.0; 4]; 2];
        for (at, end) in ends.into_iter().enumerate() {
            screen[at / 4][at % 4] = end;
        }
        (forced | crate::gpu::INSTANCE_LOD_SCREEN, self.lod_bias, screen)
    }
}

/// Everything the GPU needs for one view of the world.
pub struct ExtractedFrame {
    pub frame: GpuFrame,
    /// The sun shines through the canopy cookie, its look's, whose picture
    /// the renderer has.
    pub canopy_cookie: bool,
    /// The light the GI's probes gather, to tell when it jumps.
    pub light_key: crate::ddgi::LightKey,
    /// The camera's vertical field of view, in radians, for an upscaler.
    pub fov_y: f32,
    /// How the view is drawn in pixels and enlarged, when it is (see
    /// `pixels`).
    pub pixels: Option<crate::pixels::PixelGrid>,
    /// The camera's background of one colour, linear, where it sees nothing
    /// (see `camera::Background`).
    pub background: Option<[f32; 3]>,
    /// The camera's light cut at white: a camera without HDR.
    pub cut_at_white: bool,
    /// Whether what is hidden behind nearer things is culled.
    pub occlusion_culling: bool,
    pub instances: Vec<GpuInstance>,
    pub lights: Vec<GpuLight>,
    /// The local lights that glow far off, before the view keeps those it
    /// shows (see `far_lights::for_view`).
    pub far_lights: Vec<crate::gpu::GpuFarLight>,
    /// A directional light exists, so the sun's shadow cascades are needed.
    pub has_sun: bool,
    /// The sky's light's own colour and how strong it is, as its light says, for a shader pack's frame.
    pub sun_own: [f32; 4],
    /// How the sun's shadows are drawn, as the scene's lighting says.
    pub sun_shadows: crate::SunShadows,
    /// A worn shader pack has leaves draw the colour the sun takes through
    /// them into the glass shadow atlas.
    pub leaf_light: bool,
    /// How lamps' shadows are drawn, as the scene's lighting says.
    pub lamp_shadows: crate::LampShadows,
    /// Each slot of the local shadow atlas, in its list's order: its first
    /// view and how many its light takes this frame, none for a slot no
    /// light has (see `shadow_cache`).
    pub local_shadows: Vec<(u32, u32)>,
    /// The local lights that cast shadows this frame, the nearest the camera
    /// first, for the view to give slots of the atlas.
    pub shadow_lights: Vec<crate::shadow_cache::ShadowLight>,
    /// What each instance was made from, for tracking motion between frames.
    pub entities: Vec<Owner>,
    pub post: PostProcess,
    /// The small cubes every world of blocks' faces are drawn as, where a
    /// look pack the player wears says (`WornLook::voxels`).
    pub block_voxels: Option<crate::blocks::BlockVoxels>,
    /// The colour worlds of blocks' water is drawn in, where the pack says
    /// (`WaterLook::block_water`).
    pub block_water: [f32; 4],
    /// The size the scene is drawn at: the view's own, or less when TAA
    /// upscales it (see `AntiAliasing::render_scale`).
    pub render_size: (u32, u32),
    /// The first Ocean, its Obj's height, and its sea now.
    pub ocean: Option<(crate::Ocean, f32, crate::SeaState)>,
    /// The Pools and Dry Areas nearest the camera.
    pub water_bodies: crate::water::WaterBodies,
    /// The Track Makers over a terrain (see `tracks`).
    pub track_makers: Vec<crate::tracks::Maker>,
    /// What stirs the water, each with where its Obj is now (see
    /// `water_trails`).
    pub stirs: Vec<(crate::water_trails::Stir, voxear_core::math::Vec3)>,
    /// Where the world's middle is from the level's, in whole metres (see
    /// `voxear_scene::WorldOrigin`).
    pub origin: voxear_core::math::I64Vec3,
    /// The dimension the view sees: nothing of any other is drawn in it.
    pub dimension: voxear_scene::DimensionId,
    /// Which dimension every Obj is in, as the view was taken.
    pub dimensioned: std::sync::Arc<voxear_scene::Dimensioned>,
}

impl ExtractedFrame {
    /// Whether an Obj is in the dimension the view sees.
    pub fn sees(&self, entity: Entity) -> bool {
        self.dimensioned.of_obj(entity) == self.dimension
    }
}

/// What an instance was made from: its Obj, for a plant of a Foliage its
/// place among the Foliage's plants, and for a part of a Model Renderer
/// which part.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Owner {
    pub entity: Entity,
    pub plant: Option<u32>,
    pub part: Option<u32>,
    /// Drawn again where a Portal its Obj is part-way through takes it
    /// (see `portals::Straddles`): the instance on the far side.
    pub far_side: bool,
}

/// What the game draws of what it may leave out, as its project's modules
/// decide: a world's resource, all of it when there is none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderFeatures {
    /// Foliage's plants.
    pub vegetation: bool,
    /// Oceans, Pools and Streams.
    pub water: bool,
    /// Terrains.
    pub terrain: bool,
}

impl Default for RenderFeatures {
    fn default() -> Self {
        Self { vegetation: true, water: true, terrain: true }
    }
}

/// Per-view settings that are not part of the scene.
#[derive(Clone, Copy, Debug)]
pub struct ViewOptions {
    pub debug_view: u32,
    /// Largest LOD error allowed on screen, in pixels.
    pub lod_threshold: f32,
    /// LOD fades complete in `1 / lod_fade_speed` seconds.
    pub lod_fade_speed: f32,
    /// Replaces the scene's post-processing, e.g. to compare presets.
    pub post_override: Option<PostProcess>,
    /// The Obj whose camera to look through, rather than the first camera
    /// found, as the editor's Scene view does.
    pub camera: Option<voxear_ecs::Entity>,
    /// Whether debug draw's lines from behaviours' gizmos show, as in the
    /// editor's Scene views with their Gizmos button on, but not its Game view.
    pub gizmos: bool,
    /// Whether each draw is culled meshlet by meshlet, against the frustum,
    /// the meshlets' normal cones and the depth pyramid, rather than drawn as
    /// whole LODs. On by default; off, to compare.
    pub meshlet_culling: bool,
    /// Draws the scene at this share of the view's size, whatever its
    /// post-processing says, as `vox render --render-scale` does.
    pub render_scale: Option<f32>,
    /// The most of the view's size the scene is drawn at, whatever else
    /// says, as when the GPU's memory runs short (see `memory_fit`).
    pub most_scale: f32,
    /// The size the scene is drawn at, whatever its post-processing says: a
    /// view through a Portal draws into the picture of the view it is seen
    /// in, at the size that one was drawn at, though the dimension it shows
    /// draws at a scale of its own.
    pub drawn_size: Option<(u32, u32)>,
    /// The upscaler in place of the post-processing's, to compare them.
    pub upscaler: Option<crate::post::Upscaler>,
    /// Whether local lights keep their shadows of what stands still from
    /// frame to frame, drawing only what moves each frame (see
    /// `shadow_cache`). On by default; off, to compare.
    pub local_shadow_cache: bool,
    /// Whether a Foliage's plants are made into instances on the GPU, from
    /// records of them kept there, rather than each frame on the CPU (see
    /// `foliage`). On by default; off, to compare.
    pub plants_on_gpu: bool,
    /// Whether worlds of cubes are lit once a pixel, after a depth pass that
    /// says which face each pixel shows (see `blocks::record_once`), rather
    /// than face by face as they are drawn. On by default; off, to compare.
    pub block_faces_once: bool,
    /// How the sun's shadows are drawn, whatever the scene's lighting says,
    /// as `vox render --sun-shadows` does, to compare.
    pub sun_shadows: Option<crate::SunShadows>,
    /// How lamps' shadows are drawn, whatever the scene's lighting says, as
    /// `vox render --lamp-shadows` does, to compare.
    pub lamp_shadows: Option<crate::LampShadows>,
    /// The Obj whose camera this view culls and picks LODs from, in place of
    /// its own: what that camera leaves out, by its frustum, its draw
    /// distances, its LODs and, while a view draws through it in the same
    /// frame, its depth, is left out here too. The editor's Scene view in
    /// play takes the game's camera, to show what the game draws.
    pub cull_camera: Option<voxear_ecs::Entity>,
    /// Laid over what is drawn in its place before it, which shows wherever
    /// it draws nothing: a camera stacked over another, or one whose
    /// background is nothing (see `camera::camera_views`).
    pub over: bool,
}

impl Default for ViewOptions {
    fn default() -> Self {
        Self {
            debug_view: 0,
            lod_threshold: 1.0,
            lod_fade_speed: 4.0,
            post_override: None,
            camera: None,
            gizmos: true,
            meshlet_culling: true,
            render_scale: None,
            most_scale: 1.0,
            drawn_size: None,
            upscaler: None,
            local_shadow_cache: true,
            plants_on_gpu: true,
            block_faces_once: true,
            sun_shadows: None,
            lamp_shadows: None,
            cull_camera: None,
            over: false,
        }
    }
}

/// Sky colours (linear) and ambient light, as a world resource. Without one
/// the scene gets a clear midday.
#[derive(Clone, Copy, Debug)]
pub struct Sky {
    pub mode: SkyMode,
    /// A gradient sky's colours.
    pub zenith: Vec3,
    pub horizon: Vec3,
    pub ground: Vec3,
    /// Scales the ambient light the sky gives the scene.
    pub ambient: f32,
    /// How bright the stars are: 1 as the night sky shows them, 0 for none.
    /// They show only when the sky is dark, as at night under the moon.
    pub stars: f32,
    /// The atmosphere's haze: how much dust and moisture hangs in the air,
    /// 1 as on a clear day, more for a hazy, golden or smoggy one.
    pub haze: f32,
    /// Linear: the colour the haze scatters, white for moisture's grey,
    /// warmer for dust, which takes blue out.
    pub haze_tint: Vec3,
    /// How much the haze glows round the sun rather than evenly, 0 to 0.95:
    /// higher gives a brighter, tighter glow looking towards the sun.
    pub haze_glow: f32,
    /// How quickly haze builds up with distance over the scene: things
    /// count as this many times as far for the haze over them.
    pub distance_haze: f32,
    /// The sun's disc across the sky, in degrees: half a degree as on Earth.
    pub sun_size: f32,
    /// The clouds in it; none by default.
    pub clouds: Clouds,
    /// A gradient sky drawn as a picture of the whole sky round it, an
    /// equirectangular panorama, in place of its colours: the picture
    /// asset it names, turned round by `picture_turn` degrees.
    pub picture: Option<voxear_assets::AssetGuid>,
    pub picture_turn: f32,
    /// The picture as the engine uploaded it, and the light of its top, its
    /// horizon and its bottom (linear), which light the scene in place of
    /// the zenith, horizon and ground colours. The engine sets them.
    pub picture_texture: Option<TextureId>,
    pub picture_light: Option<[Vec3; 3]>,
}

/// The light of a sky's picture, an equirectangular panorama, as a gradient
/// sky's three colours: the sky above 45 degrees, round the horizon up to 20
/// degrees, and below it, each averaged over the sky's own area, so the scene
/// is lit by the picture's light. Linear floats in, linear colours out.
pub fn picture_sky_light(pixels: &[[f32; 4]], width: u32, height: u32) -> [Vec3; 3] {
    let mut sums = [(Vec3::ZERO, 0.0f32); 3];
    for y in 0..height {
        // Each row's height above the horizon, and how much of the sky it covers.
        let up = std::f32::consts::FRAC_PI_2 - (y as f32 + 0.5) / height as f32 * std::f32::consts::PI;
        let band = match up.to_degrees() {
            a if a >= 45.0 => 0,
            a if a >= 0.0 && a < 20.0 => 1,
            a if a < 0.0 => 2,
            _ => continue,
        };
        let weight = up.cos();
        for x in 0..width {
            let [r, g, b, _] = pixels[(y * width + x) as usize];
            let colour = Vec3::new(r, g, b).max(Vec3::ZERO);
            sums[band].0 += colour * weight;
            sums[band].1 += weight;
        }
    }
    sums.map(|(sum, weight)| if weight > 0.0 { sum / weight } else { Vec3::ZERO })
}

/// Clouds in the sky: a layer of them between two heights, drifting with the
/// wind, lit by the sun and the sky, and shading the ground under them (see
/// `clouds`). With no cover there are none, and they cost nothing.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Clouds {
    /// How much of the sky they cover, from 0 for a clear sky to 1 for
    /// overcast.
    pub cover: f32,
    /// How high their undersides are over the level's ground, in metres.
    pub height: f32,
    /// How tall they are from their undersides to their tops, in metres.
    pub thickness: f32,
    /// How far across a cloud is, in metres.
    pub size: f32,
    /// How thick they are to look through: 1 for fair-weather clouds, less
    /// for thin ones the sky shows through, more for heavy ones.
    pub density: f32,
    /// How fast they drift, in metres a second, the way the level's wind
    /// blows.
    pub drift: f32,
    /// How dark their shadows on the ground are, from 0 for none to 1.
    pub shadows: f32,
    /// Soft clouds, or clouds built of cubes.
    pub kind: CloudKind,
    /// How wide one cube of a cloud built of them is, in metres.
    pub block: f32,
    /// How soft a cloud built of cubes is, from 0 for solid cubes to 1 for
    /// cubes of mist: faint at a cloud's edges, where the sky shows through
    /// them, and lit as mist is rather than a face at a time.
    pub softness: f32,
    /// Their own colour, sRGB as files write it: the light they give back
    /// is tinted by it. White leaves them the colour of the sun and the
    /// sky; a grey makes them darker, a warm or a cold colour tints them.
    pub color: [f32; 3],
}

/// What a sky's clouds are made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CloudKind {
    /// Heaped clouds with soft, billowing edges.
    #[default]
    Soft,
    /// The same clouds built of cubes, each flat-sided and one colour a
    /// face, for a world of blocks.
    Blocks,
}

impl Default for Clouds {
    fn default() -> Self {
        Self {
            cover: 0.0,
            height: 1200.0,
            thickness: 700.0,
            size: 900.0,
            density: 1.0,
            drift: 8.0,
            shadows: 0.8,
            kind: CloudKind::Soft,
            block: 100.0,
            softness: 0.0,
            color: [1.0; 3],
        }
    }
}

impl Clouds {
    /// Clouds covering `cover` of the sky, the rest as they are by default.
    pub fn covering(cover: f32) -> Self {
        Self { cover, ..Self::default() }
    }

    /// Clouds built of cubes covering `cover` of the sky, the rest as they
    /// are by default.
    pub fn blocks(cover: f32) -> Self {
        Self { cover, kind: CloudKind::Blocks, ..Self::default() }
    }

    /// Whether there are none.
    pub fn is_none(&self) -> bool {
        self.cover <= 0.0
    }
}

/// What the sky is drawn as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SkyMode {
    /// A gradient of the sky's own colours, from the horizon up and down.
    #[default]
    Gradient,
    /// The Earth's air, lit by the sun: blue by day, red and
    /// orange as the sun sets, with haze over distant things (see
    /// `atmosphere`).
    Atmosphere,
}

impl Default for Sky {
    fn default() -> Self {
        Self {
            mode: SkyMode::Gradient,
            zenith: Vec3::new(0.23, 0.45, 0.85),
            horizon: Vec3::new(0.62, 0.72, 0.86),
            ground: Vec3::new(0.22, 0.2, 0.18),
            ambient: 1.0,
            stars: 1.0,
            haze: 1.0,
            haze_tint: Vec3::ONE,
            haze_glow: 0.8,
            distance_haze: 10.0,
            sun_size: 0.5357,
            clouds: Clouds::default(),
            picture: None,
            picture_turn: 0.0,
            picture_texture: None,
            picture_light: None,
        }
    }
}

/// The sky, sun, post-processing and weather of a dimension the game is not
/// seen from, which a view through a Portal into it is drawn with.
#[derive(Clone, Copy, Debug)]
pub struct DimensionLook {
    pub sky: Sky,
    pub sun: Option<crate::looks::SunLook>,
    pub post: Option<PostProcess>,
    pub weather: crate::weather::Weather,
}

/// Each dimension's look but the one the game is seen from, whose look is
/// the world's own resources: a resource the engine keeps.
#[derive(Clone, Debug, Default)]
pub struct DimensionLooks(pub std::collections::HashMap<voxear_scene::DimensionId, DimensionLook>);

/// `frame_index` picks TAA's sub-pixel camera offset. `sphere` gives a
/// mesh's bounding sphere, which LOD Groups measure their size from.
/// `cull_size` is the size of the view that draws through the camera
/// `options.cull_camera` names, for its frustum's shape; this view's own
/// where none does.
pub fn extract(
    world: &World,
    (width, height): (u32, u32),
    (time, frame_index): (f32, u64),
    options: &ViewOptions,
    sphere: &dyn Fn(MeshHandle) -> Option<(Vec3, f32)>,
    through: Option<&crate::portals::Through>,
    cull_size: Option<(u32, u32)>,
    far_meshes: &[Vec<MeshHandle>],
    kept: &mut KeptInstances,
) -> ExtractedFrame {
    let viewing = voxear_core::profile_marker!("View").scope();
    let aspect = width as f32 / height.max(1) as f32;
    // Nothing switched off draws, lights or looks: neither an Obj that is off nor a component.
    let switched = Switched::of(world);
    let on = |entity: Entity, switch: Switch| switched.is_on(world, entity, switch);
    let looking = |chosen: Option<Entity>| {
        world
            .query_ref::<(voxear_ecs::Entity, &Camera, &Transform, Option<&WorldTransform>)>()
            .without::<Destroying>()
            .into_iter()
            .filter(|(entity, ..)| on(*entity, Switch::Camera))
            .find(|(entity, ..)| chosen.is_none_or(|chosen| chosen == *entity))
            .map(|(entity, camera, local, placed)| {
                let (_, rotation, position) = placed
                    .map_or((local.scale, local.rotation, local.position), |w| w.0.to_scale_rotation_translation());
                // A camera whose view a Portal carries looks from the other side of it.
                let (position, rotation) = crate::portals::ViewCarry::of(world, entity, position, rotation);
                (*camera, position, rotation, Some(entity))
            })
    };
    let (camera, position, rotation, filming) =
        looking(options.camera).unwrap_or((Camera::default(), Vec3::new(0.0, 1.0, -5.0), Quat::IDENTITY, None));
    // The camera culling is judged from, where it is another than the view's own; never through a Portal.
    let borrowed = options
        .cull_camera
        .filter(|chosen| through.is_none() && Some(*chosen) != filming)
        .and_then(|chosen| looking(Some(chosen)));
    // A view sees one dimension: its camera's, or for a view through a Portal, the far Portal's. What is in any
    // other is as if switched off.
    let dimensioned = std::sync::Arc::new(voxear_scene::Dimensioned::of(world));
    let dimension = match through {
        Some(through) => through.dimension,
        // Carried through a Portal, a camera sees the dimension that Portal is in.
        None => filming.map_or(voxear_scene::DimensionId::LEVEL, |entity| match world.get::<crate::portals::ViewCarry>(entity) {
            Some(carry) => carry.1,
            None => dimensioned.of_obj(entity),
        }),
    };
    // A dimension the game is not seen from has its own sky, sun, post-processing and weather, kept aside.
    let elsewhere = (dimension != voxear_scene::CurrentDimension::of(world))
        .then(|| world.resource::<DimensionLooks>().and_then(|looks| looks.0.get(&dimension)))
        .flatten();
    let switched = switched.only_in(dimension, dimensioned.clone());
    let on = |entity: Entity, switch: Switch| switched.is_on(world, entity, switch);
    // A view through a Portal looks from the far side, in a space of its own (see `portals::Through`): everything
    // drawn is moved into it at the end. `seen_from` is where the camera is in the world's, for what is picked by
    // how far it is.
    let offset = through.map_or(Vec3::ZERO, |through| through.offset);
    let (position, rotation) = through.map_or((position, rotation), |through| (through.position, through.rotation));
    let seen_from = position + offset;

    // The weather is laid over the level's lighting: its sky, sun, fog and wind as they are, and what it adds.
    let weathered = match elsewhere {
        Some(look) => look.weather,
        None => world.resource::<crate::weather::Weather>().copied().unwrap_or_default(),
    };
    let weather = weathered.now();
    // A look pack the player wears is laid over the level's lighting first: the engine has worked that out.
    let worn = world.resource::<crate::looks::WornLook>().copied();
    let own_sky = match elsewhere {
        Some(look) => look.sky,
        None => worn.map(|worn| worn.sky).or_else(|| world.resource::<Sky>().copied()).unwrap_or_default(),
    };
    let mut sky = weather.sky(own_sky);
    // The clouds themselves are as the level's own weather makes them. A storm's are drawn where it lies (see
    // `WeatherPlaces`): what it adds where the viewer stands filled in, thickened and reshaped every cloud in the sky,
    // so they changed as the player walked under its edge, and in a Scene view as the player walked anywhere.
    sky.clouds = weathered.everywhere().sky(own_sky).clouds;
    let far_haze = world.resource::<crate::atmosphere::FarHaze>().map_or(0.0, |haze| haze.0);
    // Lightning lights the sky for a moment, and all it lights: a gradient's own colours here, the atmosphere's
    // sky light as it is worked out.
    let flash = weathered.flash() * crate::weather::FLASH_LIGHT;
    // The sky's light as the GI's probes keep it, the flash aside (`ddgi::LightKey`).
    let steady_sky = sky;
    sky.zenith += crate::weather::FLASH_COLOUR * flash;
    sky.horizon += crate::weather::FLASH_COLOUR * flash;
    // Debug views show their colours as they are, the ambient occlusion view
    // the scene's own occlusion, on even where the scene turns it off.
    let own_post = match elsewhere {
        Some(look) => look.post,
        None => worn.map(|worn| worn.post).or_else(|| world.resource::<PostProcess>().copied()),
    };
    // What scripts set is laid over the level's, before post volumes.
    let own_post = match world.resource::<crate::post::ScriptPost>() {
        Some(script) => Some(script.over(own_post.unwrap_or_default())),
        None => own_post,
    };
    let scene_post = options.post_override.or(own_post).unwrap_or_default();
    // Post volumes blend in where the camera is, unless a view sets its own settings.
    let scene_post = match options.post_override {
        Some(_) => scene_post,
        None => {
            let blended = crate::post_volume::blend_volumes_in(world, scene_post, seen_from, &switched);
            let mut fog = weather.fog(blended.fog, sky.horizon);
            // What falls from weather far off is drawn with the fog: on, however thin, wherever any does.
            let falls = |place: &crate::weather::WeatherPlace| {
                place.amounts.rain > 0.0 || place.amounts.snow > 0.0 || place.amounts.dust > 0.0
            };
            // Storms are the dimension seen from's: another's has none.
            let places = world.resource::<crate::weather::WeatherPlaces>().filter(|_| elsewhere.is_none());
            let curtains = places.is_some_and(|places| places.0.iter().any(falls));
            if curtains && !(fog.enabled && fog.density > 0.0) {
                fog = crate::post::Fog { enabled: true, density: 1e-7, ..fog };
            }
            PostProcess { fog, ..blended }
        }
    };
    let scene_post = match options.upscaler {
        Some(upscaler) => PostProcess {
            anti_aliasing: crate::post::AntiAliasing { upscaler, ..scene_post.anti_aliasing },
            ..scene_post
        },
        None => scene_post,
    };
    let post = match options.debug_view {
        DEBUG_VIEW_NONE => scene_post,
        DEBUG_VIEW_AMBIENT_OCCLUSION => PostProcess {
            ambient_occlusion: AmbientOcclusion { enabled: true, ..scene_post.ambient_occlusion },
            ..PostProcess::debug_view()
        },
        DEBUG_VIEW_GLOBAL_ILLUMINATION => PostProcess {
            global_illumination: GlobalIllumination { enabled: true, ..scene_post.global_illumination },
            ..PostProcess::debug_view()
        },
        _ => PostProcess::debug_view(),
    };
    // With TAA, the scene may be drawn smaller and upscaled; LODs are still picked for the view's own size.
    let output_height = height;
    let output_size = (width, height);
    // A shader pack may ask for the scene drawn in pixels, in place of the settings' own.
    // A camera's own, as a Pixel Perfect Camera sets it, before either.
    let own_pixels = filming.and_then(|entity| world.get::<crate::CameraPixels>(entity)).map(|own| own.0);
    let pixels = own_pixels.or_else(|| worn_pack_pixels(world)).unwrap_or(post.pixels);
    // The camera's own finish: no post-processing at all, as a debug view has it, its own anti-aliasing.
    let post = match camera.finish.post || options.debug_view != DEBUG_VIEW_NONE {
        true => post,
        false => PostProcess { anti_aliasing: post.anti_aliasing, ..PostProcess::debug_view() },
    };
    let post = match camera.finish.anti_aliasing {
        Some(mode) => PostProcess { anti_aliasing: crate::post::AntiAliasing { mode, ..post.anti_aliasing }, ..post },
        None => post,
    };
    // A projection of the camera's own is read for what the passes need of it; its lens's shape is the matrix's.
    let custom = camera.custom_projection.map(|matrix| (matrix, crate::camera::lens_of(&matrix)));
    let mut lens = custom.map_or_else(|| crate::Lens::of(&camera, aspect), |(_, (lens, _))| lens);
    // Drawn in pixels, the scene is drawn small and enlarged nearest, with nothing to smooth it: no TAA, FXAA or
    // sharpening. A view through a Portal is drawn at the size it is given.
    let mut grid = match (options.debug_view, through) {
        (DEBUG_VIEW_NONE, None) => crate::pixels::PixelGrid::new(output_size, &pixels, pixels.snap && lens.ortho.is_some()),
        _ => None,
    };
    let mut post = post;
    // The screen pulses playing now, over the view's own distortion: not through a Portal, nor in a debug view.
    if let (None, DEBUG_VIEW_NONE, Some(pulses)) =
        (through, options.debug_view, world.resource::<crate::distortion::ScreenPulses>())
    {
        post.distortion = pulses.over(post.distortion, time);
    }
    if grid.is_some() {
        post.anti_aliasing.mode = AntiAliasingMode::Off;
        post.anti_aliasing.sharpness = 0.0;
    }
    let taa = post.anti_aliasing.mode == AntiAliasingMode::Taa;
    let scale = match (taa, options.drawn_size) {
        (_, Some(drawn)) => drawn.1 as f32 / height.max(1) as f32,
        (true, None) => options
            .render_scale
            .map_or_else(|| post.anti_aliasing.drawn_scale(), |scale| scale.clamp(0.25, 1.0))
            .min(options.most_scale),
        (false, None) => 1.0,
    };
    let (width, height) = match (&grid, options.drawn_size) {
        (_, Some(drawn)) => drawn,
        (Some(grid), None) => grid.drawn,
        (None, None) => render_size((width, height), scale),
    };
    let fov = lens.fov_y;
    // The drawn picture sees its margin round the view too; an orthographic camera snaps onto its pixels' grid.
    let position = match &mut grid {
        Some(grid) => {
            lens = lens.grown(grid.growth(output_size));
            let metres = 2.0 * lens.half_height(1.0) / height as f32;
            grid.snap(position, rotation, metres)
        }
        None => position,
    };
    let view = Mat4::from_rotation_translation(rotation, position).inverse();
    // A physical camera's lens shift moves the picture off the lens's middle.
    let shift = camera.physical.map_or([0.0; 2], |physical| physical.shift);
    let projection = match custom {
        Some((matrix, _)) => matrix,
        None if shift != [0.0; 2] => lens.shifted(lens.projection(), shift),
        None => lens.projection(),
    };
    let ortho_depth = custom.map_or(crate::ORTHO_DEPTH, |(_, (_, depth))| depth);
    // A shifted or custom projection's frustum is read from it; the far limit, where there is one, is its sixth side.
    let forward = rotation * Vec3::Z;
    let mut planes = match custom.is_some() || shift != [0.0; 2] {
        true => crate::lens::planes_of(projection * view),
        false => lens.planes(position, rotation),
    };
    if let Some(far) = camera.far {
        planes[5] = crate::far_plane(position, forward, Some(far));
    }
    // The lights' depth slices start from a usual near distance even for a camera seeing from very close.
    let cluster_near = camera.near.max(0.1);
    let unjittered = projection * view;
    // Each drawn pixel covers 1 / scale² of the output's, so the jitter needs as many more phases to reach them.
    let phases = ((8.0 / (scale * scale)).ceil() as u64).clamp(8, 64);
    let jitter = match taa {
        true => taa_jitter(frame_index, post.anti_aliasing.taa_jitter, phases),
        false => [0.0; 2],
    };
    // Moving the projection shifts the image by a constant amount in NDC.
    let jittered_projection = lens.moved(projection, [jitter[0] * 2.0 / width as f32, jitter[1] * 2.0 / height as f32]);
    let view_proj = jittered_projection * view;

    let mut gpu_post = post.to_gpu(sky.horizon);
    // A look pack's own shader, unless a view sets its own settings, as a debug view does.
    if let Some(shader) = worn.and_then(|worn| worn.shader).filter(|_| options.post_override.is_none()) {
        (gpu_post.look_shader, gpu_post.look_values) = (shader.number, shader.values);
    }
    gpu_post.ao_unproject = [1.0 / projection.x_axis.x, 1.0 / projection.y_axis.y];
    // The fog's base is measured from the level's ground, wherever the world's middle has moved to.
    let origin = voxear_scene::WorldOrigin::of(world).0 + offset.as_i64vec3();
    gpu_post.fog_base_height = (f64::from(gpu_post.fog_base_height) - origin.y as f64) as f32;
    gpu_post.lut_texture = post.grading.lut.map_or(NO_TEXTURE, |lut| lut.0);
    let pictured = sky.picture_texture.filter(|_| sky.mode == SkyMode::Gradient).and(sky.picture_light);
    let mut frame = GpuFrame {
        view_proj: cols(view_proj),
        planes: through.map_or(planes, |t| t.planes),
        // The camera's oblique near plane and far limit, but through a Portal the far Portal's plane.
        cut: through.map_or(camera.clip_plane.unwrap_or(crate::gpu::NO_CUT), |through| through.cut),
        clip: match through {
            Some(_) => crate::gpu::NO_CUT,
            None => crate::far_plane(position, forward, camera.far),
        },
        camera_position: vec3(position),
        camera_forward: vec3(rotation * Vec3::Z),
        near: camera.near,
        lod_scale: crate::Lens::of(&camera, aspect).pixels_a_metre(output_height),
        ortho: lens.ortho.unwrap_or(0.0),
        ortho_depth,
        lod_threshold: options.lod_threshold,
        debug_view: options.debug_view,
        hiz_texture: NO_TEXTURE,
        shadow_texture: NO_TEXTURE,
        view: cols(view),
        unjittered_view_proj: cols(unjittered),
        jitter,
        post: gpu_post,
        cluster_grid: CLUSTER_GRID,
        cluster_max_lights: MAX_CLUSTER_LIGHTS,
        cluster_scale: CLUSTER_GRID[2] as f32 / (CLUSTER_FAR / cluster_near).ln(),
        cluster_bias: CLUSTER_GRID[2] as f32 * cluster_near.ln() / (CLUSTER_FAR / cluster_near).ln(),
        tile_size: [width as f32 / CLUSTER_GRID[0] as f32, height as f32 / CLUSTER_GRID[1] as f32],
        lod_fade_speed: options.lod_fade_speed,
        time,
        sun_direction: vec3(Vec3::new(0.3, -0.8, 0.5).normalize()),
        sun_color: [0.0; 3],
        exposure: camera.exposure,
        // A picture sky lights the scene with its own light, as a gradient's colours would.
        sky_zenith: vec3(pictured.map_or(sky.zenith, |light| light[0])),
        sky_horizon: vec3(pictured.map_or(sky.horizon, |light| light[1])),
        ground_color: vec3(pictured.map_or(sky.ground, |light| light[2])),
        ambient: sky.ambient,
        stars: sky.stars.max(0.0),
        viewport: [width, height],
        inv_view_proj: cols(view_proj.inverse()),
        eye_rays: cols((jittered_projection * Mat4::from_quat(rotation.inverse())).inverse()),
        lighting: GpuLighting {
            sky: match sky.mode {
                SkyMode::Gradient => SKY_GRADIENT,
                SkyMode::Atmosphere => SKY_ATMOSPHERE,
            },
            atmosphere: crate::atmosphere::of_sky(&sky, far_haze),
            clouds: crate::gpu::GpuClouds { gloom: weathered.everywhere().gloom(), ..crate::clouds::gpu(&sky.clouds) },
            sun_cookie: NO_TEXTURE,
            transmittance: NO_TEXTURE,
            multi_scattering: NO_TEXTURE,
            sky_view: NO_TEXTURE,
            aerial_perspective: NO_TEXTURE,
            sky_picture: match (sky.mode, sky.picture_texture) {
                (SkyMode::Gradient, Some(texture)) => texture.0 + 1,
                _ => 0,
            },
            sky_picture_turn: sky.picture_turn.to_radians(),
            ..GpuLighting::default()
        },
        origin: crate::gpu::frame_origin(origin),
        ..Default::default()
    };

    // The camera culling and LODs are judged from: the view's own, or the one it borrows, shaped as the view that
    // draws through it is.
    frame.cull = match borrowed {
        Some((culler, at, turned, _)) => {
            let (cull_width, cull_height) = cull_size.unwrap_or(output_size);
            let cull_aspect = cull_width as f32 / cull_height.max(1) as f32;
            let cull_lens = crate::Lens::of(&culler, cull_aspect);
            let cull_view = Mat4::from_rotation_translation(turned, at).inverse();
            let lod_scale = cull_lens.pixels_a_metre(cull_height);
            let drawn_height = render_size((cull_width, cull_height), scale).1;
            crate::gpu::GpuCull {
                view_proj: cols(cull_lens.projection() * cull_view),
                planes: cull_lens.planes(at, turned),
                position: vec3(at),
                lod_scale,
                near: culler.near,
                tan_half: cull_lens.ortho.unwrap_or(drawn_height as f32 / (2.0 * lod_scale)),
                borrowed: 1,
                ortho: cull_lens.ortho.unwrap_or(0.0),
            }
        }
        None => crate::gpu::GpuCull::own(&frame),
    };
    // What LOD Groups hide from the camera culling is judged from is neither drawn nor lit.
    let lod_camera = match borrowed {
        Some((culler, at, ..)) => LodCamera::of(at, &culler),
        None => LodCamera::of(seen_from, &camera),
    };
    drop(viewing);
    let choosing = voxear_core::profile_marker!("LODs").scope();
    let lods = LodChoices::new(world, lod_camera, sphere);
    // Cells of the level's far meshes past their distance draw their far mesh in place of their Objs.
    let far = crate::far_meshes::choose(world, lod_camera.position, far_meshes);
    drop(choosing);
    let lighting = voxear_core::profile_marker!("Lights").scope();
    let mut lights = Vec::new();
    let mut far_lights = Vec::new();
    // The local lights that may cast shadows, by their index in `lights`.
    let mut shadowed = Vec::new();
    let mut sun_found = false;
    let mut sun_own = [0.0; 4];
    let mut canopy_cookie = false;
    let shining = world.query_ref::<(Entity, &Light, &Transform)>().without::<Destroying>();
    let sun_look = match (elsewhere, worn) {
        (Some(look), _) => look.sun,
        (None, Some(worn)) => worn.sun,
        (None, None) => world.resource::<crate::looks::SunLook>().copied(),
    };
    // A worn shader pack's settings for the sun's shadows, each in place of the look's and the light's.
    let pack_shadows = world
        .resource::<crate::shader_packs::WornShaderPack>()
        .map(|worn| worn.pack.manifest.shadows.clone())
        .unwrap_or_default();
    // What scripts set of the shadows, over the look's and the pack's, as a game's graphics options do.
    let script_shadows = world.resource::<crate::shadows::ScriptShadows>().copied().unwrap_or_default();
    let lit = shining.into_iter().filter(|(entity, ..)| !lods.hidden.contains(entity) && on(*entity, Switch::Light));
    // Baked lights first, then Mixed, then Realtime, so the shaders tell them apart by where they are in the list;
    // and among each, by where they are and what they are, never by how the world happens to keep them, so a
    // lighting bake, which takes each lamp's random numbers in turn, comes out the same in every run.
    let mut lit: Vec<_> = lit.collect();
    lit.sort_by(|(_, a, at), (_, b, bt)| {
        let key = |light: &Light, at: &Transform| {
            let p = at.position;
            [p.x, p.y, p.z, light.kind as u8 as f32, light.intensity, light.color.x, light.color.y, light.color.z]
        };
        let (ka, kb) = (key(a, at), key(b, bt));
        a.mode.order().cmp(&b.mode.order()).then_with(|| {
            ka.iter().zip(&kb).map(|(x, y)| x.total_cmp(y)).find(|o| o.is_ne()).unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    let source = post.global_illumination.source;
    let mut bake = crate::gpu::GpuBake {
        source: match source {
            crate::GiSource::Realtime => crate::gpu::GI_REALTIME,
            crate::GiSource::Baked => crate::gpu::GI_BAKED,
            crate::GiSource::Both => crate::gpu::GI_BOTH,
        },
        sun_mode: crate::LightMode::Realtime.order(),
        strength: post.global_illumination.strength.max(0.0),
        texels_per_metre: post.global_illumination.texels_per_metre,
        ..Default::default()
    };
    for (entity, light, transform) in lit {
        // A look changes the sun's colour and strength, and gives what the light leaves at its default.
        let looked;
        let light = match (light.kind, sun_look) {
            (LightKind::Directional, Some(look)) => {
                looked = Light {
                    color: light.light_color() * look.tint,
                    temperature: None,
                    intensity: light.intensity * look.strength,
                    softness: if light.softness == 0.5 { look.softness } else { light.softness },
                    shadow_tint: if light.shadow_tint == Vec3::ZERO { look.shadow_tint } else { light.shadow_tint },
                    cookie_size: if light.cookie.is_none() && look.canopy > 0.0 { look.canopy } else { light.cookie_size },
                    ..*light
                };
                &looked
            }
            _ => light,
        };
        let forward = transform.rotation * Vec3::Z;
        let radiance = light.light_color() * light.intensity;
        match light.kind {
            LightKind::Directional if !sun_found => {
                sun_found = true;
                if source.uses_bake() {
                    bake.sun_mode = light.mode.order();
                }
                frame.sun_direction = vec3(forward);
                frame.sun_color = vec3(radiance * weather.sun());
                let own = light.light_color();
                sun_own = [own.x, own.y, own.z, light.intensity];
                let softness = pack_shadows.softness.unwrap_or(light.softness);
                frame.lighting.sun_softness = (softness.clamp(0.0, 20.0).to_radians() * 0.5).tan();
                let tint = pack_shadows.tint.map_or(light.shadow_tint, Vec3::from);
                frame.lighting.sun_shadow_tint = vec3(tint.max(Vec3::ZERO));
                frame.lighting.moon = u32::from(light.body == SkyBody::Moon);
                // A look's canopy where the light has no cookie: the renderer names its picture.
                let canopy = light.cookie.is_none() && sun_look.is_some_and(|look| look.canopy > 0.0);
                if light.cookie.is_some() || canopy {
                    frame.lighting.sun_cookie = light.cookie.map_or(NO_TEXTURE, |cookie| cookie.0);
                    frame.lighting.sun_cookie_size = light.cookie_size;
                    frame.lighting.sun_right = vec3(transform.rotation * Vec3::X);
                    frame.lighting.sun_up = vec3(transform.rotation * Vec3::Y);
                }
                canopy_cookie = canopy;
            }
            LightKind::Directional => {}
            _ => {
                let mut gpu = gpu_light(light, transform, radiance);
                if light.shadows && light.range > 0.0 {
                    let shadow = shadow_light(light, transform, &gpu);
                    (gpu.shadow_near, gpu.shadow_far) = (shadow.near, shadows::local_far(&shadow));
                    shadowed.push((lights.len(), entity, shadow));
                }
                if light.far_glow {
                    far_lights.extend(crate::far_lights::far_light(&gpu));
                }
                lights.push(gpu);
                if source.uses_bake() {
                    bake.baked_lights += u32::from(light.mode == crate::LightMode::Baked);
                    bake.bake_lights += u32::from(light.mode != crate::LightMode::Realtime);
                }
            }
        }
    }
    frame.bake = bake;
    frame.light_count = lights.len() as u32;
    // Lamps cast no shadows through a Portal.
    let shadowed = if through.is_some() { Vec::new() } else { shadowed };
    let shadow_lights = shadow_lights(&frame, shadowed);
    drop(lighting);
    let around = voxear_core::profile_marker!("Surroundings").scope();
    // What pushes through foliage, the nearest the camera first.
    let pushing = world.query_ref::<(Entity, &crate::FoliageInteraction, &Transform, Option<&WorldTransform>)>();
    let walkers = world.resource::<crate::Walkers>().map(|walkers| walkers.0.as_slice()).unwrap_or_default();
    let pushers = pushing
        .without::<Destroying>()
        .into_iter()
        .filter(|(entity, ..)| on(*entity, Switch::FoliageInteraction))
        .map(|(_, push, transform, at)| (at.map_or(transform.position, |w| w.0.w_axis.truncate()), *push))
        .chain(walkers.iter().copied())
        .collect();
    // How plants move, as the project or a script has it.
    let motion = crate::FoliageMotion::of(world).bounded();
    // Plants seen through a Portal stand as they grew: what pushes them is where the world has it.
    if through.is_none() {
        frame.pushes = crate::foliage::pushes(position, pushers, motion);
    }
    // What presses tracks into the ground, each with how high it is above the ground under it.
    let pressing = world.query_ref::<(Entity, &crate::TrackMaker, &Transform, Option<&WorldTransform>)>();
    let track_makers = pressing
        .without::<Destroying>()
        .into_iter()
        .filter(|(entity, ..)| through.is_none() && on(*entity, Switch::TrackMaker))
        .filter_map(|(entity, maker, transform, at)| {
            let at = at.map_or(transform.position, |w| w.0.w_axis.truncate());
            let ground = voxear_terrain::ground_at(world, at.x, at.z)?;
            Some((entity, at, at.y - ground.height, *maker))
        })
        .collect();
    // What stirs the water, where each is now: water seen through a Portal lies still.
    let stirs = match (through, world.resource::<crate::water_trails::Stirs>()) {
        (None, Some(stirs)) => stirs
            .0
            .iter()
            .filter(|stir| world.is_alive(stir.entity))
            .map(|stir| {
                let at = world.get::<WorldTransform>(stir.entity).map(|w| w.0.w_axis.truncate());
                (*stir, at.or_else(|| world.get::<Transform>(stir.entity).map(|t| t.position)).unwrap_or_default())
            })
            .collect(),
        _ => Vec::new(),
    };
    // The level's Wind Zone, or a fair day's wind, as the weather makes it.
    let blows = |entity: Entity| on(entity, Switch::WindZone);
    frame.wind = crate::wind::plants_wind_where(world, weather, motion, &blows);
    // The sea's wind is the Wind Zone's, or the weather's own: a fair day's breeze is the plants' alone.
    let zone = crate::wind::level_zone(world, &blows).map(|(zone, rotation)| (weather.wind(zone), rotation));
    let zone = zone.or_else(|| weather.wind_alone());
    if !frame.pushes.spring.is_normal() {
        frame.pushes.spring = motion.spring;
    }
    // Weather over parts of the level, and the sea under it.
    let places = world.resource::<crate::weather::WeatherPlaces>().filter(|_| elsewhere.is_none());
    let places = places.map_or(&[][..], |places| &places.0[..]);
    let sea = world.resource::<crate::sea::RoughSea>();
    if sea.is_some() || !places.is_empty() {
        let flat = crate::sea::RoughSea { look: crate::sea::SeaLook::Flat, ..Default::default() };
        frame.sea = sea.unwrap_or(&flat).gpu(places);
        // A sky with no clouds of its own has them over weather that brings them.
        if places.iter().any(|place| place.amounts.cloud > 0.0) && frame.lighting.clouds.cover <= 0.0 {
            frame.lighting.clouds.cover = 1e-4;
        }
    }
    // The first world of blocks' sea level, in the world, which what grows under it sways by.
    let seas = world.query_ref::<(Entity, &crate::sea::SeaLevel, &Transform, Option<&WorldTransform>)>();
    let seas = seas.into_iter().filter(|(entity, ..)| switched.is_active(*entity));
    let level = seas
        .min_by_key(|(entity, ..)| entity.to_bits())
        .map(|(_, level, local, placed)| placed.map_or(local.position.y, |placed| placed.0.w_axis.y) + level.0);
    frame.sea.level = level.unwrap_or(crate::sea::ANY_WATER);
    // The first Ocean is the sea, at its Obj's height: as its wind has eased it where the engine runs, or as its wind
    // makes it now.
    let water_look = worn.map(|worn| worn.water).unwrap_or_default();
    let ocean = crate::ocean::seas(world).into_iter().find(|sea| switched.is_active(sea.entity)).map(|sea| {
        let blown = || sea.ocean.sea_blown(sea.rotation, zone.map(|(zone, along)| (along, zone.strength)));
        let now = world.get::<crate::SeaNow>(sea.entity);
        (water_look.over_ocean(sea.ocean), sea.position.y - offset.y, now.map_or_else(blown, |now| now.0))
    });
    // Pools, streams and lava are not drawn through a Portal.
    let water_bodies = match through {
        Some(_) => crate::water::WaterBodies::default(),
        None => water_bodies(world, position, water_look, &switched),
    };
    // Lava lights what is round it, a terrain's as a lake's.
    let terrain_lava = match through {
        Some(_) => Vec::new(),
        None => {
            let terrains: Vec<_> = voxear_terrain::terrains(world)
                .into_iter()
                .filter(|(entity, ..)| switched.is_active(*entity))
                .filter_map(|(entity, terrain, corner)| {
                    Some((terrain, world.get::<crate::TerrainLook>(entity)?, corner))
                })
                .collect();
            crate::water_bodies::terrain_lava_lights(&terrains, position)
        }
    };
    lights.extend(crate::water_bodies::lava_lights(&water_bodies, position, terrain_lava));
    // And Particle Systems that cast a light: a fire's flicker, an explosion's flash.
    let sees = |entity: Entity| switched.is_active(entity);
    lights.extend(crate::particles::lights(world, seen_from, crate::particles::time_of(world, time), &sees));
    frame.light_count = lights.len() as u32;
    // And the first Seasons turns all its plants.
    let seasons = world.query_ref::<(Entity, &crate::Seasons)>().without::<Destroying>();
    if let Some((_, seasons)) = seasons.into_iter().find(|(entity, _)| on(*entity, Switch::Seasons)) {
        frame.seasons = seasons.gpu();
    }
    // What the weather has left lying on everything, Seasons or none.
    frame.seasons.weather_wet = weathered.ground().wet;
    frame.seasons.weather_snow = weathered.ground().snow;
    frame.lighting.clouds.flash = flash;

    drop(around);
    if sun_found {
        let view = shadows::View { position, rotation, fov_y: fov, aspect: lens.aspect, near: camera.near, ortho: lens.ortho, origin };
        let (distance, split) = sun_look.map_or((shadows::SHADOW_DISTANCE, shadows::SHADOW_SPLIT), |look| {
            (look.shadow_distance, look.shadow_split)
        });
        let distance = script_shadows.distance.or(pack_shadows.distance).unwrap_or(distance);
        let split = script_shadows.split.or(pack_shadows.split).unwrap_or(split);
        // Through a Portal the sun's shadows reach only a little way past the opening: the far side is seen through a
        // small part of the screen, and what is further off in it casts none.
        let distance = if through.is_some() { distance.min(PORTAL_SHADOW_REACH) } else { distance };
        let count = pack_shadows.cascades.map_or(CASCADES, |count| count as usize);
        let cascades = shadows::cascades_in(&view, Vec3::from(frame.sun_direction), (distance, split), count);
        for (i, cascade) in cascades.iter().enumerate().take(CASCADES) {
            frame.cascade_view_proj[i] = cols(cascade.view_proj);
            frame.cascade_planes[i] = cascade.planes;
            frame.cascade_far[i] = cascade.far;
            frame.cascade_texel[i] = cascade.texel * if through.is_some() { 2.0 } else { 1.0 };
        }
    }

    let gathering = voxear_core::profile_marker!("Renderers").scope();
    let (mut instances, mut entities) = std::mem::take(&mut kept.spare);
    (instances.clear(), entities.clear());
    let any_hidden = world.query_ref::<&Hidden>().into_iter().next().is_some();
    // A camera that sees only some layers leaves the rest's Objs out; one that sees them all asks nothing.
    let layered = camera.layers != crate::camera::EVERY_LAYER;
    let on_layer = |entity: Entity| {
        !layered || crate::sees_layer(camera.layers, world.get::<voxear_scene::Layer>(entity).map_or(0, |layer| layer.0))
    };
    let shown = |entity: Entity| {
        !lods.hidden.contains(&entity)
            && !far.hidden.contains(&entity)
            && !(any_hidden && hidden(world, entity))
            && on_layer(entity)
    };
    // What each Obj drew last frame stands for it where nothing it is drawn from was written since.
    let written = kept.written(world);
    let renderers = world.query_ref::<(Entity, &MeshRenderer, &Transform, Option<&WorldTransform>)>();
    for (entity, renderer, transform, world_transform) in renderers.without::<Destroying>() {
        if !shown(entity) || !on(entity, Switch::Renderer) {
            continue;
        }
        entities.push(Owner { entity, plant: None, part: None, far_side: false });
        let first = instances.len();
        let found = kept.meshes.find(entity).filter(|_| !written.contains(&entity));
        match found {
            Some((at, count)) => instances.extend_from_slice(&kept.drawn[at as usize..(at + count) as usize]),
            None => instances.push(mesh_instance(renderer, placed(transform, world_transform))),
        }
        kept.meshes.drew(entity, first, instances.len() - first, found.is_some());
    }
    drop(gathering);
    let parting = voxear_core::profile_marker!("Model Parts").scope();
    // Each part of a model an Obj draws whole, where the model puts it.
    let models = world.query_ref::<(Entity, &crate::ModelRenderer, &Transform, Option<&WorldTransform>)>();
    for (entity, drawn, transform, world_transform) in models.without::<Destroying>() {
        if !shown(entity) || !on(entity, Switch::Model) {
            continue;
        }
        let first = instances.len();
        let found = kept.models.find(entity).filter(|_| !written.contains(&entity));
        match found {
            Some((at, count)) => instances.extend_from_slice(&kept.drawn[at as usize..(at + count) as usize]),
            None => instances.extend(model_instances(drawn, placed(transform, world_transform))),
        }
        let count = instances.len() - first;
        entities.extend((0..count as u32).map(|part| Owner { entity, plant: None, part: Some(part), far_side: false }));
        kept.models.drew(entity, first, count, found.is_some());
    }
    kept.keep(&instances);
    // The far meshes drawn in place of their cells' Objs, owned by none.
    for (instance, part) in far.instances {
        instances.push(instance);
        entities.push(Owner { entity: Entity::NULL, plant: None, part: Some(part), far_side: false });
    }
    drop(parting);
    let straddling = voxear_core::profile_marker!("Straddles").scope();
    // An Obj part-way through a Portal is drawn on both sides: here, and where the Portal takes it.
    for index in 0..instances.len() {
        let Some(straddles) = world.get::<crate::portals::Straddles>(entities[index].entity) else { continue };
        let model = straddles.0.matrix() * Mat4::from_cols_array_2d(&instances[index].model);
        let normal = Mat3::from_mat4(model).inverse().transpose();
        entities.push(Owner { far_side: true, ..entities[index] });
        instances.push(GpuInstance {
            model: cols(model),
            prev_model: cols(model),
            normal: [normal.x_axis, normal.y_axis, normal.z_axis].map(|c| Vec4::from((c, 0.0)).to_array()),
            ..instances[index]
        });
    }
    drop(straddling);
    frame.instance_count = instances.len() as u32;
    // Into the view's own space, whose middle is a whole number of metres from the world's.
    if through.is_some() {
        for instance in &mut instances {
            rebase(&mut instance.model, offset);
            instance.prev_model = instance.model;
        }
        for light in &mut lights {
            light.position = (Vec3::from(light.position) - offset).to_array();
        }
        // And where storms and whirlpools are over the sea.
        for place in frame.sea.places.iter_mut().chain(&mut frame.sea.pools) {
            (place[0], place[1]) = (place[0] - offset.x, place[1] - offset.z);
        }
    }

    let steady_light = pictured.unwrap_or([steady_sky.zenith, steady_sky.horizon, steady_sky.ground]);
    let light_key = crate::ddgi::LightKey {
        sun: Vec3::from(frame.sun_color),
        sun_way: if sun_found { Vec3::from(frame.sun_direction) } else { Vec3::ZERO },
        sky: steady_light.map(|light| light * steady_sky.ambient),
        atmosphere: steady_sky.mode == SkyMode::Atmosphere,
    };

    ExtractedFrame {
        canopy_cookie,
        light_key,
        fov_y: lens.fov_y,
        pixels: grid,
        background: match (camera.background, through) {
            (crate::Background::Color { color }, None) => Some(color.map(crate::texture_codec::srgb_to_linear)),
            _ => None,
        },
        cut_at_white: !camera.finish.hdr,
        occlusion_culling: camera.finish.occlusion_culling,
        block_voxels: worn.and_then(|worn| worn.voxels),
        block_water: water_look.block_water(),
        frame,
        instances,
        lights,
        far_lights,
        has_sun: sun_found,
        sun_own,
        local_shadows: Vec::new(),
        shadow_lights,
        leaf_light: pack_shadows.leaves,
        sun_shadows: options
            .sun_shadows
            .or(script_shadows.sun)
            .or(pack_shadows.maps)
            .unwrap_or(sun_look.map_or(crate::SunShadows::default(), |look| look.sun_shadows)),
        lamp_shadows: options
            .lamp_shadows
            .or(script_shadows.lamps)
            .unwrap_or(sun_look.map_or(crate::LampShadows::default(), |look| look.lamp_shadows)),
        entities,
        post,
        render_size: (width, height),
        ocean,
        water_bodies,
        track_makers,
        stirs,
        origin,
        dimension,
        dimensioned,
    }
}

/// How far from the camera the sun casts shadows in a view through a
/// Portal, in metres.
const PORTAL_SHADOW_REACH: f32 = 48.0;

/// What each Obj's renderer drew as instances in a view's last frame, so an
/// Obj none of whose drawing has changed is copied rather than worked out
/// again: one whose renderer, Transform and World Transform are in chunks
/// the world's change ticks say were not written since. Also the lists the
/// last frame's instances were in, to be filled again without growing.
#[derive(Default)]
pub struct KeptInstances {
    /// The world they were kept from, and its change tick then, less one:
    /// what was written in that tick after the view looked counts too.
    world: u64,
    since: Option<u32>,
    /// Last frame's instances of Mesh and Model Renderers as they were
    /// worked out, and which Obj drew which of them, each kind in the order
    /// the world gave them: where in `drawn` its instances start, and how
    /// many.
    drawn: Vec<GpuInstance>,
    meshes: KeptOrder,
    models: KeptOrder,
    /// The last frame's instance lists, emptied, for this one's.
    pub(crate) spare: (Vec<GpuInstance>, Vec<Owner>),
}

/// Which Obj drew which of the kept instances, in the order the world gave
/// them, and this frame's as it is made.
#[derive(Default)]
struct KeptOrder {
    last: Vec<(Entity, u32, u32)>,
    now: Vec<(Entity, u32, u32)>,
    /// Where the next Obj is looked for in `last`: most come in the order
    /// they did. Those that do not are looked up by where each Obj is.
    next: usize,
    index: voxear_ecs::EntityMap<usize>,
    indexed: bool,
    /// Every Obj came where it did last frame, with the same instances.
    unmoved: bool,
}

impl KeptOrder {
    fn start(&mut self, keep: bool) {
        std::mem::swap(&mut self.last, &mut self.now);
        self.now.clear();
        if !keep {
            self.last.clear();
        }
        (self.next, self.indexed, self.unmoved) = (0, false, true);
        self.index.clear();
    }

    /// Where `entity`'s instances were in last frame's, if it drew any.
    fn find(&mut self, entity: Entity) -> Option<(u32, u32)> {
        if let Some(&(_, first, count)) = self.last.get(self.next).filter(|(kept, ..)| *kept == entity) {
            self.next += 1;
            return Some((first, count));
        }
        if !self.indexed {
            self.indexed = true;
            self.index.extend(self.last.iter().enumerate().map(|(at, (kept, ..))| (*kept, at)));
        }
        let at = *self.index.get(&entity)?;
        self.next = at + 1;
        let (_, first, count) = self.last[at];
        Some((first, count))
    }

    /// Notes where `entity`'s instances are this frame, `kept` if they were
    /// copied from last frame's.
    fn drew(&mut self, entity: Entity, first: usize, count: usize, kept: bool) {
        let place = (entity, first as u32, count as u32);
        self.unmoved &= kept && self.last.get(self.now.len()) == Some(&place);
        self.now.push(place);
    }

    fn all_unmoved(&self) -> bool {
        self.unmoved && self.now.len() == self.last.len()
    }
}

impl KeptInstances {
    /// Starts a frame: the Objs whose drawing may have changed since the
    /// last; none are kept of another world, or from before its ticks
    /// started again.
    fn written(&mut self, world: &World) -> voxear_ecs::EntitySet {
        let tick = world.change_tick();
        let since = self.since.filter(|&since| self.world == world.id() && since <= tick);
        (self.world, self.since) = (world.id(), Some(tick.saturating_sub(1)));
        self.meshes.start(since.is_some());
        self.models.start(since.is_some());
        let mut written = voxear_ecs::EntitySet::default();
        let Some(since) = since else { return written };
        let chunks = |written: &mut voxear_ecs::EntitySet, query: voxear_ecs::Query<'_, Entity>| written.extend(query);
        let meshes = || world.query_ref::<Entity>().with::<MeshRenderer>();
        let models = || world.query_ref::<Entity>().with::<crate::ModelRenderer>();
        chunks(&mut written, meshes().changed::<MeshRenderer>(since));
        chunks(&mut written, models().changed::<crate::ModelRenderer>(since));
        chunks(&mut written, meshes().changed::<Transform>(since));
        chunks(&mut written, models().changed::<Transform>(since));
        chunks(&mut written, meshes().changed::<WorldTransform>(since));
        chunks(&mut written, models().changed::<WorldTransform>(since));
        written
    }

    /// Keeps this frame's instances of Objs, `drawn`, for the next.
    fn keep(&mut self, drawn: &[GpuInstance]) {
        if !(self.meshes.all_unmoved() && self.models.all_unmoved() && self.drawn.len() == drawn.len()) {
            self.drawn.clear();
            self.drawn.extend_from_slice(drawn);
        }
    }
}

/// Where an Obj is in the world: its World Transform, or for one without,
/// its own Transform.
fn placed(transform: &Transform, world_transform: Option<&WorldTransform>) -> Mat4 {
    world_transform.map_or_else(
        || Mat4::from_scale_rotation_translation(transform.scale, transform.rotation, transform.position),
        |w| w.0,
    )
}

/// The instance a Mesh Renderer draws at `model`.
fn mesh_instance(renderer: &MeshRenderer, model: Mat4) -> GpuInstance {
    let normal = Mat3::from_mat4(model).inverse().transpose();
    let (flags, lod_bias, lod_screen) = renderer.lod_bits();
    GpuInstance {
        model: cols(model),
        prev_model: cols(model),
        normal: [normal.x_axis, normal.y_axis, normal.z_axis].map(|c| Vec4::from((c, 0.0)).to_array()),
        mesh: renderer.mesh.0,
        material: renderer.material.0,
        flags,
        lod_bias,
        lod_screen,
        fade: [0.0; 4],
        custom: crate::model_renderer::gpu_custom(renderer.custom),
        ..GpuInstance::default()
    }
}

/// The instances of each of a model's parts, its Obj at `obj`.
fn model_instances(drawn: &crate::ModelRenderer, obj: Mat4) -> impl Iterator<Item = GpuInstance> + '_ {
    let lod = MeshRenderer { lod_bias: drawn.lod_bias, ..MeshRenderer::new(MeshHandle(0), MaterialHandle(0)) };
    let (flags, lod_bias, lod_screen) = lod.lod_bits();
    let tints = drawn.gpu_tints();
    let glow = drawn.gpu_glow();
    let custom = drawn.gpu_custom();
    let part = move |part: &crate::ModelPart| {
        let model = obj * part.transform;
        let normal = Mat3::from_mat4(model).inverse().transpose();
        GpuInstance {
            model: cols(model),
            prev_model: cols(model),
            normal: [normal.x_axis, normal.y_axis, normal.z_axis].map(|c| Vec4::from((c, 0.0)).to_array()),
            mesh: part.mesh.0,
            material: part.material.0,
            flags,
            lod_bias,
            lod_screen,
            fade: [0.0, 0.0, 0.0, glow],
            tints,
            custom,
            ..GpuInstance::default()
        }
    };
    drawn.parts.iter().map(part)
}

/// Moves a model matrix into a space whose middle is `offset` from the
/// world's: by whole metres, so what is near that middle loses nothing.
pub(crate) fn rebase(model: &mut crate::gpu::Mat4Cols, offset: Vec3) {
    for axis in 0..3 {
        model[3][axis] -= offset[axis];
    }
}

/// The drawing in pixels a worn shader pack asks for, in place of the
/// settings' own: none without one, or where its size is 1.
fn worn_pack_pixels(world: &World) -> Option<crate::Pixels> {
    let worn = world.resource::<crate::shader_packs::WornShaderPack>()?;
    worn.pack.manifest.pixels?.settings(&worn.options)
}

/// Whether `entity` or an Obj it is under is `Hidden`.
pub(crate) fn hidden(world: &World, entity: Entity) -> bool {
    let mut at = Some(entity);
    // As deep as any hierarchy goes, and no further should one loop.
    for _ in 0..64 {
        let Some(here) = at else { return false };
        if world.has::<Hidden>(here) {
            return true;
        }
        at = world.get::<Parent>(here).map(|parent| parent.0);
    }
    false
}

/// The size a view of `size` is drawn at, at `scale` of it, at least a
/// pixel each way.
pub(crate) fn render_size((width, height): (u32, u32), scale: f32) -> (u32, u32) {
    let scaled = |value: u32| ((value as f32 * scale).round() as u32).clamp(1, value.max(1));
    (scaled(width), scaled(height))
}

/// A local light as its shadow is drawn. It starts to cast a little past its
/// own shape, so the bulb, flame or tube drawn round it does not shut its
/// light in.
fn shadow_light(light: &Light, transform: &Transform, gpu: &GpuLight) -> shadows::LocalLight {
    let extent = match light.kind {
        LightKind::Rectangle => Vec3::new(gpu.size[0], gpu.size[1], 0.0).length(),
        LightKind::Disc => gpu.size[0],
        LightKind::Tube => gpu.size[0] + gpu.size[1],
        LightKind::Point | LightKind::Spot => light.radius.max(0.0),
        LightKind::Directional => 0.0,
    };
    shadows::LocalLight {
        position: transform.position,
        rotation: transform.rotation,
        range: light.range + extent,
        near: (extent * 1.1).max(0.1),
        cone_degrees: (light.kind == LightKind::Spot).then_some(light.spot_outer_degrees),
    }
}

/// The lights that may cast shadows this frame: those in view whose reach
/// the camera is nearest first, up to `LOCAL_SHADOW_LIGHTS` of them. The
/// rest light without a shadow this frame.
fn shadow_lights(
    frame: &GpuFrame,
    mut shadowed: Vec<(usize, Entity, shadows::LocalLight)>,
) -> Vec<crate::shadow_cache::ShadowLight> {
    let camera = Vec3::from(frame.camera_position);
    let visible = |light: &shadows::LocalLight| {
        frame.planes.iter().all(|p| Vec3::new(p[0], p[1], p[2]).dot(light.position) + p[3] >= -light.range)
    };
    shadowed.retain(|(_, _, light)| visible(light));
    shadowed.sort_by(|(_, _, a), (_, _, b)| {
        let reach = |light: &shadows::LocalLight| camera.distance(light.position) - light.range;
        reach(a).total_cmp(&reach(b))
    });
    shadowed.truncate(LOCAL_SHADOW_LIGHTS);
    shadowed
        .into_iter()
        .map(|(index, entity, light)| crate::shadow_cache::ShadowLight { index, entity, light })
        .collect()
}

/// A local light as the shaders read it. A shape's size is halved, as they
/// measure from its middle, and a disc's radius doubled into both halves,
/// as it is drawn as a polygon of that size (see `shaders/lights.slang`).
fn gpu_light(light: &Light, transform: &Transform, radiance: Vec3) -> GpuLight {
    let scale = |size: f32| size.max(0.0);
    let (kind, size) = match light.kind {
        LightKind::Spot => (LIGHT_SPOT, [0.0; 2]),
        LightKind::Rectangle => (LIGHT_RECTANGLE, [scale(light.width) * 0.5, scale(light.height) * 0.5]),
        LightKind::Disc => (LIGHT_DISC, [scale(light.radius); 2]),
        LightKind::Tube => (LIGHT_TUBE, [scale(light.length) * 0.5, scale(light.radius)]),
        LightKind::Point | LightKind::Directional => (LIGHT_POINT, [0.0; 2]),
    };
    GpuLight {
        position: vec3(transform.position),
        range: light.range,
        color: vec3(radiance),
        kind,
        direction: vec3(transform.rotation * Vec3::Z),
        cos_outer: (light.spot_outer_degrees.to_radians() * 0.5).cos(),
        right: vec3(transform.rotation * Vec3::X),
        cos_inner: (light.spot_inner_degrees.to_radians() * 0.5).cos(),
        size,
        cookie: light.cookie.filter(|_| light.kind == LightKind::Spot).map_or(NO_TEXTURE, |cookie| cookie.0),
        profile: light
            .profile
            .filter(|_| matches!(light.kind, LightKind::Point | LightKind::Spot))
            .map_or(NO_TEXTURE, |profile| profile.0),
        shadow: NO_SHADOW,
        shadow_near: 0.0,
        shadow_far: 0.0,
        shadow_radius: if light.soft_shadows { shadow_radius(light, size) } else { 0.0 },
    }
}

/// How far a light reaches round its middle, as its shadow softens by it:
/// a point or spot light's radius; for a shape, the farthest it reaches,
/// which its shadow's search for blockers keeps within, the shaders taking
/// its shape from `size` (`localLightAcross`). 0 for a hard edge. `size` is
/// as `GpuLight::size` holds it.
fn shadow_radius(light: &Light, size: [f32; 2]) -> f32 {
    match light.kind {
        LightKind::Rectangle => size[0].max(size[1]),
        LightKind::Disc => size[0],
        LightKind::Tube => size[0] + size[1],
        LightKind::Point | LightKind::Spot => light.radius.max(0.0),
        LightKind::Directional => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::temperature_color;

    #[test]
    fn a_sky_pictures_light_is_its_sky_its_horizon_and_its_ground() {
        // Blue overhead, white round the horizon, brown below, as a panorama 16 by 8.
        let (width, height) = (16, 8);
        let pixels: Vec<[f32; 4]> = (0..width * height)
            .map(|i| match i / width {
                0 | 1 => [0.1, 0.3, 2.0, 1.0],
                2 => [0.5, 0.5, 0.5, 1.0],
                3 => [4.0, 4.0, 4.0, 1.0],
                _ => [0.2, 0.1, 0.05, 1.0],
            })
            .collect();
        let [sky, horizon, ground] = super::picture_sky_light(&pixels, width, height);
        assert!((sky - voxear_core::math::Vec3::new(0.1, 0.3, 2.0)).length() < 1e-4, "{sky}");
        assert!((horizon.x - 4.0).abs() < 1e-4, "the row just above the horizon: {horizon}");
        assert!((ground - voxear_core::math::Vec3::new(0.2, 0.1, 0.05)).length() < 1e-4, "{ground}");
    }

    #[test]
    fn a_candle_is_orange_daylight_white_and_a_blue_sky_blue() {
        let luminance = |c: voxear_core::math::Vec3| 0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z;
        let candle = temperature_color(1900.0);
        assert!(candle.x > candle.y * 1.5 && candle.y > candle.z * 2.0, "a candle is orange: {candle}");
        let daylight = temperature_color(6500.0);
        assert!((daylight - voxear_core::math::Vec3::ONE).abs().max_element() < 0.06, "daylight is white: {daylight}");
        let sky = temperature_color(10000.0);
        assert!(sky.z > sky.x * 1.3, "a clear sky is blue: {sky}");
        for kelvin in [1900.0, 2700.0, 6500.0, 10000.0] {
            let bright = luminance(temperature_color(kelvin));
            assert!((bright - 1.0).abs() < 0.02, "only the colour changes, not the brightness: {bright} at {kelvin}");
        }
    }

    use super::*;

    #[test]
    fn still_objs_keep_what_they_drew_and_what_is_written_is_drawn_anew() {
        let part = |mesh: u32| crate::ModelPart {
            mesh: MeshHandle(mesh),
            material: MaterialHandle(0),
            transform: Mat4::from_translation(Vec3::Y),
            node: 0,
            skin: None,
        };
        let at = |x: f32| Transform::from_position(Vec3::new(x, 0.0, 0.0));
        let mesh = |mesh: u32| MeshRenderer::new(MeshHandle(mesh), MaterialHandle(0));
        let level = |x: f32| {
            let mut world = World::new();
            world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.0, -5.0))));
            let still = world.spawn((mesh(1), at(x)));
            let moving = world.spawn((mesh(2), at(x + 1.0)));
            let model = world.spawn((crate::ModelRenderer::new(vec![part(3), part(4)]), at(x + 2.0)));
            (world, [still, moving, model])
        };
        // A frame as the game draws one: the transforms placed, the view extracted, the tick moved on.
        let frame = |world: &mut World, kept: &mut KeptInstances| {
            voxear_scene::propagate_transforms(world);
            let extracted = extract(world, (64, 64), (0.0, 0), &ViewOptions::default(), &|_| None, None, None, &[], kept);
            world.advance_tick();
            let drawn: Vec<(Owner, u32, f32)> = extracted
                .entities
                .iter()
                .zip(&extracted.instances)
                .map(|(owner, instance)| (*owner, instance.mesh, instance.model[3][0]))
                .collect();
            kept.spare = (extracted.instances, extracted.entities);
            drawn
        };
        let found = |drawn: &[(Owner, u32, f32)], entity: Entity| -> Vec<(u32, f32)> {
            drawn.iter().filter(|(owner, ..)| owner.entity == entity).map(|(_, mesh, x)| (*mesh, *x)).collect()
        };
        let (mut world, [still, moving, model]) = level(0.0);
        let mut kept = KeptInstances::default();
        let first = frame(&mut world, &mut kept);
        assert_eq!(first.len(), 4);
        assert_eq!(frame(&mut world, &mut kept), first, "nothing written, nothing drawn differently");

        world.get_mut::<Transform>(moving).unwrap().position.x = 5.0;
        let drawn = frame(&mut world, &mut kept);
        assert_eq!(found(&drawn, moving), [(2, 5.0)], "a moved Obj is drawn where it went");
        assert_eq!(found(&drawn, still), [(1, 0.0)]);
        assert_eq!(found(&drawn, model), [(3, 2.0), (4, 2.0)]);

        world.get_mut::<crate::ModelRenderer>(model).unwrap().parts = vec![part(5)].into();
        let drawn = frame(&mut world, &mut kept);
        assert_eq!(found(&drawn, model), [(5, 2.0)], "a model whose parts change draws its new ones");

        world.despawn(still);
        let drawn = frame(&mut world, &mut kept);
        assert!(found(&drawn, still).is_empty(), "what is gone is not drawn");
        assert_eq!(found(&drawn, moving), [(2, 5.0)]);

        // Another world's Objs may have the same entities: nothing kept of the last one stands for them.
        let (mut other, [still, ..]) = level(10.0);
        let drawn = frame(&mut other, &mut kept);
        assert_eq!(found(&drawn, still), [(1, 10.0)]);
        assert_eq!(drawn.len(), 4);
    }

    fn inside(planes: &[[f32; 4]; 6], point: Vec3, radius: f32) -> bool {
        planes.iter().all(|p| Vec3::new(p[0], p[1], p[2]).dot(point) + p[3] >= -radius)
    }

    #[test]
    fn frustum_keeps_what_is_in_front_and_drops_the_rest() {
        let lens = crate::Lens { fov_y: 60f32.to_radians(), aspect: 16.0 / 9.0, near: 0.1, ortho: None };
        let planes = lens.planes(Vec3::ZERO, Quat::IDENTITY);
        assert!(inside(&planes, Vec3::new(0.0, 0.0, 10.0), 0.5));
        assert!(inside(&planes, Vec3::new(0.0, 0.0, 10_000.0), 0.5), "the far plane is at infinity");
        assert!(!inside(&planes, Vec3::new(0.0, 0.0, -10.0), 0.5), "behind the camera");
        assert!(!inside(&planes, Vec3::new(50.0, 0.0, 10.0), 0.5), "far to the right");
        assert!(!inside(&planes, Vec3::new(0.0, 20.0, 10.0), 0.5), "far above");
        assert!(inside(&planes, Vec3::new(5.9, 0.0, 10.0), 0.5), "just inside the right edge");
    }

    #[test]
    fn camera_looks_along_positive_z() {
        let view = Mat4::from_rotation_translation(Quat::IDENTITY, Vec3::ZERO).inverse();
        let lens = crate::Lens { fov_y: 1.0, aspect: 1.0, near: 0.1, ortho: None };
        let clip = lens.projection() * view * Vec4::new(0.0, 1.0, 5.0, 1.0);
        let ndc = clip.truncate() / clip.w;
        assert!(clip.w > 0.0, "points in front have positive w");
        assert!(ndc.y < 0.0, "up in the world is up on screen, which is -Y in Vulkan");
        assert!(ndc.z > 0.0 && ndc.z < 1.0, "reverse-Z depth lies in (0, 1)");
    }
}

/// The Pools, the Streams and then the Dry Areas nearest `camera`, as many
/// as a frame draws, and the points along the Streams.
fn water_bodies(
    world: &World,
    camera: Vec3,
    look: crate::looks::WaterLook,
    switched: &Switched,
) -> crate::water::WaterBodies {
    use crate::water_bodies::{DryArea, MAX_STREAM_POINTS, MAX_WATER_BODIES, Pool, Stream};
    let placed = |transform: &Transform, at: Option<&WorldTransform>| {
        at.map_or((transform.position, transform.rotation), |w| {
            let (_, rotation, position) = w.0.to_scale_rotation_translation();
            (position, rotation)
        })
    };
    let mut pools: Vec<(f32, crate::gpu::GpuWaterBody)> = world
        .query_ref::<(Entity, &Pool, &Transform, Option<&WorldTransform>)>()
        .without::<Destroying>()
        .into_iter()
        .filter(|(entity, ..)| switched.is_active(*entity))
        .map(|(_, pool, transform, at)| {
            let (position, rotation) = placed(transform, at);
            (position.distance_squared(camera), look.over_pool(*pool).gpu(position, rotation))
        })
        .collect();
    // Sphere and Box Wind Zones go with the Dry Areas, which the shaders tell apart by their kind.
    type Dry = (f32, crate::gpu::GpuWaterBody, Option<crate::MeshHandle>, Option<crate::gpu::GpuWaterBody>);
    let gusts: Vec<Dry> = world
        .query_ref::<(Entity, &crate::WindZone, &Transform, Option<&WorldTransform>)>()
        .without::<Destroying>()
        .into_iter()
        .filter(|(entity, zone, ..)| zone.shape != crate::WindShape::Global && switched.is_on(world, *entity, Switch::WindZone))
        .map(|(_, zone, transform, at)| {
            let (position, rotation) = placed(transform, at);
            (position.distance_squared(camera), zone.gpu_local(position, rotation), None, None)
        })
        .collect();
    // A mesh Dry Area takes its own mesh or its Obj's Mesh Renderer's; with neither it keeps nothing dry. Each brings
    // its bilge, if it has one.
    let mut dries: Vec<Dry> = world
        .query_ref::<(Entity, &DryArea, &Transform, Option<&WorldTransform>, Option<&MeshRenderer>)>()
        .without::<Destroying>()
        .into_iter()
        .filter(|(entity, ..)| switched.is_active(*entity))
        .filter_map(|(_, dry, transform, at, drawn)| {
            let (position, rotation) = placed(transform, at);
            let near = position.distance_squared(camera);
            match dry.shape {
                crate::DryShape::Mesh => {
                    let mesh = dry.mesh.or(drawn.map(|renderer| renderer.mesh))?;
                    let model = at.map_or_else(|| transform.matrix(), |w| w.0);
                    Some((near, DryArea::gpu_mesh(mesh, model), Some(mesh), dry.gpu_bilge(model)))
                }
                _ => {
                    let bilge = dry.gpu_bilge(Mat4::from_rotation_translation(rotation, position));
                    Some((near, dry.gpu(position, rotation), None, bilge))
                }
            }
        })
        .collect();
    // The water a Stream can run into: the sea, at its level, and each Pool of water.
    let sea =
        crate::ocean::seas(world).into_iter().find(|sea| switched.is_active(sea.entity)).map(|sea| sea.position.y);
    let ponds: Vec<(Pool, Vec3, Quat)> = world
        .query_ref::<(Entity, &Pool, &Transform, Option<&WorldTransform>)>()
        .without::<Destroying>()
        .into_iter()
        .filter(|(entity, pool, ..)| pool.liquid == crate::Liquid::Water && switched.is_active(*entity))
        .map(|(_, pool, t, at)| {
            let (position, rotation) = placed(t, at);
            (*pool, position, rotation)
        })
        .collect();
    // Each Stream's points along its Path, by how near the nearest of them is; a Stream of water running into a Pool
    // or the sea eases into it at its mouth.
    let mut streams: Vec<(f32, Stream, Vec<crate::water_bodies::StreamPoint>, Option<usize>)> = world
        .query_ref::<(Entity, &Stream, &voxear_scene::Path, &Transform, Option<&WorldTransform>)>()
        .without::<Destroying>()
        .into_iter()
        .filter(|(entity, ..)| switched.is_active(*entity))
        .map(|(_, stream, path, transform, at)| {
            let mut points = stream.points(path, at.map_or_else(|| transform.matrix(), |w| w.0));
            let mut pours = None;
            if let Some(end) = points.last().map(|p| p.position).filter(|_| stream.liquid == crate::Liquid::Water) {
                let pond = ponds.iter().find_map(|(pool, position, rotation)| {
                    pool.surface_over(*position, *rotation, end).filter(|surface| end.y < surface + 1.0)
                });
                let meets = pond.or(sea.filter(|level| end.y < level + 1.0));
                if let Some(level) = meets {
                    pours = crate::water_bodies::run_into(&mut points, level);
                }
            }
            let near = points.iter().map(|p| p.position.distance_squared(camera)).fold(f32::INFINITY, f32::min);
            (near, *stream, points, pours)
        })
        .collect();
    // Where Streams of water run into each other.
    let mut joining: Vec<crate::water_bodies::Joining> = streams
        .iter_mut()
        .map(|(_, stream, points, pours)| (stream.liquid == crate::Liquid::Water, std::mem::take(points), *pours))
        .collect();
    crate::water_bodies::join_streams(&mut joining);
    for ((_, _, points, pours), (_, joined, poured)) in streams.iter_mut().zip(joining) {
        (*points, *pours) = (joined, poured);
    }
    pools.sort_by(|a, b| a.0.total_cmp(&b.0));
    // The blocks' water the camera is in, first: a Pool over the same place is found after it, and is the one seen.
    // Likewise a Voxel Volume's rivers and lakes.
    let own = crate::water_bodies::block_water(world, camera, look.block_water());
    if let Some(body) = own.or_else(|| crate::water_bodies::voxel_water(world, camera, look.block_water())) {
        pools.insert(0, (0.0, body));
    }
    streams.sort_by(|a, b| a.0.total_cmp(&b.0));
    dries.extend(gusts);
    dries.sort_by(|a, b| a.0.total_cmp(&b.0));
    pools.truncate(MAX_WATER_BODIES / 2);
    streams.truncate(MAX_WATER_BODIES / 4);
    // Bilges are Pools, listed after the others, and find their Dry Area once it is listed.
    let bilges = MAX_WATER_BODIES / 2 - pools.len();
    let mut bilges: Vec<(usize, crate::gpu::GpuWaterBody)> =
        dries.iter().enumerate().filter_map(|(at, dry)| Some((at, dry.3?))).take(bilges).collect();
    dries.truncate(MAX_WATER_BODIES - pools.len() - bilges.len() - streams.len());
    bilges.retain(|(at, _)| *at < dries.len());
    let mut bodies: Vec<crate::gpu::GpuWaterBody> = pools.iter().map(|(_, body)| *body).chain(bilges.iter().map(|(_, body)| *body)).collect();
    let listed = (pools.len(), bodies.len());
    let (mut counts, mut points) = (Vec::new(), Vec::new());
    for (_, stream, along, pours) in &streams {
        let room = MAX_STREAM_POINTS - points.len();
        if along.len() < 2 || along.len() > room {
            continue;
        }
        bodies.push(stream.gpu(points.len() as u32, along.len() as u32, *pours));
        counts.push(along.len() as u32);
        points.extend(along.iter().map(|p| p.gpu()));
    }
    let first_dry = bodies.len() as u32;
    for (body, (dry, _)) in bodies[listed.0..listed.1].iter_mut().zip(&bilges) {
        body.shape = first_dry + *dry as u32 + 1;
    }
    let dry_meshes = (first_dry..).zip(&dries).filter_map(|(body, (_, _, mesh, _))| mesh.map(|mesh| (body, mesh))).collect();
    bodies.extend(dries.into_iter().map(|(_, body, ..)| body));
    crate::water::WaterBodies { bodies, pools: listed.1 as u32, streams: counts, points, dry_meshes }
}
