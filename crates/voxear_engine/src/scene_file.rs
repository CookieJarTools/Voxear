//! The `.scene` file format: plain TOML, so scenes diff and merge cleanly in
//! version control. Builds will use a binary form made by the content build.
//!
//! ```toml
//! format = 1
//!
//! [[obj]]
//! id = 1
//! name = "Main Camera"
//! position = [0.0, 2.2, -7.0]
//! rotation = [12.0, 0.0, 0.0]   # Euler degrees, applied Z, X, then Y, as in Unity
//! [obj.camera]
//! fov = 55.0
//!
//! [[obj]]
//! id = 2
//! name = "Crate"
//! parent = 1
//! behaviours = ["Game.Spinner"]
//! components = ["Game.Spin"]     # C# IComponent structs, which systems work on
//! [obj.enabled]                  # what is unticked: built-in components and behaviours
//! "Game.Spinner" = false
//! [obj.fields."Game.Spinner"]
//! degrees_per_second = 45.0
//! [obj.fields."Game.Spin"]
//! speed = 90.0
//! [obj.renderer]
//! mesh = "builtin:cube"          # or "<model guid>#mesh0.0", or a project path
//! material = { color = [0.5, 0.3, 0.9] }
//! ```
//!
//! An Obj's `[obj.audio]` is an Audio Source, and `audio_listener = true`
//! hears the game from it (see [`crate::audio`]). `[obj.ui_panel]` shows a
//! UI document on a rectangle in the world (see [`crate::ui_panels`]), and
//! `[obj.screen_ui]` one over the game's view (see [`crate::screen_ui`]), and `[obj.localized_text]` a string
//! table key's text in an element of either (see [`crate::localized_text`]). `[obj.lod_group]` is a
//! LOD Group, which shows one of its levels' Objs at a time (see
//! [`crate::lod_groups`]). `layer = 3` puts an Obj on a layer by its
//! number, which stays the same when the project renames it; a file
//! written by hand may name it instead, as `layer = "Player"` (see
//! [`LayerRef`]). `[obj.collider]`, `[obj.rigidbody]` and
//! `[obj.character]` are its physics (see [`crate::physics`]), with
//! `[obj.joint]` holding it to another (see [`crate::joints`]), `[obj.portal]`
//! showing the place another Portal stands in (see [`crate::portals`]), and
//! `[obj.vehicle]` and `[obj.wheel]` a vehicle and its wheels,
//! `[obj.collider2d]` and `[obj.rigidbody2d]` its 2D physics (see
//! [`crate::physics2d`]).
//!
//! An optional `[sky]` sets the sky colours and `[post]` the
//! post-processing (see [`PostProcess`]). Like Unity's global volume, the
//! last scene loaded with either one sets it for the whole level.
//!
//! An Obj with `prefab = "..."` is a prefab instance; see [`crate::prefab`].

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use voxear_assets::{AssetGuid, AssetRef};
use voxear_core::math::{EulerRot, Quat, Vec3};
use voxear_terrain::generate::{CaveExit, CaveShape};
use voxear_ecs::{Entity, World};
use voxear_render::{
    Camera, Foliage, FoliageInteraction, Light, LightKind, Lightmap, LightMode, LightProbeGroup, LodGroup, Look, LookName, MAX_TRANSITIONS, MeshRenderer, PostProcess, PostVolume, ProbeFill, ProbeResolution, ProbeUpdate, ReflectionProbe, Renderer,
    DryArea, ForceField, Ocean, ParticleSystem, Plant, Pool, Seasons, Sky, SkyBody, SkyMode, Stream, SunLook, VolumeShape, WindZone, scatter,
};
use voxear_scene::{
    BehaviourSpec, Behaviours, Layer, Layers, Name, OffComponents, Parent, SceneComponents, ScenePersistence, Switch,
    Transform,
};

use crate::{
    lighting::{LampsData, Lighting, LightingFile, SunData, WeatherData},
    audio::{AudioListener, AudioSource, AudioSourceData, audio_source_data},
    content::{Content, MaterialData, MaterialSource, linear, srgb},
    engine::{EditBehaviours, Engine},
    joints::JointData,
    lod_groups::LodGroupData,
    physics::{CharacterController, Collider, Joint, Rigidbody, Vehicle, Wheel},
    physics2d::{Collider2D, Rigidbody2D},
    prefab::{self, FlatObj, FromPrefab, ObjPath, PrefabInstance, Template},
};

pub const SCENE_FORMAT: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneFile {
    pub format: u32,
    /// The lighting settings it is lit by: a `.lighting` asset, by GUID or
    /// project path, or built-in lighting such as `builtin:golden_hour`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lighting: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sky: Option<SkyData>,
    /// A preset and the settings that differ from it, kept as written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post: Option<toml::Table>,
    /// The sun's look and shadows, as lighting settings write `[sun]`, where
    /// the scene names none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sun: Option<SunData>,
    /// How lamps cast their shadows, as lighting settings write `[lamps]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lamps: Option<LampsData>,
    /// The weather the level is in, as lighting settings write `[weather]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weather: Option<toml::Table>,
    #[serde(default, rename = "obj", skip_serializing_if = "Vec::is_empty")]
    pub objs: Vec<ObjData>,
}

impl Default for SceneFile {
    fn default() -> Self {
        Self {
            format: SCENE_FORMAT,
            lighting: None,
            sky: None,
            post: None,
            sun: None,
            lamps: None,
            weather: None,
            objs: Vec::new(),
        }
    }
}

impl SceneFile {
    /// Its own sun, lamps and weather.
    pub fn own_sun(&self) -> OwnSun {
        OwnSun { sun: self.sun, lamps: self.lamps, weather: self.weather.clone() }
    }

    /// Gives it `own` sun, lamps and weather.
    pub fn set_own_sun(&mut self, own: OwnSun) {
        (self.sun, self.lamps, self.weather) = (own.sun, own.lamps, own.weather);
    }

    /// Whether it sets any of the level's lighting: lighting settings it
    /// names, or a sky, post-processing, sun, lamps or weather of its own.
    pub fn has_environment(&self) -> bool {
        self.lighting.is_some() || self.sky.is_some() || self.post.is_some() || !self.own_sun().is_empty()
    }
}

/// A scene's own sun, lamps and weather, as lighting settings write them:
/// what it is lit by, with its own `[sky]` and `[post]`, where it names no
/// lighting settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OwnSun {
    pub sun: Option<SunData>,
    pub lamps: Option<LampsData>,
    pub weather: Option<toml::Table>,
}

impl OwnSun {
    pub fn is_empty(&self) -> bool {
        self.sun.is_none() && self.lamps.is_none() && self.weather.is_none()
    }
}

/// The sun, lamps and weather the scene lighting the level sets of its own,
/// as it writes them, so a save writes them back.
pub struct SceneSun(pub OwnSun);

/// A scene's own sky, post-processing, sun, lamps and weather as lighting
/// settings write them: the look its `[post]` picks, its `[sky]`, and the
/// rest of its `[post]`.
pub fn own_lighting(sky: Option<SkyData>, post: Option<&toml::Table>, own: &OwnSun) -> Result<LightingFile> {
    let mut post = post.cloned().unwrap_or_default();
    let look = post.remove("look").and_then(|look| look.as_str().map(str::to_string));
    Ok(LightingFile {
        look,
        sky: sky.map(toml::Table::try_from).transpose().context("writing the scene's sky")?,
        sun: own.sun,
        lamps: own.lamps,
        post: (!post.is_empty()).then_some(post),
        weather: own.weather.clone(),
        ..LightingFile::default()
    })
}

/// A scene's own settings from lighting settings, as [`own_lighting`] writes
/// them: its `[sky]`, `[post]` and the rest. A `[sky]` that writes only some
/// settings is laid over `sky`, the scene's sky before, or its look's.
pub fn split_own_lighting(
    file: &LightingFile,
    sky: Option<SkyData>,
) -> Result<(Option<SkyData>, Option<toml::Table>, OwnSun)> {
    let sky = match &file.sky {
        Some(written) => {
            let look = file.look.as_deref().map(LookName::parse).transpose()?.map(Look::of);
            let before = sky.unwrap_or_else(|| sky_data(&look.map_or_else(Sky::default, |look| look.sky)));
            let mut table = toml::Table::try_from(before).context("writing the scene's sky")?;
            crate::lighting::merge(&mut table, written);
            Some(table.try_into().context("reading the scene's [sky]")?)
        }
        None => None,
    };
    let mut post = file.post.clone().unwrap_or_default();
    if let Some(look) = &file.look {
        post.insert("look".into(), toml::Value::String(look.clone()));
    }
    let post = (!post.is_empty()).then_some(post);
    // Checked as lighting settings would be, so a scene is never given one it could not be lit by.
    file.resolve()?;
    Ok((sky, post, OwnSun { sun: file.sun, lamps: file.lamps, weather: file.weather.clone() }))
}

/// The `[post]` table the current post-processing came from, so saving a
/// scene writes back its preset and overrides rather than every setting.
pub struct PostTable(pub toml::Table);

/// The sky came from the scene's look or lighting rather than its own
/// `[sky]`, so a save leaves it out, and changing the look changes the sky.
pub struct SkyFromLook;

/// The lighting settings the scene names, as it names them, so a save
/// writes them back.
pub struct SceneLighting(pub String);

/// The post-processing of the scene's lighting settings, beneath the
/// scene's own `[post]`, for what reads assets from it (its colour
/// lookup table).
pub struct LightingPost(pub toml::Table);

/// Sky colours are sRGB, like every colour in project files.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkyData {
    /// `"gradient"`, the colours below, or `"atmosphere"`, the Earth's sky
    /// lit by the sun.
    #[serde(default, skip_serializing_if = "is_gradient")]
    pub mode: SkyModeData,
    pub zenith: [f32; 3],
    pub horizon: [f32; 3],
    pub ground: [f32; 3],
    #[serde(default = "one_f32")]
    pub ambient: f32,
    /// How bright the stars are, 1 as the night sky shows them; they show
    /// only when the sky is dark.
    #[serde(default = "one_f32", skip_serializing_if = "is_one_f32")]
    pub stars: f32,
    /// The atmosphere's haze, 1 as on a clear day.
    #[serde(default = "one_f32", skip_serializing_if = "is_one_f32")]
    pub haze: f32,
    /// The colour the haze scatters, white for grey moisture, warmer for dust.
    #[serde(default = "white", skip_serializing_if = "is_white")]
    pub haze_tint: [f32; 3],
    /// How much the haze glows round the sun, 0 to 0.95.
    #[serde(default = "default_haze_glow", skip_serializing_if = "is_default_haze_glow")]
    pub haze_glow: f32,
    /// How quickly haze builds up with distance.
    #[serde(default = "default_distance_haze", skip_serializing_if = "is_default_distance_haze")]
    pub distance_haze: f32,
    /// The sun's disc across the sky, in degrees.
    #[serde(default = "default_sun_size", skip_serializing_if = "is_default_sun_size")]
    pub sun_size: f32,
    /// The sky's clouds, left out where they are as a new sky's: none.
    #[serde(default, skip_serializing_if = "no_clouds_set")]
    pub clouds: voxear_render::Clouds,
    /// A gradient sky drawn as a picture of the whole sky, an equirectangular
    /// panorama such as an HDR picture, by the picture's ID, and how far it
    /// is turned round, in degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<voxear_assets::AssetGuid>,
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub picture_turn: f32,
}

fn no_clouds_set(clouds: &voxear_render::Clouds) -> bool {
    *clouds == voxear_render::Clouds::default()
}

fn default_haze_glow() -> f32 {
    Sky::default().haze_glow
}

fn is_default_haze_glow(glow: &f32) -> bool {
    *glow == default_haze_glow()
}

fn default_distance_haze() -> f32 {
    Sky::default().distance_haze
}

fn is_default_distance_haze(distance: &f32) -> bool {
    *distance == default_distance_haze()
}

fn default_sun_size() -> f32 {
    Sky::default().sun_size
}

fn is_default_sun_size(size: &f32) -> bool {
    *size == default_sun_size()
}

fn is_white(color: &[f32; 3]) -> bool {
    *color == [1.0; 3]
}

/// A [`SkyMode`] as scene files write it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkyModeData {
    #[default]
    Gradient,
    Atmosphere,
}

/// A [`SkyBody`] as scene files write it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkyBodyData {
    #[default]
    Sun,
    Moon,
}

fn is_sun(body: &SkyBodyData) -> bool {
    *body == SkyBodyData::Sun
}

fn is_gradient(mode: &SkyModeData) -> bool {
    *mode == SkyModeData::Gradient
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjData {
    /// Unique within the file; `parent` refers to it.
    pub id: u32,
    /// Prefab instances keep the prefab root's name when this is empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Makes this Obj an instance of a prefab, by GUID or project path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefab: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u32>,
    /// Left out, the transform is the identity, or a prefab instance keeps
    /// its prefab root's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f32; 3]>,
    /// Euler degrees, applied Z, then X, then Y, as in Unity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<[f32; 3]>,
    /// Survives level changes, like Unity's `DontDestroyOnLoad`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub persistent: bool,
    /// `false` switches the Obj off, and everything under it, as Unity's
    /// `SetActive(false)`. Left out, it is on, or a prefab instance keeps
    /// its prefab root's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,
    /// Components and behaviours switched off, as Unity's `enabled`: a
    /// built-in component by its name, a behaviour by its C# type, as
    /// `enabled = { light = false, "Game.Spinner" = false }`. One left out is
    /// on, or as its prefab has it; an instance writes `true` to switch on
    /// one its prefab has off.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub enabled: BTreeMap<String, bool>,
    /// Full C# type names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub behaviours: Vec<String>,
    /// C# components (`IComponent` structs), by full type name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<String>,
    /// Values for the behaviours' and components' serialized fields, by type
    /// and then field name. Field names may be written in snake_case.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, toml::Table>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<CameraData>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<LightData>,
    /// A post volume, whose post-processing blends in as the camera comes
    /// into it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_volume: Option<PostVolumeData>,
    /// A reflection probe, whose box reflects what can be seen from its
    /// middle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reflection_probe: Option<ReflectionProbeData>,
    /// A box of reverb probes, baked for how long sound rings through it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reverb_probe: Option<ReverbProbeData>,
    /// Still for lighting: a lighting bake gives its meshes a lightmap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lightmap: Option<LightmapData>,
    /// Light probes, which a lighting bake bakes and Objs without a
    /// lightmap are lit by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_probe_group: Option<LightProbeGroupData>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renderer: Option<RendererData>,
    /// A whole model drawn by the Obj, each part where the model puts it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelData>,
    /// An Audio Source, which plays a sound from the Obj.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<AudioSourceData>,
    /// Hears the game's sound from here rather than from the camera.
    #[serde(default, skip_serializing_if = "is_false")]
    pub audio_listener: bool,
    /// A UI Panel, which shows a UI document on a rectangle in the world.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui_panel: Option<crate::ui_panels::UiPanelData>,
    /// A Screen UI, which shows a UI document over the game's view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_ui: Option<crate::screen_ui::ScreenUiData>,
    /// A Map, which shows the world of blocks as a minimap and a map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<crate::map::MapData>,
    /// A Map Marker, which marks its Obj on every map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_marker: Option<crate::map::MapMarker>,
    /// A Localized Text, which shows a key's text in its UI document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub localized_text: Option<crate::localized_text::LocalizedText>,
    /// A LOD Group, which shows one of its levels' Objs at a time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lod_group: Option<LodGroupData>,
    /// Its layer, when not Default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<LayerRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collider: Option<Collider>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rigidbody: Option<Rigidbody>,
    /// A Wind Zone, blowing along the Obj's +Z over the whole level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind_zone: Option<WindZone>,
    /// A rope tied at the Obj, holding up what was built in an endless
    /// Voxel Volume (see [`crate::voxel_ropes`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voxel_rope: Option<crate::voxel_ropes::VoxelRope>,
    /// A Particle System, sending out particles from the Obj.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub particles: Option<ParticleSystem>,
    /// A Force Field, moving the particles round the Obj.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force_field: Option<ForceField>,
    /// Smoke filling the space round the Obj.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smoke: Option<voxear_render::Smoke>,
    /// A box of small voxels drawn on the Obj, and what is stamped into it.
    pub voxel_volume: Option<crate::voxel_volumes::VoxelVolumeData>,
    /// A trail of mist left behind the Obj as it moves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mist: Option<voxear_render::Mist>,
    /// Bends the picture behind the Obj and splits its colours, in a shape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distortion: Option<voxear_render::Distortion>,
    /// A picture laid onto whatever stands in the Obj's box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decal: Option<voxear_render::Decal>,
    /// Shared with a networked game's players.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net: Option<crate::net::NetObject>,
    /// Plays one of the Obj's model's clips.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animator: Option<crate::animation::Animator>,
    /// Animates the Obj's model from how the Obj moves, by what its bones say they are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mob_motion: Option<crate::animation::MobMotion>,
    /// Walks the Obj through a world of blocks by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_mob: Option<crate::block_mob::BlockMob>,
    /// Finds the Obj's way to where it is sent, and walks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nav_agent: Option<crate::nav_agent::NavAgent>,
    /// Gives a box of the world an area of ground for navigation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nav_area: Option<crate::navigation::NavArea>,
    /// Joins its Obj to a point that walking does not reach, for navigation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nav_link: Option<crate::navigation::NavLink>,
    /// Shapes the ground a world of blocks makes under and round it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground_fit: Option<crate::ground_fit::GroundFit>,
    /// Makes it come and go with the ground of a world of blocks under it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streams_with_ground: Option<crate::ground_streaming::StreamsWithGround>,
    /// A road laid on the ground of a world of blocks along its points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub road: Option<crate::roads::Road>,
    /// An area of a world of blocks laid with blocks, level or following the ground.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area_fill: Option<crate::roads::AreaFill>,
    /// A part of a world with tags, which structures keep to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world_area: Option<crate::world_areas::WorldArea>,
    /// A world's own data for each area tag, where no area carries it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area_defaults: Option<crate::world_areas::AreaDefaults>,
    /// A way through a world of a kind: road, sea, air or the game's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<crate::world_routes::Route>,
    /// A place on a route, with data of the game's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route_stop: Option<crate::world_routes::RouteStop>,
    /// How much ground a prefab takes up, its front and its door, for placing it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<crate::prefab_placing::Placement>,
    /// Paints prefabs onto the ground under its Obj in the editor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefab_brush: Option<crate::prefab_placing::PrefabBrush>,
    /// Its still collider walked on in a world of blocks's navigation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub walkable: Option<crate::walkable_models::Walkable>,
    /// A box agents go round, cut out of the nav where it stands still.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nav_obstacle: Option<crate::nav_obstacle::NavObstacle>,
    /// The Obj's own place in a crowd: its tier, or how much it matters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crowd_member: Option<crate::crowds::CrowdMember>,
    /// Animates the Obj's model by motion matching over its clips.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_matcher: Option<crate::animation::MotionMatcher>,
    /// Keeps the Obj on a bone of its parent's model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bone_attachment: Option<crate::animation::BoneAttachment>,
    /// A First-Person View, a camera in a character's own head.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_person: Option<crate::first_person::FirstPersonView>,
    /// A Gun, and a Gun Holder holding one (the Guns module).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gun: Option<crate::guns::Gun>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gun_holder: Option<crate::guns::GunHolder>,
    /// A moving part of the gun this Obj is under (the Guns module).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gun_part: Option<crate::guns::mechanism::GunPart>,
    /// An Ocean, the sea filling the level at the Obj's height.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ocean: Option<Ocean>,
    /// A Pool, water (or lava) over a box of ground at the Obj's height.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pool: Option<Pool>,
    /// A Dry Area, keeping water out of its shape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dry_area: Option<DryAreaData>,
    /// A Path, points joined by a curve through them, for a Stream to run along.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<voxear_scene::Path>,
    /// A Stream, water (or lava) running along the Obj's Path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<Stream>,
    /// A Buoyancy, floating the Obj's Rigidbody on water.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buoyancy: Option<crate::water::Buoyancy>,
    /// Seasons, turning the level's plants through the year.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seasons: Option<Seasons>,
    /// A Climate: the level's clock, and its climate where no generator gives one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub climate: Option<crate::heat::Climate>,
    /// Storms: whether the level's storms come by themselves, and how its sea is drawn in rough weather.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storms: Option<crate::storms::StormRules>,
    /// A Heat Source, warming or cooling what is near it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heat_source: Option<crate::heat::HeatSource>,
    /// A Heat Zone, an area hotter or colder than round it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heat_zone: Option<crate::heat::HeatZone>,
    /// A Heat Body, taking the temperature of where it is and changing with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heat_body: Option<crate::heat::HeatBody>,
    /// Bends foliage out of the Obj's way as it passes through.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foliage_interaction: Option<FoliageInteraction>,
    /// Leaves tracks in the ground where the Obj touches it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_maker: Option<voxear_render::TrackMaker>,
    /// How the Obj stirs the water it moves through (`voxear_render::WaterWake`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water_wake: Option<voxear_render::WaterWake>,
    /// One shape of a cave room, and where a tunnel may join one: what a Cave Network's rooms are made of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cave_shape: Option<CaveShape>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cave_exit: Option<CaveExit>,
    /// One plant, grown in many places without an Obj each.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foliage: Option<FoliageData>,
    /// A Terrain, ground from the Obj's position along +x and +z (the
    /// Terrain module).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terrain: Option<TerrainData>,
    /// A Block World, blocks from the Obj's position along +x, +y and +z
    /// (the Terrain module).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_world: Option<BlockWorldData>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character: Option<CharacterController>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joint: Option<JointData>,
    /// A Portal, which shows the place another stands in and takes Objs
    /// there (see [`crate::portals`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portal: Option<crate::portals::PortalData>,
    /// The Obj its camera films, by its place in the same file: the
    /// camera's view is carried through a Portal that lies between them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_follows: Option<crate::lod_groups::FileRef>,
    /// The camera its camera is drawn over, stacked, by its place in the
    /// same file (see `voxear_render::CameraOver`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_over: Option<crate::lod_groups::FileRef>,
    /// The camera whose picture its mesh shows (see
    /// `voxear_render::CameraScreen`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_screen: Option<CameraScreenData>,
    /// Keeps a group of Objs in view, by their places in the same file
    /// (see [`crate::camera_rigs`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_rig: Option<crate::camera_rigs::CameraRigData>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collider2d: Option<Collider2D>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rigidbody2d: Option<Rigidbody2D>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sprite_renderer: Option<voxear_render::SpriteRenderer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sprite_animator: Option<voxear_render::SpriteAnimator>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<crate::two_d::tilemaps::Grid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilemap: Option<crate::two_d::tilemaps::Tilemap>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilemap_collider2d: Option<crate::two_d::tilemaps::TilemapCollider2D>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light2d: Option<voxear_render::Light2D>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow_caster2d: Option<voxear_render::ShadowCaster2D>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pixel_perfect_camera: Option<crate::two_d::pixel_camera::PixelPerfectCamera>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vehicle: Option<Vehicle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wheel: Option<Wheel>,
    /// Changes to Objs inside a prefab instance, by path (`"2"`, `"3/2"`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub overrides: BTreeMap<String, toml::Table>,
    /// Components a prefab locks, so its instances show designers only some
    /// fields: by component (a behaviour's type, or `renderer`, `light`,
    /// `camera` or `audio`), each with the fields still shown. Only a prefab's own file
    /// sets them; an instance cannot change them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub locks: BTreeMap<String, Vec<String>>,
}

impl ObjData {
    pub fn new(id: u32, name: &str) -> Self {
        Self {
            id,
            name: name.to_string(),
            prefab: None,
            parent: None,
            position: None,
            rotation: None,
            scale: None,
            persistent: false,
            active: None,
            enabled: BTreeMap::new(),
            behaviours: Vec::new(),
            components: Vec::new(),
            fields: BTreeMap::new(),
            camera: None,
            light: None,
            post_volume: None,
            reflection_probe: None,
            reverb_probe: None,
            lightmap: None,
            light_probe_group: None,
            renderer: None,
            model: None,
            audio: None,
            audio_listener: false,
            ui_panel: None,
            screen_ui: None,
            map: None,
            map_marker: None,
            localized_text: None,
            layer: None,
            collider: None,
            wind_zone: None,
            voxel_rope: None,
            particles: None,
            force_field: None,
            smoke: None,
            voxel_volume: None,
            mist: None,
            distortion: None,
            decal: None,
            net: None,
            animator: None,
            mob_motion: None,
            block_mob: None,
            nav_agent: None,
            nav_area: None,
            nav_link: None,
            ground_fit: None,
            streams_with_ground: None,
            road: None,
            area_fill: None,
            world_area: None,
            area_defaults: None,
            route: None,
            route_stop: None,
            placement: None,
            prefab_brush: None,
            walkable: None,
            nav_obstacle: None,
            crowd_member: None,
            motion_matcher: None,
            bone_attachment: None,
            first_person: None,
            gun: None,
            gun_holder: None,
            gun_part: None,
            ocean: None,
            pool: None,
            dry_area: None,
            path: None,
            stream: None,
            buoyancy: None,
            seasons: None,
            climate: None,
            storms: None,
            heat_source: None,
            heat_zone: None,
            heat_body: None,
            foliage_interaction: None,
            track_maker: None,
            water_wake: None,
            cave_shape: None,
            cave_exit: None,
            foliage: None,
            terrain: None,
            block_world: None,
            rigidbody: None,
            character: None,
            joint: None,
            portal: None,
            camera_follows: None,
            camera_over: None,
            camera_screen: None,
            camera_rig: None,
            collider2d: None,
            rigidbody2d: None,
            sprite_renderer: None,
            sprite_animator: None,
            grid: None,
            tilemap: None,
            tilemap_collider2d: None,
            light2d: None,
            shadow_caster2d: None,
            pixel_perfect_camera: None,
            vehicle: None,
            wheel: None,
            lod_group: None,
            overrides: BTreeMap::new(),
            locks: BTreeMap::new(),
        }
    }

    pub fn position(&self) -> [f32; 3] {
        self.position.unwrap_or([0.0; 3])
    }

    /// Whether the behaviour of this type starts enabled.
    pub fn is_enabled(&self, behaviour: &str) -> bool {
        self.enabled.get(behaviour) != Some(&false)
    }

    /// Whether the Obj's own switch is on.
    pub fn is_active(&self) -> bool {
        self.active != Some(false)
    }

    /// The built-in components it switches off.
    pub fn off_components(&self) -> OffComponents {
        self.enabled.iter().filter(|(_, on)| !**on).filter_map(|(name, _)| Switch::named(name)).collect()
    }

    pub fn rotation(&self) -> [f32; 3] {
        self.rotation.unwrap_or([0.0; 3])
    }

    pub fn scale(&self) -> [f32; 3] {
        self.scale.unwrap_or([1.0; 3])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraData {
    #[serde(default = "default_fov")]
    pub fov: f32,
    #[serde(default = "one_f32", skip_serializing_if = "is_one_f32")]
    pub exposure: f32,
    /// How near the camera sees, in metres.
    #[serde(default = "default_near", skip_serializing_if = "is_default_near")]
    pub near: f32,
    /// `perspective`, or `orthographic`, every ray parallel.
    #[serde(default, skip_serializing_if = "is_perspective")]
    pub projection: voxear_render::Projection,
    /// With an orthographic projection, half the height it sees, in metres.
    #[serde(default = "default_ortho_size", skip_serializing_if = "is_default_ortho_size")]
    pub size: f32,
    /// `vertical` or `horizontal`: which way `fov` is measured.
    #[serde(default, skip_serializing_if = "is_default")]
    pub fov_axis: voxear_render::FovAxis,
    /// A physical camera's lens: `{ focal_length = 35, sensor = [36, 24], gate_fit = "fill", shift = [0, 0] }`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physical: Option<voxear_render::PhysicalLens>,
    /// How far it sees, in metres; left out, as far as there is anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub far: Option<f32>,
    /// Where on the screen it draws: left, bottom, width and height from 0 to 1.
    #[serde(default = "whole_viewport", skip_serializing_if = "is_whole_viewport")]
    pub viewport: [f32; 4],
    /// The lowest draws first, the highest on top.
    #[serde(default, skip_serializing_if = "is_default")]
    pub priority: i32,
    /// The layers it sees, a bit each; left out, every one.
    #[serde(default = "every_layer", skip_serializing_if = "is_every_layer")]
    pub layers: u32,
    /// `{ kind = "display", display = 1 }`, or `{ kind = "picture", width = 512, height = 512 }`.
    #[serde(default = "first_display", skip_serializing_if = "is_first_display")]
    pub target: voxear_render::CameraTarget,
    /// `{ kind = "sky" }`, `{ kind = "color", color = [r, g, b] }` or `{ kind = "nothing" }`.
    #[serde(default, skip_serializing_if = "is_default")]
    pub background: voxear_render::Background,
    /// `{ post = true, anti_aliasing = "taa", hdr = true, occlusion_culling = true }`.
    #[serde(default, skip_serializing_if = "is_default")]
    pub finish: voxear_render::CameraFinish,
    /// An oblique near plane, `[nx, ny, nz, d]`, what is behind it not drawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip_plane: Option<[f32; 4]>,
}

/// A camera's picture on an Obj's mesh, as a scene writes it:
/// `camera_screen = { camera = "Security Camera", brightness = 1.0 }`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraScreenData {
    pub camera: crate::lod_groups::FileRef,
    #[serde(default = "one_f32", skip_serializing_if = "is_one_f32")]
    pub brightness: f32,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

fn whole_viewport() -> [f32; 4] {
    [0.0, 0.0, 1.0, 1.0]
}

fn is_whole_viewport(viewport: &[f32; 4]) -> bool {
    *viewport == whole_viewport()
}

fn every_layer() -> u32 {
    voxear_render::EVERY_LAYER
}

fn is_every_layer(layers: &u32) -> bool {
    *layers == every_layer()
}

fn first_display() -> voxear_render::CameraTarget {
    voxear_render::CameraTarget::Display { display: 0 }
}

fn is_first_display(target: &voxear_render::CameraTarget) -> bool {
    *target == first_display()
}

impl CameraData {
    pub fn of(camera: &Camera) -> Self {
        let Camera {
            fov_y_degrees: fov,
            exposure,
            near,
            projection,
            size,
            fov_axis,
            physical,
            far,
            viewport,
            priority,
            layers,
            target,
            background,
            finish,
            custom_projection: _,
            clip_plane,
        } = *camera;
        Self {
            fov,
            exposure,
            near,
            projection,
            size,
            fov_axis,
            physical,
            far,
            viewport,
            priority,
            layers,
            target,
            background,
            finish,
            clip_plane,
        }
    }

    /// The camera it makes; a projection of its own is a script's alone.
    pub fn camera(&self) -> Camera {
        let Self {
            fov,
            exposure,
            near,
            projection,
            size,
            fov_axis,
            physical,
            far,
            viewport,
            priority,
            layers,
            target,
            background,
            finish,
            clip_plane,
        } = *self;
        Camera {
            fov_y_degrees: fov,
            exposure,
            near,
            projection,
            size,
            fov_axis,
            physical,
            far,
            viewport,
            priority,
            layers,
            target,
            background,
            finish,
            custom_projection: None,
            clip_plane,
        }
    }
}

fn is_perspective(projection: &voxear_render::Projection) -> bool {
    *projection == voxear_render::Projection::Perspective
}

fn default_ortho_size() -> f32 {
    Camera::default().size
}

fn is_default_ortho_size(size: &f32) -> bool {
    *size == default_ortho_size()
}

/// A post volume as a scene writes it:
///
/// ```toml
/// [obj.post_volume]
/// shape = "box"            # or "sphere", or "global" for everywhere
/// blend_distance = 2.0     # metres outside it that it fades in over
/// weight = 1.0
/// priority = 0
/// [obj.post_volume.post]   # what it changes, as [post] writes it
/// bloom = { intensity = 0.2 }
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostVolumeData {
    #[serde(default)]
    pub shape: VolumeShapeData,
    #[serde(default = "one_f32")]
    pub blend_distance: f32,
    #[serde(default = "one_f32")]
    pub weight: f32,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub priority: i32,
    #[serde(default)]
    pub post: toml::Table,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VolumeShapeData {
    Global,
    #[default]
    Box,
    Sphere,
}

fn is_zero_i32(value: &i32) -> bool {
    *value == 0
}

impl PostVolumeData {
    pub fn component(&self) -> Result<PostVolume> {
        let shape = match self.shape {
            VolumeShapeData::Global => VolumeShape::Global,
            VolumeShapeData::Box => VolumeShape::Box,
            VolumeShapeData::Sphere => VolumeShape::Sphere,
        };
        let volume = PostVolume {
            shape,
            blend_distance: self.blend_distance,
            weight: self.weight,
            priority: self.priority,
            overrides: self.post.clone(),
        };
        volume.check()?;
        Ok(volume)
    }

    pub fn of(volume: &PostVolume) -> Self {
        let shape = match volume.shape {
            VolumeShape::Global => VolumeShapeData::Global,
            VolumeShape::Box => VolumeShapeData::Box,
            VolumeShape::Sphere => VolumeShapeData::Sphere,
        };
        Self {
            shape,
            blend_distance: volume.blend_distance,
            weight: volume.weight,
            priority: volume.priority,
            post: volume.overrides.clone(),
        }
    }
}

/// A reflection probe as a scene writes it, each value left out at its
/// default:
///
/// ```toml
/// [obj.reflection_probe]
/// update = "live"          # or "once", the default: as the level opens, or from its bake
/// interval = 0.5           # a live probe's seconds between captures, 0 for every frame
/// blend_distance = 1.0     # metres outside its box that it fades out over
/// box_projection = true
/// intensity = 1.0
/// importance = 0           # where boxes overlap, the higher first
/// resolution = 128         # texels across each face: 64, 128, 256 or 512
/// capture_offset = [0.0, 0.0, 0.0]  # where it takes its picture, from its box's middle
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReflectionProbeData {
    #[serde(default, skip_serializing_if = "ProbeUpdateData::is_once")]
    pub update: ProbeUpdateData,
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub interval: f32,
    #[serde(default = "one_f32", skip_serializing_if = "is_one_f32")]
    pub blend_distance: f32,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub box_projection: bool,
    #[serde(default = "one_f32", skip_serializing_if = "is_one_f32")]
    pub intensity: f32,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub importance: i32,
    #[serde(default = "probe_size", skip_serializing_if = "is_probe_size")]
    pub resolution: u32,
    #[serde(default, skip_serializing_if = "is_origin")]
    pub capture_offset: [f32; 3],
}

fn probe_size() -> u32 {
    ProbeResolution::default().texels()
}

fn is_probe_size(texels: &u32) -> bool {
    *texels == probe_size()
}

fn is_origin(point: &[f32; 3]) -> bool {
    *point == [0.0; 3]
}

/// When a reflection probe is captured, as a scene names it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProbeUpdateData {
    #[default]
    Once,
    Live,
}

impl ProbeUpdateData {
    fn is_once(&self) -> bool {
        *self == Self::Once
    }
}

impl ReflectionProbeData {
    pub fn component(&self) -> ReflectionProbe {
        let update = match self.update {
            ProbeUpdateData::Once => ProbeUpdate::Once,
            ProbeUpdateData::Live => ProbeUpdate::Live,
        };
        ReflectionProbe {
            update,
            interval: self.interval.max(0.0),
            blend_distance: self.blend_distance.max(0.0),
            box_projection: self.box_projection,
            intensity: self.intensity.max(0.0),
            importance: self.importance,
            // Between sizes, the next one up.
            resolution: ProbeResolution::ALL
                .into_iter()
                .find(|resolution| resolution.texels() >= self.resolution)
                .unwrap_or(ProbeResolution::Size512),
            capture_offset: self.capture_offset.into(),
            captures: 0,
        }
    }

    pub fn of(probe: &ReflectionProbe) -> Self {
        let update = match probe.update {
            ProbeUpdate::Once => ProbeUpdateData::Once,
            ProbeUpdate::Live => ProbeUpdateData::Live,
        };
        Self {
            update,
            interval: probe.interval,
            blend_distance: probe.blend_distance,
            box_projection: probe.box_projection,
            intensity: probe.intensity,
            importance: probe.importance,
            resolution: probe.resolution.texels(),
            capture_offset: probe.capture_offset.into(),
        }
    }
}

/// A box of reverb probes as a scene writes it, each value left out at its
/// default:
///
/// ```toml
/// [obj.reverb_probe]
/// size = [20.0, 6.0, 20.0]   # metres along each axis of the world, round the Obj
/// spacing = 3.0              # metres between its probes
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReverbProbeData {
    #[serde(default = "default_reverb_size", skip_serializing_if = "is_default_reverb_size")]
    pub size: [f32; 3],
    #[serde(default = "default_reverb_spacing", skip_serializing_if = "is_default_reverb_spacing")]
    pub spacing: f32,
}

fn default_reverb_size() -> [f32; 3] {
    crate::reverb_probes::ReverbProbe::default().size
}

fn is_default_reverb_size(size: &[f32; 3]) -> bool {
    *size == default_reverb_size()
}

fn default_reverb_spacing() -> f32 {
    crate::reverb_probes::ReverbProbe::default().spacing
}

fn is_default_reverb_spacing(spacing: &f32) -> bool {
    *spacing == default_reverb_spacing()
}

impl ReverbProbeData {
    pub fn component(&self) -> crate::reverb_probes::ReverbProbe {
        crate::reverb_probes::ReverbProbe { size: self.size.map(|side| side.max(0.0)), spacing: self.spacing.max(0.25) }
    }

    pub fn of(probe: &crate::reverb_probes::ReverbProbe) -> Self {
        Self { size: probe.size, spacing: probe.spacing }
    }
}
/// A Lightmap as a scene writes it, each value left out at its default:
///
/// ```toml
/// [obj.lightmap]
/// scale = 2.0        # times the level's texels a metre
/// cast = false       # shades and bounces no light in the bake
/// receive = false    # lit by the light probes, not a lightmap
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightmapData {
    #[serde(default = "one_f32", skip_serializing_if = "is_one_f32")]
    pub scale: f32,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub cast: bool,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub receive: bool,
}

impl LightmapData {
    pub fn component(&self) -> Lightmap {
        Lightmap { scale: self.scale.max(0.0), cast: self.cast, receive: self.receive }
    }

    pub fn of(lightmap: &Lightmap) -> Self {
        Self { scale: lightmap.scale, cast: lightmap.cast, receive: lightmap.receive }
    }
}

/// A Light Probe Group as a scene writes it: probes placed by hand, in the
/// Obj's space, and a grid filling its box, `spacing` metres apart; without
/// `fill`, only the points.
///
/// ```toml
/// [obj.light_probe_group]
/// points = [[0.0, 1.5, 0.0], [2.0, 1.5, 0.0]]
/// fill = 2.0
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightProbeGroupData {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<f32>,
}

impl LightProbeGroupData {
    pub fn component(&self) -> LightProbeGroup {
        LightProbeGroup {
            points: self.points.iter().map(|&p| Vec3::from(p)).collect(),
            fill: self.fill.map(|spacing| ProbeFill { spacing: spacing.max(0.05) }),
        }
    }

    pub fn of(group: &LightProbeGroup) -> Self {
        Self {
            points: group.points.iter().map(|p| p.to_array()).collect(),
            fill: group.fill.map(|fill| fill.spacing),
        }
    }
}

/// A light as a scene writes it. A `cookie` is a picture the light shines
/// through, and a `profile` an `.ies` file, each by GUID or project path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum LightData {
    Directional {
        #[serde(default = "white")]
        color: [f32; 3],
        #[serde(default = "default_sun")]
        intensity: f32,
        /// The colour of a light this hot, in kelvin, which `color` then filters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        temperature: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cookie: Option<String>,
        /// How many metres the cookie covers before it repeats.
        #[serde(default = "default_cookie_size")]
        cookie_size: f32,
        /// How wide the sun looks, in degrees, which softens its shadows.
        #[serde(default = "default_softness")]
        softness: f32,
        /// sRGB: the colour its shadows take, as a share of its light.
        #[serde(default, skip_serializing_if = "is_black3")]
        shadow_tint: [f32; 3],
        /// What it shows as in the sky: `"sun"`, or `"moon"` for a night sky.
        #[serde(default, skip_serializing_if = "is_sun")]
        body: SkyBodyData,
        /// What of it a lighting bake keeps: `"realtime"`, `"mixed"` (the default) or `"baked"`.
        #[serde(default, skip_serializing_if = "LightModeData::is_mixed")]
        mode: LightModeData,
    },
    Point {
        #[serde(default = "white")]
        color: [f32; 3],
        #[serde(default = "default_lamp")]
        intensity: f32,
        /// The colour of a light this hot, in kelvin, which `color` then filters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        temperature: Option<f32>,
        #[serde(default = "default_range")]
        range: f32,
        /// Whether it casts shadows (see `Light::shadows`).
        #[serde(default = "yes", skip_serializing_if = "is_true")]
        shadows: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
        /// What of it a lighting bake keeps: `"realtime"`, `"mixed"` (the default) or `"baked"`.
        #[serde(default, skip_serializing_if = "LightModeData::is_mixed")]
        mode: LightModeData,
        /// Its bulb's radius, which softens its shadow (see `Light::radius`).
        #[serde(default, skip_serializing_if = "is_zero_f32")]
        radius: f32,
        /// Whether its shadow softens as wide as it is (see `Light::soft_shadows`).
        #[serde(default = "yes", skip_serializing_if = "is_true")]
        soft_shadows: bool,
        /// Whether it glows as a small point far off (see `Light::far_glow`).
        #[serde(default = "yes", skip_serializing_if = "is_true")]
        far_glow: bool,
    },
    Spot {
        #[serde(default = "white")]
        color: [f32; 3],
        #[serde(default = "default_lamp")]
        intensity: f32,
        /// The colour of a light this hot, in kelvin, which `color` then filters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        temperature: Option<f32>,
        #[serde(default = "default_range")]
        range: f32,
        /// Whether it casts shadows (see `Light::shadows`).
        #[serde(default = "yes", skip_serializing_if = "is_true")]
        shadows: bool,
        #[serde(default = "default_inner")]
        inner_angle: f32,
        #[serde(default = "default_outer")]
        outer_angle: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cookie: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
        /// What of it a lighting bake keeps: `"realtime"`, `"mixed"` (the default) or `"baked"`.
        #[serde(default, skip_serializing_if = "LightModeData::is_mixed")]
        mode: LightModeData,
        /// Its bulb's radius, which softens its shadow (see `Light::radius`).
        #[serde(default, skip_serializing_if = "is_zero_f32")]
        radius: f32,
        /// Whether its shadow softens as wide as it is (see `Light::soft_shadows`).
        #[serde(default = "yes", skip_serializing_if = "is_true")]
        soft_shadows: bool,
        /// Whether it glows as a small point far off (see `Light::far_glow`).
        #[serde(default = "yes", skip_serializing_if = "is_true")]
        far_glow: bool,
    },
    /// A panel shining from its face along the Obj's +Z, `width` along +X.
    Rectangle {
        #[serde(default = "white")]
        color: [f32; 3],
        #[serde(default = "default_lamp")]
        intensity: f32,
        /// The colour of a light this hot, in kelvin, which `color` then filters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        temperature: Option<f32>,
        #[serde(default = "default_range")]
        range: f32,
        /// Whether it casts shadows (see `Light::shadows`).
        #[serde(default = "yes", skip_serializing_if = "is_true")]
        shadows: bool,
        #[serde(default = "one")]
        width: f32,
        #[serde(default = "one")]
        height: f32,
        /// Whether its shadow softens as wide as it is (see `Light::soft_shadows`).
        #[serde(default = "yes", skip_serializing_if = "is_true")]
        soft_shadows: bool,
        /// Whether it glows as a small point far off (see `Light::far_glow`).
        #[serde(default = "yes", skip_serializing_if = "is_true")]
        far_glow: bool,
        /// What of it a lighting bake keeps: `"realtime"`, `"mixed"` (the default) or `"baked"`.
        #[serde(default, skip_serializing_if = "LightModeData::is_mixed")]
        mode: LightModeData,
    },
    Disc {
        #[serde(default = "white")]
        color: [f32; 3],
        #[serde(default = "default_lamp")]
        intensity: f32,
        /// The colour of a light this hot, in kelvin, which `color` then filters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        temperature: Option<f32>,
        #[serde(default = "default_range")]
        range: f32,
        /// Whether it casts shadows (see `Light::shadows`).
        #[serde(default = "yes", skip_serializing_if = "is_true")]
        shadows: bool,
        #[serde(default = "half")]
        radius: f32,
        /// Whether its shadow softens as wide as it is (see `Light::soft_shadows`).
        #[serde(default = "yes", skip_serializing_if = "is_true")]
        soft_shadows: bool,
        /// Whether it glows as a small point far off (see `Light::far_glow`).
        #[serde(default = "yes", skip_serializing_if = "is_true")]
        far_glow: bool,
        /// What of it a lighting bake keeps: `"realtime"`, `"mixed"` (the default) or `"baked"`.
        #[serde(default, skip_serializing_if = "LightModeData::is_mixed")]
        mode: LightModeData,
    },
    /// A glowing capsule along the Obj's +X.
    Tube {
        #[serde(default = "white")]
        color: [f32; 3],
        #[serde(default = "default_lamp")]
        intensity: f32,
        /// The colour of a light this hot, in kelvin, which `color` then filters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        temperature: Option<f32>,
        #[serde(default = "default_range")]
        range: f32,
        /// Whether it casts shadows (see `Light::shadows`).
        #[serde(default = "yes", skip_serializing_if = "is_true")]
        shadows: bool,
        #[serde(default = "one")]
        length: f32,
        #[serde(default = "default_tube_radius")]
        radius: f32,
        /// Whether its shadow softens as wide as it is (see `Light::soft_shadows`).
        #[serde(default = "yes", skip_serializing_if = "is_true")]
        soft_shadows: bool,
        /// Whether it glows as a small point far off (see `Light::far_glow`).
        #[serde(default = "yes", skip_serializing_if = "is_true")]
        far_glow: bool,
        /// What of it a lighting bake keeps: `"realtime"`, `"mixed"` (the default) or `"baked"`.
        #[serde(default, skip_serializing_if = "LightModeData::is_mixed")]
        mode: LightModeData,
    },
}

/// What of a light a lighting bake keeps, as a scene names it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LightModeData {
    Realtime,
    #[default]
    Mixed,
    Baked,
}

impl LightModeData {
    fn is_mixed(&self) -> bool {
        *self == Self::Mixed
    }

    pub fn mode(self) -> LightMode {
        match self {
            Self::Realtime => LightMode::Realtime,
            Self::Mixed => LightMode::Mixed,
            Self::Baked => LightMode::Baked,
        }
    }

    pub fn of(mode: LightMode) -> Self {
        match mode {
            LightMode::Realtime => Self::Realtime,
            LightMode::Mixed => Self::Mixed,
            LightMode::Baked => Self::Baked,
        }
    }
}

fn one() -> f32 {
    1.0
}

fn half() -> f32 {
    0.5
}

fn default_tube_radius() -> f32 {
    0.05
}

fn default_cookie_size() -> f32 {
    10.0
}

fn default_softness() -> f32 {
    0.5
}

fn is_black3(colour: &[f32; 3]) -> bool {
    colour.iter().all(|&c| c <= 0.0)
}

impl LightData {
    /// The light's colour temperature, in kelvin, whichever kind it is.
    /// Whether a local light casts shadows; the sun always does.
    pub fn shadows(&self) -> bool {
        match *self {
            Self::Directional { .. } => false,
            Self::Point { shadows, .. }
            | Self::Spot { shadows, .. }
            | Self::Rectangle { shadows, .. }
            | Self::Disc { shadows, .. }
            | Self::Tube { shadows, .. } => shadows,
        }
    }

    /// Whether a shaped light's shadow softens as wide as it is; any other's
    /// has no shape to soften it.
    pub fn soft_shadows(&self) -> bool {
        match *self {
            Self::Point { soft_shadows, .. }
            | Self::Spot { soft_shadows, .. }
            | Self::Rectangle { soft_shadows, .. }
            | Self::Disc { soft_shadows, .. }
            | Self::Tube { soft_shadows, .. } => soft_shadows,
            Self::Directional { .. } => true,
        }
    }

    /// Whether a local light glows as a small point far off; the sun is
    /// never drawn so.
    pub fn far_glow(&self) -> bool {
        match *self {
            Self::Point { far_glow, .. }
            | Self::Spot { far_glow, .. }
            | Self::Rectangle { far_glow, .. }
            | Self::Disc { far_glow, .. }
            | Self::Tube { far_glow, .. } => far_glow,
            Self::Directional { .. } => true,
        }
    }

    /// What of the light a lighting bake keeps.
    pub fn mode(&self) -> LightModeData {
        match *self {
            Self::Directional { mode, .. }
            | Self::Point { mode, .. }
            | Self::Spot { mode, .. }
            | Self::Rectangle { mode, .. }
            | Self::Disc { mode, .. }
            | Self::Tube { mode, .. } => mode,
        }
    }

    pub fn temperature(&self) -> Option<f32> {
        match *self {
            Self::Directional { temperature, .. }
            | Self::Point { temperature, .. }
            | Self::Spot { temperature, .. }
            | Self::Rectangle { temperature, .. }
            | Self::Disc { temperature, .. }
            | Self::Tube { temperature, .. } => temperature,
        }
    }

    /// The light's cookie and IES profile, as the scene names them.
    pub fn assets(&self) -> (Option<&str>, Option<&str>) {
        match self {
            Self::Directional { cookie, .. } => (cookie.as_deref(), None),
            Self::Point { profile, .. } => (None, profile.as_deref()),
            Self::Spot { cookie, profile, .. } => (cookie.as_deref(), profile.as_deref()),
            Self::Rectangle { .. } | Self::Disc { .. } | Self::Tube { .. } => (None, None),
        }
    }
}

/// A Foliage as a scene writes it: one plant, its mesh and material as a
/// Mesh Renderer names them, grown in many places in the Obj's space.
///
/// ```toml
/// [obj.foliage]
/// mesh = "Models/Grass.glb#mesh0.0"
/// material = "Materials/Grass.material"
/// draw_distance = 60.0
/// plants = [[1.0, 0.0, 2.0, 45.0, 1.1]]   # x, y, z, turn in degrees, size
/// cut = "Prefabs/Felled Tree.prefab"      # what a plant cut down becomes
/// [obj.foliage.trunk]                     # plants' trunks collide
/// radius = 0.3
/// height = 5.0
/// [obj.foliage.scatter]
/// size = [40.0, 40.0]   # metres across, centred on the Obj
/// density = 2.0         # plants to a square metre
/// ```
///
/// A plant leaning with the ground it was painted on has two numbers more,
/// the x and z of the way its up points.
///
/// A Foliage under a Block World can grow by itself, on the world's ground
/// as it is made (see [`GrowData`]):
///
/// ```toml
/// [obj.foliage.grow]
/// on = ["Blocks/Grass.block"]   # the blocks its plants stand on
/// humidity = [0.5, 1.0]         # where it is wet enough
/// spacing = 6.0                 # metres between tries
/// chance = 0.6                  # how many tries grow
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FoliageData {
    pub mesh: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<MaterialRef>,
    /// How far from the camera plants are drawn, in metres.
    #[serde(default = "default_draw_distance")]
    pub draw_distance: f32,
    /// Over how many metres short of the draw distance they fade out.
    #[serde(default = "default_fade_distance")]
    pub fade_distance: f32,
    /// How far from the camera they cast shadows, in metres; 0 for none.
    #[serde(default = "default_shadow_distance")]
    pub shadow_distance: f32,
    /// The colours plants are tinted between, in sRGB, in patches
    /// `color_spread` metres across. White leaves them as made.
    #[serde(default = "white", skip_serializing_if = "is_white")]
    pub healthy_color: [f32; 3],
    #[serde(default = "white", skip_serializing_if = "is_white")]
    pub dry_color: [f32; 3],
    #[serde(default = "default_color_spread", skip_serializing_if = "is_default_color_spread")]
    pub color_spread: f32,
    /// Whether far plants are drawn as impostors: `auto`, `off`, or `from`
    /// `impostor_distance` metres.
    #[serde(default, skip_serializing_if = "is_auto_impostors")]
    pub impostors: voxear_render::Impostors,
    #[serde(default = "default_impostor_distance", skip_serializing_if = "is_default_impostor_distance")]
    pub impostor_distance: f32,
    /// Whether plants made of cubes are drawn as their cubes, walked by a
    /// ray, from where impostors start, and as pictures only from where a
    /// cube is smaller than a pixel.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub voxel_impostors: bool,
    /// Plants placed one by one, or painted: x, y and z in the Obj's space,
    /// a turn in degrees, a size, and for a leaning plant the x and z of
    /// its up.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plants: Vec<PlantRow>,
    /// Plants scattered over an area, besides those placed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scatter: Option<ScatterData>,
    /// The plants' trunks, which collide; none for plants walked through.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trunk: Option<voxear_scene::Trunk>,
    /// The prefab a plant becomes when it is cut down: a falling trunk and
    /// a stump, say. None leaves nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut: Option<String>,
    /// How the Scene view's brush paints its plants.
    #[serde(default, skip_serializing_if = "PaintData::is_default")]
    pub paint: PaintData,
    /// Where it grows by itself on the Block World it is under; none for a
    /// Foliage of placed and scattered plants alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grow: Option<GrowData>,
}

/// One placed plant as written: x, y, z, a turn in degrees and a size, and
/// for a leaning one the x and z of its up.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PlantRow {
    Upright([f32; 5]),
    Leaning([f32; 7]),
}

impl PlantRow {
    pub fn plant(&self) -> Plant {
        let (row, lean) = match *self {
            PlantRow::Upright(row) => (row, [0.0; 2]),
            PlantRow::Leaning([x, y, z, turn, size, lx, lz]) => ([x, y, z, turn, size], [lx, lz]),
        };
        let [x, y, z, turn, scale] = row;
        Plant { position: [x, y, z], yaw: turn.to_radians(), scale, lean }
    }

    /// A plant as written, to a millimetre and a tenth of a degree, which
    /// keeps a scene of thousands small.
    pub fn of(plant: &Plant) -> Self {
        let round = |v: f32, by: f32| (v * by).round() / by;
        let [x, y, z] = plant.position.map(|v| round(v, 1000.0));
        let turn = round(plant.yaw.to_degrees().rem_euclid(360.0), 10.0);
        let size = round(plant.scale, 1000.0);
        match plant.lean.map(|v| round(v, 1000.0)) {
            [0.0, 0.0] => PlantRow::Upright([x, y, z, turn, size]),
            [lx, lz] => PlantRow::Leaning([x, y, z, turn, size, lx, lz]),
        }
    }
}

/// How a Foliage's plants are painted: how many to a hundred square metres
/// under a full brush, the smallest and largest size, how far each leans
/// with the ground (0 upright, 1 square to it), the steepest ground they
/// grow on in degrees, and how near two may stand, in metres.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PaintData {
    pub density: f32,
    pub scale: [f32; 2],
    pub lean: f32,
    pub steepest: f32,
    pub spacing: f32,
}

impl Default for PaintData {
    fn default() -> Self {
        Self { density: 10.0, scale: [0.8, 1.2], lean: 0.3, steepest: 35.0, spacing: 1.0 }
    }
}

impl PaintData {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

fn default_color_spread() -> f32 {
    8.0
}

fn is_default_color_spread(spread: &f32) -> bool {
    *spread == default_color_spread()
}

fn is_auto_impostors(impostors: &voxear_render::Impostors) -> bool {
    *impostors == voxear_render::Impostors::Auto
}

fn default_impostor_distance() -> f32 {
    60.0
}

fn is_default_impostor_distance(distance: &f32) -> bool {
    *distance == default_impostor_distance()
}

/// Plants scattered evenly over an area round the Obj (see
/// `voxear_render::scatter`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScatterData {
    /// Metres across, along X and Z, centred on the Obj.
    pub size: [f32; 2],
    /// Plants to a square metre.
    pub density: f32,
    /// Another seed scatters them another way.
    #[serde(default)]
    pub seed: u32,
    /// The smallest and largest size.
    #[serde(default = "plain_scale")]
    pub scale: [f32; 2],
}

/// Where a Foliage grows by itself on the Block World it is under (see
/// `voxear_terrain::blocks::grow`), or the heightmap Terrain (see
/// `voxear_terrain::scatter` and `terrain_plants`): the blocks or the
/// terrain's surfaces its plants stand on, the climate and heights they
/// like, the steepest ground, and how thickly.
/// The same world grows the same plants every time; another `seed` grows
/// them in other places.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GrowData {
    /// The blocks its plants stand on, each a `.block` by GUID or project
    /// path; none for any ground.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub on: Vec<String>,
    /// On a heightmap Terrain, the surfaces its plants stand on, each by
    /// its material, a `.material` by GUID or project path; none for any
    /// ground. They stand on as much of the ground as those surfaces are.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub surfaces: Vec<String>,
    /// How warm, in °C, from and to; left out for any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<[f32; 2]>,
    /// How wet, from 0 for dry to 1; left out for any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub humidity: Option<[f32; 2]>,
    /// How high over the sea, in metres, from and to; left out for any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<[f32; 2]>,
    /// Whether they grow on the bed under water, as seaweed and coral do:
    /// their height is then how far under the water's top, less than
    /// nothing.
    #[serde(skip_serializing_if = "is_false")]
    pub under_water: bool,
    /// The steepest ground they stand on, in degrees.
    pub slope: f32,
    /// How far apart its tries are, in metres: one a square that size.
    pub spacing: f32,
    /// The least between two plants, in metres.
    pub separation: f32,
    /// How many of its tries grow, from 0 for none to 1 for all.
    pub chance: f32,
    /// How many metres across the patches it grows in are; left out for
    /// everywhere.
    #[serde(skip_serializing_if = "is_no_bias")]
    pub patches: f32,
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub seed: u32,
    /// The smallest and largest size.
    pub scale: [f32; 2],
    /// Whether a plant stands on the middle of its block, turned by quarter
    /// turns, as the blocks are.
    #[serde(skip_serializing_if = "is_true")]
    pub aligned: bool,
    /// The block its plants show as in a world's far view, where they are
    /// thick enough to be a wood: a `.block` by GUID or project path; left
    /// out for plants that do not show so far off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub far_block: Option<String>,
    /// The plants its own keep near to: each the model another Foliage of
    /// the same world grows, by GUID or project path. None, with no
    /// `near_blocks` either, for plants that grow anywhere.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub near_plants: Vec<String>,
    /// The blocks its plants keep near to, each a `.block` by GUID or
    /// project path: where one is the highest block of its place.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub near_blocks: Vec<String>,
    /// How near, in metres.
    #[serde(skip_serializing_if = "is_usual_within")]
    pub within: f32,
}

/// How near its plants keep to what they keep near to, unless a rule says.
pub const USUAL_WITHIN: f32 = 6.0;

fn is_usual_within(metres: &f32) -> bool {
    *metres == USUAL_WITHIN
}

impl Default for GrowData {
    fn default() -> Self {
        let rule = voxear_terrain::blocks::grow::GrowRule::default();
        Self {
            on: Vec::new(),
            surfaces: Vec::new(),
            temperature: None,
            humidity: None,
            height: None,
            under_water: false,
            slope: rule.slope,
            spacing: rule.spacing,
            separation: rule.separation,
            chance: rule.chance,
            patches: 0.0,
            seed: 0,
            scale: rule.scale,
            aligned: true,
            far_block: None,
            near_plants: Vec::new(),
            near_blocks: Vec::new(),
            within: USUAL_WITHIN,
        }
    }
}

impl GrowData {
    /// The rule it is in a world, `number` giving each block it names its
    /// number there. A block the world does not hold is one nothing stands
    /// on.
    pub fn rule(&self, mut number: impl FnMut(&str) -> Option<u16>) -> voxear_terrain::blocks::grow::GrowRule {
        // The blocks it keeps near to; the plants it keeps near to are other Foliages' rules, which whoever has
        // the world's Foliages puts in (`near.plants`).
        let near_blocks: Vec<u16> = self.near_blocks.iter().filter_map(|block| number(block)).collect();
        let near = (!self.near_plants.is_empty() || !self.near_blocks.is_empty()).then(|| {
            voxear_terrain::blocks::grow::Near { within: self.within.max(0.0), plants: Vec::new(), blocks: near_blocks }
        });
        voxear_terrain::blocks::grow::GrowRule {
            on: self.on.iter().map(|block| number(block).unwrap_or(voxear_terrain::blocks::chunk::AIR)).collect(),
            temperature: self.temperature,
            humidity: self.humidity,
            height: self.height,
            under_water: self.under_water,
            slope: self.slope,
            spacing: self.spacing,
            separation: self.separation,
            chance: self.chance,
            patches: self.patches,
            seed: self.seed,
            scale: self.scale,
            aligned: self.aligned,
            near,
        }
    }
}

fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

fn default_draw_distance() -> f32 {
    60.0
}

fn default_fade_distance() -> f32 {
    10.0
}

fn default_shadow_distance() -> f32 {
    25.0
}

fn plain_scale() -> [f32; 2] {
    [1.0, 1.0]
}

impl FoliageData {
    /// Every plant: those placed, then those scattered.
    pub fn plants(&self) -> Vec<Plant> {
        let placed = self.plants.iter().map(PlantRow::plant);
        let scattered = self.scatter.map(|s| scatter(s.size, s.density, s.seed, s.scale)).unwrap_or_default();
        placed.chain(scattered).collect()
    }

    /// Its plants as the game has them, with their trunks.
    pub fn grown(&self) -> voxear_scene::Plants {
        voxear_scene::Plants { trunk: self.trunk, cut: self.cut.clone(), ..voxear_scene::Plants::new(self.plants()) }
    }
}

/// A whole model drawn by one Obj, as a scene writes it, with the parts
/// this Obj changes:
///
/// ```toml
/// [obj.model]
/// model = "fdfa941753cd46a487317019a970cbc2"  # Models/Sponza/Sponza.gltf
///
/// [[obj.model.part]]
/// node = 12
/// material = "Materials/Brass.material"
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelData {
    /// The model, by GUID or project path.
    pub model: String,
    /// As a Mesh Renderer's, shifting which LOD each part draws.
    #[serde(default, skip_serializing_if = "is_no_bias")]
    pub lod_bias: f32,
    /// The colour, in sRGB, that multiplies everything the model draws for
    /// this Obj; white leaves it as made (see `ModelRenderer::tints`).
    #[serde(default = "white", skip_serializing_if = "is_white")]
    pub tint: [f32; 3],
    /// The second and third tints, which show where a part's material has
    /// a tint mask that says so.
    #[serde(default = "white", skip_serializing_if = "is_white")]
    pub tint2: [f32; 3],
    #[serde(default = "white", skip_serializing_if = "is_white")]
    pub tint3: [f32; 3],
    /// How much brighter or dimmer the model glows than made, 1 as made
    /// (see `ModelRenderer::glow`).
    #[serde(default = "one_f32", skip_serializing_if = "is_one_f32")]
    pub glow: f32,
    /// Four numbers its materials' custom shaders read, as
    /// `SurfaceInput.custom` (see `ModelRenderer::custom`); 0 for none.
    #[serde(default, skip_serializing_if = "is_zero_f32x4")]
    pub custom: [f32; 4],
    /// Posed by the skeleton of the Obj it is under, bone by bone by name,
    /// as a part worn on a body.
    #[serde(default, skip_serializing_if = "is_false")]
    pub follow_parent: bool,
    /// Merged into the level's far meshes when it keeps still, so it is
    /// drawn as part of its cell's far mesh far off (see `far_meshes`).
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub far_mesh: bool,
    /// For a box model, a picture, by GUID or project path, its pixels are
    /// drawn from in place of the sheet inside its file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    /// The parts this Obj changes from the model, each by its node.
    #[serde(default, rename = "part", skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<PartData>,
    /// How much of each of the model's blend shapes the Obj wears, by name,
    /// 0 to 1; a shape not named is not worn (see `voxear_render::BlendShapes`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub shapes: std::collections::BTreeMap<String, f32>,
}

/// What an Obj changes of one part of the model it draws: where the part
/// sits in the model, as the node's own position, rotation in degrees and
/// scale, and the material it draws with, each only when changed; or that
/// an Obj of its own draws it now, so the model leaves it out.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartData {
    /// Which of the model's nodes, in its order.
    pub node: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<[f32; 3]>,
    /// A material asset, by GUID or project path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub apart: bool,
}

impl Default for ModelData {
    fn default() -> Self {
        Self {
            model: String::new(),
            lod_bias: 0.0,
            tint: white(),
            tint2: white(),
            tint3: white(),
            glow: 1.0,
            custom: [0.0; 4],
            follow_parent: false,
            far_mesh: true,
            sheet: None,
            parts: Vec::new(),
            shapes: Default::default(),
        }
    }
}

impl ModelData {
    /// The model by GUID or project path, as it is made.
    pub fn of(model: impl Into<String>) -> Self {
        Self { model: model.into(), ..Self::default() }
    }

    /// The tints a Model Renderer draws it with.
    pub fn tints(&self) -> [[f32; 3]; voxear_render::TINTS] {
        [self.tint, self.tint2, self.tint3]
    }

    /// Sets one of its tints; false for one it has not.
    pub fn set_tint(&mut self, slot: usize, color: [f32; 3]) -> bool {
        match slot {
            0 => self.tint = color,
            1 => self.tint2 = color,
            2 => self.tint3 = color,
            _ => return false,
        }
        true
    }

    /// What this Obj changes of the model's node `node`, if anything.
    pub fn part(&self, node: u32) -> Option<&PartData> {
        self.parts.iter().find(|part| part.node == node)
    }

    /// What this Obj changes of node `node`, made empty if it changes
    /// nothing of it yet. Empty changes are left out when written.
    pub fn part_mut(&mut self, node: u32) -> &mut PartData {
        let at = match self.parts.iter().position(|part| part.node == node) {
            Some(at) => at,
            None => {
                self.parts.push(PartData { node, ..PartData::default() });
                self.parts.sort_by_key(|part| part.node);
                self.parts.iter().position(|part| part.node == node).expect("just put in")
            }
        };
        &mut self.parts[at]
    }

    /// Leaves out the parts this Obj no longer changes.
    pub fn tidy_parts(&mut self) {
        self.parts.retain(|part| part.changes());
    }
}

impl PartData {
    pub fn changes(&self) -> bool {
        let PartData { node: _, position, rotation, scale, material, apart } = self;
        position.is_some() || rotation.is_some() || scale.is_some() || material.is_some() || *apart
    }

    /// Where the part sits in the model, as changed, over where the model
    /// puts it.
    pub fn transform(&self, (position, rotation, scale): (Vec3, Quat, Vec3)) -> (Vec3, Quat, Vec3) {
        let euler =
            |[x, y, z]: [f32; 3]| Quat::from_euler(EulerRot::YXZ, y.to_radians(), x.to_radians(), z.to_radians());
        (
            self.position.map_or(position, Vec3::from),
            self.rotation.map_or(rotation, euler),
            self.scale.map_or(scale, Vec3::from),
        )
    }
}

fn is_no_bias(bias: &f32) -> bool {
    *bias == 0.0
}

/// How the Obj's model was written, kept beside its Model Renderer so a save
/// writes it back, and kept alone where nothing draws, as headless.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelSource(pub ModelData);
impl voxear_ecs::Component for ModelSource {}

/// How the Obj's Foliage was written, so a save writes it back as it was:
/// its scatter rather than every plant it made.
#[derive(Clone, Debug, PartialEq)]
pub struct FoliageSource(pub FoliageData);
impl voxear_ecs::Component for FoliageSource {}

/// A Terrain as a scene writes it: the `.terrain` its ground is, and how
/// it is drawn. The heights are the asset's, shared by every Obj that names
/// it, so the scene keeps none of them.
///
/// ```toml
/// [obj.terrain]
/// data = "Terrains/Hills.terrain"
/// material = "Materials/Grass.material"
/// texture_size = 4.0        # metres one picture of the material covers
/// detail_distance = 80.0    # metres the finest level of detail reaches
/// cast_shadows = true
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerrainData {
    pub data: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<MaterialRef>,
    #[serde(default = "default_texture_size")]
    pub texture_size: f32,
    #[serde(default = "default_detail_distance")]
    pub detail_distance: f32,
    #[serde(default = "yes")]
    pub cast_shadows: bool,
}

fn default_texture_size() -> f32 {
    voxear_render::TerrainLook::DEFAULT_TEXTURE_SIZE
}

fn default_detail_distance() -> f32 {
    voxear_terrain::Terrain::DEFAULT_DETAIL_DISTANCE
}

/// How the Obj's Terrain was written, so a save writes it back as it was.
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainSource(pub TerrainData);
impl voxear_ecs::Component for TerrainSource {}

/// A Block World as a scene writes it: the `.blockworld` its blocks are,
/// and whether it casts the sun's shadows.
/// ```toml
/// [obj.block_world]
/// data = "Blocks/Ground.blockworld"
/// cast_shadows = true
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockWorldData {
    pub data: String,
    #[serde(default = "yes")]
    pub cast_shadows: bool,
}

/// How the Obj's Block World was written, so a save writes it back as it
/// was.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockWorldSource(pub BlockWorldData);
impl voxear_ecs::Component for BlockWorldSource {}

/// A Dry Area as a scene writes it: its shape and size, and for the Mesh
/// shape the mesh, written as a Mesh Renderer's is, or none for the Obj's own
/// Mesh Renderer's.
/// ```toml
/// [obj.dry_area]
/// shape = "mesh"
/// mesh = "Models/Boat.glb#mesh1.0"
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DryAreaData {
    pub shape: voxear_render::DryShape,
    pub size: [f32; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mesh: Option<String>,
    /// How deep the water in it stands, in metres; none when left out.
    #[serde(skip_serializing_if = "no_bilge")]
    pub bilge: f32,
    /// Whether its bilge is there; on when left out.
    #[serde(skip_serializing_if = "is_true")]
    pub bilge_on: bool,
}

fn no_bilge(depth: &f32) -> bool {
    *depth == 0.0
}

impl Default for DryAreaData {
    fn default() -> Self {
        let area = DryArea::default();
        Self { shape: area.shape, size: area.size, mesh: None, bilge: area.bilge, bilge_on: area.bilge_on }
    }
}

impl DryAreaData {
    /// `area` as a scene writes it, its mesh named as `content` knows it.
    pub fn of(content: &Content, area: &DryArea) -> Self {
        let mesh = area.mesh.and_then(|mesh| content.mesh_ref(mesh)).map(|reference| reference.to_string());
        Self { shape: area.shape, size: area.size, mesh, bilge: area.bilge, bilge_on: area.bilge_on }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RendererData {
    /// `builtin:cube|sphere|plane`, `<model guid>#mesh<m>.<p>`, or a project path.
    pub mesh: String,
    /// A `.material` or model material reference, or an inline material.
    /// The default grey material when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<MaterialRef>,
    /// Shifts which LOD of the mesh is drawn: 1 switches to simpler ones
    /// sooner, -1 later (see `MeshRenderer::lod_bias`).
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub lod_bias: f32,
    /// A LOD drawn at every distance. Left out, or -1, the distance picks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force_lod: Option<i32>,
    /// Where each LOD ends, as the share of the screen's height each shows
    /// down to (see `MeshRenderer::lod_transitions`). Left out, or empty, the
    /// engine switches them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lod_transitions: Vec<f32>,
    /// Four numbers its material's custom shader reads, as
    /// `SurfaceInput.custom` (see `MeshRenderer::custom`); 0 for none.
    #[serde(default, skip_serializing_if = "is_zero_f32x4")]
    pub custom: [f32; 4],
}

impl RendererData {
    /// The LOD it forces, if any.
    pub fn forced_lod(&self) -> Option<u8> {
        self.force_lod.filter(|lod| *lod >= 0).map(|lod| lod.min(255) as u8)
    }

    /// Where its LODs end, as the renderer keeps them: those not written end
    /// at nothing, so the LOD before shows all the way down.
    pub fn transitions(&self) -> Option<[f32; MAX_TRANSITIONS]> {
        if self.lod_transitions.is_empty() {
            return None;
        }
        let mut ends = [0.0; MAX_TRANSITIONS];
        for (end, &written) in ends.iter_mut().zip(&self.lod_transitions) {
            *end = written.clamp(0.0, 1.0);
        }
        Some(ends)
    }
}

/// Where a renderer's LODs end, as a file writes them: rounded, with the
/// ends at nothing after the last that says something left out.
fn written_transitions(ends: Option<[f32; MAX_TRANSITIONS]>) -> Vec<f32> {
    let mut written: Vec<f32> = ends.map_or_else(Vec::new, |ends| ends.map(|end| (end * 1e4).round() / 1e4).to_vec());
    while written.last() == Some(&0.0) && written.len() > 1 {
        written.pop();
    }
    written
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum MaterialRef {
    Asset(String),
    Inline(MaterialData),
}

pub fn read(path: &Path) -> Result<SceneFile> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    parse(&text, &path.display().to_string())
}

/// A scene from its text; `name` says which file it was, for errors.
pub fn parse(text: &str, name: &str) -> Result<SceneFile> {
    let scene: SceneFile = toml::from_str(text).with_context(|| format!("reading {name}"))?;
    ensure!(scene.format == SCENE_FORMAT, "{name} uses scene format {}, not {SCENE_FORMAT}", scene.format);
    Ok(scene)
}

pub fn write(path: &Path, scene: &SceneFile) -> Result<()> {
    let text = format!("# Voxear scene\n{}", toml::to_string(scene)?);
    std::fs::write(path, text).with_context(|| format!("writing {}", path.display()))
}

/// Creates the scene's Objs, expanding prefab instances, and returns each
/// with its path in the scene. Their behaviours start together as one batch.
/// Objs in `skip`, and everything under them, are left out. Without a
/// renderer (headless runs) meshes are skipped.
pub fn spawn(
    engine: &mut Engine,
    content: &mut Content,
    renderer: Option<&mut Renderer>,
    scene: &SceneFile,
    skip: &HashSet<ObjPath>,
) -> Result<Vec<(ObjPath, Entity)>> {
    let lighting = match &scene.lighting {
        Some(reference) => Some((reference.as_str(), content.lighting(&content.parse(reference)?)?)),
        None => None,
    };
    let lighting = lighting.as_ref().map(|(reference, lit)| (*reference, lit));
    let own = scene.own_sun();
    apply_environment(engine, Environment { lighting, sky: scene.sky, post: scene.post.as_ref(), own: Some(&own) })?;
    spawn_objs(engine, content, renderer, scene, skip)
}

/// Spawns a scene's Objs, but for those at the paths in `skip`, leaving the
/// world's sky and post-processing as they are.
pub fn spawn_objs(
    engine: &mut Engine,
    content: &mut Content,
    renderer: Option<&mut Renderer>,
    scene: &SceneFile,
    skip: &HashSet<ObjPath>,
) -> Result<Vec<(ObjPath, Entity)>> {
    let objs = without(prefab::expand(content, &scene.objs)?, skip);
    let template = Template::resolve(content, renderer, &objs)?;
    let entities = engine.spawn_template(&template, None, None)?;
    Ok(template.objs.iter().map(|o| o.path.clone()).zip(entities).collect())
}

/// Sets the level's sky and post-processing from a scene that has them:
/// the lighting settings it names, which are its lighting whole, or
/// failing those, its own `[sky]`, `[post]`, `[sun]`, `[lamps]` and
/// `[weather]`. What a scene leaves out stays as it was.
pub fn apply_environment(engine: &mut Engine, environment: Environment<'_>) -> Result<()> {
    let Environment { lighting, sky, post, own } = environment;
    let (sky, post) = if lighting.is_some() { (None, None) } else { (sky, post) };
    let own = own.filter(|own| lighting.is_none() && !own.is_empty());
    // A look, picked in [post], brings its sun, and its sky where the scene has none of its own.
    let look = match post.and_then(|table| table.get("look")).and_then(|value| value.as_str()) {
        Some(name) => Some(Look::of(LookName::parse(name)?)),
        None => None,
    };
    let base_sky = look.map(|look| look.sky).or_else(|| lighting.map(|(_, lit)| lit.sky));
    let mut sun = look.map(|look| look.sun).or_else(|| lighting.map(|(_, lit)| lit.sun));
    // The scene's own sun and lamps over its look's, or over a plain sun: never over the world's, which may be
    // this scene's own already, so applying it again changes nothing.
    if let Some(own) = own.filter(|own| own.sun.is_some() || own.lamps.is_some()) {
        let mut base = sun.unwrap_or_else(crate::lighting::plain_sun);
        if let Some(data) = own.sun {
            data.lay_over(&mut base);
        }
        if let Some(shadows) = own.lamps.and_then(|lamps| lamps.shadows) {
            base.lamp_shadows = shadows.lamp_shadows();
        }
        sun = Some(base);
    }
    let weather = match own.and_then(|own| own.weather.clone()) {
        Some(table) => Some(table.try_into::<WeatherData>().context("reading the scene's [weather]")?.weather()),
        None => None,
    };
    // A scene without lighting or [post] leaves the look as it was; one with either and no look drops it, sky and all.
    match (sun, lighting.is_some() || post.is_some()) {
        (Some(sun), _) => drop(engine.world.insert_resource(sun)),
        (None, true) => {
            engine.world.remove_resource::<SunLook>();
            if engine.world.remove_resource::<SkyFromLook>().is_some() && sky.is_none() {
                engine.world.insert_resource(Sky::default());
            }
        }
        (None, false) => {}
    }
    if let (Some(base), None) = (base_sky, sky) {
        engine.world.insert_resource(base);
        engine.world.insert_resource(SkyFromLook);
    }
    if let Some(sky) = sky {
        engine.world.remove_resource::<SkyFromLook>();
        engine.world.insert_resource(sky_from_data(&sky));
    }
    if let Some(weather) = weather {
        engine.world.insert_resource(weather);
    }
    match (lighting, own) {
        (Some(_), _) => drop(engine.world.remove_resource::<SceneSun>()),
        (None, Some(own)) => drop(engine.world.insert_resource(SceneSun(own.clone()))),
        (None, None) if post.is_some() || sky.is_some() => drop(engine.world.remove_resource::<SceneSun>()),
        (None, None) => {}
    }
    match lighting {
        Some((reference, lit)) => {
            engine.world.insert_resource(SceneLighting(reference.to_string()));
            engine.world.insert_resource(LightingPost(lit.post.clone()));
            // Lighting settings are the level's lighting whole, its weather too: their own, or clear.
            engine.world.insert_resource(lit.weather.weather());
        }
        None if post.is_some() => {
            engine.world.remove_resource::<SceneLighting>();
            engine.world.remove_resource::<LightingPost>();
        }
        None => {}
    }
    let mut effective = lighting.map(|(_, lit)| lit.post.clone()).unwrap_or_default();
    if let Some(table) = post {
        crate::lighting::merge(&mut effective, table);
        engine.world.insert_resource(PostTable(table.clone()));
    } else if lighting.is_some() {
        engine.world.remove_resource::<PostTable>();
    }
    if lighting.is_some() || post.is_some() {
        engine.world.insert_resource(PostProcess::from_toml(&effective)?);
    }
    Ok(())
}

/// What a scene sets its environment from: its lighting settings, as the
/// scene names them and worked out, and its own `[sky]`, `[post]`, sun,
/// lamps and weather.
#[derive(Clone, Copy, Default)]
pub struct Environment<'a> {
    pub lighting: Option<(&'a str, &'a Lighting)>,
    pub sky: Option<SkyData>,
    pub post: Option<&'a toml::Table>,
    pub own: Option<&'a OwnSun>,
}

/// The sky as a scene file writes it, in sRGB.
pub fn sky_data(sky: &Sky) -> SkyData {
    SkyData {
        mode: match sky.mode {
            SkyMode::Gradient => SkyModeData::Gradient,
            SkyMode::Atmosphere => SkyModeData::Atmosphere,
        },
        zenith: round3(srgb(sky.zenith.to_array())),
        horizon: round3(srgb(sky.horizon.to_array())),
        ground: round3(srgb(sky.ground.to_array())),
        ambient: sky.ambient,
        stars: sky.stars,
        haze: sky.haze,
        haze_tint: round3(srgb(sky.haze_tint.to_array())),
        haze_glow: sky.haze_glow,
        distance_haze: sky.distance_haze,
        sun_size: sky.sun_size,
        clouds: sky.clouds,
        picture: sky.picture,
        picture_turn: sky.picture_turn,
    }
}

/// The sky a scene file describes, in linear colour.
pub fn sky_from_data(sky: &SkyData) -> Sky {
    Sky {
        mode: match sky.mode {
            SkyModeData::Gradient => SkyMode::Gradient,
            SkyModeData::Atmosphere => SkyMode::Atmosphere,
        },
        zenith: Vec3::from(linear(sky.zenith)),
        horizon: Vec3::from(linear(sky.horizon)),
        ground: Vec3::from(linear(sky.ground)),
        ambient: sky.ambient,
        stars: sky.stars,
        haze: sky.haze,
        haze_tint: Vec3::from(linear(sky.haze_tint)),
        haze_glow: sky.haze_glow,
        distance_haze: sky.distance_haze,
        sun_size: sky.sun_size,
        clouds: sky.clouds,
        picture: sky.picture,
        picture_turn: sky.picture_turn,
        ..Sky::default()
    }
}

/// Leaves out the Objs in `skip` and everything parented under them.
fn without(objs: Vec<FlatObj>, skip: &HashSet<ObjPath>) -> Vec<FlatObj> {
    if skip.is_empty() {
        return objs;
    }
    let mut skipped = skip.clone();
    loop {
        let before = skipped.len();
        for obj in &objs {
            if obj.parent.as_ref().is_some_and(|p| skipped.contains(p)) {
                skipped.insert(obj.path.clone());
            }
        }
        if skipped.len() == before {
            return objs.into_iter().filter(|o| !skipped.contains(&o.path)).collect();
        }
    }
}

/// Describes Objs as a scene, the inverse of [`spawn`]. Parents outside
/// `entities` are left out, making those Objs roots. Prefab instances are
/// saved as instances, with what changed inside them as overrides.
///
/// Not saved yet: Objs destroyed inside an instance, and cameras, lights or
/// renderers removed from one. Both come back from the prefab on reload.
pub fn capture(world: &World, content: &mut Content, entities: &[Entity]) -> SceneFile {
    let objs: Vec<(ObjPath, Entity)> = entities.iter().map(|&e| (ObjPath::default(), e)).collect();
    capture_scene(world, content, &objs)
}

/// [`capture`], keeping each Obj's id from where it was loaded (a single-id
/// [`ObjPath`]) so the scene reads back with the same paths, as play mode
/// needs for persistent Objs to be recognised. Objs without one, such as
/// those created at runtime, get ids after the highest.
pub fn capture_scene(world: &World, content: &mut Content, objs: &[(ObjPath, Entity)]) -> SceneFile {
    capture_scene_with_ids(world, content, objs).0
}

thread_local! {
    /// Whether what is being captured is a copy made at once, whose
    /// references to Objs outside it keep pointing at them.
    static KEEPING_OUTSIDE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// [`capture_scene_with_ids`] for a copy of Objs made at once: a behaviour
/// field pointing at an Obj not being copied keeps pointing at it, where a
/// scene saved would drop it.
pub fn capture_copy(
    world: &World,
    content: &mut Content,
    objs: &[(ObjPath, Entity)],
) -> (SceneFile, HashMap<Entity, u32>) {
    struct Keeping;
    impl Drop for Keeping {
        fn drop(&mut self) {
            KEEPING_OUTSIDE.set(false);
        }
    }
    KEEPING_OUTSIDE.set(true);
    let _keeping = Keeping;
    capture_scene_with_ids(world, content, objs)
}

/// [`capture_scene`], and the id each Obj that is not inside a prefab
/// instance was given, for keeping track of Objs that had none.
pub fn capture_scene_with_ids(
    world: &World,
    content: &mut Content,
    objs: &[(ObjPath, Entity)],
) -> (SceneFile, HashMap<Entity, u32>) {
    let alive: Vec<Entity> = objs.iter().map(|(_, e)| *e).filter(|e| world.is_alive(*e)).collect();
    let captured: HashSet<Entity> = alive.iter().copied().collect();
    // Objs inside a captured instance are saved as its overrides, not on their own.
    let instance_of = |entity: Entity| {
        world.get::<FromPrefab>(entity).filter(|f| !f.path.is_root() && captured.contains(&f.instance))
    };
    let top: Vec<Entity> = alive.iter().copied().filter(|e| instance_of(*e).is_none()).collect();
    let loaded: HashMap<Entity, u32> =
        objs.iter().filter(|(path, _)| path.ids().len() == 1).map(|(path, e)| (*e, path.ids()[0])).collect();
    let mut next = loaded.values().max().copied().unwrap_or_default();
    let mut ids = HashMap::with_capacity(top.len());
    for &entity in &top {
        let id = loaded.get(&entity).copied().unwrap_or_else(|| {
            next += 1;
            next
        });
        ids.insert(entity, id);
    }

    let mut objs = Vec::with_capacity(top.len());
    for &entity in &top {
        let mut obj = capture_obj(world, content, entity, &ids);
        if let Some(parent) = world.get::<Parent>(entity).and_then(|p| instance_of(p.0)) {
            tracing::warn!(
                "{} is parented inside a prefab instance, which scenes cannot save yet; it moves to the instance's root",
                obj.name
            );
            obj.parent = ids.get(&parent.instance).copied();
        }
        if let Some(PrefabInstance(guid)) = world.get::<PrefabInstance>(entity).copied() {
            let members: HashMap<ObjPath, Entity> = alive
                .iter()
                .filter_map(|&e| instance_of(e).filter(|f| f.instance == entity).map(|f| (f.path.clone(), e)))
                .collect();
            match capture_instance(world, content, guid, obj.clone(), &members, &ids) {
                Ok(instance) => obj = instance,
                Err(error) => tracing::warn!("{} is saved without its prefab link: {error:#}", obj.name),
            }
        }
        objs.push(obj);
    }

    let sky = world.resource::<Sky>().filter(|_| world.resource::<SkyFromLook>().is_none()).map(sky_data);
    let post = world.resource::<PostTable>().map(|table| table.0.clone());
    let lighting = world.resource::<SceneLighting>().map(|lighting| lighting.0.clone());
    let mut scene = SceneFile { lighting, sky, post, objs, ..SceneFile::default() };
    if let Some(own) = world.resource::<SceneSun>() {
        scene.set_own_sun(own.0.clone());
    }
    (scene, ids)
}

/// An instance of `guid` whose root was captured as `root`, with everything
/// that differs from the prefab written as instance fields and overrides.
fn capture_instance(
    world: &World,
    content: &mut Content,
    guid: AssetGuid,
    root: ObjData,
    members: &HashMap<ObjPath, Entity>,
    ids: &HashMap<Entity, u32>,
) -> Result<ObjData> {
    let mut expected = prefab::expand_prefab(content, guid)?;
    // Inside the prefab, references read from its root; in this file, from the instance.
    for obj in &mut expected {
        prefab::map_obj_refs(&mut obj.data, &|target| ObjPath::new(root.id).join(target))?;
        obj.data.layer = LayerRef::as_saved(&obj.data.layer, world);
    }
    let mut instance = ObjData::new(root.id, "");
    // By path, as scenes are written by hand; the GUID only when the asset is not in the database.
    let prefab_path = content.db().get(guid).map(|entry| entry.path.clone());
    instance.prefab = Some(prefab_path.unwrap_or_else(|| AssetRef::asset(guid, None).to_string()));
    instance.parent = root.parent;
    let changed = |actual: [f32; 3], expected: [f32; 3]| Some(actual).filter(|a| !nearly_equal(*a, expected));

    let prefab_root = &expected.iter().find(|o| o.path.is_root()).expect("a prefab always has its root").data;
    instance.position = changed(root.position(), prefab_root.position());
    instance.rotation = changed(root.rotation(), prefab_root.rotation());
    instance.scale = changed(root.scale(), prefab_root.scale());
    if root.name != prefab_root.name {
        instance.name = root.name.clone();
    }
    instance.persistent = root.persistent && !prefab_root.persistent;
    instance.active = (root.is_active() != prefab_root.is_active()).then_some(root.is_active());
    instance.enabled = switched_from(prefab_root, &root);
    match root.behaviours.strip_prefix(prefab_root.behaviours.as_slice()) {
        Some(added) => instance.behaviours = added.to_vec(),
        None => tracing::warn!("{}: behaviours removed from a prefab root are not saved yet", root.name),
    }
    match root.components.strip_prefix(prefab_root.components.as_slice()) {
        Some(added) => instance.components = added.to_vec(),
        None => tracing::warn!("{}: components removed from a prefab root are not saved yet", root.name),
    }
    instance.fields = changed_fields(&prefab_root.fields, &root.fields);
    if root.camera.is_some() && root.camera != prefab_root.camera {
        instance.camera = root.camera;
    }
    if root.post_volume.is_some() && root.post_volume != prefab_root.post_volume {
        instance.post_volume = root.post_volume.clone();
    }
    if root.reflection_probe.is_some() && root.reflection_probe != prefab_root.reflection_probe {
        instance.reflection_probe = root.reflection_probe;
    }
    if root.reverb_probe.is_some() && root.reverb_probe != prefab_root.reverb_probe {
        instance.reverb_probe = root.reverb_probe;
    }
    if root.lightmap.is_some() && root.lightmap != prefab_root.lightmap {
        instance.lightmap = root.lightmap;
    }
    if root.light_probe_group.is_some() && root.light_probe_group != prefab_root.light_probe_group {
        instance.light_probe_group = root.light_probe_group.clone();
    }
    if root.light.is_some() && root.light != prefab_root.light {
        instance.light = root.light;
    }
    if root.renderer.is_some() && !same_renderer(content, &root.renderer, &prefab_root.renderer) {
        instance.renderer = root.renderer.clone();
    }
    if root.audio.is_some() && root.audio != prefab_root.audio {
        instance.audio = root.audio.clone();
    }
    instance.audio_listener = root.audio_listener && !prefab_root.audio_listener;
    if root.ui_panel.is_some() && root.ui_panel != prefab_root.ui_panel {
        instance.ui_panel = root.ui_panel.clone();
    }
    if root.screen_ui.is_some() && root.screen_ui != prefab_root.screen_ui {
        instance.screen_ui = root.screen_ui.clone();
    }
    if root.map.is_some() && root.map != prefab_root.map {
        instance.map = root.map.clone();
    }
    if root.map_marker.is_some() && root.map_marker != prefab_root.map_marker {
        instance.map_marker = root.map_marker.clone();
    }
    if root.localized_text.is_some() && root.localized_text != prefab_root.localized_text {
        instance.localized_text = root.localized_text.clone();
    }
    if root.lod_group.is_some() && root.lod_group != prefab_root.lod_group {
        instance.lod_group = root.lod_group.clone();
    }
    if root.layer != prefab_root.layer {
        instance.layer = Some(root.layer.clone().unwrap_or(LayerRef::Number(0)));
    }
    if root.collider.is_some() && root.collider != prefab_root.collider {
        instance.collider = root.collider;
    }
    if root.wind_zone.is_some() && root.wind_zone != prefab_root.wind_zone {
        instance.wind_zone = root.wind_zone;
    }
    if root.voxel_rope.is_some() && root.voxel_rope != prefab_root.voxel_rope {
        instance.voxel_rope = root.voxel_rope;
    }
    if root.particles.is_some() && root.particles != prefab_root.particles {
        instance.particles = root.particles;
    }
    if root.force_field.is_some() && root.force_field != prefab_root.force_field {
        instance.force_field = root.force_field;
    }
    if root.smoke.is_some() && root.smoke != prefab_root.smoke {
        instance.smoke = root.smoke;
    }
    if root.voxel_volume.is_some() && root.voxel_volume != prefab_root.voxel_volume {
        instance.voxel_volume = root.voxel_volume.clone();
    }
    if root.mist.is_some() && root.mist != prefab_root.mist {
        instance.mist = root.mist;
    }
    if root.distortion.is_some() && root.distortion != prefab_root.distortion {
        instance.distortion = root.distortion;
    }
    if root.decal.is_some() && root.decal != prefab_root.decal {
        instance.decal = root.decal;
    }
    if root.net.is_some() && root.net != prefab_root.net {
        instance.net = root.net;
    }
    if root.animator.is_some() && root.animator != prefab_root.animator {
        instance.animator = root.animator.clone();
    }
    if root.mob_motion.is_some() && root.mob_motion != prefab_root.mob_motion {
        instance.mob_motion = root.mob_motion.clone();
    }
    if root.block_mob.is_some() && root.block_mob != prefab_root.block_mob {
        instance.block_mob = root.block_mob.clone();
    }
    if root.nav_agent.is_some() && root.nav_agent != prefab_root.nav_agent {
        instance.nav_agent = root.nav_agent.clone();
    }
    if root.nav_area.is_some() && root.nav_area != prefab_root.nav_area {
        instance.nav_area = root.nav_area;
    }
    if root.nav_link.is_some() && root.nav_link != prefab_root.nav_link {
        instance.nav_link = root.nav_link;
    }
    if root.ground_fit.is_some() && root.ground_fit != prefab_root.ground_fit {
        instance.ground_fit = root.ground_fit.clone();
    }
    if root.streams_with_ground.is_some() && root.streams_with_ground != prefab_root.streams_with_ground {
        instance.streams_with_ground = root.streams_with_ground;
    }
    if root.road.is_some() && root.road != prefab_root.road {
        instance.road = root.road.clone();
    }
    if root.area_fill.is_some() && root.area_fill != prefab_root.area_fill {
        instance.area_fill = root.area_fill.clone();
    }
    if root.world_area.is_some() && root.world_area != prefab_root.world_area {
        instance.world_area = root.world_area.clone();
    }
    if root.area_defaults.is_some() && root.area_defaults != prefab_root.area_defaults {
        instance.area_defaults = root.area_defaults.clone();
    }
    if root.route.is_some() && root.route != prefab_root.route {
        instance.route = root.route.clone();
    }
    if root.route_stop.is_some() && root.route_stop != prefab_root.route_stop {
        instance.route_stop = root.route_stop.clone();
    }
    if root.placement.is_some() && root.placement != prefab_root.placement {
        instance.placement = root.placement;
    }
    if root.prefab_brush.is_some() && root.prefab_brush != prefab_root.prefab_brush {
        instance.prefab_brush = root.prefab_brush.clone();
    }
    if root.walkable.is_some() && root.walkable != prefab_root.walkable {
        instance.walkable = root.walkable;
    }
    if root.nav_obstacle.is_some() && root.nav_obstacle != prefab_root.nav_obstacle {
        instance.nav_obstacle = root.nav_obstacle;
    }
    if root.crowd_member.is_some() && root.crowd_member != prefab_root.crowd_member {
        instance.crowd_member = root.crowd_member;
    }
    if root.motion_matcher.is_some() && root.motion_matcher != prefab_root.motion_matcher {
        instance.motion_matcher = root.motion_matcher.clone();
    }
    if root.bone_attachment.is_some() && root.bone_attachment != prefab_root.bone_attachment {
        instance.bone_attachment = root.bone_attachment.clone();
    }
    if root.first_person.is_some() && root.first_person != prefab_root.first_person {
        instance.first_person = root.first_person.clone();
    }
    if root.gun.is_some() && root.gun != prefab_root.gun {
        instance.gun = root.gun.clone();
    }
    if root.gun_holder.is_some() && root.gun_holder != prefab_root.gun_holder {
        instance.gun_holder = root.gun_holder.clone();
    }
    if root.gun_part.is_some() && root.gun_part != prefab_root.gun_part {
        instance.gun_part = root.gun_part.clone();
    }
    if root.ocean.is_some() && root.ocean != prefab_root.ocean {
        instance.ocean = root.ocean;
    }
    if root.pool.is_some() && root.pool != prefab_root.pool {
        instance.pool = root.pool;
    }
    if root.dry_area.is_some() && root.dry_area != prefab_root.dry_area {
        instance.dry_area.clone_from(&root.dry_area);
    }
    if root.path.is_some() && root.path != prefab_root.path {
        instance.path.clone_from(&root.path);
    }
    if root.stream.is_some() && root.stream != prefab_root.stream {
        instance.stream = root.stream;
    }
    if root.buoyancy.is_some() && root.buoyancy != prefab_root.buoyancy {
        instance.buoyancy = root.buoyancy;
    }
    if root.model.is_some() && root.model != prefab_root.model {
        instance.model.clone_from(&root.model);
    }
    if root.seasons.is_some() && root.seasons != prefab_root.seasons {
        instance.seasons = root.seasons;
    }
    if root.climate.is_some() && root.climate != prefab_root.climate {
        instance.climate = root.climate;
    }
    if root.storms.is_some() && root.storms != prefab_root.storms {
        instance.storms = root.storms;
    }
    if root.heat_source.is_some() && root.heat_source != prefab_root.heat_source {
        instance.heat_source = root.heat_source;
    }
    if root.heat_zone.is_some() && root.heat_zone != prefab_root.heat_zone {
        instance.heat_zone = root.heat_zone;
    }
    if root.heat_body.is_some() && root.heat_body != prefab_root.heat_body {
        instance.heat_body.clone_from(&root.heat_body);
    }
    if root.foliage_interaction.is_some() && root.foliage_interaction != prefab_root.foliage_interaction {
        instance.foliage_interaction = root.foliage_interaction;
    }
    if root.track_maker.is_some() && root.track_maker != prefab_root.track_maker {
        instance.track_maker = root.track_maker;
    }
    if root.water_wake.is_some() && root.water_wake != prefab_root.water_wake {
        instance.water_wake = root.water_wake;
    }
    if root.cave_shape.is_some() && root.cave_shape != prefab_root.cave_shape {
        instance.cave_shape = root.cave_shape;
    }
    if root.cave_exit.is_some() && root.cave_exit != prefab_root.cave_exit {
        instance.cave_exit = root.cave_exit;
    }
    if root.rigidbody.is_some() && root.rigidbody != prefab_root.rigidbody {
        instance.rigidbody = root.rigidbody;
    }
    if root.character.is_some() && root.character != prefab_root.character {
        instance.character = root.character;
    }
    if root.joint.is_some() && root.joint != prefab_root.joint {
        instance.joint = root.joint.clone();
    }
    if root.portal.is_some() && root.portal != prefab_root.portal {
        instance.portal = root.portal.clone();
    }
    if root.camera_follows.is_some() && root.camera_follows != prefab_root.camera_follows {
        instance.camera_follows = root.camera_follows.clone();
    }
    if root.camera_over.is_some() && root.camera_over != prefab_root.camera_over {
        instance.camera_over = root.camera_over.clone();
    }
    if root.camera_rig.is_some() && root.camera_rig != prefab_root.camera_rig {
        instance.camera_rig = root.camera_rig.clone();
    }
    if root.camera_screen.is_some() && root.camera_screen != prefab_root.camera_screen {
        instance.camera_screen = root.camera_screen.clone();
    }
    if root.collider2d.is_some() && root.collider2d != prefab_root.collider2d {
        instance.collider2d = root.collider2d;
    }
    if root.rigidbody2d.is_some() && root.rigidbody2d != prefab_root.rigidbody2d {
        instance.rigidbody2d = root.rigidbody2d;
    }
    if root.sprite_renderer.is_some() && root.sprite_renderer != prefab_root.sprite_renderer {
        instance.sprite_renderer = root.sprite_renderer.clone();
    }
    if root.sprite_animator.is_some() && root.sprite_animator != prefab_root.sprite_animator {
        instance.sprite_animator = root.sprite_animator;
    }
    if root.grid.is_some() && root.grid != prefab_root.grid {
        instance.grid = root.grid.clone();
    }
    if root.tilemap.is_some() && root.tilemap != prefab_root.tilemap {
        instance.tilemap = root.tilemap.clone();
    }
    if root.tilemap_collider2d.is_some() && root.tilemap_collider2d != prefab_root.tilemap_collider2d {
        instance.tilemap_collider2d = root.tilemap_collider2d.clone();
    }
    if root.light2d.is_some() && root.light2d != prefab_root.light2d {
        instance.light2d = root.light2d.clone();
    }
    if root.shadow_caster2d.is_some() && root.shadow_caster2d != prefab_root.shadow_caster2d {
        instance.shadow_caster2d = root.shadow_caster2d.clone();
    }
    if root.pixel_perfect_camera.is_some() && root.pixel_perfect_camera != prefab_root.pixel_perfect_camera {
        instance.pixel_perfect_camera = root.pixel_perfect_camera.clone();
    }
    if root.vehicle.is_some() && root.vehicle != prefab_root.vehicle {
        instance.vehicle = root.vehicle;
    }
    if root.wheel.is_some() && root.wheel != prefab_root.wheel {
        instance.wheel = root.wheel;
    }

    for inner in expected.iter().filter(|o| !o.path.is_root()) {
        let Some(&entity) = members.get(&inner.path) else { continue };
        let actual = capture_obj(world, content, entity, ids);
        let changes = differences(content, &inner.data, &actual)?;
        if !changes.is_empty() {
            instance.overrides.insert(inner.path.to_string(), changes);
        }
    }
    Ok(instance)
}

/// The components and behaviours switched otherwise in `actual` than in
/// `expected`, each with whether it is on.
fn switched_from(expected: &ObjData, actual: &ObjData) -> BTreeMap<String, bool> {
    let (was, now) = (expected.off_components(), actual.off_components());
    let components = Switch::ALL.into_iter().filter(|&s| was.contains(s) != now.contains(s));
    let mut switched: BTreeMap<String, bool> = components.map(|s| (s.name().to_string(), !now.contains(s))).collect();
    let differs = |name: &&String| actual.is_enabled(name) != expected.is_enabled(name);
    switched.extend(actual.behaviours.iter().filter(differs).map(|name| (name.clone(), actual.is_enabled(name))));
    switched
}

/// A component's every value as a table, those at their defaults too, as
/// an override writes it so that none of the prefab's stays.
fn whole<T: Serialize>(value: &T, defaults: &T) -> Result<toml::Value> {
    let mut table = toml::Table::try_from(value)?;
    for (key, default) in toml::Table::try_from(defaults)? {
        table.entry(key).or_insert(default);
    }
    Ok(toml::Value::Table(table))
}

/// The fields of `actual` that differ from `expected`, as an override.
pub(crate) fn differences(content: &Content, expected: &ObjData, actual: &ObjData) -> Result<toml::Table> {
    let mut changes = toml::Table::new();
    let mut put = |key: &str, value: toml::Value| {
        changes.insert(key.to_string(), value);
    };
    if actual.name != expected.name {
        put("name", actual.name.clone().into());
    }
    for (key, actual, expected) in [
        ("position", actual.position(), expected.position()),
        ("rotation", actual.rotation(), expected.rotation()),
        ("scale", actual.scale(), expected.scale()),
    ] {
        if !nearly_equal(actual, expected) {
            put(key, toml::Value::try_from(actual)?);
        }
    }
    if actual.persistent != expected.persistent {
        put("persistent", actual.persistent.into());
    }
    if actual.is_active() != expected.is_active() {
        put("active", actual.is_active().into());
    }
    let switched = switched_from(expected, actual);
    if !switched.is_empty() {
        put("enabled", toml::Value::try_from(&switched)?);
    }
    if actual.behaviours != expected.behaviours {
        put("behaviours", toml::Value::try_from(&actual.behaviours)?);
    }
    if actual.components != expected.components {
        put("components", toml::Value::try_from(&actual.components)?);
    }
    let fields = changed_fields(&expected.fields, &actual.fields);
    if !fields.is_empty() {
        put("fields", toml::Value::try_from(&fields)?);
    }
    if let Some(camera) = actual.camera.filter(|c| Some(*c) != expected.camera) {
        put("camera", toml::Value::try_from(camera)?);
    }
    if let Some(volume) = actual.post_volume.as_ref().filter(|v| Some(*v) != expected.post_volume.as_ref()) {
        put("post_volume", toml::Value::try_from(volume)?);
    }
    if let Some(probe) = actual.reflection_probe.filter(|p| Some(*p) != expected.reflection_probe) {
        put("reflection_probe", toml::Value::try_from(probe)?);
    }
    if let Some(probe) = actual.reverb_probe.filter(|p| Some(*p) != expected.reverb_probe) {
        put("reverb_probe", toml::Value::try_from(probe)?);
    }
    if let Some(lightmap) = actual.lightmap.filter(|l| Some(*l) != expected.lightmap) {
        put("lightmap", toml::Value::try_from(lightmap)?);
    }
    if let Some(group) = actual.light_probe_group.as_ref().filter(|g| Some(*g) != expected.light_probe_group.as_ref()) {
        put("light_probe_group", toml::Value::try_from(group)?);
    }
    if let Some(light) = actual.light.as_ref().filter(|l| Some(*l) != expected.light.as_ref()) {
        put("light", toml::Value::try_from(light)?);
    }
    if actual.renderer.is_some() && !same_renderer(content, &actual.renderer, &expected.renderer) {
        put("renderer", renderer_changes(content, &actual.renderer, &expected.renderer)?);
    }
    if let Some(audio) = actual.audio.as_ref().filter(|a| Some(*a) != expected.audio.as_ref()) {
        put("audio", toml::Value::Table(audio.changes_from(expected.audio.as_ref())));
    }
    if let Some(panel) = actual.ui_panel.as_ref().filter(|p| Some(*p) != expected.ui_panel.as_ref()) {
        put("ui_panel", toml::Value::Table(panel.changes_from(expected.ui_panel.as_ref())));
    }
    if let Some(screen) = actual.screen_ui.as_ref().filter(|s| Some(*s) != expected.screen_ui.as_ref()) {
        put("screen_ui", toml::Value::Table(screen.changes_from(expected.screen_ui.as_ref())));
    }
    if let Some(map) = actual.map.as_ref().filter(|m| Some(*m) != expected.map.as_ref()) {
        put("map", toml::Value::Table(map.changes_from(expected.map.as_ref())));
    }
    if let Some(text) = actual.localized_text.as_ref().filter(|t| Some(*t) != expected.localized_text.as_ref()) {
        put("localized_text", toml::Value::Table(text.changes_from(expected.localized_text.as_ref())));
    }
    if let Some(marker) = actual.map_marker.as_ref().filter(|m| Some(*m) != expected.map_marker.as_ref()) {
        put("map_marker", toml::Value::Table(marker.changes_from(expected.map_marker.as_ref())));
    }
    if actual.audio_listener != expected.audio_listener {
        put("audio_listener", actual.audio_listener.into());
    }
    if actual.layer != expected.layer {
        put("layer", toml::Value::try_from(actual.layer.clone().unwrap_or(LayerRef::Number(0)))?);
    }
    // Each written whole, as an override merges into the prefab's and a value left out would keep the prefab's.
    if let Some(collider) = actual.collider.filter(|c| Some(*c) != expected.collider) {
        put("collider", whole(&collider, &crate::physics::Collider::default())?);
    }
    if let Some(model) = actual.model.as_ref().filter(|m| Some(*m) != expected.model.as_ref()) {
        put("model", toml::Value::try_from(model)?);
    }
    if let Some(terrain) = actual.terrain.as_ref().filter(|t| Some(*t) != expected.terrain.as_ref()) {
        put("terrain", toml::Value::try_from(terrain)?);
    }
    if let Some(blocks) = actual.block_world.as_ref().filter(|b| Some(*b) != expected.block_world.as_ref()) {
        put("block_world", toml::Value::try_from(blocks)?);
    }
    if let Some(wind) = actual.wind_zone.filter(|w| Some(*w) != expected.wind_zone) {
        put("wind_zone", whole(&wind, &WindZone::default())?);
    }
    if let Some(rope) = actual.voxel_rope.filter(|r| Some(*r) != expected.voxel_rope) {
        put("voxel_rope", whole(&rope, &crate::voxel_ropes::VoxelRope::default())?);
    }
    if let Some(particles) = actual.particles.filter(|p| Some(*p) != expected.particles) {
        put("particles", whole(&particles, &ParticleSystem::default())?);
    }
    if let Some(field) = actual.force_field.filter(|f| Some(*f) != expected.force_field) {
        put("force_field", whole(&field, &ForceField::default())?);
    }
    if let Some(smoke) = actual.smoke.filter(|s| Some(*s) != expected.smoke) {
        put("smoke", whole(&smoke, &voxear_render::Smoke::default())?);
    }
    if let Some(volume) = actual.voxel_volume.as_ref().filter(|v| Some(*v) != expected.voxel_volume.as_ref()) {
        put("voxel_volume", toml::Value::try_from(volume)?);
    }
    if let Some(mist) = actual.mist.filter(|m| Some(*m) != expected.mist) {
        put("mist", whole(&mist, &voxear_render::Mist::default())?);
    }
    if let Some(distortion) = actual.distortion.filter(|d| Some(*d) != expected.distortion) {
        put("distortion", whole(&distortion, &voxear_render::Distortion::default())?);
    }
    if let Some(decal) = actual.decal.filter(|d| Some(*d) != expected.decal) {
        put("decal", whole(&decal, &voxear_render::Decal::default())?);
    }
    if let Some(net) = actual.net.filter(|n| Some(*n) != expected.net) {
        put("net", whole(&net, &crate::net::NetObject::default())?);
    }
    if let Some(animator) = actual.animator.as_ref().filter(|a| Some(*a) != expected.animator.as_ref()) {
        put("animator", whole(animator, &crate::animation::Animator::default())?);
    }
    if let Some(motion) = actual.mob_motion.as_ref().filter(|m| Some(*m) != expected.mob_motion.as_ref()) {
        put("mob_motion", whole(motion, &crate::animation::MobMotion::default())?);
    }
    if let Some(mob) = actual.block_mob.as_ref().filter(|m| Some(*m) != expected.block_mob.as_ref()) {
        put("block_mob", whole(mob, &crate::block_mob::BlockMob::default())?);
    }
    if let Some(agent) = actual.nav_agent.as_ref().filter(|a| Some(*a) != expected.nav_agent.as_ref()) {
        put("nav_agent", whole(agent, &crate::nav_agent::NavAgent::default())?);
    }
    if let Some(area) = actual.nav_area.as_ref().filter(|a| Some(*a) != expected.nav_area.as_ref()) {
        put("nav_area", whole(area, &crate::navigation::NavArea::default())?);
    }
    if let Some(link) = actual.nav_link.as_ref().filter(|l| Some(*l) != expected.nav_link.as_ref()) {
        put("nav_link", whole(link, &crate::navigation::NavLink::default())?);
    }
    if let Some(fit) = actual.ground_fit.as_ref().filter(|f| Some(*f) != expected.ground_fit.as_ref()) {
        put("ground_fit", whole(fit, &crate::ground_fit::GroundFit::default())?);
    }
    let streams = actual.streams_with_ground.as_ref().filter(|s| Some(*s) != expected.streams_with_ground.as_ref());
    if let Some(streams) = streams {
        put("streams_with_ground", whole(streams, &crate::ground_streaming::StreamsWithGround::default())?);
    }
    if let Some(road) = actual.road.as_ref().filter(|r| Some(*r) != expected.road.as_ref()) {
        put("road", whole(road, &crate::roads::Road::default())?);
    }
    if let Some(area) = actual.area_fill.as_ref().filter(|a| Some(*a) != expected.area_fill.as_ref()) {
        put("area_fill", whole(area, &crate::roads::AreaFill::default())?);
    }
    if let Some(value) = actual.world_area.as_ref().filter(|v| Some(*v) != expected.world_area.as_ref()) {
        put("world_area", whole(value, &crate::world_areas::WorldArea::default())?);
    }
    if let Some(value) = actual.area_defaults.as_ref().filter(|v| Some(*v) != expected.area_defaults.as_ref()) {
        put("area_defaults", whole(value, &crate::world_areas::AreaDefaults::default())?);
    }
    if let Some(value) = actual.route.as_ref().filter(|v| Some(*v) != expected.route.as_ref()) {
        put("route", whole(value, &crate::world_routes::Route::default())?);
    }
    if let Some(value) = actual.route_stop.as_ref().filter(|v| Some(*v) != expected.route_stop.as_ref()) {
        put("route_stop", whole(value, &crate::world_routes::RouteStop::default())?);
    }
    if let Some(placement) = actual.placement.as_ref().filter(|p| Some(*p) != expected.placement.as_ref()) {
        put("placement", whole(placement, &crate::prefab_placing::Placement::default())?);
    }
    if let Some(brush) = actual.prefab_brush.as_ref().filter(|b| Some(*b) != expected.prefab_brush.as_ref()) {
        put("prefab_brush", whole(brush, &crate::prefab_placing::PrefabBrush::default())?);
    }
    if let Some(walkable) = actual.walkable.as_ref().filter(|w| Some(*w) != expected.walkable.as_ref()) {
        put("walkable", whole(walkable, &crate::walkable_models::Walkable::default())?);
    }
    if let Some(obstacle) = actual.nav_obstacle.as_ref().filter(|o| Some(*o) != expected.nav_obstacle.as_ref()) {
        put("nav_obstacle", whole(obstacle, &crate::nav_obstacle::NavObstacle::default())?);
    }
    if let Some(member) = actual.crowd_member.as_ref().filter(|m| Some(*m) != expected.crowd_member.as_ref()) {
        put("crowd_member", whole(member, &crate::crowds::CrowdMember::default())?);
    }
    let matcher = actual.motion_matcher.as_ref().filter(|m| Some(*m) != expected.motion_matcher.as_ref());
    if let Some(matcher) = matcher {
        put("motion_matcher", whole(matcher, &crate::animation::MotionMatcher::default())?);
    }
    if let Some(gun) = actual.gun.as_ref().filter(|g| Some(*g) != expected.gun.as_ref()) {
        put("gun", whole(gun, &crate::guns::Gun::default())?);
    }
    if let Some(holder) = actual.gun_holder.as_ref().filter(|h| Some(*h) != expected.gun_holder.as_ref()) {
        put("gun_holder", whole(holder, &crate::guns::GunHolder::default())?);
    }
    if let Some(part) = actual.gun_part.as_ref().filter(|p| Some(*p) != expected.gun_part.as_ref()) {
        put("gun_part", whole(part, &crate::guns::mechanism::GunPart::default())?);
    }
    let view = actual.first_person.as_ref().filter(|v| Some(*v) != expected.first_person.as_ref());
    if let Some(view) = view {
        put("first_person", whole(view, &crate::first_person::FirstPersonView::default())?);
    }
    let attachment = actual.bone_attachment.as_ref().filter(|a| Some(*a) != expected.bone_attachment.as_ref());
    if let Some(attachment) = attachment {
        put("bone_attachment", whole(attachment, &crate::animation::BoneAttachment::default())?);
    }
    if let Some(ocean) = actual.ocean.filter(|o| Some(*o) != expected.ocean) {
        put("ocean", whole(&ocean, &Ocean::default())?);
    }
    if let Some(pool) = actual.pool.filter(|p| Some(*p) != expected.pool) {
        put("pool", whole(&pool, &Pool::default())?);
    }
    if let Some(dry) = actual.dry_area.as_ref().filter(|d| Some(*d) != expected.dry_area.as_ref()) {
        put("dry_area", whole(dry, &DryAreaData::default())?);
    }
    if let Some(path) = actual.path.as_ref().filter(|p| Some(*p) != expected.path.as_ref()) {
        put("path", whole(path, &voxear_scene::Path::default())?);
    }
    if let Some(stream) = actual.stream.filter(|s| Some(*s) != expected.stream) {
        put("stream", whole(&stream, &Stream::default())?);
    }
    if let Some(buoyancy) = actual.buoyancy.filter(|b| Some(*b) != expected.buoyancy) {
        put("buoyancy", whole(&buoyancy, &crate::water::Buoyancy::default())?);
    }
    if let Some(seasons) = actual.seasons.filter(|s| Some(*s) != expected.seasons) {
        put("seasons", whole(&seasons, &Seasons::default())?);
    }
    if let Some(climate) = actual.climate.filter(|c| Some(*c) != expected.climate) {
        put("climate", whole(&climate, &crate::heat::Climate::default())?);
    }
    if let Some(storms) = actual.storms.filter(|c| Some(*c) != expected.storms) {
        put("storms", whole(&storms, &crate::storms::StormRules::default())?);
    }
    if let Some(source) = actual.heat_source.filter(|h| Some(*h) != expected.heat_source) {
        put("heat_source", whole(&source, &crate::heat::HeatSource::default())?);
    }
    if let Some(zone) = actual.heat_zone.filter(|h| Some(*h) != expected.heat_zone) {
        put("heat_zone", whole(&zone, &crate::heat::HeatZone::default())?);
    }
    if let Some(body) = actual.heat_body.as_ref().filter(|h| Some(*h) != expected.heat_body.as_ref()) {
        put("heat_body", whole(body, &crate::heat::HeatBody::default())?);
    }
    if let Some(push) = actual.foliage_interaction.filter(|p| Some(*p) != expected.foliage_interaction) {
        put("foliage_interaction", whole(&push, &FoliageInteraction::default())?);
    }
    if let Some(maker) = actual.track_maker.filter(|m| Some(*m) != expected.track_maker) {
        put("track_maker", whole(&maker, &voxear_render::TrackMaker::default())?);
    }
    if let Some(wake) = actual.water_wake.filter(|w| Some(*w) != expected.water_wake) {
        put("water_wake", whole(&wake, &voxear_render::WaterWake::default())?);
    }
    if let Some(shape) = actual.cave_shape.filter(|s| Some(*s) != expected.cave_shape) {
        put("cave_shape", whole(&shape, &CaveShape::default())?);
    }
    if let Some(exit) = actual.cave_exit.filter(|e| Some(*e) != expected.cave_exit) {
        put("cave_exit", whole(&exit, &CaveExit::default())?);
    }
    if let Some(body) = actual.rigidbody.filter(|b| Some(*b) != expected.rigidbody) {
        put("rigidbody", whole(&body, &crate::physics::Rigidbody::default())?);
    }
    if let Some(character) = actual.character.filter(|c| Some(*c) != expected.character) {
        put("character", whole(&character, &crate::physics::CharacterController::default())?);
    }
    if let Some(joint) = actual.joint.as_ref().filter(|j| Some(*j) != expected.joint.as_ref()) {
        put("joint", joint.whole()?);
    }
    if let Some(portal) = actual.portal.as_ref().filter(|p| Some(*p) != expected.portal.as_ref()) {
        put("portal", portal.whole()?);
    }
    if let Some(follows) = actual.camera_follows.as_ref().filter(|f| Some(*f) != expected.camera_follows.as_ref()) {
        put("camera_follows", toml::Value::try_from(follows)?);
    }
    if let Some(over) = actual.camera_over.as_ref().filter(|f| Some(*f) != expected.camera_over.as_ref()) {
        put("camera_over", toml::Value::try_from(over)?);
    }
    if let Some(rig) = actual.camera_rig.as_ref().filter(|r| Some(*r) != expected.camera_rig.as_ref()) {
        put("camera_rig", rig.whole()?);
    }
    if let Some(screen) = actual.camera_screen.as_ref().filter(|s| Some(*s) != expected.camera_screen.as_ref()) {
        put("camera_screen", toml::Value::try_from(screen)?);
    }
    if let Some(collider) = actual.collider2d.filter(|c| Some(*c) != expected.collider2d) {
        put("collider2d", whole(&collider, &Collider2D::default())?);
    }
    if let Some(body) = actual.rigidbody2d.filter(|b| Some(*b) != expected.rigidbody2d) {
        put("rigidbody2d", whole(&body, &Rigidbody2D::default())?);
    }
    if let Some(part) = actual.sprite_renderer.as_ref().filter(|p| Some(*p) != expected.sprite_renderer.as_ref()) {
        put("sprite_renderer", whole(part, &voxear_render::SpriteRenderer::default())?);
    }
    if let Some(part) = actual.sprite_animator.as_ref().filter(|p| Some(*p) != expected.sprite_animator.as_ref()) {
        put("sprite_animator", whole(part, &voxear_render::SpriteAnimator::default())?);
    }
    if let Some(part) = actual.grid.as_ref().filter(|p| Some(*p) != expected.grid.as_ref()) {
        put("grid", whole(part, &crate::two_d::tilemaps::Grid::default())?);
    }
    if let Some(part) = actual.tilemap.as_ref().filter(|p| Some(*p) != expected.tilemap.as_ref()) {
        put("tilemap", whole(part, &crate::two_d::tilemaps::Tilemap::default())?);
    }
    if let Some(part) = actual.tilemap_collider2d.as_ref().filter(|p| Some(*p) != expected.tilemap_collider2d.as_ref()) {
        put("tilemap_collider2d", whole(part, &crate::two_d::tilemaps::TilemapCollider2D::default())?);
    }
    if let Some(part) = actual.light2d.as_ref().filter(|p| Some(*p) != expected.light2d.as_ref()) {
        put("light2d", whole(part, &voxear_render::Light2D::default())?);
    }
    if let Some(part) = actual.shadow_caster2d.as_ref().filter(|p| Some(*p) != expected.shadow_caster2d.as_ref()) {
        put("shadow_caster2d", whole(part, &voxear_render::ShadowCaster2D::default())?);
    }
    if let Some(part) = actual.pixel_perfect_camera.as_ref().filter(|p| Some(*p) != expected.pixel_perfect_camera.as_ref()) {
        put("pixel_perfect_camera", whole(part, &crate::two_d::pixel_camera::PixelPerfectCamera::default())?);
    }
    if let Some(vehicle) = actual.vehicle.filter(|v| Some(*v) != expected.vehicle) {
        put("vehicle", whole(&vehicle, &Vehicle::default())?);
    }
    if let Some(wheel) = actual.wheel.filter(|w| Some(*w) != expected.wheel) {
        put("wheel", whole(&wheel, &Wheel::default())?);
    }
    if let Some(lod) = actual.lod_group.as_ref().filter(|l| Some(*l) != expected.lod_group.as_ref()) {
        put("lod_group", lod.whole()?);
    }
    Ok(changes)
}

/// What differs between a renderer and the prefab's, as an override merges
/// it: only the mesh if it changed, and only the material values that did.
fn renderer_changes(
    content: &Content,
    actual: &Option<RendererData>,
    expected: &Option<RendererData>,
) -> Result<toml::Value> {
    let actual_value = toml::Value::try_from(actual)?;
    let (Some(actual), Some(expected)) = (actual, expected) else { return Ok(actual_value) };
    let (toml::Value::Table(mut changes), toml::Value::Table(before)) =
        (actual_value, toml::Value::try_from(expected)?)
    else {
        return Ok(toml::Value::try_from(actual)?);
    };
    let parse = |text: &str| content.parse(text).ok();
    if parse(&actual.mesh) == parse(&expected.mesh) {
        changes.remove("mesh");
    }
    // LOD settings back at their defaults are written out, or the prefab's would stay.
    if actual.lod_bias != expected.lod_bias {
        changes.insert("lod_bias".into(), toml::Value::Float(f64::from(actual.lod_bias)));
    } else {
        changes.remove("lod_bias");
    }
    if actual.forced_lod() != expected.forced_lod() {
        changes.insert("force_lod".into(), i64::from(actual.force_lod.unwrap_or(-1)).into());
    } else {
        changes.remove("force_lod");
    }
    // Empty, as an override writes the engine switching them again.
    if actual.transitions() != expected.transitions() {
        changes.insert("lod_transitions".into(), toml::Value::try_from(&actual.lod_transitions)?);
    } else {
        changes.remove("lod_transitions");
    }
    if let (Some(toml::Value::Table(material)), Some(toml::Value::Table(was))) =
        (changes.get_mut("material"), before.get("material"))
    {
        material.retain(|key, value| was.get(key) != Some(value));
    }
    if changes.get("material").and_then(toml::Value::as_table).is_some_and(toml::Table::is_empty) {
        changes.remove("material");
    }
    Ok(toml::Value::Table(changes))
}

/// A copy of behaviour fields with each `{ entity = n }` written back as a
/// path in the file being saved. An Obj outside the saved set becomes an
/// empty table, which loads as `Obj.None`, like a missing reference in Unity.
fn unbind_refs(world: &World, ids: &HashMap<Entity, u32>, fields: &toml::Table) -> toml::Table {
    let mut unbound = fields.clone();
    unbound.iter_mut().for_each(|(_, v)| unbind_value(world, ids, v));
    unbound
}

fn unbind_value(world: &World, ids: &HashMap<Entity, u32>, value: &mut toml::Value) {
    match value {
        toml::Value::Table(table) => match entity_ref(table) {
            Some(entity) => {
                // A Bone field's reference keeps its bone.
                let bone = prefab::bone_of(table).cloned().map(|bone| (prefab::BONE_KEY.to_string(), bone));
                *table = match file_path(world, ids, entity) {
                    Some(path) => toml::Table::from_iter(
                        std::iter::once(("obj".to_string(), prefab::ref_value(&path))).chain(bone),
                    ),
                    // Bound as it was, so the copy points at the same Obj.
                    None if KEEPING_OUTSIDE.get() => toml::Table::from_iter(
                        std::iter::once(("entity".to_string(), toml::Value::Integer(entity.to_bits() as i64)))
                            .chain(bone),
                    ),
                    None => {
                        tracing::warn!(
                            "a behaviour field points at an Obj that is not being saved; it is saved as none"
                        );
                        toml::Table::new()
                    }
                };
            }
            None => table.iter_mut().for_each(|(_, v)| unbind_value(world, ids, v)),
        },
        toml::Value::Array(items) => items.iter_mut().for_each(|v| unbind_value(world, ids, v)),
        _ => {}
    }
}

/// The entity in a bound reference, `{ entity = n }`, or a Bone field's,
/// `{ entity = n, bone = "hand_r" }`.
fn entity_ref(table: &toml::Table) -> Option<Entity> {
    let bone = prefab::bone_of(table).is_some();
    match (table.len(), table.get("entity")) {
        (1, Some(toml::Value::Integer(bits))) => Some(Entity::from_bits(*bits as u64)),
        (2, Some(toml::Value::Integer(bits))) if bone => Some(Entity::from_bits(*bits as u64)),
        _ => None,
    }
}

/// Where an entity is in the file being saved: its own id, or its path
/// inside a saved prefab instance.
fn file_path(world: &World, ids: &HashMap<Entity, u32>, entity: Entity) -> Option<ObjPath> {
    if let Some(&id) = ids.get(&entity) {
        return Some(ObjPath::new(id));
    }
    let link = world.get::<FromPrefab>(entity)?;
    ids.get(&link.instance).map(|&id| ObjPath::new(id).join(&link.path))
}

/// The field values in `actual` that `expected` does not already have. Fields
/// merge one by one, so only these need writing.
fn changed_fields(
    expected: &BTreeMap<String, toml::Table>,
    actual: &BTreeMap<String, toml::Table>,
) -> BTreeMap<String, toml::Table> {
    let mut changed = BTreeMap::new();
    for (behaviour, values) in actual {
        let before = expected.get(behaviour);
        let values: toml::Table = values
            .iter()
            .filter(|(k, v)| before.and_then(|b| b.get(*k)) != Some(*v))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if !values.is_empty() {
            changed.insert(behaviour.clone(), values);
        }
    }
    changed
}

/// Compares renderers by what they load, so `Models/Ship.gltf` and its GUID
/// count as the same mesh.
fn same_renderer(content: &Content, a: &Option<RendererData>, b: &Option<RendererData>) -> bool {
    let parse = |text: &str| content.parse(text).ok();
    let material = |m: &Option<MaterialRef>| match m {
        None => Some(MaterialSource::Inline(default_material())),
        Some(MaterialRef::Inline(data)) => Some(MaterialSource::Inline(data.clone())),
        Some(MaterialRef::Asset(text)) => parse(text).map(MaterialSource::Asset),
    };
    match (a, b) {
        (Some(a), Some(b)) => {
            parse(&a.mesh) == parse(&b.mesh)
                && material(&a.material) == material(&b.material)
                && (a.lod_bias, a.forced_lod(), a.transitions()) == (b.lod_bias, b.forced_lod(), b.transitions())
        }
        (None, None) => true,
        _ => false,
    }
}

/// Saved transforms are rounded and Euler angles go through a quaternion, so
/// exact comparison would see changes that are not there.
fn nearly_equal(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-3)
}

pub(crate) fn capture_obj(world: &World, content: &Content, entity: Entity, ids: &HashMap<Entity, u32>) -> ObjData {
    let name = world.get::<Name>(entity).map_or("Obj", |n| n.0.as_str());
    // Objs inside a prefab instance have no id of their own in the file.
    let mut obj = ObjData::new(ids.get(&entity).copied().unwrap_or_default(), name);
    if let Some(transform) = world.get::<Transform>(entity) {
        let (y, x, z) = transform.rotation.to_euler(EulerRot::YXZ);
        obj.position = Some(round3(transform.position.to_array())).filter(|p| !is_zero(p));
        obj.rotation = Some(round3([x, y, z].map(f32::to_degrees))).filter(|r| !is_zero(r));
        obj.scale = Some(round3(transform.scale.to_array())).filter(|s| !is_one(s));
    }
    obj.parent = world.get::<Parent>(entity).and_then(|p| ids.get(&p.0).copied());
    obj.persistent = world.has::<ScenePersistence>(entity);
    obj.active = (!voxear_scene::is_active_self(world, entity)).then_some(false);
    let off = world.get::<OffComponents>(entity).copied().unwrap_or_default();
    let off = off.iter().filter(|&switch| has_component(world, entity, switch));
    obj.enabled = off.map(|switch| (switch.name().to_string(), false)).collect();
    obj.locks = world.get::<crate::prefab::Locks>(entity).map(|locks| locks.0.clone()).unwrap_or_default();
    // Running behaviours and the components made from the scene, or in edit
    // mode the same as data.
    let mut specs: Vec<&BehaviourSpec> = match (world.get::<Behaviours>(entity), world.get::<EditBehaviours>(entity)) {
        (Some(behaviours), _) => behaviours.0.iter().map(|b| &b.spec).collect(),
        (None, Some(kept)) => kept.0.iter().collect(),
        (None, None) => Vec::new(),
    };
    specs.extend(world.get::<SceneComponents>(entity).into_iter().flat_map(|made| &made.0));
    let names = |component: bool| specs.iter().filter(move |s| s.component == component).map(|s| s.type_name.clone());
    obj.behaviours = names(false).collect();
    obj.components = names(true).collect();
    let disabled = specs.iter().filter(|spec| !spec.component && !spec.enabled);
    obj.enabled.extend(disabled.map(|spec| (spec.type_name.clone(), false)));
    // Saved as loaded: values scripts change at runtime are not written back.
    obj.fields = specs
        .iter()
        .filter(|spec| !spec.fields.is_empty())
        .map(|spec| (spec.type_name.clone(), unbind_refs(world, ids, &spec.fields)))
        .collect();
    obj.camera = world.get::<Camera>(entity).map(CameraData::of);
    obj.light = world.get::<Light>(entity).map(|light| light_data(content, light));
    obj.post_volume = world.get::<PostVolume>(entity).map(PostVolumeData::of);
    obj.reflection_probe = world.get::<ReflectionProbe>(entity).map(ReflectionProbeData::of);
    obj.reverb_probe = world.get::<crate::reverb_probes::ReverbProbe>(entity).map(ReverbProbeData::of);
    obj.lightmap = world.get::<Lightmap>(entity).map(LightmapData::of);
    obj.light_probe_group = world.get::<LightProbeGroup>(entity).map(LightProbeGroupData::of);
    obj.renderer = world.get::<MeshRenderer>(entity).and_then(|r| {
        let mesh = content.mesh_ref(r.mesh)?.to_string();
        let material = match content.material_source(r.material) {
            Some(MaterialSource::Asset(reference)) => Some(MaterialRef::Asset(reference.to_string())),
            Some(MaterialSource::Inline(data)) if *data == default_material() => None,
            Some(MaterialSource::Inline(data)) => Some(MaterialRef::Inline(data.clone())),
            None => None,
        };
        let (lod_bias, force_lod, lod_transitions) =
            (r.lod_bias, r.forced_lod.map(i32::from), written_transitions(r.lod_transitions));
        Some(RendererData { mesh, material, lod_bias, force_lod, lod_transitions, custom: r.custom })
    });
    obj.audio = world.get::<AudioSource>(entity).map(|source| audio_source_data(content, source));
    obj.audio_listener = world.has::<AudioListener>(entity);
    obj.ui_panel = world.get::<voxear_render::UiPanel>(entity).map(crate::ui_panels::ui_panel_data);
    obj.screen_ui = world.get::<crate::screen_ui::ScreenUi>(entity).map(crate::screen_ui::screen_ui_data);
    obj.map = world.get::<crate::map::Map>(entity).map(crate::map::map_data);
    obj.map_marker = world.get::<crate::map::MapMarker>(entity).cloned();
    obj.localized_text = world.get::<crate::localized_text::LocalizedText>(entity).cloned();
    obj.layer = world.get::<Layer>(entity).filter(|layer| layer.0 != 0).map(|layer| LayerRef::Number(layer.0));
    obj.collider = world.get::<Collider>(entity).copied();
    obj.wind_zone = world.get::<WindZone>(entity).copied();
    obj.voxel_rope = world.get::<crate::voxel_ropes::VoxelRope>(entity).copied();
    obj.particles = world.get::<ParticleSystem>(entity).copied();
    obj.force_field = world.get::<ForceField>(entity).copied();
    obj.smoke = world.get::<voxear_render::Smoke>(entity).copied();
    obj.voxel_volume = world.get::<crate::voxel_volumes::VoxelVolumeSource>(entity).map(|source| source.0.clone());
    obj.mist = world.get::<voxear_render::Mist>(entity).copied();
    obj.distortion = world.get::<voxear_render::Distortion>(entity).copied();
    obj.decal = world.get::<voxear_render::Decal>(entity).copied();
    obj.net = world.get::<crate::net::NetObject>(entity).copied();
    obj.animator = world.get::<crate::animation::Animator>(entity).cloned();
    // As saved: where a game sent it is not part of the scene.
    obj.block_mob = world.get::<crate::block_mob::BlockMob>(entity).map(|mob| crate::block_mob::BlockMob {
        goal: crate::block_mob::MobGoal::Stand,
        arrived: true,
        ..mob.clone()
    });
    obj.nav_area = world.get::<crate::navigation::NavArea>(entity).copied();
    obj.nav_link = world.get::<crate::navigation::NavLink>(entity).copied();
    obj.ground_fit = world.get::<crate::ground_fit::GroundFit>(entity).cloned();
    obj.streams_with_ground = world.get::<crate::ground_streaming::StreamsWithGround>(entity).copied();
    obj.road = world.get::<crate::roads::Road>(entity).cloned();
    obj.area_fill = world.get::<crate::roads::AreaFill>(entity).cloned();
    obj.world_area = world.get::<crate::world_areas::WorldArea>(entity).cloned();
    obj.area_defaults = world.get::<crate::world_areas::AreaDefaults>(entity).cloned();
    obj.route = world.get::<crate::world_routes::Route>(entity).cloned();
    obj.route_stop = world.get::<crate::world_routes::RouteStop>(entity).cloned();
    obj.placement = world.get::<crate::prefab_placing::Placement>(entity).copied();
    obj.prefab_brush = world.get::<crate::prefab_placing::PrefabBrush>(entity).cloned();
    obj.walkable = world.get::<crate::walkable_models::Walkable>(entity).copied();
    obj.nav_obstacle = world.get::<crate::nav_obstacle::NavObstacle>(entity).copied();
    obj.crowd_member = world.get::<crate::crowds::CrowdMember>(entity).copied();
    // As saved: where a game sent it is not part of the scene.
    obj.nav_agent = world.get::<crate::nav_agent::NavAgent>(entity).map(|agent| crate::nav_agent::NavAgent {
        destination: None,
        destination_dimension: None,
        stopped: false,
        ..agent.clone()
    });
    // As saved: what a game told it this frame is not part of the scene.
    obj.mob_motion = world.get::<crate::animation::MobMotion>(entity).map(|motion| crate::animation::MobMotion {
        look_at: None,
        velocity: None,
        attacks: 0,
        hurts: 0,
        ..motion.clone()
    });
    obj.motion_matcher = world.get::<crate::animation::MotionMatcher>(entity).cloned();
    obj.bone_attachment = world.get::<crate::animation::BoneAttachment>(entity).cloned();
    obj.first_person = world.get::<crate::first_person::FirstPersonView>(entity).cloned();
    obj.gun = world.get::<crate::guns::Gun>(entity).cloned();
    obj.gun_holder = world.get::<crate::guns::GunHolder>(entity).cloned();
    obj.gun_part = world.get::<crate::guns::mechanism::GunPart>(entity).cloned();
    obj.ocean = world.get::<Ocean>(entity).copied();
    obj.pool = world.get::<Pool>(entity).copied();
    obj.dry_area = world.get::<DryArea>(entity).map(|area| DryAreaData::of(content, area));
    obj.path = world.get::<voxear_scene::Path>(entity).cloned();
    obj.stream = world.get::<Stream>(entity).copied();
    obj.buoyancy = world.get::<crate::water::Buoyancy>(entity).copied();
    obj.seasons = world.get::<Seasons>(entity).copied();
    obj.climate = world.get::<crate::heat::Climate>(entity).copied();
    obj.storms = world.get::<crate::storms::StormRules>(entity).copied();
    obj.heat_source = world.get::<crate::heat::HeatSource>(entity).copied();
    obj.heat_zone = world.get::<crate::heat::HeatZone>(entity).copied();
    obj.heat_body = world.get::<crate::heat::HeatBody>(entity).cloned();
    obj.foliage_interaction = world.get::<FoliageInteraction>(entity).copied();
    obj.track_maker = world.get::<voxear_render::TrackMaker>(entity).copied();
    obj.water_wake = world.get::<voxear_render::WaterWake>(entity).copied();
    obj.cave_shape = world.get::<CaveShape>(entity).copied();
    obj.cave_exit = world.get::<CaveExit>(entity).copied();
    obj.model =
        world.get::<ModelSource>(entity).map(|source| match world.get::<voxear_render::ModelRenderer>(entity) {
            Some(drawn) => {
                let [tint, tint2, tint3] = drawn.tints;
                ModelData { lod_bias: drawn.lod_bias, tint, tint2, tint3, ..source.0.clone() }
            }
            None => source.0.clone(),
        });
    obj.foliage = world.get::<FoliageSource>(entity).map(|source| {
        let mut data = source.0.clone();
        if let Some(foliage) = world.get::<Foliage>(entity) {
            (data.draw_distance, data.fade_distance, data.shadow_distance) =
                (foliage.draw_distance, foliage.fade_distance, foliage.shadow_distance);
            (data.healthy_color, data.dry_color, data.color_spread) =
                (foliage.healthy_color, foliage.dry_color, foliage.color_spread);
            (data.impostors, data.impostor_distance) = (foliage.impostors, foliage.impostor_distance);
            data.voxel_impostors = foliage.voxel_impostors;
        }
        data
    });
    obj.terrain = world.get::<TerrainSource>(entity).map(|source| {
        let mut data = source.0.clone();
        if let Some(terrain) = world.get::<voxear_terrain::Terrain>(entity) {
            (data.detail_distance, data.cast_shadows) = (terrain.detail_distance, terrain.cast_shadows);
        }
        if let Some(look) = world.get::<voxear_render::TerrainLook>(entity) {
            data.texture_size = look.texture_size;
        }
        data
    });
    obj.block_world = world.get::<BlockWorldSource>(entity).map(|source| {
        let mut data = source.0.clone();
        if let Some(blocks) = world.get::<voxear_terrain::blocks::BlockWorld>(entity) {
            data.cast_shadows = blocks.cast_shadows;
        }
        data
    });
    obj.rigidbody = world.get::<Rigidbody>(entity).copied();
    obj.character = world.get::<CharacterController>(entity).copied();
    obj.joint = world.get::<Joint>(entity).map(|joint| JointData::of(joint, &|e| file_path(world, ids, e)));
    let portal = world.get::<voxear_render::Portal>(entity);
    obj.portal = portal.map(|portal| crate::portals::PortalData {
        into: world.get::<crate::portals::PortalInto>(entity).map(|into| into.0.clone()),
        ..crate::portals::PortalData::of(portal, &|e| file_path(world, ids, e))
    });
    let follows = world.get::<voxear_render::CameraFollows>(entity).and_then(|follows| file_path(world, ids, follows.0));
    obj.camera_follows = follows.map(|path| crate::lod_groups::FileRef::new(&path));
    let over = world.get::<voxear_render::CameraOver>(entity).and_then(|over| file_path(world, ids, over.0));
    obj.camera_over = over.map(|path| crate::lod_groups::FileRef::new(&path));
    let rig = world.get::<crate::camera_rigs::CameraRig>(entity);
    obj.camera_rig = rig.map(|rig| crate::camera_rigs::CameraRigData::of(rig, &|e| file_path(world, ids, e)));
    obj.camera_screen = world.get::<voxear_render::CameraScreen>(entity).and_then(|screen| {
        let camera = crate::lod_groups::FileRef::new(&file_path(world, ids, screen.camera)?);
        Some(CameraScreenData { camera, brightness: screen.brightness })
    });
    obj.collider2d = world.get::<Collider2D>(entity).copied();
    obj.rigidbody2d = world.get::<Rigidbody2D>(entity).copied();
    obj.sprite_renderer = world.get::<voxear_render::SpriteRenderer>(entity).copied();
    obj.sprite_animator = world.get::<voxear_render::SpriteAnimator>(entity).copied();
    obj.grid = world.get::<crate::two_d::tilemaps::Grid>(entity).copied();
    obj.tilemap = world.get::<crate::two_d::tilemaps::Tilemap>(entity).cloned();
    obj.tilemap_collider2d = world.get::<crate::two_d::tilemaps::TilemapCollider2D>(entity).copied();
    obj.light2d = world.get::<voxear_render::Light2D>(entity).cloned();
    obj.shadow_caster2d = world.get::<voxear_render::ShadowCaster2D>(entity).cloned();
    obj.pixel_perfect_camera = world.get::<crate::two_d::pixel_camera::PixelPerfectCamera>(entity).copied();
    // What drives a Vehicle and how it goes are the game's, not the scene's.
    obj.vehicle = world.get::<Vehicle>(entity).map(|vehicle| Vehicle {
        throttle: 0.0,
        steering: 0.0,
        brake: 0.0,
        handbrake: 0.0,
        speed: 0.0,
        rpm: 0.0,
        gear: 0,
        ..*vehicle
    });
    obj.wheel = world.get::<Wheel>(entity).copied();
    obj.lod_group = world.get::<LodGroup>(entity).map(|lod| LodGroupData::of(lod, &|e| file_path(world, ids, e)));
    obj
}

/// Whether the Obj has the component a switch switches. A switch is kept
/// only for one it has.
pub fn has_component(world: &World, entity: Entity, switch: Switch) -> bool {
    match switch {
        Switch::Renderer => world.has::<MeshRenderer>(entity),
        Switch::Model => world.has::<ModelSource>(entity),
        Switch::Light => world.has::<Light>(entity),
        Switch::Camera => world.has::<Camera>(entity),
        Switch::Audio => world.has::<AudioSource>(entity),
        Switch::AudioListener => world.has::<AudioListener>(entity),
        Switch::LodGroup => world.has::<LodGroup>(entity),
        Switch::Collider => world.has::<Collider>(entity),
        Switch::Character => world.has::<CharacterController>(entity),
        Switch::Collider2d => world.has::<Collider2D>(entity),
        Switch::Vehicle => world.has::<Vehicle>(entity),
        Switch::Wheel => world.has::<Wheel>(entity),
        Switch::PostVolume => world.has::<PostVolume>(entity),
        Switch::WindZone => world.has::<WindZone>(entity),
        Switch::Seasons => world.has::<Seasons>(entity),
        Switch::FoliageInteraction => world.has::<FoliageInteraction>(entity),
        Switch::Foliage => world.has::<FoliageSource>(entity),
        Switch::TrackMaker => world.has::<voxear_render::TrackMaker>(entity),
        Switch::ReflectionProbe => world.has::<ReflectionProbe>(entity),
        Switch::LightProbeGroup => world.has::<LightProbeGroup>(entity),
        Switch::WaterWake => world.has::<voxear_render::WaterWake>(entity),
    }
}

/// A light of `kind` as a scene makes one when it says nothing more about it.
pub fn default_light(kind: LightKind) -> Light {
    let name = match kind {
        LightKind::Directional => "directional",
        LightKind::Point => "point",
        LightKind::Spot => "spot",
        LightKind::Rectangle => "rectangle",
        LightKind::Disc => "disc",
        LightKind::Tube => "tube",
    };
    light_component(&toml::from_str(&format!("type = \"{name}\"")).expect("every light field has a default"))
}

/// A light as a scene describes it, without its cookie and profile, which
/// need their assets loaded (see [`light_with_assets`]).
pub(crate) fn light_component(data: &LightData) -> Light {
    let light = match *data {
        LightData::Directional { color, intensity, cookie_size, softness, shadow_tint, body, .. } => {
            let shadow_tint = Vec3::from(linear(shadow_tint));
            let body = match body {
                SkyBodyData::Sun => SkyBody::Sun,
                SkyBodyData::Moon => SkyBody::Moon,
            };
            Light {
                cookie_size,
                softness,
                shadow_tint,
                body,
                ..Light::directional(Vec3::from(linear(color)), intensity)
            }
        }
        LightData::Point { color, intensity, range, radius, .. } => {
            Light { radius, ..Light::point(Vec3::from(linear(color)), intensity, range) }
        }
        LightData::Spot { color, intensity, range, inner_angle, outer_angle, radius, .. } => {
            Light { radius, ..Light::spot(Vec3::from(linear(color)), intensity, range, inner_angle, outer_angle) }
        }
        LightData::Rectangle { color, intensity, range, width, height, .. } => {
            Light::rectangle(Vec3::from(linear(color)), intensity, range, width, height)
        }
        LightData::Disc { color, intensity, range, radius, .. } => {
            Light::disc(Vec3::from(linear(color)), intensity, range, radius)
        }
        LightData::Tube { color, intensity, range, length, radius, .. } => {
            Light::tube(Vec3::from(linear(color)), intensity, range, length, radius)
        }
    };
    Light {
        temperature: data.temperature(),
        shadows: data.shadows(),
        soft_shadows: data.soft_shadows(),
        far_glow: data.far_glow(),
        mode: data.mode().mode(),
        ..light
    }
}

/// A light with its cookie and IES profile loaded, as a scene names them.
pub(crate) fn light_with_assets(content: &mut Content, renderer: &mut Renderer, data: &LightData) -> Result<Light> {
    let mut light = light_component(data);
    let (cookie, profile) = data.assets();
    if let Some(cookie) = cookie {
        light.cookie = Some(content.cookie(renderer, &content.parse(cookie)?)?);
    }
    if let Some(profile) = profile {
        light.profile = Some(content.light_profile(renderer, &content.parse(profile)?)?);
    }
    Ok(light)
}

fn light_data(content: &Content, light: &Light) -> LightData {
    let color = round3(srgb(light.color.to_array()));
    let intensity = light.intensity;
    let temperature = light.temperature;
    let cookie = light.cookie.and_then(|texture| content.picture_guid(texture)).map(|guid| guid.to_string());
    let profile = light.profile.and_then(|texture| content.light_profile_guid(texture)).map(|guid| guid.to_string());
    let (shadows, soft_shadows, far_glow) = (light.shadows, light.soft_shadows, light.far_glow);
    let mode = LightModeData::of(light.mode);
    match light.kind {
        LightKind::Directional => LightData::Directional {
            color,
            intensity,
            temperature,
            cookie,
            cookie_size: light.cookie_size,
            softness: light.softness,
            shadow_tint: round3(srgb(light.shadow_tint.to_array())),
            body: match light.body {
                SkyBody::Sun => SkyBodyData::Sun,
                SkyBody::Moon => SkyBodyData::Moon,
            },
            mode,
        },
        LightKind::Point => LightData::Point {
            color,
            intensity,
            temperature,
            range: light.range,
            shadows,
            profile,
            radius: light.radius,
            soft_shadows,
            far_glow,
            mode,
        },
        LightKind::Spot => LightData::Spot {
            color,
            intensity,
            temperature,
            range: light.range,
            shadows,
            inner_angle: light.spot_inner_degrees,
            outer_angle: light.spot_outer_degrees,
            cookie,
            profile,
            mode,
            radius: light.radius,
            soft_shadows,
            far_glow,
        },
        LightKind::Rectangle => {
            let (width, height) = (light.width, light.height);
            LightData::Rectangle {
                color,
                intensity,
                temperature,
                range: light.range,
                shadows,
                width,
                height,
                soft_shadows,
                far_glow,
                mode,
            }
        }
        LightKind::Disc => {
            let radius = light.radius;
            LightData::Disc { color, intensity, temperature, range: light.range, shadows, radius, soft_shadows, far_glow, mode }
        }
        LightKind::Tube => {
            let (length, radius) = (light.length, light.radius);
            LightData::Tube { color, intensity, temperature, range: light.range, shadows, length, radius, soft_shadows, far_glow, mode }
        }
    }
}

/// An Obj's layer as a file has it: by number, as a save writes it, so
/// that renaming a layer keeps its Objs on it, or by the name the project
/// gives it, as one may write by hand: `layer = 7` or `layer = "Player"`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum LayerRef {
    Number(u8),
    Name(String),
}

impl LayerRef {
    /// The layer it names in the world's project; one it does not have is
    /// Default, with a warning.
    pub fn layer(&self, world: &World) -> Layer {
        let found = self.find(world);
        if let (None, Self::Name(name)) = (found, self) {
            tracing::warn!("there is no layer {name}; the Obj is on Default");
        }
        found.unwrap_or_default()
    }

    fn find(&self, world: &World) -> Option<Layer> {
        match self {
            Self::Number(number) => Some(Layer(*number % voxear_scene::LAYER_COUNT as u8)),
            Self::Name(name) => world.resource::<Layers>().and_then(|layers| layers.find(name)).map(Layer),
        }
    }

    /// An Obj's layer as a save writes it, by number and left out for
    /// Default, so that a prefab's file naming its layer and an instance
    /// on the same one compare alike.
    pub fn as_saved(layer: &Option<Self>, world: &World) -> Option<Self> {
        let layer = layer.as_ref().and_then(|layer| layer.find(world))?;
        (layer.0 != 0).then_some(Self::Number(layer.0))
    }
}

/// The material an Obj gets when its scene names none.
pub fn default_material() -> MaterialData {
    toml::from_str("").expect("every material field has a default")
}

/// Keeps saved files readable: `12.0`, not `12.000000953674316`.
fn round3(values: [f32; 3]) -> [f32; 3] {
    values.map(|v| {
        let rounded = (v * 10_000.0).round() / 10_000.0;
        if rounded == -0.0 { 0.0 } else { rounded }
    })
}

fn is_zero(v: &[f32; 3]) -> bool {
    *v == [0.0; 3]
}

fn is_one(v: &[f32; 3]) -> bool {
    *v == [1.0; 3]
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn yes() -> bool {
    true
}

fn is_true(v: &bool) -> bool {
    *v
}

fn is_one_f32(v: &f32) -> bool {
    *v == 1.0
}

fn is_zero_f32(v: &f32) -> bool {
    *v == 0.0
}

fn is_zero_f32x4(v: &[f32; 4]) -> bool {
    *v == [0.0; 4]
}

fn one_f32() -> f32 {
    1.0
}

fn white() -> [f32; 3] {
    [1.0; 3]
}

fn default_fov() -> f32 {
    60.0
}

fn default_near() -> f32 {
    Camera::default().near
}

fn is_default_near(near: &f32) -> bool {
    *near == default_near()
}

fn default_sun() -> f32 {
    3.0
}

fn default_lamp() -> f32 {
    10.0
}

fn default_range() -> f32 {
    10.0
}

fn default_inner() -> f32 {
    30.0
}

fn default_outer() -> f32 {
    45.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cameras_settings_are_written_only_where_they_differ_and_read_back() {
        let plain = toml::to_string(&CameraData::of(&Camera::default())).unwrap();
        assert_eq!(plain.trim(), "fov = 60.0", "a plain camera writes its field of view alone: {plain}");
        let camera = Camera {
            projection: voxear_render::Projection::Orthographic,
            size: 3.0,
            fov_axis: voxear_render::FovAxis::Horizontal,
            physical: Some(voxear_render::PhysicalLens { focal_length: 35.0, ..Default::default() }),
            far: Some(80.0),
            viewport: [0.5, 0.0, 0.5, 1.0],
            priority: 3,
            layers: 0b1011,
            target: voxear_render::CameraTarget::Picture { width: 256, height: 128 },
            background: voxear_render::Background::Color { color: [0.1, 0.2, 0.3] },
            finish: voxear_render::CameraFinish { post: false, hdr: false, ..Default::default() },
            clip_plane: Some([0.0, 1.0, 0.0, -2.0]),
            ..Camera::default()
        };
        let text = toml::to_string(&CameraData::of(&camera)).unwrap();
        let read: CameraData = toml::from_str(&text).unwrap();
        assert_eq!(read.camera(), camera, "{text}");
    }

    #[test]
    fn a_sky_names_its_picture_by_id_and_keeps_it_through_a_save() {
        let data: SkyData = toml::from_str(
            "zenith = [0.2, 0.4, 0.8]\nhorizon = [0.6, 0.7, 0.8]\nground = [0.2, 0.2, 0.2]\n\
             picture = \"5b0e2a7c41d94f3c8a1f0e6b2d9c7a13\"\npicture_turn = 45.0\n",
        )
        .unwrap();
        let sky = sky_from_data(&data);
        assert_eq!(sky.picture.map(|guid| guid.to_string()).as_deref(), Some("5b0e2a7c41d94f3c8a1f0e6b2d9c7a13"));
        assert_eq!(sky.picture_turn, 45.0);
        let written = toml::to_string(&sky_data(&sky)).unwrap();
        assert!(written.contains("picture = \"5b0e2a7c41d94f3c8a1f0e6b2d9c7a13\"") && written.contains("picture_turn = 45"), "{written}");
        let plain = toml::to_string(&sky_data(&Sky::default())).unwrap();
        assert!(!plain.contains("picture"), "a sky without one writes none: {plain}");
    }

    #[test]
    fn a_sky_is_a_gradient_unless_it_says_atmosphere() {
        let colours = "zenith = [0.5, 0.7, 0.9]\nhorizon = [0.8, 0.8, 0.9]\nground = [0.5, 0.5, 0.4]";
        let gradient: SkyData = toml::from_str(colours).unwrap();
        assert_eq!(gradient.mode, SkyModeData::Gradient);
        assert!(!toml::to_string(&gradient).unwrap().contains("mode"), "a gradient is not written out");
        let air: SkyData = toml::from_str(&format!("mode = \"atmosphere\"\n{colours}")).unwrap();
        assert_eq!(air.mode, SkyModeData::Atmosphere);
        assert_eq!(toml::from_str::<SkyData>(&toml::to_string(&air).unwrap()).unwrap(), air);
    }

    #[test]
    fn a_scene_that_names_lighting_is_lit_by_it_alone() {
        let file: crate::lighting::LightingFile =
            toml::from_str("look = \"golden_hour\"\n[sky]\nhaze = 2.5\n[post.bloom]\nintensity = 0.3").unwrap();
        let lit = file.resolve().unwrap();
        let mut engine = Engine::new();
        let own: toml::Table = toml::from_str("[bloom]\nscatter = 0.5").unwrap();
        let environment =
            Environment { lighting: Some(("Lighting/Dusk.lighting", &lit)), sky: None, post: Some(&own), own: None };
        apply_environment(&mut engine, environment).unwrap();
        assert_eq!(engine.world.resource::<Sky>().map(|sky| sky.haze), Some(2.5), "the lighting's sky");
        assert!(engine.world.resource::<SkyFromLook>().is_some(), "which a save leaves out");
        assert_eq!(engine.world.resource::<SunLook>().copied(), Some(lit.sun));
        let post = engine.world.resource::<PostProcess>().copied().unwrap();
        let golden = Look::of(LookName::GoldenHour).post;
        assert_eq!((post.bloom.intensity, post.bloom.scatter), (0.3, golden.bloom.scatter), "the lighting's alone");
        assert_eq!(engine.world.resource::<SceneLighting>().map(|l| l.0.as_str()), Some("Lighting/Dusk.lighting"));
        assert!(engine.world.resource::<PostTable>().is_none(), "the scene's own [post] waits until it names none");
    }

    #[test]
    fn a_scenes_own_sun_lamps_and_weather_light_it_as_lighting_settings_would() {
        let text = "format = 1\n[post]\nlook = \"storybook\"\n[sun]\nshadows = \"cascades\"\nshadow_distance = 60.0\n\
                    [lamps]\nshadows = \"atlas\"\n[weather]\nkind = \"rain\"\n";
        let scene = parse(text, "Own.scene").unwrap();
        let own = scene.own_sun();
        let mut engine = Engine::new();
        let environment = Environment { post: scene.post.as_ref(), own: Some(&own), ..Environment::default() };
        apply_environment(&mut engine, environment).unwrap();

        // The same as lighting settings that write them.
        let lit = own_lighting(scene.sky, scene.post.as_ref(), &own).unwrap().resolve().unwrap();
        let sun = engine.world.resource::<SunLook>().copied().unwrap();
        assert_eq!(sun, lit.sun, "the look's sun with the scene's own over it");
        assert_eq!(sun.sun_shadows, voxear_render::SunShadows::Cascades);
        assert_eq!((sun.shadow_distance, sun.lamp_shadows), (60.0, voxear_render::LampShadows::Atlas));
        assert_eq!(engine.world.resource::<voxear_render::weather::Weather>().copied(), Some(lit.weather.weather()));
        assert_eq!(engine.world.resource::<SceneSun>().map(|sun| &sun.0), Some(&own), "kept to save back");
        assert!(toml::to_string(&scene).unwrap().contains("[sun]"), "and written back as read");

        // Applied again, as the editor does after each change, it is the same, not laid over itself.
        apply_environment(&mut engine, environment).unwrap();
        assert_eq!(engine.world.resource::<SunLook>().copied(), Some(sun));

        // Lighting settings named are the scene's lighting whole, and its own sun waits until it names none.
        let named =
            Environment { lighting: Some(("builtin:golden_hour", &lit)), own: Some(&own), ..Environment::default() };
        apply_environment(&mut engine, named).unwrap();
        assert!(engine.world.resource::<SceneSun>().is_none());

        // A scene's own settings go to lighting settings and back unchanged; a [sky] writing only some is laid over.
        let mut written = own_lighting(None, scene.post.as_ref(), &own).unwrap();
        written.sky = Some(toml::from_str("haze = 2.5").unwrap());
        let (sky, post, back) = split_own_lighting(&written, None).unwrap();
        assert_eq!((post.as_ref(), &back), (scene.post.as_ref(), &own));
        let storybook = sky_data(&Look::of(LookName::Storybook).sky);
        assert_eq!(sky.map(|sky| (sky.haze, sky.zenith)), Some((2.5, storybook.zenith)), "over the look's sky");
        written.weather = Some(toml::from_str("kind = \"locusts\"").unwrap());
        assert!(split_own_lighting(&written, None).is_err(), "a scene is never given lighting it could not be lit by");
    }

    #[test]
    fn a_look_brings_its_sun_and_its_sky_where_the_scene_has_none() {
        let post = |text: &str| toml::from_str::<toml::Table>(text).unwrap();
        let apply = |engine: &mut Engine, sky: Option<SkyData>, text: Option<&str>| {
            let table = text.map(post);
            apply_environment(engine, Environment { lighting: None, sky, post: table.as_ref(), own: None })
        };
        let mut engine = Engine::new();
        apply(&mut engine, None, Some("look = \"storybook\"")).unwrap();
        let storybook = Look::of(LookName::Storybook);
        assert_eq!(engine.world.resource::<SunLook>().copied(), Some(storybook.sun));
        assert_eq!(engine.world.resource::<Sky>().map(|sky| sky.zenith), Some(storybook.sky.zenith));
        assert!(engine.world.resource::<SkyFromLook>().is_some(), "so a save leaves the sky out");

        apply(&mut engine, None, None).unwrap();
        assert!(engine.world.resource::<SunLook>().is_some(), "a scene without [post] keeps the look");

        let own: SkyData = toml::from_str("zenith = [0.1, 0.2, 0.3]\nhorizon = [0.5, 0.5, 0.5]\nground = [0.3, 0.3, 0.3]").unwrap();
        apply(&mut engine, Some(own), Some("look = \"soft_overcast\"")).unwrap();
        assert!(engine.world.resource::<SkyFromLook>().is_none(), "the scene's own sky wins and is saved");
        assert_eq!(engine.world.resource::<SunLook>().copied(), Some(Look::of(LookName::SoftOvercast).sun));

        apply(&mut engine, None, Some("look = \"storybook\"")).unwrap();
        apply(&mut engine, None, Some("[bloom]\nintensity = 0.1")).unwrap();
        assert!(engine.world.resource::<SunLook>().is_none(), "[post] without a look drops it");
        assert_eq!(engine.world.resource::<Sky>().map(|sky| sky.zenith), Some(Sky::default().zenith));
        assert!(apply(&mut engine, None, Some("look = \"gloomy\"")).is_err());
    }

    #[test]
    fn a_moon_and_the_skys_stars_read_and_write_back() {
        let moon: LightData = toml::from_str("type = \"directional\"\nintensity = 0.15\nbody = \"moon\"").unwrap();
        assert_eq!(light_component(&moon).body, SkyBody::Moon);
        assert!(toml::to_string(&moon).unwrap().contains("body = \"moon\""));
        let sun: LightData = toml::from_str("type = \"directional\"").unwrap();
        assert_eq!(light_component(&sun).body, SkyBody::Sun);
        assert!(!toml::to_string(&sun).unwrap().contains("body"), "the sun, as most are, is not written out");

        let colours = "zenith = [0.0, 0.0, 0.1]\nhorizon = [0.0, 0.0, 0.1]\nground = [0.0, 0.0, 0.0]";
        let plain: SkyData = toml::from_str(colours).unwrap();
        assert_eq!(plain.stars, 1.0);
        assert!(!toml::to_string(&plain).unwrap().contains("stars"));
        let dim: SkyData = toml::from_str(&format!("{colours}\nstars = 0.5")).unwrap();
        assert_eq!(toml::from_str::<SkyData>(&toml::to_string(&dim).unwrap()).unwrap().stars, 0.5);
    }

    #[test]
    fn seasons_read_and_write_back_with_each_seasons_look_and_leaves_on_materials() {
        let text = "id = 1\nname = \"Seasons\"\n[seasons]\ntime_of_year = 2.5\n[seasons.autumn]\ncolor_amount = 0.5";
        let obj: ObjData = toml::from_str(text).unwrap();
        let seasons = obj.seasons.expect("the seasons are read");
        assert_eq!((seasons.time_of_year, seasons.autumn.color_amount), (2.5, 0.5));
        assert_eq!(seasons.autumn.snow, Seasons::default().autumn.snow, "the rest of autumn as it starts");
        assert_eq!(toml::from_str::<ObjData>(&toml::to_string(&obj).unwrap()).unwrap().seasons, Some(seasons));
        let pine: MaterialData = toml::from_str("foliage = true\nleaves = \"stay\"").unwrap();
        assert_eq!(pine.leaves, voxear_render::Leaves::Stay);
        assert!(!toml::to_string(&MaterialData::default()).unwrap().contains("leaves"), "leaves that turn are not written");
    }

    #[test]
    fn an_ocean_reads_and_writes_back() {
        let obj: ObjData = toml::from_str("id = 1\nname = \"Sea\"\n[ocean]\nweather = \"stormy\"\nfoam = 0.8").unwrap();
        let ocean = obj.ocean.expect("the sea is read");
        assert_eq!((ocean.weather, ocean.foam), (voxear_render::Weather::Stormy, 0.8));
        assert_eq!(ocean.choppiness, Ocean::default().choppiness, "the rest as they start");
        assert_eq!(toml::from_str::<ObjData>(&toml::to_string(&obj).unwrap()).unwrap().ocean, Some(ocean));
        let obj: ObjData = toml::from_str("id = 2\n[pool]\nsize = [4.0, 8.0]\nliquid = \"lava\"\n[dry_area]\nshape = \"capsule\"").unwrap();
        assert_eq!(obj.pool.map(|p| (p.size, p.liquid)), Some(([4.0, 8.0], voxear_render::Liquid::Lava)));
        assert_eq!(obj.dry_area.as_ref().map(|d| d.shape), Some(voxear_render::DryShape::Capsule));
        let back: ObjData = toml::from_str(&toml::to_string(&obj).unwrap()).unwrap();
        assert_eq!((back.pool, back.dry_area), (obj.pool, obj.dry_area));
        let river = "id = 3\n[stream]\nspeed = 2.5\n[path]\npoints = [{ position = [0.0, 0.0, 0.0] }, { position = [0.0, -1.0, 8.0], width = 6.0 }]";
        let obj: ObjData = toml::from_str(river).unwrap();
        let path = obj.path.clone().expect("its path");
        assert_eq!((path.points.len(), path.points[0].width, path.points[1].width), (2, 4.0, 6.0), "a width left out as it starts");
        assert_eq!(obj.stream.map(|s| s.speed), Some(2.5));
        let back: ObjData = toml::from_str(&toml::to_string(&obj).unwrap()).unwrap();
        assert_eq!((back.path, back.stream), (obj.path, obj.stream));
        let raft: ObjData = toml::from_str("id = 4\n[buoyancy]\nsubmerged = 0.3").unwrap();
        assert_eq!(raft.buoyancy.map(|b| (b.submerged, b.drag)), Some((0.3, crate::water::Buoyancy::default().drag)));
    }

    #[test]
    fn a_lightmap_a_probe_group_and_a_lights_mode_read_and_write_back() {
        let text = "id = 1\n[lightmap]\nscale = 2.0\ncast = false\n[light_probe_group]\npoints = [[0.0, 1.0, 0.0]]\nfill = 3.0\n[light]\ntype = \"point\"\nmode = \"baked\"";
        let obj: ObjData = toml::from_str(text).unwrap();
        let lightmap = obj.lightmap.unwrap().component();
        assert_eq!((lightmap.scale, lightmap.cast, lightmap.receive), (2.0, false, true));
        let group = obj.light_probe_group.clone().unwrap().component();
        assert_eq!((group.points.len(), group.fill.map(|f| f.spacing)), (1, Some(3.0)));
        assert_eq!(light_component(obj.light.as_ref().unwrap()).mode, LightMode::Baked);
        let back: ObjData = toml::from_str(&toml::to_string(&obj).unwrap()).unwrap();
        assert_eq!((back.lightmap, back.light_probe_group, back.light), (obj.lightmap, obj.light_probe_group, obj.light));
        let plain = ObjData { lightmap: Some(LightmapData::of(&Lightmap::default())), ..ObjData::new(2, "Wall") };
        let written = toml::to_string(&plain).unwrap();
        assert!(written.contains("[lightmap]") && !written.contains("scale"), "{written}");
        let mixed: LightData = toml::from_str("type = \"point\"").unwrap();
        assert_eq!(light_component(&mixed).mode, LightMode::Mixed);
        assert!(!toml::to_string(&mixed).unwrap().contains("mode"), "a Mixed light writes no mode");
    }

    #[test]
    fn a_reflection_probe_reads_and_writes_back_its_defaults_left_out() {
        let text = "id = 1\nname = \"Hall\"\n[reflection_probe]\nupdate = \"live\"\ninterval = 0.5\nbox_projection = false\nimportance = 2\nresolution = 256\ncapture_offset = [0.0, -1.5, 0.0]";
        let obj: ObjData = toml::from_str(text).unwrap();
        let probe = obj.reflection_probe.expect("the probe is read").component();
        assert_eq!((probe.update, probe.interval, probe.box_projection, probe.importance), (ProbeUpdate::Live, 0.5, false, 2));
        assert_eq!((probe.resolution, probe.capture_offset), (ProbeResolution::Size256, voxear_core::math::Vec3::new(0.0, -1.5, 0.0)));
        let fresh = ReflectionProbe::default();
        assert_eq!((probe.blend_distance, probe.intensity), (fresh.blend_distance, fresh.intensity), "the rest as a new one has");
        let back: ObjData = toml::from_str(&toml::to_string(&obj).unwrap()).unwrap();
        assert_eq!(back.reflection_probe, obj.reflection_probe);
        assert_eq!(ReflectionProbeData::of(&probe).component(), probe);
        // One as it starts writes only its table, and reads back as it was.
        let plain = ObjData { reflection_probe: Some(ReflectionProbeData::of(&fresh)), ..ObjData::new(2, "Room") };
        let written = toml::to_string(&plain).unwrap();
        assert!(written.contains("[reflection_probe]") && !written.contains("update") && !written.contains("resolution"), "{written}");
        let back: ObjData = toml::from_str(&written).unwrap();
        assert_eq!(back.reflection_probe.map(|data| data.component()), Some(fresh));
    }

    #[test]
    fn a_mesh_dry_area_writes_its_mesh_as_a_renderer_does() {
        let obj: ObjData = toml::from_str("id = 3\n[dry_area]\nshape = \"mesh\"\nmesh = \"builtin:sphere\"").unwrap();
        let dry = obj.dry_area.clone().unwrap();
        assert_eq!((dry.shape, dry.mesh.as_deref()), (voxear_render::DryShape::Mesh, Some("builtin:sphere")));
        let back: ObjData = toml::from_str(&toml::to_string(&obj).unwrap()).unwrap();
        assert_eq!(back.dry_area, obj.dry_area);
        // Its own Mesh Renderer's mesh, written as none.
        let own: ObjData = toml::from_str("id = 4\n[dry_area]\nshape = \"mesh\"").unwrap();
        assert_eq!(own.dry_area.and_then(|d| d.mesh), None);
    }

    #[test]
    fn a_dry_area_s_bilge_is_written_only_when_it_has_one_and_switched_off_only_when_off() {
        let dry = |data: DryAreaData| ObjData { dry_area: Some(data), ..ObjData::new(5, "Hold") };
        let written = toml::to_string(&dry(DryAreaData::default())).unwrap();
        assert!(!written.contains("bilge"), "{written}");
        let flooded = dry(DryAreaData { bilge: 1.25, bilge_on: false, ..DryAreaData::default() });
        let written = toml::to_string(&flooded).unwrap();
        assert!(written.contains("bilge = 1.25") && written.contains("bilge_on = false"), "{written}");
        let back: ObjData = toml::from_str(&written).unwrap();
        assert_eq!(back.dry_area, flooded.dry_area);
        let on: ObjData = toml::from_str("id = 6\n[dry_area]\nbilge = 0.5").unwrap();
        assert!(on.dry_area.is_some_and(|area| area.bilge_on && area.bilge == 0.5), "on when left out");
    }

    #[test]
    fn a_particle_system_reads_and_writes_back() {
        let text = "id = 1\nname = \"Sparks\"\n[particles]\nrate = 40.0\nblend = \"additive\"\nshape = \"sphere\"";
        let obj: ObjData = toml::from_str(text).unwrap();
        let system = obj.particles.expect("the system is read");
        use voxear_render::{EmitShape, ParticleBlend};
        assert_eq!((system.rate, system.blend, system.shape), (40.0, ParticleBlend::Additive, EmitShape::Sphere));
        assert_eq!(system.lifetime, ParticleSystem::default().lifetime, "the rest as a new one has");
        assert_eq!(toml::from_str::<ObjData>(&toml::to_string(&obj).unwrap()).unwrap().particles, Some(system));
    }

    #[test]
    fn a_force_field_and_a_colliding_particle_system_read_and_write_back() {
        use voxear_render::{ForceField, ForceKind, ParticleCollision};
        let text = "id = 1\nname = \"Whirl\"\n[force_field]\nkind = \"vortex\"\nradius = 3.5";
        let obj: ObjData = toml::from_str(text).unwrap();
        let field = obj.force_field.expect("the field is read");
        assert_eq!(field, ForceField { kind: ForceKind::Vortex, radius: 3.5, ..ForceField::default() });
        assert_eq!(toml::from_str::<ObjData>(&toml::to_string(&obj).unwrap()).unwrap().force_field, Some(field));
        let sparks: ObjData = toml::from_str("id = 2\n[particles]\ncollision = \"depth\"\nforces = 0.5\nhit_events = true").unwrap();
        let system = sparks.particles.expect("the system is read");
        assert_eq!((system.collision, system.forces, system.bounce), (ParticleCollision::Depth, 0.5, 0.4));
        assert!(system.hit_events);
        let written = toml::to_string(&sparks).unwrap();
        assert!(written.contains("collision") && !written.contains("bounce"), "only what is not as new: {written}");
        // An effect and a texture are named as files name them, built in or by GUID.
        let fire: ObjData = toml::from_str("id = 4\n[particles]\neffect = \"builtin:fire\"").unwrap();
        let system = fire.particles.expect("the system is read");
        assert_eq!(system.effect, Some(voxear_render::EffectRef::Builtin(voxear_render::Starter::Fire)));
        assert!(toml::to_string(&fire).unwrap().contains("effect = \"builtin:fire\""));
        let guid = voxear_assets::AssetGuid::new_random();
        let text = format!("id = 5\n[particles]\ntexture = \"{guid}\"\ntiles = [4, 4]\nstretch = 0.05");
        let streaks: ObjData = toml::from_str(&text).unwrap();
        let system = streaks.particles.expect("the system is read");
        assert_eq!((system.texture, system.tiles), (voxear_render::ParticleTexture::Asset(guid), [4, 4]));
        assert_eq!(toml::from_str::<ObjData>(&toml::to_string(&streaks).unwrap()).unwrap().particles, Some(system));
        assert!(toml::from_str::<ObjData>("id = 6\n[particles]\neffect = \"builtin:nothing\"").is_err());
        // Trails and a mesh, the mesh named as a texture is.
        let text = format!("id = 7\n[particles]\ntrails = \"ribbon\"\ntrail_width = 0.25\nmesh = \"builtin:chunk\"");
        let rubble: ObjData = toml::from_str(&text).unwrap();
        let system = rubble.particles.expect("the system is read");
        use voxear_render::{BuiltinMesh, ParticleMesh, ParticleTrails};
        assert_eq!((system.trails, system.trail_width, system.trail_time), (ParticleTrails::Ribbon, 0.25, 0.5));
        assert_eq!(system.mesh, Some(ParticleMesh::Builtin(BuiltinMesh::Chunk)));
        let written = toml::to_string(&rubble).unwrap();
        assert!(written.contains("mesh = \"builtin:chunk\"") && !written.contains("trail_time"), "{written}");
        let model: ObjData = toml::from_str(&format!("id = 8\n[particles]\nmesh = \"{guid}\"")).unwrap();
        assert_eq!(model.particles.expect("the system is read").mesh, Some(ParticleMesh::Asset(guid)));
        // One written before there were any of these reads as it did, and writes none of them.
        let plain: ObjData = toml::from_str("id = 3\n[particles]\nrate = 5.0").unwrap();
        let written = toml::to_string(&plain).unwrap();
        assert!(!written.contains("collision") && !written.contains("forces") && !written.contains("wind"), "{written}");
        assert!(!written.contains("texture") && !written.contains("effect") && !written.contains("tiles"), "{written}");
        assert!(!written.contains("trail") && !written.contains("mesh"), "{written}");
    }

    #[test]
    fn a_wind_zone_reads_and_writes_back_and_foliage_moves_in_it_unless_told() {
        let obj: ObjData = toml::from_str("id = 1\nname = \"Wind\"\n[wind_zone]\nstrength = 2.0\ngusts = 0.0").unwrap();
        let wind = obj.wind_zone.expect("the zone is read");
        assert_eq!((wind.strength, wind.gusts, wind.turbulence), (2.0, 0.0, WindZone::default().turbulence));
        assert_eq!(toml::from_str::<ObjData>(&toml::to_string(&obj).unwrap()).unwrap().wind_zone, Some(wind));
        let runner: ObjData = toml::from_str("id = 2\nname = \"Runner\"\n[foliage_interaction]\nradius = 1.2").unwrap();
        let push = runner.foliage_interaction.expect("the interaction is read");
        assert_eq!((push.radius, push.strength), (1.2, 1.0));
        assert_eq!(toml::from_str::<ObjData>(&toml::to_string(&runner).unwrap()).unwrap().foliage_interaction, Some(push));

        let leaf: MaterialData = toml::from_str("foliage = true").unwrap();
        assert_eq!((leaf.wind_bend(), leaf.wind_flutter()), (1.0, 1.0), "foliage moves without setup");
        let still: MaterialData = toml::from_str("foliage = true\nwind_bend = 0.0\nwind_flutter = 0.0").unwrap();
        assert_eq!((still.wind_bend(), still.wind_flutter()), (0.0, 0.0));
        let trunk: MaterialData = toml::from_str("wind_bend = 1.0").unwrap();
        assert_eq!((trunk.wind_bend(), trunk.wind_flutter()), (1.0, 0.0), "a trunk bends with its leaves");
        assert!(!toml::to_string(&MaterialData::default()).unwrap().contains("wind"), "nothing written unset");
    }

    #[test]
    fn the_skys_haze_reads_and_writes_back_and_is_left_out_unset() {
        let colours = "zenith = [0.3, 0.5, 0.9]\nhorizon = [0.7, 0.8, 0.9]\nground = [0.4, 0.4, 0.4]";
        let plain: SkyData = toml::from_str(colours).unwrap();
        let written = toml::to_string(&plain).unwrap();
        assert!(!written.contains("haze") && !written.contains("sun_size"), "{written}");
        let hazy = "haze = 2.0\nhaze_tint = [1.0, 0.9, 0.8]\nhaze_glow = 0.9\ndistance_haze = 20.0\nsun_size = 1.0";
        let dusty: SkyData = toml::from_str(&format!("{colours}\n{hazy}")).unwrap();
        assert_eq!(toml::from_str::<SkyData>(&toml::to_string(&dusty).unwrap()).unwrap(), dusty);
        assert_eq!((dusty.haze, dusty.haze_glow, dusty.distance_haze, dusty.sun_size), (2.0, 0.9, 20.0, 1.0));
    }

    #[test]
    fn the_skys_clouds_read_and_write_back_and_are_left_out_unset() {
        let colours = "zenith = [0.3, 0.5, 0.9]\nhorizon = [0.7, 0.8, 0.9]\nground = [0.4, 0.4, 0.4]";
        let clear: SkyData = toml::from_str(colours).unwrap();
        assert!(sky_from_data(&clear).clouds.is_none(), "no clouds unless the sky says so");
        assert!(!toml::to_string(&clear).unwrap().contains("clouds"));
        // Only what is written changes: the rest are a new sky's.
        let cloudy: SkyData = toml::from_str(&format!("{colours}\n[clouds]\ncover = 0.6\nheight = 2000.0")).unwrap();
        let clouds = sky_from_data(&cloudy).clouds;
        let fresh = voxear_render::Clouds::default();
        assert_eq!((clouds.cover, clouds.height, clouds.size), (0.6, 2000.0, fresh.size));
        assert_eq!(toml::from_str::<SkyData>(&toml::to_string(&cloudy).unwrap()).unwrap(), cloudy);
        assert_eq!(sky_data(&sky_from_data(&cloudy)).clouds, cloudy.clouds);
        assert!(toml::from_str::<SkyData>(&format!("{colours}\n[clouds]\ncovr = 0.6")).is_err(), "a misspelt setting");
        // White unless written, and read back as written.
        assert_eq!(clouds.color, [1.0; 3]);
        let tinted = format!("{colours}\n[clouds]\ncover = 0.6\ncolor = [1.0, 0.8, 0.7]");
        let tinted: SkyData = toml::from_str(&tinted).unwrap();
        assert_eq!(sky_from_data(&tinted).clouds.color, [1.0, 0.8, 0.7]);
        assert!(toml::to_string(&tinted).unwrap().contains("color = [1.0, 0.8, 0.7]"));
    }

    #[test]
    fn a_lights_temperature_reads_and_writes_back_and_is_left_out_unset() {
        let candle: LightData = toml::from_str("type = \"point\"\ntemperature = 1900.0").unwrap();
        assert_eq!(light_component(&candle).temperature, Some(1900.0));
        assert_eq!(toml::from_str::<LightData>(&toml::to_string(&candle).unwrap()).unwrap(), candle);
        let plain: LightData = toml::from_str("type = \"spot\"").unwrap();
        assert_eq!(light_component(&plain).temperature, None);
        assert!(!toml::to_string(&plain).unwrap().contains("temperature"));
        let lit = Light { temperature: Some(1900.0), ..default_light(LightKind::Point) };
        let warm = lit.light_color();
        assert!(warm.x > warm.z * 3.0, "a candle lights orange: {warm}");
    }

    #[test]
    fn a_models_tint_reads_and_writes_back_and_white_is_left_out() {
        let tinted: ModelData =
            toml::from_str("model = \"Characters/Hair.boxmodel\"\ntint = [0.5, 0.25, 0.125]\n").unwrap();
        assert_eq!(tinted.tints()[0], [0.5, 0.25, 0.125]);
        assert_eq!(toml::from_str::<ModelData>(&toml::to_string(&tinted).unwrap()).unwrap(), tinted);
        let plain: ModelData = toml::from_str("model = \"Characters/Hair.boxmodel\"\n").unwrap();
        assert_eq!(plain.tint, [1.0; 3]);
        assert!(!toml::to_string(&plain).unwrap().contains("tint"));
        assert!(!toml::to_string(&plain).unwrap().contains("follow_parent"));

        let worn: ModelData =
            toml::from_str("model = \"Parts/Coat.boxmodel\"\ntint2 = [0.2, 0.3, 0.4]\nfollow_parent = true\n").unwrap();
        assert_eq!(worn.tints(), [[1.0; 3], [0.2, 0.3, 0.4], [1.0; 3]]);
        assert!(worn.follow_parent);
        assert_eq!(toml::from_str::<ModelData>(&toml::to_string(&worn).unwrap()).unwrap(), worn);
    }

    #[test]
    fn a_models_part_changes_read_and_write_back_and_go_when_they_change_nothing() {
        let text = "model = \"Models/Pair.gltf\"\n\n[[part]]\nnode = 1\nposition = [-3.0, 0.0, 0.0]\n\
                    material = \"Materials/Brass.material\"\n\n[[part]]\nnode = 0\napart = true\n";
        let mut data: ModelData = toml::from_str(text).unwrap();
        assert_eq!(data.part(1).and_then(|part| part.position), Some([-3.0, 0.0, 0.0]));
        assert!(data.part(0).is_some_and(|part| part.apart));
        assert_eq!(toml::from_str::<ModelData>(&toml::to_string(&data).unwrap()).unwrap(), data);
        let placed = (Vec3::new(1.0, 2.0, 3.0), Quat::IDENTITY, Vec3::ONE);
        assert_eq!(data.part(1).unwrap().transform(placed).0, Vec3::new(-3.0, 0.0, 0.0), "moved where it says");
        assert_eq!(data.part(1).unwrap().transform(placed).2, Vec3::ONE, "and the rest as the model has it");
        *data.part_mut(1) = PartData { node: 1, ..PartData::default() };
        data.part_mut(2);
        data.tidy_parts();
        assert_eq!(data.parts.len(), 1, "a part changed in nothing is left out: {data:?}");
    }

    #[test]
    fn a_lights_shadows_are_on_unless_turned_off_and_left_out_when_on() {
        for kind in ["point", "spot", "rectangle", "disc", "tube"] {
            let plain: LightData = toml::from_str(&format!("type = \"{kind}\"")).unwrap();
            assert!(light_component(&plain).shadows, "{kind} casts shadows unless told not to");
            assert!(!toml::to_string(&plain).unwrap().contains("shadows"));
            let none: LightData = toml::from_str(&format!("type = \"{kind}\"\nshadows = false")).unwrap();
            assert!(!light_component(&none).shadows, "{kind}");
            assert_eq!(toml::from_str::<LightData>(&toml::to_string(&none).unwrap()).unwrap(), none);
        }
        assert!(default_light(LightKind::Point).shadows, "a new light casts them too");
    }

    #[test]
    fn a_lights_soft_shadows_are_on_unless_turned_off_and_left_out_when_on() {
        for kind in ["point", "spot", "rectangle", "disc", "tube"] {
            let plain: LightData = toml::from_str(&format!("type = \"{kind}\"")).unwrap();
            assert!(light_component(&plain).soft_shadows, "{kind} softens its shadow unless told not to");
            assert!(!toml::to_string(&plain).unwrap().contains("soft_shadows"));
            let hard: LightData = toml::from_str(&format!("type = \"{kind}\"\nsoft_shadows = false")).unwrap();
            assert!(!light_component(&hard).soft_shadows, "{kind}");
            assert_eq!(toml::from_str::<LightData>(&toml::to_string(&hard).unwrap()).unwrap(), hard);
        }
    }

    #[test]
    fn a_light_glows_far_off_unless_turned_off_and_says_so_only_when_off() {
        for kind in ["point", "spot", "rectangle", "disc", "tube"] {
            let plain: LightData = toml::from_str(&format!("type = \"{kind}\"")).unwrap();
            assert!(light_component(&plain).far_glow, "{kind} glows far off unless told not to");
            assert!(!toml::to_string(&plain).unwrap().contains("far_glow"));
            let dark: LightData = toml::from_str(&format!("type = \"{kind}\"\nfar_glow = false")).unwrap();
            assert!(!light_component(&dark).far_glow, "{kind}");
            assert_eq!(toml::from_str::<LightData>(&toml::to_string(&dark).unwrap()).unwrap(), dark);
        }
    }

    #[test]
    fn a_point_or_spot_lights_radius_reads_and_writes_back_and_is_left_out_at_none() {
        for kind in ["point", "spot"] {
            let plain: LightData = toml::from_str(&format!("type = \"{kind}\"")).unwrap();
            assert_eq!(light_component(&plain).radius, 0.0, "{kind}: a point of light unless it says");
            assert!(!toml::to_string(&plain).unwrap().contains("radius"));
            let bulb: LightData = toml::from_str(&format!("type = \"{kind}\"\nradius = 0.05")).unwrap();
            assert_eq!(light_component(&bulb).radius, 0.05, "{kind}");
            assert_eq!(toml::from_str::<LightData>(&toml::to_string(&bulb).unwrap()).unwrap(), bulb);
        }
    }

    #[test]
    fn area_and_tube_lights_read_and_write_back() {
        for text in [
            "type = \"rectangle\"\nwidth = 2.0\nheight = 0.5",
            "type = \"disc\"\nradius = 0.3",
            "type = \"tube\"\nlength = 1.2\nradius = 0.02\nrange = 4.0",
        ] {
            let read: LightData = toml::from_str(text).unwrap();
            let light = light_component(&read);
            assert!(light.kind.has_shape(), "{text}");
            assert_eq!(toml::from_str::<LightData>(&toml::to_string(&read).unwrap()).unwrap(), read, "{text}");
        }
        let panel = default_light(LightKind::Rectangle);
        assert_eq!((panel.width, panel.height), (1.0, 1.0));
        assert_eq!(default_light(LightKind::Tube).radius, 0.05);
    }

    #[test]
    fn a_renderers_lod_settings_are_written_only_when_set() {
        let plain: RendererData = toml::from_str("mesh = \"builtin:sphere\"").unwrap();
        assert_eq!((plain.lod_bias, plain.forced_lod()), (0.0, None));
        assert_eq!(toml::to_string(&plain).unwrap().trim(), "mesh = \"builtin:sphere\"");

        let tuned: RendererData = toml::from_str("mesh = \"builtin:sphere\"\nlod_bias = 1.5\nforce_lod = 2").unwrap();
        assert_eq!((tuned.lod_bias, tuned.forced_lod()), (1.5, Some(2)));
        let back: RendererData = toml::from_str(&toml::to_string(&tuned).unwrap()).unwrap();
        assert_eq!(back, tuned);

        let unforced: RendererData = toml::from_str("mesh = \"builtin:sphere\"\nforce_lod = -1").unwrap();
        assert_eq!(unforced.forced_lod(), None, "-1, as an override writes it, picks by distance again");

        let ends: RendererData = toml::from_str("mesh = \"builtin:sphere\"\nlod_transitions = [0.5, 0.25]").unwrap();
        assert_eq!(ends.transitions(), Some([0.5, 0.25, 0.0, 0.0, 0.0]), "LODs not written end at nothing");
        assert_eq!(written_transitions(ends.transitions()), [0.5, 0.25], "and are left out again");
        assert_eq!(written_transitions(None), Vec::<f32>::new());
    }

    #[test]
    fn painted_plants_trunks_and_what_a_plant_cut_down_becomes_read_and_write_back() {
        let text = r#"
mesh = "builtin:cube"
plants = [[1.0, 0.0, 2.0, 90.0, 1.5], [3.0, 1.0, 4.0, 0.0, 1.0, 0.6, 0.0]]
cut = "Prefabs/Stump.prefab"
trunk = { radius = 0.3, height = 5.0 }
paint = { density = 25.0, spacing = 2.0 }
"#;
        let data: FoliageData = toml::from_str(text).expect("foliage");
        let grown = data.grown();
        assert_eq!(grown.plants.len(), 2);
        assert_eq!(grown.plants[1].lean, [0.6, 0.0], "the second leans");
        assert_eq!((grown.trunk.map(|t| t.height), grown.cut.as_deref()), (Some(5.0), Some("Prefabs/Stump.prefab")));
        assert_eq!((data.paint.density, data.paint.spacing, data.paint.lean), (25.0, 2.0, PaintData::default().lean));
        let again: FoliageData = toml::from_str(&toml::to_string(&data).unwrap()).unwrap();
        assert_eq!(again, data);
        // A plant solid all through, as a rock is, collides as a box, and is written back as one.
        let rocks: FoliageData = toml::from_str("mesh = \"builtin:cube\"\ntrunk = { box = [1.4, 0.7, 1.1] }").unwrap();
        assert_eq!(rocks.grown().trunk, Some(voxear_scene::Trunk::solid([1.4, 0.7, 1.1])));
        let written = toml::to_string(&rocks).unwrap();
        assert!(written.contains("box = [1.4"), "{written}");
        assert_eq!(toml::from_str::<FoliageData>(&written).unwrap(), rocks);
        assert!(!toml::to_string(&data).unwrap().contains("box"), "a trunk writes no box");
        // Written to a millimetre and a tenth of a degree, upright plants with five numbers.
        let plant = Plant { position: [1.23456, 0.0, -2.0], yaw: 1.0, scale: 1.0, lean: [0.0; 2] };
        assert_eq!(PlantRow::of(&plant), PlantRow::Upright([1.235, 0.0, -2.0, 57.3, 1.0]));
        assert!(!toml::to_string(&FoliageData { paint: PaintData::default(), ..data }).unwrap().contains("paint"));
    }

    #[test]
    fn where_a_foliage_grows_by_itself_reads_writes_back_small_and_names_its_blocks_by_number() {
        let text = r#"
mesh = "builtin:cube"
[grow]
on = ["Blocks/Grass.block", "Blocks/Moss.block", "Blocks/Lost.block"]
humidity = [0.5, 1.0]
spacing = 6.0
patches = 20.0
seed = 3
"#;
        let data: FoliageData = toml::from_str(text).expect("foliage");
        let grow = data.grow.clone().expect("where it grows");
        let (spacing, separation, chance) = (grow.spacing, grow.separation, grow.chance);
        assert_eq!((spacing, separation, chance), (6.0, GrowData::default().separation, GrowData::default().chance));
        assert!(grow.aligned && grow.temperature.is_none() && grow.height.is_none());
        let again: FoliageData = toml::from_str(&toml::to_string(&data).unwrap()).unwrap();
        assert_eq!(again, data);
        // What is as it starts is left out; a Foliage that grows nowhere says nothing of it.
        let plain = toml::to_string(&FoliageData { grow: Some(GrowData::default()), ..data.clone() }).unwrap();
        let left = ["on", "humidity", "temperature", "height", "patches", "seed", "aligned", "far_block"];
        for left_out in left.into_iter().chain(["near_plants", "near_blocks", "within"]) {
            assert!(!plain.contains(&format!("\n{left_out} =")), "{left_out} in {plain}");
        }
        assert!(!toml::to_string(&FoliageData { grow: None, ..data }).unwrap().contains("grow"));
        assert!(toml::from_str::<FoliageData>("mesh = \"builtin:cube\"\n[grow]\nspacng = 2.0\n").is_err());
        // In a world, each block it names is that world's number for it; one the world has not is no ground.
        let rule = grow.rule(|block| match block {
            "Blocks/Grass.block" => Some(1),
            "Blocks/Moss.block" => Some(7),
            _ => None,
        });
        assert_eq!(rule.on, [1, 7, voxear_terrain::blocks::chunk::AIR]);
        assert_eq!((rule.humidity, rule.patches, rule.seed, rule.spacing), (Some([0.5, 1.0]), 20.0, 3, 6.0));
        assert!(rule.near.is_none(), "it grows anywhere");
        // What its plants keep near to: blocks by the world's numbers, those it has not left out; the plants are
        // other Foliages' rules, for whoever has them to put in.
        let near = "mesh = \"builtin:cube\"\n[grow]\nnear_plants = [\"Plants/Tree.boxmodel\"]\n\
                    near_blocks = [\"Blocks/Moss.block\", \"Blocks/Lost.block\"]\nwithin = 4.5\n";
        let data: FoliageData = toml::from_str(near).expect("foliage");
        assert_eq!(toml::from_str::<FoliageData>(&toml::to_string(&data).unwrap()).unwrap(), data);
        let rule = data.grow.as_ref().unwrap().rule(|block| (block == "Blocks/Moss.block").then_some(7));
        let kept = rule.near.expect("what it keeps near to");
        assert_eq!((kept.within, kept.blocks, kept.plants.len()), (4.5, vec![7], 0));
        let only_plants = "mesh = \"builtin:cube\"\n[grow]\nnear_plants = [\"Plants/Tree.boxmodel\"]\n";
        let data: FoliageData = toml::from_str(only_plants).unwrap();
        let rule = data.grow.unwrap().rule(|_| None);
        assert_eq!(rule.near.map(|near| near.within), Some(USUAL_WITHIN), "near nothing until the plants are put in");
    }
}
