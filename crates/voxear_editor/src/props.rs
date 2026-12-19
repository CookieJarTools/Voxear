//! The components the Inspector shows below the Transform, and the values
//! in each that it edits. A component is a [`Part`]; each value in it is
//! named by a [`Prop`], read from the world as a [`Value`] and written
//! back. Script fields, and the values inside them, are props too (see
//! `fields`).

use voxear_assets::AssetKind;
use voxear_core::math::Vec3;
use voxear_ecs::{Entity, World};
use voxear_engine::reverb_probes::ReverbProbe;
use voxear_engine::first_person::FirstPersonView;
use voxear_engine::guns::mechanism::{GunPart, PartMotion, PartRole};
use voxear_engine::guns::{Gun, GunHolder, GunKind};

/// A Gun Part's roles as the Inspector names them, in its menu's order.
const PART_ROLES: [(PartRole, &str); 9] = [
    (PartRole::Bolt, "Bolt"),
    (PartRole::Slide, "Slide"),
    (PartRole::Toggle, "Toggle"),
    (PartRole::Pump, "Pump"),
    (PartRole::Magazine, "Magazine"),
    (PartRole::Clip, "Clip"),
    (PartRole::Cover, "Cover"),
    (PartRole::Barrel, "Barrel"),
    (PartRole::Case, "Case"),
];
use voxear_engine::modules::Module;
use voxear_engine::{
    EditBehaviours, Game, MaterialSource,
    animation::{BoneAttachment, CLIP_PART},
    audio::{AudioBus, AudioListener, AudioSource, SoundOcclusion, SoundSpace},
    physics::{
        Acoustic, Axes, CharacterController, Collider, ColliderShape, Joint, JointType, Rigidbody, Vehicle,
        VehicleKind, Wheel,
    },
    physics2d::{Collider2D, ColliderShape2D, Rigidbody2D},
    linear,
    prefab::Locks,
    scene_file::{FoliageData, FoliageSource, ModelData, ModelSource, ScatterData, default_light, default_material},
    script_types::ScriptTypes,
    srgb,
};
use voxear_render::{
    Camera, Foliage, FoliageInteraction, Impostors, Light, LightKind, LodGroup, LodLevel, LodMeasure, MAX_TRANSITIONS, MeshRenderer, Portal, PostVolume, ProbeResolution, ProbeUpdate, ReflectionProbe, Renderer,
    ModelRenderer, Ocean, Season, Seasons, SkyBody, VolumeShape, Weather, WindShape, WindSource, WindZone, DryArea, DryShape, Liquid, Pool, Stream,
    BuiltinMesh, BuiltinTexture, EffectRef, EmitShape, ForceField, ForceKind, ParticleBlend, ParticleMesh, DistortionShape, ParticleTexture, ParticleTrails, RibbonPicture, Starter, ParticleCollision, ParticleSpace, ParticleSystem,
};
use voxear_scene::{BehaviourSpec, Behaviours, Name, Parent, SceneComponents, Switch};
use voxear_terrain::generate::{CaveExit, CaveMode, CaveShape, RoomForm};

use crate::fields::{self, Pick, Step};

/// The meshes every project has, as the Mesh menu lists them first.
const BUILTIN_MESHES: [(&str, &str); 3] =
    [("Cube", "builtin:cube"), ("Sphere", "builtin:sphere"), ("Plane", "builtin:plane")];
/// A mesh Dry Area's Mesh menu's first choice: its Obj's own Mesh Renderer's.
const OWN_MESH: &str = "Mesh Renderer";
/// The materials every project has, as the Material menu lists them after
/// the default.
pub(crate) const BUILTIN_MATERIALS: [(&str, &str); 1] = [("Glass", "builtin:glass")];
/// How a light's colour is set: as it is, or as a filter over a colour
/// temperature, as Unity's Light Appearance.
const LIGHT_APPEARANCES: [&str; 2] = ["Colour", "Filter and Temperature"];
/// The temperature a light starts at when it turns to one: daylight's.
const DAYLIGHT_KELVIN: f32 = 6500.0;
const LIGHT_KINDS: [&str; 6] = ["Directional", "Point", "Spot", "Rectangle", "Disc", "Tube"];
/// The light kinds in `LIGHT_KINDS`'s order.
const LIGHT_KIND_ORDER: [LightKind; 6] =
    [LightKind::Directional, LightKind::Point, LightKind::Spot, LightKind::Rectangle, LightKind::Disc, LightKind::Tube];
const SOUND_SPACES: [&str; 2] = ["3D", "2D"];
const SKY_BODIES: [&str; 2] = ["Sun", "Moon"];
/// The sky bodies in `SKY_BODIES`'s order.
const SKY_BODY_ORDER: [SkyBody; 2] = [SkyBody::Sun, SkyBody::Moon];
/// A Cave Shape's forms, in `RoomForm::ALL`'s order, and its modes.
const CAVE_FORMS: [&str; 3] = ["Ball", "Half Ball", "Box"];
const CAVE_MODES: [&str; 2] = ["Carve", "Fill"];
const VOLUME_SHAPES: [&str; 3] = ["Global", "Box", "Sphere"];
/// The volume shapes in `VOLUME_SHAPES`'s order.
const VOLUME_SHAPE_ORDER: [VolumeShape; 3] = [VolumeShape::Global, VolumeShape::Box, VolumeShape::Sphere];
/// When a reflection probe is captured, in `PROBE_UPDATE_ORDER`'s order.
const PROBE_UPDATES: [&str; 2] = ["Once", "Live"];
const PROBE_UPDATE_ORDER: [ProbeUpdate; 2] = [ProbeUpdate::Once, ProbeUpdate::Live];
/// A reflection probe's resolutions, as `ProbeResolution::ALL` orders them.
const PROBE_RESOLUTIONS: [&str; 4] = ["64", "128", "256", "512"];
/// What of a light a lighting bake keeps, in `LightMode::ALL`'s order.
const LIGHT_MODES: [&str; 3] = ["Realtime", "Mixed", "Baked"];
const AUDIO_BUSES: [&str; 2] = ["Effects", "Music"];
const LOD_MEASURES: [&str; 2] = ["Screen size", "Distance"];

/// A component the Inspector shows as a section of its own.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Renderer,
    Light,
    Camera,
    Audio,
    Listener,
    LodGroup,
    Collider,
    Rigidbody,
    Character,
    Joint,
    Portal,
    Collider2D,
    Rigidbody2D,
    Vehicle,
    Wheel,
    PostVolume,
    /// A Reflection Probe: a box whose surfaces reflect what its middle sees.
    ReflectionProbe,
    /// A Reverb Probe: a box of probes baked for how long sound rings.
    ReverbProbe,
    /// A Lightmap: still for lighting, so a lighting bake gives it a lightmap.
    Lightmap,
    /// A Light Probe Group: probes a lighting bake bakes, which light Objs
    /// without a lightmap.
    LightProbeGroup,
    WindZone,
    /// A rope tied at the Obj, holding up what was built in an endless Voxel Volume.
    VoxelRope,
    ParticleSystem,
    /// A Force Field: what moves the particles round its Obj.
    ForceField,
    Smoke,
    Mist,
    /// A Voxel Volume: a box of small voxels drawn with no meshes.
    VoxelVolume,
    /// A UI Panel: a UI document shown on a rectangle in the world.
    UiPanel,
    /// A Screen UI: a UI document shown over the game's view.
    ScreenUi,
    /// A Localized Text: a string table key's text in an element of either.
    LocalizedText,
    /// A Map: the world of blocks as a minimap and a map on the screen.
    Map,
    /// A Map Marker: its Obj marked on every map.
    MapMarker,
    /// The level's clock and climate, a Heat Source, a Heat Zone and a Heat
    /// Body (see `heat_props`).
    Climate,
    /// The level's storms and its sea in rough weather (see `storm_props`).
    Storms,
    /// What finds its Obj's way and walks it (see `nav_props`).
    NavAgent,
    /// A box of the world given an area of ground (see `nav_props`).
    NavArea,
    /// A way joining two places walking does not (see `nav_props`).
    NavLink,
    /// Shapes the ground of a world of blocks under its Obj (see `fit_props`).
    GroundFit,
    /// Makes its Obj come and go with the ground under it (see `fit_props`).
    StreamsWithGround,
    /// A road laid on a world of blocks along its points (see `road_props`).
    Road,
    /// An area of a world of blocks paved with blocks (see `road_props`).
    AreaFill,
    /// A part of a world with tags, its world's own data for each tag, a way
    /// through it, and a place on one (see `world_props`).
    WorldArea,
    AreaDefaults,
    Route,
    RouteStop,
    /// How much ground a prefab takes up, its front and door (see `road_props`).
    Placement,
    /// Paints prefabs onto the ground under its Obj (see `road_props`).
    PrefabBrush,
    /// Its still collider walked on in a world of blocks (see `road_props`).
    Walkable,
    /// A box agents go round, cut out of the nav where it stands still (see `nav_props`).
    NavObstacle,
    /// A camera that keeps a group of Objs in view, and shakes (see `rig_props`).
    CameraRig,
    /// Bends the picture behind its Obj and splits its colours (see `distortion_props`).
    Distortion,
    /// A picture laid onto whatever stands in its Obj's box (see `decal_props`).
    Decal,
    /// A 2D component (see `two_d_props`).
    SpriteRenderer,
    SpriteAnimator,
    Grid,
    Tilemap,
    TilemapCollider2D,
    Light2D,
    ShadowCaster2D,
    PixelPerfectCamera,
    /// An Obj's own place in a crowd: its tier, or how much it matters (see `nav_props`).
    CrowdMember,
    HeatSource,
    HeatZone,
    HeatBody,
    NetObject,
    Animator,
    MobMotion,
    BlockMob,
    MotionMatcher,
    BoneAttachment,
    FirstPersonView,
    Gun,
    GunHolder,
    GunPart,
    Ocean,
    Pool,
    DryArea,
    /// One shape of a cave room, and where a tunnel may join one.
    CaveShape,
    CaveExit,
    /// A Path, and a Stream running along it.
    Path,
    Stream,
    /// Floats its Obj's Rigidbody on water.
    Buoyancy,
    Seasons,
    FoliageInteraction,
    Foliage,
    /// Ground from heights (the Terrain module).
    Terrain,
    BlockWorld,
    /// A Block World drawn smooth, as Add Component offers it: once added,
    /// an Obj's Block World is its part, smooth or not.
    VoxelTerrain,
    /// Leaves tracks in the ground where its Obj touches it.
    TrackMaker,
    /// How its Obj stirs the water it moves through.
    WaterWake,
    /// A Model Renderer: a whole model drawn by the Obj.
    Model,
    /// A script, by its full type name.
    Behaviour(String),
}

impl Part {
    /// The component as a prefab's locks name it: a behaviour by its type, or
    /// `renderer`, `light`, `camera`, `audio`, `audio_listener` or `lod_group`.
    pub fn lock_key(&self) -> String {
        match self {
            Part::Renderer => "renderer".into(),
            Part::Light => "light".into(),
            Part::Camera => "camera".into(),
            Part::Audio => "audio".into(),
            Part::Listener => "audio_listener".into(),
            Part::LodGroup => "lod_group".into(),
            Part::Collider => "collider".into(),
            Part::Rigidbody => "rigidbody".into(),
            Part::Character => "character".into(),
            Part::Joint => "joint".into(),
            Part::Portal => "portal".into(),
            Part::Collider2D => "collider2d".into(),
            Part::Rigidbody2D => "rigidbody2d".into(),
            Part::Vehicle => "vehicle".into(),
            Part::Wheel => "wheel".into(),
            Part::PostVolume => "post_volume".into(),
            Part::ReflectionProbe => "reflection_probe".into(),
            Part::ReverbProbe => "reverb_probe".into(),
            Part::Lightmap => "lightmap".into(),
            Part::LightProbeGroup => "light_probe_group".into(),
            Part::WindZone => "wind_zone".into(),
            Part::VoxelRope => "voxel_rope".into(),
            Part::ParticleSystem => "particles".into(),
            Part::ForceField => "force_field".into(),
            Part::Smoke => "smoke".into(),
            Part::Mist => "mist".into(),
            Part::VoxelVolume => "voxel_volume".into(),
            Part::UiPanel => "ui_panel".into(),
            Part::ScreenUi => "screen_ui".into(),
            Part::LocalizedText => "localized_text".into(),
            Part::Map => "map".into(),
            Part::MapMarker => "map_marker".into(),
            Part::Climate => "climate".into(),
            Part::Storms => "storms".into(),
            Part::NavAgent => "nav_agent".into(),
            Part::NavArea => "nav_area".into(),
            Part::NavLink => "nav_link".into(),
            Part::GroundFit => "ground_fit".into(),
            Part::StreamsWithGround => "streams_with_ground".into(),
            Part::Road => "road".into(),
            Part::AreaFill => "area_fill".into(),
            Part::WorldArea => "world_area".into(),
            Part::AreaDefaults => "area_defaults".into(),
            Part::Route => "route".into(),
            Part::RouteStop => "route_stop".into(),
            Part::Placement => "placement".into(),
            Part::PrefabBrush => "prefab_brush".into(),
            Part::Walkable => "walkable".into(),
            Part::NavObstacle => "nav_obstacle".into(),
            Part::CameraRig => "camera_rig".into(),
            Part::Distortion => "distortion".into(),
            Part::Decal => "decal".into(),
            Part::SpriteRenderer => "sprite_renderer".into(),
            Part::SpriteAnimator => "sprite_animator".into(),
            Part::Grid => "grid".into(),
            Part::Tilemap => "tilemap".into(),
            Part::TilemapCollider2D => "tilemap_collider2d".into(),
            Part::Light2D => "light2d".into(),
            Part::ShadowCaster2D => "shadow_caster2d".into(),
            Part::PixelPerfectCamera => "pixel_perfect_camera".into(),
            Part::CrowdMember => "crowd_member".into(),
            Part::HeatSource => "heat_source".into(),
            Part::HeatZone => "heat_zone".into(),
            Part::HeatBody => "heat_body".into(),
            Part::NetObject => "net".into(),
            Part::Animator => "animator".into(),
            Part::MobMotion => "mob_motion".into(),
            Part::BlockMob => "block_mob".into(),
            Part::MotionMatcher => "motion_matcher".into(),
            Part::BoneAttachment => "bone_attachment".into(),
            Part::FirstPersonView => "first_person".into(),
            Part::Gun => "gun".into(),
            Part::GunHolder => "gun_holder".into(),
            Part::GunPart => "gun_part".into(),
            Part::Ocean => "ocean".into(),
            Part::Pool => "pool".into(),
            Part::DryArea => "dry_area".into(),
            Part::CaveShape => "cave_shape".into(),
            Part::CaveExit => "cave_exit".into(),
            Part::Path => "path".into(),
            Part::Stream => "stream".into(),
            Part::Buoyancy => "buoyancy".into(),
            Part::Seasons => "seasons".into(),
            Part::FoliageInteraction => "foliage_interaction".into(),
            Part::Foliage => "foliage".into(),
            Part::Terrain => "terrain".into(),
            Part::BlockWorld | Part::VoxelTerrain => "block_world".into(),
            Part::TrackMaker => "track_maker".into(),
            Part::WaterWake => "water_wake".into(),
            Part::Model => "model".into(),
            Part::Behaviour(name) => name.clone(),
        }
    }

    /// The optional module it belongs to, if any: a project without that
    /// module is not offered it.
    pub fn module(&self) -> Option<Module> {
        match self {
            Part::NetObject => Some(Module::Networking),
            Part::Gun | Part::GunHolder | Part::GunPart => Some(Module::Guns),
            Part::Collider2D | Part::Rigidbody2D => Some(Module::Physics2D),
            Part::Seasons | Part::FoliageInteraction | Part::Foliage => Some(Module::Vegetation),
            Part::Ocean | Part::Pool | Part::DryArea | Part::Stream | Part::Buoyancy | Part::WaterWake => Some(Module::Water),
            Part::Terrain | Part::BlockWorld | Part::VoxelTerrain | Part::TrackMaker => Some(Module::Terrain),
            Part::CaveShape | Part::CaveExit => Some(Module::Terrain),
            _ => None,
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Part::Renderer => "Mesh Renderer",
            Part::Light => "Light",
            Part::Camera => "Camera",
            Part::Audio => "Audio Source",
            Part::Listener => "Audio Listener",
            Part::LodGroup => "LOD Group",
            Part::Collider => "Collider",
            Part::Rigidbody => "Rigidbody",
            Part::Character => "Character Controller",
            Part::Joint => "Joint",
            Part::Portal => "Portal",
            Part::Collider2D => "Collider 2D",
            Part::Rigidbody2D => "Rigidbody 2D",
            Part::Vehicle => "Vehicle",
            Part::Wheel => "Wheel",
            Part::PostVolume => "Post Volume",
            Part::ReflectionProbe => "Reflection Probe",
            Part::ReverbProbe => "Reverb Probe",
            Part::Lightmap => "Lightmap",
            Part::LightProbeGroup => "Light Probe Group",
            Part::WindZone => "Wind Zone",
            Part::VoxelRope => "Voxel Rope",
            Part::ParticleSystem => "Particle System",
            Part::ForceField => "Force Field",
            Part::Smoke => "Smoke",
            Part::Mist => "Mist",
            Part::VoxelVolume => "Voxel Volume",
            Part::UiPanel => "UI Panel",
            Part::ScreenUi => "Screen UI",
            Part::LocalizedText => "Localized Text",
            Part::Map => "Map",
            Part::MapMarker => "Map Marker",
            Part::Climate => "Climate",
            Part::Storms => "Storms",
            Part::NavAgent => "Nav Agent",
            Part::NavArea => "Nav Area",
            Part::NavLink => "Nav Link",
            Part::GroundFit => "Ground Fit",
            Part::StreamsWithGround => "Streams With Ground",
            Part::Road => "Road",
            Part::AreaFill => "Area Fill",
            Part::WorldArea => "World Area",
            Part::AreaDefaults => "Area Defaults",
            Part::Route => "Route",
            Part::RouteStop => "Route Stop",
            Part::Placement => "Placement",
            Part::PrefabBrush => "Prefab Brush",
            Part::Walkable => "Walkable",
            Part::NavObstacle => "Nav Obstacle",
            Part::CameraRig => "Camera Rig",
            Part::Distortion => "Distortion",
            Part::Decal => "Decal",
            Part::SpriteRenderer => "Sprite Renderer",
            Part::SpriteAnimator => "Sprite Animator",
            Part::Grid => "Grid",
            Part::Tilemap => "Tilemap",
            Part::TilemapCollider2D => "Tilemap Collider 2D",
            Part::Light2D => "2D Light",
            Part::ShadowCaster2D => "Shadow Caster 2D",
            Part::PixelPerfectCamera => "Pixel Perfect Camera",
            Part::CrowdMember => "Crowd Member",
            Part::HeatSource => "Heat Source",
            Part::HeatZone => "Heat Zone",
            Part::HeatBody => "Heat Body",
            Part::NetObject => "Net Object",
            Part::Animator => "Animator",
            Part::MobMotion => "Mob Motion",
            Part::BlockMob => "Block Mob",
            Part::MotionMatcher => "Motion Matcher",
            Part::BoneAttachment => "Bone Attachment",
            Part::FirstPersonView => "First-Person View",
            Part::Gun => "Gun",
            Part::GunHolder => "Gun Holder",
            Part::GunPart => "Gun Part",
            Part::Ocean => "Ocean",
            Part::Pool => "Pool",
            Part::DryArea => "Dry Area",
            Part::CaveShape => "Cave Shape",
            Part::CaveExit => "Cave Exit",
            Part::Path => "Path",
            Part::Stream => "Stream",
            Part::Buoyancy => "Buoyancy",
            Part::Seasons => "Seasons",
            Part::FoliageInteraction => "Foliage Interaction",
            Part::Foliage => "Foliage",
            Part::Terrain => "Terrain",
            Part::BlockWorld => "Block World",
            Part::VoxelTerrain => "Voxel Terrain",
            Part::TrackMaker => "Track Maker",
            Part::WaterWake => "Water Wake",
            Part::Model => "Model Renderer",
            Part::Behaviour(name) => name.rsplit('.').next().unwrap_or(name),
        }
    }

    /// What switches the component on and off, as its tick in the
    /// Inspector does; none for a component Unity gives no tick, such as a
    /// Rigidbody, for a script, which has its own, and for those that
    /// cannot be switched off yet.
    pub fn switch(&self) -> Option<Switch> {
        Some(match self {
            Part::Renderer => Switch::Renderer,
            Part::Light => Switch::Light,
            Part::Camera => Switch::Camera,
            Part::Audio => Switch::Audio,
            Part::Listener => Switch::AudioListener,
            Part::LodGroup => Switch::LodGroup,
            Part::Collider => Switch::Collider,
            Part::Character => Switch::Character,
            Part::Collider2D => Switch::Collider2d,
            Part::Vehicle => Switch::Vehicle,
            Part::Wheel => Switch::Wheel,
            Part::PostVolume => Switch::PostVolume,
            Part::ReflectionProbe => Switch::ReflectionProbe,
            Part::LightProbeGroup => Switch::LightProbeGroup,
            Part::WindZone => Switch::WindZone,
            Part::Seasons => Switch::Seasons,
            Part::FoliageInteraction => Switch::FoliageInteraction,
            Part::TrackMaker => Switch::TrackMaker,
            Part::WaterWake => Switch::WaterWake,
            Part::Foliage => Switch::Foliage,
            Part::Model => Switch::Model,
            _ => return None,
        })
    }

    pub fn icon(&self) -> &'static str {
        match self {
            Part::Renderer => "cube",
            Part::Light => "light",
            Part::Camera => "camera",
            Part::Audio | Part::Listener => "audio",
            Part::LodGroup => "lod",
            Part::Collider => "box",
            Part::Rigidbody => "move",
            Part::Character => "obj",
            Part::Joint => "pivot",
            Part::Portal => "box",
            Part::Collider2D => "box",
            Part::Rigidbody2D => "move",
            Part::Vehicle => "move",
            Part::Wheel => "rotate",
            Part::PostVolume => "panels",
            Part::ReflectionProbe => "globe",
            Part::ReverbProbe => "audio",
            Part::Lightmap => "light",
            Part::LightProbeGroup => "globe",
            Part::WindZone => "move",
            Part::VoxelRope => "link",
            Part::ParticleSystem => "particles",
            Part::ForceField => "move",
            Part::Smoke => "particles",
            Part::Mist => "particles",
            Part::VoxelVolume => "cube",
            Part::UiPanel | Part::ScreenUi => "panels",
            Part::LocalizedText => "globe",
            Part::Map => "globe",
            Part::MapMarker => "map-pin",
            Part::Climate => "globe",
            Part::Storms => "cloud-lightning",
            Part::NavAgent => "map-arrow",
            Part::NavArea => "map-pin",
            Part::NavLink => "map-arrow",
            Part::GroundFit => "box",
            Part::StreamsWithGround => "map-arrow",
            Part::Road => "map-town",
            Part::AreaFill => "grid",
            Part::WorldArea => "map",
            Part::AreaDefaults => "map",
            Part::Route => "route",
            Part::RouteStop => "map-pin",
            Part::Placement => "map-pin",
            Part::PrefabBrush => "sprout",
            Part::Walkable => "map-player",
            Part::NavObstacle => "box",
            Part::CameraRig => "camera",
            Part::Distortion => "particles",
            Part::Decal => "box",
            Part::SpriteRenderer => "texture",
            Part::SpriteAnimator => "play",
            Part::Grid => "grid",
            Part::Tilemap => "grid",
            Part::TilemapCollider2D => "box",
            Part::Light2D => "bulb",
            Part::ShadowCaster2D => "cover",
            Part::PixelPerfectCamera => "camera",
            Part::CrowdMember => "map-player",
            Part::HeatSource | Part::HeatBody => "sun",
            Part::HeatZone => "box",
            Part::NetObject => "globe",
            Part::Animator => "play",
            Part::MobMotion => "play",
            Part::BlockMob => "blocks",
            Part::MotionMatcher => "play",
            Part::BoneAttachment => "play",
            Part::FirstPersonView => "camera",
            Part::Gun | Part::GunHolder | Part::GunPart => "crosshair",
            Part::Ocean => "globe",
            Part::Pool => "globe",
            Part::DryArea => "box",
            Part::CaveShape => "box",
            Part::CaveExit => "move",
            Part::Path => "move",
            Part::Stream => "globe",
            Part::Buoyancy => "move",
            Part::Seasons => "globe",
            Part::FoliageInteraction => "move",
            Part::Foliage => "cube",
            Part::Terrain => "mountain",
            Part::BlockWorld => "blocks",
            Part::VoxelTerrain => "mountain",
            Part::TrackMaker => "move",
            Part::WaterWake => "drop",
            Part::Model => "box",
            Part::Behaviour(_) => "code",
        }
    }
}

/// The Animation Graph an Animator names, once the game has read it.
fn animator_graph(world: &World, reference: &str) -> Option<std::sync::Arc<voxear_engine::animation::AnimationGraph>> {
    world.resource::<voxear_engine::animation::Clips>()?.graph(reference).cloned()
}

/// One value in a component.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Prop {
    Mesh,
    Material,
    /// How soon a Mesh Renderer switches to simpler LODs.
    LodBias,
    /// The four numbers a Mesh Renderer gives its material's custom shader.
    Custom,
    LightKind,
    /// Whether a light's colour is its own, or a filter over a temperature.
    LightAppearance,
    LightColor,
    LightTemperature,
    Intensity,
    Range,
    SpotInner,
    SpotOuter,
    LightWidth,
    LightHeight,
    LightRadius,
    LightLength,
    LightCookie,
    LightCookieSize,
    LightProfile,
    /// Whether a local light casts shadows.
    LightShadows,
    /// Whether a shaped light's shadow softens as wide as it is.
    LightSoftShadows,
    LightFarGlow,
    LightSoftness,
    LightShadowTint,
    LightBody,
    VolumeShape,
    VolumeBlend,
    VolumeWeight,
    VolumePriority,
    /// From a Voxel Rope's Obj to the point of what was built it holds, in metres.
    VoxelRopeHangs,
    /// How long a Voxel Rope is: 0 for as far as to the point it holds.
    VoxelRopeLength,
    /// How hard a Voxel Rope may be pulled before it snaps, in newtons: 0 for never.
    VoxelRopeStrength,
    WindStrength,
    WindGusts,
    WindGustSize,
    WindGustSpeed,
    WindTurbulence,
    /// A Wind Zone's shape, and a Sphere's width or a Box's size, and how far
    /// out it fades.
    WindShape,
    WindSize,
    WindWidth,
    WindFalloff,
    /// A Particle System's round, its stream and burst; each particle's life,
    /// speed and size; its colours, as it starts and as it dies, how it
    /// blends and is lit; where it starts from; what pulls and turns it.
    ParticleDuration,
    ParticleLooping,
    ParticleRate,
    ParticleBurst,
    ParticleEmitRoom,
    ParticleOffScreen,
    ParticleLodDistance,
    ParticleMaxDistance,
    ParticleLifetime,
    ParticleSpeed,
    ParticleSize,
    ParticleSizeEnd,
    ParticleColor,
    ParticleOpacity,
    ParticleColorEnd,
    ParticleOpacityEnd,
    ParticleIntensity,
    ParticleBlend,
    ParticleLit,
    ParticleSoftness,
    ParticleShape,
    ParticleRadius,
    ParticleAngle,
    ParticleBoxSize,
    ParticleGravity,
    ParticleDrag,
    ParticleSpin,
    ParticleSeed,
    ParticleSizeCurve,
    ParticleOpacityCurve,
    ParticleSpeedCurve,
    ParticleColorGradient,
    /// What its particles move in, how the wind and swirls in the air take
    /// them, and which settings make it a simulated system, if any.
    ParticleSpace,
    ParticleWind,
    ParticleTurbulence,
    ParticleTurbulenceSize,
    /// What its particles meet, how they bounce and slide off it and what
    /// life it costs them; and how much forces move them.
    ParticleCollision,
    ParticleBounce,
    ParticleFriction,
    ParticleLifeLost,
    ParticleForces,
    ParticleSimulated,
    /// The effect it plays in place of its own settings; and for its own,
    /// what each particle is drawn with, how many pictures that holds and
    /// whether each plays through them, how far it stretches along its way,
    /// and how long it waits to start.
    ParticleEffect,
    ParticleTexture,
    ParticleTiles,
    ParticleAnimate,
    /// Playing through its pictures, each moved along its motion vectors:
    /// whether, a project's picture's map of them, and how far.
    ParticleMotionVectors,
    ParticleMotionMap,
    ParticleMotionStrength,
    ParticleStretch,
    ParticleDelay,
    /// A picture's second map for being lit from six sides; and the light
    /// the system casts, and how far.
    ParticleLightMap,
    ParticleLight,
    ParticleSixWay,
    ParticleEmission,
    ParticleEmissionRamp,
    ParticleLightRange,
    /// A mesh each particle is drawn as in place of a picture; and the
    /// trails they leave, how long a tail is and how wide.
    ParticleMesh,
    /// Drawn as a mesh: whether it casts the sun's shadows, and how soon a
    /// far one takes a coarser LOD.
    ParticleCastShadows,
    ParticleMeshLodBias,
    /// Flat Alpha particles blended in any order rather than sorted.
    ParticleAnyOrder,
    /// Drawn flat: how dark a shadow its particles cast in the sun.
    ParticleShadowDensity,
    ParticleTrails,
    ParticleTrailTime,
    ParticleTrailWidth,
    ParticleRibbonPicture,
    /// Whether scripts hear of its particles' strikes.
    ParticleHitEvents,
    ParticleSheltered,
    ParticleUpright,
    ParticleFogVolume,
    /// A distorting system's shape, how far it bends the picture, how far its colours part and how wide a ring is.
    ParticleDistortionShape,
    ParticleDistortionStrength,
    ParticleDistortionSplit,
    ParticleDistortionWidth,
    /// A VoxShade particle graph that moves and draws its particles.
    ParticleGraph,
    /// A Force Field's kind, how hard it moves particles and how far it reaches.
    ForceKind,
    ForceStrength,
    ForceRadius,
    /// A Smoke's size and cells, how thick it is and its colour, how soft,
    /// wispy, billowy and self-shadowed it looks, how long it spreads, lasts
    /// and fades, and which swirls.
    SmokeSize,
    SmokeCell,
    SmokeDensity,
    SmokeColor,
    SmokeSoftness,
    SmokeWisps,
    SmokeBillows,
    SmokeWind,
    SmokeSelfShadow,
    SmokeSpread,
    SmokeLasts,
    SmokeFade,
    SmokeSeed,
    SmokePlayOnStart,
    /// A Voxel Volume's size and voxels, its own ground, and what is stamped
    /// into it.
    VoxelSize,
    VoxelsPerMetre,
    VoxelEndless,
    VoxelReach,
    VoxelDistance,
    /// How many times as far each of an endless volume's rings reaches.
    VoxelRingSize,
    VoxelHorizon,
    /// An endless volume's world generator, how high its ground is at the
    /// volume's floor, and where the volume's corner lies in its world.
    VoxelGenerator,
    VoxelGeneratorFloor,
    VoxelGeneratorAt,
    /// Whether an endless volume has its generator's sea.
    VoxelSea,
    /// How an endless volume's rivers and lakes are drawn: smooth, or as voxels.
    VoxelWater,
    /// What an endless volume's felled trees become at rest: bodies, or stamped back into it.
    VoxelFelled,
    /// How many seconds an endless volume's cut grass takes to grow back: none for never.
    VoxelRegrow,
    /// Whether an endless volume has rocks hanging over its ground, and how
    /// they hang: how far apart their places are, how many have one, how
    /// large and how high they are, how far they drift and how fast they
    /// turn, how much they glow, the most drawn and their seed.
    VoxelRocks,
    VoxelRockSpacing,
    VoxelRockHowOften,
    VoxelRockSize,
    VoxelRockHeight,
    VoxelRockDrift,
    VoxelRockTurn,
    VoxelRockEmbers,
    VoxelMostRocks,
    VoxelRockSeed,
    /// What holds up what is built in an endless volume: earth and the ground, the ground alone, or everything.
    VoxelAnchor,
    /// How an endless volume finds where what is built gives way: off, load paths, or solved.
    VoxelStrain,
    /// What an endless volume's printed voxels are made of.
    VoxelBuilt,
    /// The most pieces of what was built falling at once in an endless volume.
    VoxelMostPieces,
    /// Whether an endless volume's felled and fallen pieces are held to the
    /// XY plane, as a 2.5D game's play plane.
    VoxelPiecesInPlane,
    /// Whether bodies hitting what was built in an endless volume dent and
    /// break it, from how much moving energy, and how hard it is to break.
    VoxelImpacts,
    VoxelCrushFrom,
    VoxelImpactStrength,
    /// Whether debris flies where what was built in an endless volume
    /// breaks, how much, the most at once, and how long each lasts.
    VoxelDebris,
    VoxelDebrisAmount,
    VoxelMostDebris,
    VoxelDebrisLasts,
    VoxelGround,
    VoxelGroundHeight,
    VoxelHills,
    VoxelHillSpacing,
    VoxelGrass,
    VoxelGrassHeight,
    VoxelFlowers,
    VoxelSeed,
    VoxelStamps,
    /// An endless volume's kinds of tree: each one's plant, picking none
    /// taking it away, and how many to a hectare; and a plant to add.
    VoxelTreePlant(usize),
    VoxelTreesPerHectare(usize),
    VoxelTreeAdd,
    /// A row of an endless volume's brush in the Scene view.
    VoxelBrush(crate::voxel_brush::VoxelBrushField),
    /// A row of an endless volume's trees' areas, its cover or its mobs.
    VoxelGrowth(crate::voxel_growth_props::GrowthField),
    /// A Mist's trail: whether it is left now, how wide and thick it is, its
    /// colour, how long it lingers, and which swirls.
    /// When a Reflection Probe is captured: once, or live.
    ProbeUpdate,
    ProbeInterval,
    ProbeBlend,
    ProbeBoxProjection,
    ProbeIntensity,
    ProbeImportance,
    /// A Reverb Probe's box and how far apart its probes are.
    ReverbSize,
    ReverbSpacing,
    /// How much of an Audio Source the room rings with.
    ReverbSend,
    ProbeResolution,
    ProbeCaptureOffset,
    /// What of a light a lighting bake keeps.
    LightMode,
    /// A Lightmap's scale of the level's texels a metre, and whether it
    /// shades and bounces light in the bake and takes a lightmap.
    LightmapScale,
    LightmapCast,
    LightmapReceive,
    /// A Light Probe Group's grid filling its box, how far apart, and how
    /// many probes it places.
    ProbeGroupFill,
    ProbeGroupSpacing,
    ProbeGroupCount,
    MistEmitting,
    MistWidth,
    MistDensity,
    MistColor,
    MistLinger,
    MistSeed,
    /// A UI Panel's document, its size in metres, how many of its UI's
    /// pixels a metre holds, and whether it faces the camera and the
    /// pointer works it.
    UiPanelDocument,
    UiPanelSize,
    UiPanelPixels,
    UiPanelFaceCamera,
    UiPanelTwoSided,
    UiPanelClickable,
    ScreenUiDocument,
    ScreenUiOrder,
    /// A Localized Text's key, the element it shows in, and a value its
    /// key's text names, by name.
    LocalizedKey,
    LocalizedElement,
    LocalizedValue(String),
    MapMinimap,
    MapCorner,
    MapSize,
    MapZoom,
    MapTurns,
    MapRound,
    MapTilt,
    MapOpenZoom,
    MapOpenAction,
    MapShows,
    MapOpenSize,
    MapOpenTilt,
    MapPointer,
    MarkerIcon,
    MarkerLabel,
    MarkerColor,
    MarkerShows,
    MarkerEdge,
    /// A Net Object's priority and range.
    NetPriority,
    NetRange,
    /// An Animator's clip, how fast and whether it loops, how long a change
    /// of clip blends, and whether its root moves the Obj.
    AnimatorClip,
    AnimatorSpeed,
    AnimatorLooping,
    AnimatorBlend,
    AnimatorRootMotion,
    /// An Animator's Animation Graph, and a parameter of it by its name.
    AnimatorGraph,
    AnimatorParameter(String),
    /// A Mob Motion's amounts: how far legs and arms swing, how long a step is, how much the body bobs and
    /// breathes, how the head looks, and how much tails trail.
    MobLegSwing,
    MobArmSwing,
    MobStride,
    MobBounce,
    MobIdle,
    MobLookSpeed,
    MobLookLimit,
    MobLag,
    /// A Block Mob's walking speed, how fast it turns, whether it swims, and how far it wanders by itself.
    BlockMobSpeed,
    BlockMobTurnSpeed,
    BlockMobSwims,
    BlockMobOpensDoors,
    BlockMobClimbs,
    BlockMobWander,
    /// A Motion Matcher's settings: the clip it stands with and below what
    /// speed, how often it searches, how its clips fade and pace, and how
    /// its body turns.
    MatcherMotionSet,
    MatcherIdleSpeed,
    MatcherSearchEvery,
    MatcherBlend,
    MatcherTurnRate,
    MatcherTurnToMovement,
    MatcherLegTurn,
    MatcherMatchSpeed,
    MatcherRootMotion,
    MatcherFootLocking,
    MatcherDebug,
    MatcherSearchOn,
    /// A Bone Attachment's bone, where it sits from it, whether it turns
    /// with it, and whether it hides it.
    AttachBone,
    AttachOffset,
    AttachTurn,
    AttachHide,
    /// A First-Person View's mouse look and how quick it is, how far it
    /// tilts, how much bob reaches the camera, where the eyes are, and
    /// whether it turns the Obj, leans the body and hides the head.
    ViewMouseLook,
    ViewSensitivity,
    ViewPitchLimits,
    ViewBob,
    ViewEyes,
    ViewTurnObj,
    ViewLean,
    ViewTwist,
    ViewHideHead,
    /// A Gun's kind, weight, length, rate of fire and kick; its grip and
    /// support sockets, sights and muzzle.
    GunKind,
    GunHandling,
    GunMass,
    GunLength,
    GunFireRate,
    GunRecoil,
    GunGripAt,
    GunGripTurn,
    GunSupportAt,
    GunSupportTurn,
    GunRearSight,
    GunFrontSight,
    GunEyeRelief,
    GunAimFov,
    GunMuzzle,
    GunButt,
    /// A Gun Holder's hip hold, how long aiming takes, how much it sways,
    /// bobs and breathes, and whether it pulls back from walls.
    HolderHip,
    HolderHipTurn,
    HolderShoulder,
    HolderAimTime,
    HolderSway,
    HolderBob,
    HolderBreathing,
    HolderWallCheck,
    HolderBaseOnly,
    /// A Gun Part's role, the bone of the gun's model it is, if any, how it
    /// moves (sliding or turning, along or about an axis, by how much,
    /// through what), where a hand takes it, and the pull back after a turn
    /// that a turn-bolt has.
    PartRole,
    PartBone,
    PartMotion,
    PartAxis,
    PartAmount,
    PartPivot,
    PartHandle,
    PartThenPull,
    /// An Ocean's weather, and for Custom weather its swell and wind; its
    /// crests, colours and foam.
    OceanWeather,
    /// Where an Ocean's wind comes from, and how long its waves take to follow it.
    OceanWindSource,
    OceanTransition,
    OceanSwellWind,
    OceanSwellFetch,
    OceanWind,
    OceanFetch,
    OceanChoppiness,
    OceanWaveScale,
    OceanDeep,
    OceanScatter,
    OceanFoam,
    OceanSpray,
    OceanClarity,
    OceanMurk,
    /// An Ocean's costlier looks, each turned on or off.
    OceanShores,
    OceanFoamTrails,
    OceanFoam3d,
    OceanLightBending,
    OceanLightShafts,
    OceanWetLens,
    OceanFineRipples,
    OceanSpecks,
    OceanWetEdges,
    /// A Pool's footprint and liquid, its waves, and its water's colours.
    PoolSize,
    PoolDepth,
    PoolLiquid,
    PoolWaves,
    PoolDeep,
    PoolScatter,
    PoolClarity,
    PoolMurk,
    /// Lava's: how long it takes to crust over, and how brightly it glows.
    PoolCooling,
    PoolGlow,
    /// A Path's points, edited in the Scene view, and whether it loops.
    PathPoints,
    PathClosed,
    /// A Stream's liquid, depth and speed, where it breaks into rapids, and
    /// its water's colours.
    StreamLiquid,
    StreamDepth,
    StreamSpeed,
    StreamRapids,
    StreamDeep,
    StreamScatter,
    StreamClarity,
    StreamMurk,
    StreamCooling,
    StreamGlow,
    /// How much of a floating Obj sits under still water, and how quickly
    /// the water slows it.
    BuoyancySubmerged,
    BuoyancyDrag,
    BuoyancyAngularDrag,
    /// A Dry Area's shape, and its size as that shape has it.
    DryShape,
    DrySize,
    DryWidth,
    DryHeight,
    /// A mesh Dry Area's mesh, or its Obj's Mesh Renderer's.
    DryMesh,
    /// How deep the water in a Dry Area stands, and whether it is there.
    DryBilge,
    DryBilgeOn,
    /// A Cave Shape's form, whether it carves or fills, its size, how likely a room has it, and how far in
    /// its walls' roughness may come.
    CaveForm,
    CaveMode,
    CaveSize,
    CaveChance,
    CaveMargin,
    /// A Seasons' time of year, and the season it is nearest, which the
    /// rows of a season's look below it are for.
    TimeOfYear,
    Season,
    SeasonColor(Season),
    SeasonColorAmount(Season),
    SeasonSnow(Season),
    SeasonVariation,
    SeasonPatchSize,
    Dryness,
    DryColor,
    Wetness,
    GroundCover,
    PushRadius,
    PushStrength,
    /// A Track Maker's: how wide its track is and how deep it presses.
    TrackWidth,
    TrackDepth,
    /// A Water Wake's: how wide it is (0 for as its body), how hard it stirs
    /// the water and how much foam it leaves.
    WakeSize,
    WakeStrength,
    WakeFoam,
    FoliageDraw,
    /// A Foliage's colours, which its plants are tinted between, and how
    /// wide the patches are.
    FoliageHealthy,
    FoliageDry,
    FoliageSpread,
    /// A Model Renderer's model, the colour it is tinted, its LOD bias, and
    /// how many parts it draws.
    ModelAsset,
    ModelTint,
    ModelTint2,
    ModelTint3,
    ModelFollow,
    /// Whether the level's far meshes take it in.
    ModelFarMesh,
    /// A box model's picture in place of the sheet inside its file.
    ModelSheet,
    ModelLodBias,
    /// How much brighter or dimmer it glows than made.
    ModelGlow,
    /// The four numbers it gives its materials' custom shaders.
    ModelCustom,
    ModelParts,
    /// How much of one of its model's blend shapes it wears, by the shape's name.
    ModelShape(String),
    FoliageFade,
    FoliageShadow,
    /// Whether far plants are impostors, and from how far when it says.
    FoliageImpostors,
    FoliageImpostorDistance,
    FoliageVoxelImpostors,
    /// A Terrain's settings, its picked layer's values, or its brush's (see
    /// `terrain_props`).
    Terrain(crate::terrain_props::TerrainField),
    BlockWorld(crate::block_props::BlockField),
    /// A Foliage's plants: their trunks, Cut prefab, and how they are painted (see `plants_props`).
    Plants(crate::plants_props::PlantsField),
    /// A value of heat's components (see `heat_props`).
    Heat(crate::heat_props::HeatField),
    /// A Particle System's row that only means something with an effect
    /// (see `particle_fx_props`).
    ParticleEffectField(crate::particle_fx_props::EffectField),
    /// One of its particle graph's properties a Particle System sets for
    /// itself, by its number in the graph; named as the graph names it.
    ParticleGraphValue {
        property: u32,
        name: String,
    },
    /// A value of the level's Storms (see `storm_props`).
    Storm(crate::storm_props::StormField),
    /// A value of an Obj's Nav Agent (see `nav_props`).
    Nav(crate::nav_props::NavField),
    /// A value of an Obj's Nav Area (see `nav_props`).
    NavArea(crate::nav_props::NavAreaField),
    /// A value of an Obj's Nav Link (see `nav_props`).
    NavLink(crate::nav_props::NavLinkField),
    /// A value of the Ground Fit component (see `fit_props`).
    GroundFit(crate::fit_props::FitField),
    /// What happens to an Obj with Streams With Ground when its ground goes.
    WhenUnloaded,
    /// A value of the Road component (see `road_props`).
    Road(crate::road_props::RoadField),
    /// A value of the Area Fill component (see `road_props`).
    AreaFill(crate::road_props::AreaField),
    /// A value of the World Area, Area Defaults, Route or Route Stop
    /// component (see `world_props`).
    World(crate::world_props::WorldField),
    /// A value of the Placement component (see `road_props`).
    Placement(crate::road_props::PlacementField),
    /// A value of the Prefab Brush component (see `road_props`).
    PrefabBrush(crate::road_props::BrushField),
    /// Whether a Walkable is a door that opens.
    WalkableDoor,
    /// A value of an Obj's Nav Obstacle (see `nav_props`).
    NavObstacle(crate::nav_props::NavObstacleField),
    /// A value of an Obj's Camera Rig (see `rig_props`).
    Rig(crate::rig_props::RigField),
    /// A value of an Obj's Distortion (see `distortion_props`).
    Distortion(crate::distortion_props::DistortionField),
    /// A value of an Obj's Decal, or of the decals a Particle System leaves
    /// where its particles strike (see `decal_props`).
    Decal(crate::decal_props::DecalField),
    /// A value of one of the 2D components (see `two_d_props`).
    TwoD(crate::two_d_props::TwoDField),
    /// A value of an Obj's Crowd Member (see `nav_props`).
    CrowdMember(crate::nav_props::CrowdMemberField),
    /// A Camera's projection: perspective or orthographic.
    Projection,
    FieldOfView,
    /// An orthographic Camera's size: half the height it sees.
    OrthoSize,
    /// A Camera's value past its first rows (see `camera_props`).
    Camera(crate::camera_props::CameraField),
    /// Whether a Camera sees a layer's Objs, by its number and its name.
    CameraSees(u8, String),
    Near,
    Exposure,
    Sound,
    SoundVolume,
    Pitch,
    Loop,
    PlayOnStart,
    SoundSpace,
    MinDistance,
    MaxDistance,
    /// How strongly a 3D source's pitch follows its and the listener's speed.
    DopplerLevel,
    /// Whether walls stop a 3D source's sound, how far round it a
    /// volumetric one is heard from, whether walls let some through, and
    /// whether it comes round them along the level's baked paths.
    Occlusion,
    OcclusionRadius,
    Transmission,
    Pathing,
    SoundBus,
    /// What a LOD Group's levels are measured by.
    LodMeasure,
    /// Whether a LOD Group shows nothing past its last level.
    LodCull,
    /// One of the Objs a LOD Group's level shows, by the level's index and
    /// its own.
    LodObj(usize, usize),
    /// Where an Obj is added to a LOD Group's level, by the level's index.
    LodAdd(usize),
    /// Where a LOD Group's level ends, by the level's index.
    LodUntil(usize),
    /// A collider's shape, where its middle is, and the sizes its shape
    /// uses; whether it is a trigger; and its friction and bounciness.
    ColliderShape,
    ColliderCenter,
    ColliderSize,
    ColliderRadius,
    ColliderHeight,
    /// A Mesh collider's: its mesh's convex hull rather than its triangles.
    ColliderConvex,
    ColliderTrigger,
    Friction,
    Bounciness,
    /// What a collider is made of, to sound.
    AcousticMaterial,
    /// A Rigidbody's mass, whether the game moves it, whether gravity pulls
    /// it, its drags, and whether it sweeps as it moves.
    Mass,
    Kinematic,
    UseGravity,
    Drag,
    AngularDrag,
    Continuous,
    /// How much a body breaks what was built in a Voxel Volume when it hits
    /// it: 0 never, 1 as its moving energy gives, more to break more.
    Breaks,
    /// The axes physics holds a Rigidbody's position along and its turning
    /// about.
    FreezePosition,
    FreezeRotation,
    /// A Character Controller's size, steepest slope and highest step, and
    /// how much flowing water carries it along.
    CharacterHeight,
    CharacterRadius,
    SlopeLimit,
    StepOffset,
    WaterPush,
    CharacterClimbs,
    CharacterClimbSpeed,
    /// The axes physics holds a Character Controller's position along and
    /// its Obj's turning about.
    CharacterFreezePosition,
    CharacterFreezeRotation,
    /// A Joint's type, the Obj it holds to, its anchor and axis, and whether
    /// it has limits, with the least and the greatest.
    JointKind,
    JointConnected,
    JointAnchor,
    JointAxis,
    JointLimited,
    JointMin,
    JointMax,
    /// A Portal's: the Portal it leads to, its opening's size, whether it
    /// is open, its mist's colour and how far off its far side shows.
    PortalTo,
    PortalSize,
    PortalOpen,
    PortalMist,
    /// Whether Objs on a layer go through it: the layer's number, and its
    /// name, which the row is labelled with.
    PortalPass(u8, String),
    /// Whether its view distance is the project's or its own, and its own.
    PortalViewFrom,
    PortalViewDistance,
    /// How brightly its far side lights what stands in front of it.
    PortalLight,
    /// The Obj a camera films, which its view is carried through Portals
    /// to go on seeing.
    CameraFollows,
    /// A Collider 2D's, as a Collider's, in the XY plane.
    Shape2D,
    Offset2D,
    Size2D,
    Radius2D,
    Height2D,
    Trigger2D,
    Friction2D,
    Bounciness2D,
    /// A Rigidbody 2D's mass, whether the game moves it, how hard gravity
    /// pulls it, its drags, whether it never turns, and whether it sweeps.
    Mass2D,
    Kinematic2D,
    GravityScale,
    Drag2D,
    AngularDrag2D,
    FixedRotation,
    Continuous2D,
    /// A Vehicle's kind, engine and gearbox.
    VehicleKind,
    MaxTorque,
    MinRpm,
    MaxRpm,
    Automatic,
    Gears,
    FirstGear,
    TopGear,
    AntiRoll,
    /// The engine's torque against its revs, and whether its wheels' debug
    /// view is drawn while playing.
    TorqueCurve,
    VehicleDebug,
    /// A Wheel's size, suspension, steering, drive and brakes.
    WheelRadius,
    WheelWidth,
    Suspension,
    Spring,
    Damping,
    SteerAngle,
    Powered,
    WheelBrake,
    Handbrake,
    Grip,
    SideGrip,
    /// Its tyre's friction against its slip, forwards and sideways.
    WheelFriction,
    WheelSideFriction,
    /// A script field, or a value inside one: its behaviour's type name,
    /// and the path to it from the field.
    Field {
        behaviour: String,
        path: Vec<Step>,
    },
}

impl Prop {
    /// The component the value belongs to.
    pub fn part(&self) -> Part {
        match self {
            Prop::Mesh | Prop::Material | Prop::LodBias | Prop::Custom => Part::Renderer,
            Prop::Terrain(_) => Part::Terrain,
            Prop::BlockWorld(_) => Part::BlockWorld,
            Prop::Plants(_) => Part::Foliage,
            Prop::Heat(field) => crate::heat_props::part(*field),
            Prop::ParticleEffectField(_) | Prop::ParticleGraphValue { .. } => Part::ParticleSystem,
            Prop::Storm(_) => Part::Storms,
            Prop::Nav(_) => Part::NavAgent,
            Prop::NavArea(_) => Part::NavArea,
            Prop::NavLink(_) => Part::NavLink,
            Prop::GroundFit(_) => Part::GroundFit,
            Prop::WhenUnloaded => Part::StreamsWithGround,
            Prop::Road(_) => Part::Road,
            Prop::AreaFill(_) => Part::AreaFill,
            Prop::World(field) => field.part(),
            Prop::Placement(_) => Part::Placement,
            Prop::PrefabBrush(_) => Part::PrefabBrush,
            Prop::WalkableDoor => Part::Walkable,
            Prop::NavObstacle(_) => Part::NavObstacle,
            Prop::Rig(_) => Part::CameraRig,
            Prop::Distortion(_) => Part::Distortion,
            Prop::Decal(field) => crate::decal_props::part(*field),
            Prop::TwoD(field) => crate::two_d_props::part(*field),
            Prop::CrowdMember(_) => Part::CrowdMember,
            Prop::LightKind
            | Prop::LightAppearance
            | Prop::LightTemperature
            | Prop::LightColor
            | Prop::Intensity
            | Prop::Range
            | Prop::SpotInner
            | Prop::SpotOuter
            | Prop::LightWidth
            | Prop::LightHeight
            | Prop::LightRadius
            | Prop::LightLength
            | Prop::LightCookie
            | Prop::LightCookieSize
            | Prop::LightProfile
            | Prop::LightShadows
            | Prop::LightSoftShadows
            | Prop::LightFarGlow
            | Prop::LightSoftness
            | Prop::LightShadowTint
            | Prop::LightMode
            | Prop::LightBody => {
                Part::Light
            }
            Prop::LightmapScale | Prop::LightmapCast | Prop::LightmapReceive => Part::Lightmap,
            Prop::ProbeGroupFill | Prop::ProbeGroupSpacing | Prop::ProbeGroupCount => Part::LightProbeGroup,
            Prop::Projection
            | Prop::FieldOfView
            | Prop::OrthoSize
            | Prop::Near
            | Prop::Exposure
            | Prop::CameraFollows
            | Prop::Camera(_)
            | Prop::CameraSees(..) => Part::Camera,
            Prop::VolumeShape | Prop::VolumeBlend | Prop::VolumeWeight | Prop::VolumePriority => Part::PostVolume,
            Prop::ProbeUpdate
            | Prop::ProbeInterval
            | Prop::ProbeBlend
            | Prop::ProbeBoxProjection
            | Prop::ProbeIntensity
            | Prop::ProbeImportance
            | Prop::ProbeResolution
            | Prop::ProbeCaptureOffset => Part::ReflectionProbe,
            Prop::ReverbSize | Prop::ReverbSpacing => Part::ReverbProbe,
            Prop::VoxelRopeHangs | Prop::VoxelRopeLength | Prop::VoxelRopeStrength => Part::VoxelRope,
            Prop::WindStrength
            | Prop::WindGusts
            | Prop::WindGustSize
            | Prop::WindGustSpeed
            | Prop::WindTurbulence
            | Prop::WindShape
            | Prop::WindSize
            | Prop::WindWidth
            | Prop::WindFalloff => {
                Part::WindZone
            }
            Prop::ParticleDuration
            | Prop::ParticleLooping
            | Prop::ParticleRate
            | Prop::ParticleBurst
            | Prop::ParticleEmitRoom
            | Prop::ParticleOffScreen
            | Prop::ParticleLodDistance
            | Prop::ParticleMaxDistance
            | Prop::ParticleLifetime
            | Prop::ParticleSpeed
            | Prop::ParticleSize
            | Prop::ParticleSizeEnd
            | Prop::ParticleColor
            | Prop::ParticleOpacity
            | Prop::ParticleColorEnd
            | Prop::ParticleOpacityEnd
            | Prop::ParticleIntensity
            | Prop::ParticleBlend
            | Prop::ParticleLit
            | Prop::ParticleSoftness
            | Prop::ParticleShape
            | Prop::ParticleRadius
            | Prop::ParticleAngle
            | Prop::ParticleBoxSize
            | Prop::ParticleGravity
            | Prop::ParticleDrag
            | Prop::ParticleSpin
            | Prop::ParticleSeed
            | Prop::ParticleSizeCurve
            | Prop::ParticleOpacityCurve
            | Prop::ParticleSpeedCurve
            | Prop::ParticleColorGradient
            | Prop::ParticleSpace
            | Prop::ParticleWind
            | Prop::ParticleTurbulence
            | Prop::ParticleTurbulenceSize
            | Prop::ParticleCollision
            | Prop::ParticleBounce
            | Prop::ParticleFriction
            | Prop::ParticleLifeLost
            | Prop::ParticleForces
            | Prop::ParticleSimulated
            | Prop::ParticleEffect
            | Prop::ParticleTexture
            | Prop::ParticleTiles
            | Prop::ParticleAnimate
            | Prop::ParticleMotionVectors
            | Prop::ParticleMotionMap
            | Prop::ParticleMotionStrength
            | Prop::ParticleStretch
            | Prop::ParticleDelay
            | Prop::ParticleLightMap
            | Prop::ParticleLight
            | Prop::ParticleSixWay
            | Prop::ParticleEmission
            | Prop::ParticleEmissionRamp
            | Prop::ParticleLightRange
            | Prop::ParticleMesh
            | Prop::ParticleCastShadows
            | Prop::ParticleAnyOrder
            | Prop::ParticleMeshLodBias
            | Prop::ParticleShadowDensity
            | Prop::ParticleTrails
            | Prop::ParticleTrailTime
            | Prop::ParticleTrailWidth
            | Prop::ParticleRibbonPicture
            | Prop::ParticleHitEvents
            | Prop::ParticleSheltered
            | Prop::ParticleUpright
            | Prop::ParticleFogVolume
            | Prop::ParticleDistortionShape
            | Prop::ParticleDistortionStrength
            | Prop::ParticleDistortionSplit
            | Prop::ParticleDistortionWidth
            | Prop::ParticleGraph => Part::ParticleSystem,
            Prop::ForceKind | Prop::ForceStrength | Prop::ForceRadius => Part::ForceField,
            Prop::SmokeSize
            | Prop::SmokeCell
            | Prop::SmokeDensity
            | Prop::SmokeColor
            | Prop::SmokeSoftness
            | Prop::SmokeWisps
            | Prop::SmokeBillows
            | Prop::SmokeWind
            | Prop::SmokeSelfShadow
            | Prop::SmokeSpread
            | Prop::SmokeLasts
            | Prop::SmokeFade
            | Prop::SmokeSeed
            | Prop::SmokePlayOnStart => Part::Smoke,
            Prop::VoxelSize
            | Prop::VoxelsPerMetre
            | Prop::VoxelEndless
            | Prop::VoxelReach
            | Prop::VoxelDistance
            | Prop::VoxelRingSize
            | Prop::VoxelHorizon
            | Prop::VoxelGenerator
            | Prop::VoxelGeneratorFloor
            | Prop::VoxelGeneratorAt
            | Prop::VoxelSea
            | Prop::VoxelWater
            | Prop::VoxelFelled
            | Prop::VoxelRegrow
            | Prop::VoxelRocks
            | Prop::VoxelRockSpacing
            | Prop::VoxelRockHowOften
            | Prop::VoxelRockSize
            | Prop::VoxelRockHeight
            | Prop::VoxelRockDrift
            | Prop::VoxelRockTurn
            | Prop::VoxelRockEmbers
            | Prop::VoxelMostRocks
            | Prop::VoxelRockSeed
            | Prop::VoxelAnchor
            | Prop::VoxelStrain
            | Prop::VoxelBuilt
            | Prop::VoxelMostPieces
            | Prop::VoxelPiecesInPlane
            | Prop::VoxelImpacts
            | Prop::VoxelCrushFrom
            | Prop::VoxelImpactStrength
            | Prop::VoxelDebris
            | Prop::VoxelDebrisAmount
            | Prop::VoxelMostDebris
            | Prop::VoxelDebrisLasts
            | Prop::VoxelGround
            | Prop::VoxelGroundHeight
            | Prop::VoxelHills
            | Prop::VoxelHillSpacing
            | Prop::VoxelGrass
            | Prop::VoxelGrassHeight
            | Prop::VoxelFlowers
            | Prop::VoxelSeed
            | Prop::VoxelStamps
            | Prop::VoxelTreePlant(_)
            | Prop::VoxelTreesPerHectare(_)
            | Prop::VoxelTreeAdd
            | Prop::VoxelBrush(_)
            | Prop::VoxelGrowth(_) => Part::VoxelVolume,
            Prop::MistEmitting
            | Prop::MistWidth
            | Prop::MistDensity
            | Prop::MistColor
            | Prop::MistLinger
            | Prop::MistSeed => Part::Mist,
            Prop::UiPanelDocument
            | Prop::UiPanelSize
            | Prop::UiPanelPixels
            | Prop::UiPanelFaceCamera
            | Prop::UiPanelTwoSided
            | Prop::UiPanelClickable => Part::UiPanel,
            Prop::ScreenUiDocument | Prop::ScreenUiOrder => Part::ScreenUi,
            Prop::LocalizedKey | Prop::LocalizedElement | Prop::LocalizedValue(_) => Part::LocalizedText,
            Prop::MapMinimap
            | Prop::MapCorner
            | Prop::MapSize
            | Prop::MapZoom
            | Prop::MapTurns
            | Prop::MapRound
            | Prop::MapTilt
            | Prop::MapOpenZoom
            | Prop::MapOpenAction
            | Prop::MapShows
            | Prop::MapOpenSize
            | Prop::MapOpenTilt
            | Prop::MapPointer => Part::Map,
            Prop::MarkerIcon | Prop::MarkerLabel | Prop::MarkerColor | Prop::MarkerShows | Prop::MarkerEdge => {
                Part::MapMarker
            }
            Prop::NetPriority | Prop::NetRange => Part::NetObject,
            Prop::AnimatorClip
            | Prop::AnimatorSpeed
            | Prop::AnimatorLooping
            | Prop::AnimatorBlend
            | Prop::AnimatorRootMotion
            | Prop::AnimatorGraph
            | Prop::AnimatorParameter(_) => Part::Animator,
            Prop::MobLegSwing
            | Prop::MobArmSwing
            | Prop::MobStride
            | Prop::MobBounce
            | Prop::MobIdle
            | Prop::MobLookSpeed
            | Prop::MobLookLimit
            | Prop::MobLag => Part::MobMotion,
            Prop::BlockMobSpeed
            | Prop::BlockMobTurnSpeed
            | Prop::BlockMobSwims
            | Prop::BlockMobOpensDoors
            | Prop::BlockMobClimbs
            | Prop::BlockMobWander => Part::BlockMob,
            Prop::MatcherMotionSet
            | Prop::MatcherIdleSpeed
            | Prop::MatcherSearchEvery
            | Prop::MatcherBlend
            | Prop::MatcherTurnRate
            | Prop::MatcherTurnToMovement
            | Prop::MatcherLegTurn
            | Prop::MatcherMatchSpeed
            | Prop::MatcherRootMotion
            | Prop::MatcherFootLocking
            | Prop::MatcherDebug
            | Prop::MatcherSearchOn => Part::MotionMatcher,
            Prop::AttachBone | Prop::AttachOffset | Prop::AttachTurn | Prop::AttachHide => Part::BoneAttachment,
            Prop::ViewMouseLook
            | Prop::ViewSensitivity
            | Prop::ViewPitchLimits
            | Prop::ViewBob
            | Prop::ViewEyes
            | Prop::ViewTurnObj
            | Prop::ViewLean
            | Prop::ViewTwist
            | Prop::ViewHideHead => Part::FirstPersonView,
            Prop::GunKind
            | Prop::GunHandling
            | Prop::GunMass
            | Prop::GunLength
            | Prop::GunFireRate
            | Prop::GunRecoil
            | Prop::GunGripAt
            | Prop::GunGripTurn
            | Prop::GunSupportAt
            | Prop::GunSupportTurn
            | Prop::GunRearSight
            | Prop::GunFrontSight
            | Prop::GunEyeRelief
            | Prop::GunAimFov
            | Prop::GunMuzzle
            | Prop::GunButt => Part::Gun,
            Prop::HolderHip
            | Prop::HolderHipTurn
            | Prop::HolderShoulder
            | Prop::HolderAimTime
            | Prop::HolderSway
            | Prop::HolderBob
            | Prop::HolderBreathing
            | Prop::HolderWallCheck
            | Prop::HolderBaseOnly => Part::GunHolder,
            Prop::PartRole
            | Prop::PartBone
            | Prop::PartMotion
            | Prop::PartAxis
            | Prop::PartAmount
            | Prop::PartPivot
            | Prop::PartHandle
            | Prop::PartThenPull => Part::GunPart,
            Prop::OceanWeather
            | Prop::OceanWindSource
            | Prop::OceanTransition
            | Prop::OceanSwellWind
            | Prop::OceanSwellFetch
            | Prop::OceanWind
            | Prop::OceanFetch
            | Prop::OceanChoppiness
            | Prop::OceanWaveScale
            | Prop::OceanDeep
            | Prop::OceanScatter
            | Prop::OceanFoam
            | Prop::OceanSpray
            | Prop::OceanClarity
            | Prop::OceanMurk
            | Prop::OceanShores
            | Prop::OceanFoamTrails
            | Prop::OceanFoam3d
            | Prop::OceanLightBending
            | Prop::OceanLightShafts
            | Prop::OceanWetLens
            | Prop::OceanFineRipples
            | Prop::OceanSpecks
            | Prop::OceanWetEdges => Part::Ocean,
            Prop::PoolSize
            | Prop::PoolDepth
            | Prop::PoolLiquid
            | Prop::PoolWaves
            | Prop::PoolDeep
            | Prop::PoolScatter
            | Prop::PoolClarity
            | Prop::PoolMurk
            | Prop::PoolCooling
            | Prop::PoolGlow => Part::Pool,
            Prop::DryShape
            | Prop::DrySize
            | Prop::DryWidth
            | Prop::DryHeight
            | Prop::DryMesh
            | Prop::DryBilge
            | Prop::DryBilgeOn => Part::DryArea,
            Prop::CaveForm | Prop::CaveMode | Prop::CaveSize | Prop::CaveChance | Prop::CaveMargin => Part::CaveShape,
            Prop::PathPoints | Prop::PathClosed => Part::Path,
            Prop::StreamLiquid
            | Prop::StreamDepth
            | Prop::StreamSpeed
            | Prop::StreamRapids
            | Prop::StreamDeep
            | Prop::StreamScatter
            | Prop::StreamClarity
            | Prop::StreamMurk
            | Prop::StreamCooling
            | Prop::StreamGlow => Part::Stream,
            Prop::BuoyancySubmerged | Prop::BuoyancyDrag | Prop::BuoyancyAngularDrag => Part::Buoyancy,
            Prop::TimeOfYear
            | Prop::Season
            | Prop::SeasonColor(_)
            | Prop::SeasonColorAmount(_)
            | Prop::SeasonSnow(_)
            | Prop::SeasonVariation
            | Prop::SeasonPatchSize
            | Prop::Dryness
            | Prop::DryColor
            | Prop::Wetness
            | Prop::GroundCover => Part::Seasons,
            Prop::PushRadius | Prop::PushStrength => Part::FoliageInteraction,
            Prop::TrackWidth | Prop::TrackDepth => Part::TrackMaker,
            Prop::WakeSize | Prop::WakeStrength | Prop::WakeFoam => Part::WaterWake,
            Prop::FoliageDraw
            | Prop::FoliageFade
            | Prop::FoliageShadow
            | Prop::FoliageHealthy
            | Prop::FoliageDry
            | Prop::FoliageSpread
            | Prop::FoliageImpostors
            | Prop::FoliageImpostorDistance
            | Prop::FoliageVoxelImpostors => Part::Foliage,
            Prop::ModelAsset
            | Prop::ModelTint
            | Prop::ModelTint2
            | Prop::ModelTint3
            | Prop::ModelFollow
            | Prop::ModelFarMesh
            | Prop::ModelSheet
            | Prop::ModelLodBias
            | Prop::ModelGlow
            | Prop::ModelCustom
            | Prop::ModelParts
            | Prop::ModelShape(_) => Part::Model,
            Prop::Sound
            | Prop::SoundVolume
            | Prop::Pitch
            | Prop::Loop
            | Prop::PlayOnStart
            | Prop::SoundSpace
            | Prop::MinDistance
            | Prop::MaxDistance
            | Prop::DopplerLevel
            | Prop::Occlusion
            | Prop::OcclusionRadius
            | Prop::Transmission
            | Prop::Pathing
            | Prop::ReverbSend
            | Prop::SoundBus => Part::Audio,
            Prop::LodMeasure | Prop::LodCull | Prop::LodObj(..) | Prop::LodAdd(_) | Prop::LodUntil(_) => {
                Part::LodGroup
            }
            Prop::ColliderShape
            | Prop::ColliderCenter
            | Prop::ColliderSize
            | Prop::ColliderRadius
            | Prop::ColliderHeight
            | Prop::ColliderConvex
            | Prop::ColliderTrigger
            | Prop::Friction
            | Prop::Bounciness
            | Prop::AcousticMaterial => Part::Collider,
            Prop::Mass
            | Prop::Kinematic
            | Prop::UseGravity
            | Prop::Drag
            | Prop::AngularDrag
            | Prop::Continuous
            | Prop::Breaks
            | Prop::FreezePosition
            | Prop::FreezeRotation => Part::Rigidbody,
            Prop::CharacterHeight
            | Prop::CharacterRadius
            | Prop::SlopeLimit
            | Prop::StepOffset
            | Prop::WaterPush
            | Prop::CharacterClimbs
            | Prop::CharacterClimbSpeed
            | Prop::CharacterFreezePosition
            | Prop::CharacterFreezeRotation => Part::Character,
            Prop::JointKind
            | Prop::JointConnected
            | Prop::JointAnchor
            | Prop::JointAxis
            | Prop::JointLimited
            | Prop::JointMin
            | Prop::JointMax => Part::Joint,
            Prop::PortalTo
            | Prop::PortalSize
            | Prop::PortalOpen
            | Prop::PortalMist
            | Prop::PortalPass(..)
            | Prop::PortalViewFrom
            | Prop::PortalViewDistance
            | Prop::PortalLight => Part::Portal,
            Prop::Shape2D
            | Prop::Offset2D
            | Prop::Size2D
            | Prop::Radius2D
            | Prop::Height2D
            | Prop::Trigger2D
            | Prop::Friction2D
            | Prop::Bounciness2D => Part::Collider2D,
            Prop::Mass2D
            | Prop::Kinematic2D
            | Prop::GravityScale
            | Prop::Drag2D
            | Prop::AngularDrag2D
            | Prop::FixedRotation
            | Prop::Continuous2D => Part::Rigidbody2D,
            Prop::VehicleKind
            | Prop::MaxTorque
            | Prop::MinRpm
            | Prop::MaxRpm
            | Prop::Automatic
            | Prop::Gears
            | Prop::FirstGear
            | Prop::TopGear
            | Prop::AntiRoll
            | Prop::TorqueCurve
            | Prop::VehicleDebug => Part::Vehicle,
            Prop::WheelRadius
            | Prop::WheelWidth
            | Prop::Suspension
            | Prop::Spring
            | Prop::Damping
            | Prop::SteerAngle
            | Prop::Powered
            | Prop::WheelBrake
            | Prop::Handbrake
            | Prop::Grip
            | Prop::SideGrip
            | Prop::WheelFriction
            | Prop::WheelSideFriction => Part::Wheel,
            Prop::Field { behaviour, .. } => Part::Behaviour(behaviour.clone()),
        }
    }

    /// The value as a prefab's locks name the fields shown to designers: a
    /// script value by its field, and the rest by a name of their own.
    pub fn lock_key(&self) -> String {
        let name = match self {
            Prop::Terrain(field) => crate::terrain_props::key(*field),
            Prop::BlockWorld(field) => crate::block_props::key(*field),
            Prop::Plants(field) => crate::plants_props::key(*field),
            Prop::Heat(field) => crate::heat_props::key(*field),
            Prop::ParticleEffectField(field) => return crate::particle_fx_props::key(*field),
            Prop::ParticleGraphValue { name, .. } => return crate::particle_fx_props::graph_key(name),
            Prop::Storm(field) => crate::storm_props::key(*field),
            Prop::Nav(field) => crate::nav_props::key(*field),
            Prop::NavArea(field) => crate::nav_props::area_key(*field),
            Prop::NavLink(field) => crate::nav_props::link_key(*field),
            Prop::GroundFit(field) => crate::fit_props::key(*field),
            Prop::WhenUnloaded => "when_unloaded",
            Prop::Road(field) => crate::road_props::road_key(*field),
            Prop::AreaFill(field) => crate::road_props::area_key(*field),
            Prop::World(field) => crate::world_props::key(*field),
            Prop::Placement(field) => crate::road_props::placement_key(*field),
            Prop::PrefabBrush(field) => crate::road_props::brush_key(*field),
            Prop::VoxelBrush(field) => crate::voxel_brush::key(*field),
            Prop::VoxelGrowth(field) => crate::voxel_growth_props::key(*field),
            Prop::WalkableDoor => "door",
            Prop::NavObstacle(field) => crate::nav_props::obstacle_key(*field),
            Prop::Rig(field) => crate::rig_props::key(*field),
            Prop::Distortion(field) => crate::distortion_props::key(*field),
            Prop::Decal(field) => crate::decal_props::key(*field),
            Prop::TwoD(field) => crate::two_d_props::key(*field),
            Prop::CrowdMember(field) => crate::nav_props::crowd_key(*field),
            Prop::Mesh => "mesh",
            Prop::Material => "material",
            Prop::LodBias => "lod_bias",
            Prop::Custom => "custom",
            Prop::LightKind => "type",
            Prop::LightAppearance => "appearance",
            Prop::LightColor => "color",
            Prop::LightTemperature => "temperature",
            Prop::Intensity => "intensity",
            Prop::Range => "range",
            Prop::SpotInner => "spot_inner",
            Prop::SpotOuter => "spot_outer",
            Prop::LightWidth => "width",
            Prop::LightHeight => "height",
            Prop::LightRadius => "radius",
            Prop::LightLength => "length",
            Prop::LightCookie => "cookie",
            Prop::LightCookieSize => "cookie_size",
            Prop::LightProfile => "profile",
            Prop::LightShadows => "shadows",
            Prop::LightSoftShadows => "soft_shadows",
            Prop::LightFarGlow => "far_glow",
            Prop::LightSoftness => "softness",
            Prop::LightShadowTint => "shadow_tint",
            Prop::LightBody => "body",
            Prop::LightMode => "mode",
            Prop::LightmapScale => "scale",
            Prop::LightmapCast => "cast",
            Prop::LightmapReceive => "receive",
            Prop::ProbeGroupFill | Prop::ProbeGroupSpacing => "fill",
            Prop::ProbeGroupCount => "points",
            Prop::VolumeShape => "shape",
            Prop::VolumeBlend => "blend_distance",
            Prop::VolumeWeight => "weight",
            Prop::VolumePriority => "priority",
            Prop::ProbeUpdate => "update",
            Prop::ProbeInterval => "interval",
            Prop::ProbeBlend => "blend_distance",
            Prop::ProbeBoxProjection => "box_projection",
            Prop::ProbeIntensity => "intensity",
            Prop::ProbeImportance => "importance",
            Prop::ReverbSize => "size",
            Prop::ReverbSpacing => "spacing",
            Prop::ProbeResolution => "resolution",
            Prop::ProbeCaptureOffset => "capture_offset",
            Prop::VoxelRopeHangs => "hangs",
            Prop::VoxelRopeLength => "length",
            Prop::VoxelRopeStrength => "strength",
            Prop::WindStrength => "strength",
            Prop::WindGusts => "gusts",
            Prop::WindGustSize => "gust_size",
            Prop::WindGustSpeed => "gust_speed",
            Prop::WindTurbulence => "turbulence",
            Prop::WindShape => "shape",
            Prop::WindSize | Prop::WindWidth => "size",
            Prop::WindFalloff => "falloff",
            Prop::ParticleDuration => "duration",
            Prop::ParticleLooping => "looping",
            Prop::ParticleRate => "rate",
            Prop::ParticleBurst => "burst",
            Prop::ParticleEmitRoom => "emit_room",
            Prop::ParticleOffScreen => "off_screen",
            Prop::ParticleLodDistance => "lod_distance",
            Prop::ParticleMaxDistance => "max_distance",
            Prop::ParticleLifetime => "lifetime",
            Prop::ParticleSpeed => "speed",
            Prop::ParticleSize => "size",
            Prop::ParticleSizeEnd => "size_end",
            Prop::ParticleColor => "color",
            Prop::ParticleOpacity => "color",
            Prop::ParticleColorEnd => "color_end",
            Prop::ParticleOpacityEnd => "color_end",
            Prop::ParticleIntensity => "intensity",
            Prop::ParticleBlend => "blend",
            Prop::ParticleLit => "lit",
            Prop::ParticleSoftness => "softness",
            Prop::ParticleShape => "shape",
            Prop::ParticleRadius => "radius",
            Prop::ParticleAngle => "angle",
            Prop::ParticleBoxSize => "box_size",
            Prop::ParticleGravity => "gravity",
            Prop::ParticleDrag => "drag",
            Prop::ParticleSpin => "spin",
            Prop::ParticleSeed => "seed",
            Prop::ParticleSizeCurve => "size_curve",
            Prop::ParticleOpacityCurve => "opacity_curve",
            Prop::ParticleSpeedCurve => "speed_curve",
            Prop::ParticleColorGradient => "color_gradient",
            Prop::ParticleSpace => "space",
            Prop::ParticleWind => "wind",
            Prop::ParticleTurbulence => "turbulence",
            Prop::ParticleTurbulenceSize => "turbulence_size",
            Prop::ParticleCollision => "collision",
            Prop::ParticleBounce => "bounce",
            Prop::ParticleFriction => "friction",
            Prop::ParticleLifeLost => "life_lost",
            Prop::ParticleForces => "forces",
            Prop::ParticleSimulated => "simulated",
            Prop::ParticleEffect => "effect",
            Prop::ParticleTexture => "texture",
            Prop::ParticleTiles => "tiles",
            Prop::ParticleAnimate => "animate",
            Prop::ParticleMotionVectors => "motion_vectors",
            Prop::ParticleMotionMap => "motion_map",
            Prop::ParticleMotionStrength => "motion_strength",
            Prop::ParticleStretch => "stretch",
            Prop::ParticleDelay => "delay",
            Prop::ParticleLightMap => "light_map",
            Prop::ParticleLight => "light",
            Prop::ParticleSixWay => "six_way",
            Prop::ParticleEmission => "emission",
            Prop::ParticleEmissionRamp => "emission_ramp",
            Prop::ParticleLightRange => "light_range",
            Prop::ParticleMesh => "mesh",
            Prop::ParticleCastShadows => "cast_shadows",
            Prop::ParticleAnyOrder => "any_order",
            Prop::ParticleMeshLodBias => "mesh_lod_bias",
            Prop::ParticleShadowDensity => "shadow_density",
            Prop::ParticleTrails => "trails",
            Prop::ParticleTrailTime => "trail_time",
            Prop::ParticleTrailWidth => "trail_width",
            Prop::ParticleRibbonPicture => "ribbon_picture",
            Prop::ParticleHitEvents => "hit_events",
            Prop::ParticleSheltered => "sheltered",
            Prop::ParticleUpright => "upright",
            Prop::ParticleFogVolume => "fog_volume",
            Prop::ParticleDistortionShape => "distortion_shape",
            Prop::ParticleDistortionStrength => "distortion_strength",
            Prop::ParticleDistortionSplit => "distortion_split",
            Prop::ParticleDistortionWidth => "distortion_width",
            Prop::ParticleGraph => "graph",
            Prop::ForceKind => "kind",
            Prop::ForceStrength => "strength",
            Prop::ForceRadius => "radius",
            Prop::SmokeSize => "size",
            Prop::SmokeCell => "cell",
            Prop::SmokeDensity => "density",
            Prop::SmokeColor => "color",
            Prop::SmokeSoftness => "softness",
            Prop::SmokeWisps => "wisps",
            Prop::SmokeBillows => "billows",
            Prop::SmokeWind => "wind",
            Prop::SmokeSelfShadow => "self_shadow",
            Prop::SmokeSpread => "spread",
            Prop::SmokeLasts => "lasts",
            Prop::SmokeFade => "fade",
            Prop::SmokeSeed => "seed",
            Prop::SmokePlayOnStart => "play_on_start",
            Prop::VoxelSize => "size",
            Prop::VoxelsPerMetre => "voxels_per_metre",
            Prop::VoxelEndless => "endless",
            Prop::VoxelReach => "reach",
            Prop::VoxelDistance => "distance",
            Prop::VoxelRingSize => "ring_size",
            Prop::VoxelHorizon => "horizon",
            Prop::VoxelGenerator => "generator",
            Prop::VoxelGeneratorFloor => "generator_floor",
            Prop::VoxelGeneratorAt => "generator_at",
            Prop::VoxelSea => "sea",
            Prop::VoxelWater => "water",
            Prop::VoxelFelled => "felled",
            Prop::VoxelRegrow => "regrow",
            Prop::VoxelRocks => "rocks",
            Prop::VoxelRockSpacing => "rock_spacing",
            Prop::VoxelRockHowOften => "rock_how_often",
            Prop::VoxelRockSize => "rock_size",
            Prop::VoxelRockHeight => "rock_height",
            Prop::VoxelRockDrift => "rock_drift",
            Prop::VoxelRockTurn => "rock_turn",
            Prop::VoxelRockEmbers => "rock_embers",
            Prop::VoxelMostRocks => "most_rocks",
            Prop::VoxelRockSeed => "rock_seed",
            Prop::VoxelAnchor => "anchor",
            Prop::VoxelStrain => "strain",
            Prop::VoxelBuilt => "built",
            Prop::VoxelMostPieces => "most_pieces",
            Prop::VoxelPiecesInPlane => "pieces_in_plane",
            Prop::VoxelImpacts => "impacts",
            Prop::VoxelCrushFrom => "crush_from",
            Prop::VoxelImpactStrength => "impact_strength",
            Prop::VoxelDebris => "debris",
            Prop::VoxelDebrisAmount => "debris_amount",
            Prop::VoxelMostDebris => "most_debris",
            Prop::VoxelDebrisLasts => "debris_lasts",
            Prop::VoxelGround => "ground",
            Prop::VoxelGroundHeight => "ground_height",
            Prop::VoxelHills => "hills",
            Prop::VoxelHillSpacing => "hill_spacing",
            Prop::VoxelGrass => "grass",
            Prop::VoxelGrassHeight => "grass_height",
            Prop::VoxelFlowers => "flowers",
            Prop::VoxelSeed => "seed",
            Prop::VoxelStamps => "stamps",
            Prop::VoxelTreePlant(_) | Prop::VoxelTreesPerHectare(_) | Prop::VoxelTreeAdd => "trees",
            Prop::MistEmitting => "emitting",
            Prop::NetPriority => "priority",
            Prop::NetRange => "range",
            Prop::MistWidth => "width",
            Prop::MistDensity => "density",
            Prop::MistColor => "color",
            Prop::MistLinger => "linger",
            Prop::MistSeed => "seed",
            Prop::UiPanelDocument => "document",
            Prop::UiPanelSize => "size",
            Prop::UiPanelPixels => "pixels_per_metre",
            Prop::UiPanelFaceCamera => "face_camera",
            Prop::UiPanelTwoSided => "two_sided",
            Prop::UiPanelClickable => "clickable",
            Prop::ScreenUiDocument => "document",
            Prop::ScreenUiOrder => "order",
            Prop::LocalizedKey => "key",
            Prop::LocalizedElement => "element",
            Prop::LocalizedValue(name) => return format!("values.{name}"),
            Prop::MapMinimap => "minimap",
            Prop::MapCorner => "corner",
            Prop::MapSize => "size",
            Prop::MapZoom => "zoom",
            Prop::MapTurns => "turns",
            Prop::MapRound => "round",
            Prop::MapTilt => "tilt",
            Prop::MapOpenZoom => "map_zoom",
            Prop::MapOpenAction => "open_action",
            Prop::MapShows => "shows",
            Prop::MapOpenSize => "map_size",
            Prop::MapOpenTilt => "map_tilt",
            Prop::MapPointer => "pointer_control",
            Prop::MarkerIcon => "icon",
            Prop::MarkerLabel => "label",
            Prop::MarkerColor => "color",
            Prop::MarkerShows => "shows",
            Prop::MarkerEdge => "stays_at_edge",
            Prop::AnimatorClip => "clip",
            Prop::AnimatorSpeed => "speed",
            Prop::AnimatorLooping => "looping",
            Prop::AnimatorBlend => "blend",
            Prop::AnimatorRootMotion => "root_motion",
            Prop::AnimatorGraph => "graph",
            Prop::AnimatorParameter(name) => return format!("parameters.{name}"),
            Prop::MobLegSwing => "leg_swing",
            Prop::MobArmSwing => "arm_swing",
            Prop::MobStride => "stride",
            Prop::MobBounce => "bounce",
            Prop::MobIdle => "idle",
            Prop::MobLookSpeed => "look_speed",
            Prop::MobLookLimit => "look_limit",
            Prop::MobLag => "lag",
            Prop::BlockMobSpeed => "speed",
            Prop::BlockMobTurnSpeed => "turn_speed",
            Prop::BlockMobSwims => "swims",
            Prop::BlockMobOpensDoors => "opens_doors",
            Prop::BlockMobClimbs => "climbs",
            Prop::BlockMobWander => "wander",
            Prop::MatcherMotionSet => "motion_set",
            Prop::MatcherIdleSpeed => "idle_speed",
            Prop::MatcherSearchEvery => "search_every",
            Prop::MatcherBlend => "blend",
            Prop::MatcherTurnRate => "turn_rate",
            Prop::MatcherTurnToMovement => "turn_to_movement",
            Prop::MatcherLegTurn => "leg_turn",
            Prop::MatcherMatchSpeed => "match_speed",
            Prop::MatcherRootMotion => "root_motion",
            Prop::MatcherFootLocking => "foot_locking",
            Prop::MatcherDebug => "debug",
            Prop::MatcherSearchOn => "search_on",
            Prop::AttachBone => "bone",
            Prop::AttachOffset => "offset",
            Prop::AttachTurn => "turn",
            Prop::AttachHide => "hide",
            Prop::ViewMouseLook => "mouse_look",
            Prop::ViewSensitivity => "sensitivity",
            Prop::ViewPitchLimits => "pitch_limits",
            Prop::ViewBob => "bob",
            Prop::ViewEyes => "eyes",
            Prop::ViewTurnObj => "turn_obj",
            Prop::ViewLean => "lean",
            Prop::ViewTwist => "twist",
            Prop::ViewHideHead => "hide_head",
            Prop::GunKind => "kind",
            Prop::GunHandling => "handling",
            Prop::GunMass => "mass",
            Prop::GunLength => "length",
            Prop::GunFireRate => "fire_rate",
            Prop::GunRecoil => "recoil",
            Prop::GunGripAt => "grip.position",
            Prop::GunGripTurn => "grip.rotation",
            Prop::GunSupportAt => "support.position",
            Prop::GunSupportTurn => "support.rotation",
            Prop::GunRearSight => "rear_sight",
            Prop::GunFrontSight => "front_sight",
            Prop::GunEyeRelief => "eye_relief",
            Prop::GunAimFov => "aim_fov",
            Prop::GunMuzzle => "muzzle",
            Prop::GunButt => "butt",
            Prop::HolderHip => "hip",
            Prop::HolderHipTurn => "hip_turn",
            Prop::HolderShoulder => "shoulder",
            Prop::HolderAimTime => "aim_time",
            Prop::HolderSway => "sway",
            Prop::HolderBob => "bob",
            Prop::HolderBreathing => "breathing",
            Prop::HolderWallCheck => "wall_check",
            Prop::HolderBaseOnly => "base_only",
            Prop::PartRole => "role",
            Prop::PartBone => "bone",
            Prop::PartMotion => "motion.type",
            Prop::PartAxis => "motion.axis",
            Prop::PartAmount => "motion.amount",
            Prop::PartPivot => "motion.pivot",
            Prop::PartHandle => "handle",
            Prop::PartThenPull => "then",
            Prop::OceanWeather => "weather",
            Prop::OceanWindSource => "wind_source",
            Prop::OceanTransition => "transition",
            Prop::OceanSwellWind => "swell_wind",
            Prop::OceanSwellFetch => "swell_fetch",
            Prop::OceanWind => "wind",
            Prop::OceanFetch => "fetch",
            Prop::OceanChoppiness => "choppiness",
            Prop::OceanWaveScale => "wave_scale",
            Prop::OceanDeep => "deep",
            Prop::OceanScatter => "scatter",
            Prop::OceanFoam => "foam",
            Prop::OceanSpray => "spray",
            Prop::OceanClarity => "clarity",
            Prop::OceanMurk => "murk",
            Prop::OceanShores => "shores",
            Prop::OceanFoamTrails => "foam_trails",
            Prop::OceanFoam3d => "foam_3d",
            Prop::OceanLightBending => "light_bending",
            Prop::OceanLightShafts => "light_shafts",
            Prop::OceanWetLens => "wet_lens",
            Prop::OceanFineRipples => "fine_ripples",
            Prop::OceanSpecks => "specks",
            Prop::OceanWetEdges => "wet_edges",
            Prop::PoolSize => "size",
            Prop::PoolDepth => "depth",
            Prop::PoolLiquid => "liquid",
            Prop::PoolWaves => "waves",
            Prop::PoolDeep => "deep",
            Prop::PoolScatter => "scatter",
            Prop::PoolClarity => "clarity",
            Prop::PoolMurk => "murk",
            Prop::PoolCooling | Prop::StreamCooling => "cooling",
            Prop::PoolGlow | Prop::StreamGlow => "glow",
            Prop::BuoyancySubmerged => "submerged",
            Prop::BuoyancyDrag => "drag",
            Prop::BuoyancyAngularDrag => "angular_drag",
            Prop::PathPoints => "points",
            Prop::PathClosed => "closed",
            Prop::StreamLiquid => "liquid",
            Prop::StreamDepth => "depth",
            Prop::StreamSpeed => "speed",
            Prop::StreamRapids => "rapids",
            Prop::StreamDeep => "deep",
            Prop::StreamScatter => "scatter",
            Prop::StreamClarity => "clarity",
            Prop::StreamMurk => "murk",
            Prop::DryShape => "shape",
            Prop::DrySize | Prop::DryWidth | Prop::DryHeight => "size",
            Prop::DryMesh => "mesh",
            Prop::DryBilge => "bilge",
            Prop::DryBilgeOn => "bilge_on",
            Prop::CaveForm => "shape",
            Prop::CaveMode => "mode",
            Prop::CaveSize => "size",
            Prop::CaveChance => "chance",
            Prop::CaveMargin => "margin",
            Prop::TimeOfYear | Prop::Season => "time_of_year",
            Prop::SeasonColor(season) => return format!("{}.color", season_key(*season)),
            Prop::SeasonColorAmount(season) => return format!("{}.color_amount", season_key(*season)),
            Prop::SeasonSnow(season) => return format!("{}.snow", season_key(*season)),
            Prop::SeasonVariation => "variation",
            Prop::SeasonPatchSize => "patch_size",
            Prop::Dryness => "dryness",
            Prop::DryColor => "dry_color",
            Prop::Wetness => "wetness",
            Prop::GroundCover => "ground_cover",
            Prop::PushRadius => "radius",
            Prop::PushStrength => "strength",
            Prop::TrackWidth => "width",
            Prop::TrackDepth => "depth",
            Prop::WakeSize => "size",
            Prop::WakeStrength => "strength",
            Prop::WakeFoam => "foam",
            Prop::FoliageDraw => "draw_distance",
            Prop::FoliageHealthy => "healthy_color",
            Prop::FoliageDry => "dry_color",
            Prop::FoliageSpread => "color_spread",
            Prop::ModelAsset => "model",
            Prop::ModelTint => "tint",
            Prop::ModelTint2 => "tint2",
            Prop::ModelTint3 => "tint3",
            Prop::ModelFollow => "follow_parent",
            Prop::ModelFarMesh => "far_mesh",
            Prop::ModelSheet => "sheet",
            Prop::ModelLodBias => "lod_bias",
            Prop::ModelGlow => "glow",
            Prop::ModelCustom => "custom",
            Prop::ModelParts => "parts",
            Prop::ModelShape(name) => return format!("shapes.{name}"),
            Prop::FoliageFade => "fade_distance",
            Prop::FoliageShadow => "shadow_distance",
            Prop::FoliageImpostors => "impostors",
            Prop::FoliageImpostorDistance => "impostor_distance",
            Prop::FoliageVoxelImpostors => "voxel_impostors",
            Prop::Projection => "projection",
            Prop::FieldOfView => "fov",
            Prop::OrthoSize => "size",
            Prop::Near => "near",
            Prop::Exposure => "exposure",
            Prop::Sound => "sound",
            Prop::SoundVolume => "volume",
            Prop::Pitch => "pitch",
            Prop::Loop => "loop",
            Prop::PlayOnStart => "play_on_start",
            Prop::SoundSpace => "mode",
            Prop::MinDistance => "min_distance",
            Prop::MaxDistance => "max_distance",
            Prop::DopplerLevel => "doppler",
            Prop::Occlusion => "occlusion",
            Prop::OcclusionRadius => "occlusion_radius",
            Prop::Transmission => "transmission",
            Prop::Pathing => "pathing",
            Prop::ReverbSend => "reverb_send",
            Prop::SoundBus => "bus",
            Prop::LodMeasure => "measure",
            Prop::LodCull => "cull",
            Prop::LodObj(..) | Prop::LodAdd(_) | Prop::LodUntil(_) => "levels",
            Prop::ColliderShape => "shape",
            Prop::ColliderCenter => "center",
            Prop::ColliderSize => "size",
            Prop::ColliderRadius | Prop::CharacterRadius => "radius",
            Prop::ColliderHeight | Prop::CharacterHeight => "height",
            Prop::ColliderConvex => "convex",
            Prop::ColliderTrigger => "trigger",
            Prop::Friction => "friction",
            Prop::Bounciness => "bounciness",
            Prop::AcousticMaterial => "acoustic",
            Prop::Mass => "mass",
            Prop::Kinematic => "kinematic",
            Prop::UseGravity => "gravity",
            Prop::Drag => "drag",
            Prop::AngularDrag => "angular_drag",
            Prop::Continuous => "continuous",
            Prop::Breaks => "breaks",
            Prop::FreezePosition | Prop::CharacterFreezePosition => "freeze_position",
            Prop::FreezeRotation | Prop::CharacterFreezeRotation => "freeze_rotation",
            Prop::SlopeLimit => "slope_limit",
            Prop::StepOffset => "step_offset",
            Prop::WaterPush => "water_push",
            Prop::CharacterClimbs => "climbs",
            Prop::CharacterClimbSpeed => "climb_speed",
            Prop::JointKind => "type",
            Prop::JointConnected => "connected",
            Prop::JointAnchor => "anchor",
            Prop::JointAxis => "axis",
            Prop::JointLimited | Prop::JointMin | Prop::JointMax => "limits",
            Prop::PortalTo => "to",
            Prop::PortalSize => "size",
            Prop::PortalOpen => "open",
            Prop::PortalMist => "mist",
            Prop::PortalPass(_, name) => return format!("passes.{name}"),
            Prop::CameraSees(_, name) => return format!("sees.{name}"),
            Prop::Camera(field) => crate::camera_props::key(*field),
            Prop::PortalViewFrom | Prop::PortalViewDistance => "view_distance",
            Prop::PortalLight => "light",
            Prop::CameraFollows => "camera_follows",
            Prop::Shape2D => "shape",
            Prop::Offset2D => "offset",
            Prop::Size2D => "size",
            Prop::Radius2D => "radius",
            Prop::Height2D => "height",
            Prop::Trigger2D => "trigger",
            Prop::Friction2D => "friction",
            Prop::Bounciness2D => "bounciness",
            Prop::Mass2D => "mass",
            Prop::Kinematic2D => "kinematic",
            Prop::GravityScale => "gravity_scale",
            Prop::Drag2D => "drag",
            Prop::AngularDrag2D => "angular_drag",
            Prop::FixedRotation => "fixed_rotation",
            Prop::Continuous2D => "continuous",
            Prop::VehicleKind => "kind",
            Prop::MaxTorque => "max_torque",
            Prop::MinRpm => "min_rpm",
            Prop::MaxRpm => "max_rpm",
            Prop::Automatic => "automatic",
            Prop::Gears => "gears",
            Prop::FirstGear => "first_gear",
            Prop::TopGear => "top_gear",
            Prop::AntiRoll => "anti_roll",
            Prop::TorqueCurve => "torque_curve",
            Prop::VehicleDebug => "debug",
            Prop::WheelRadius => "radius",
            Prop::WheelWidth => "width",
            Prop::Suspension => "suspension",
            Prop::Spring => "spring",
            Prop::Damping => "damping",
            Prop::SteerAngle => "steer_angle",
            Prop::Powered => "powered",
            Prop::WheelBrake => "brake",
            Prop::Handbrake => "handbrake",
            Prop::Grip => "grip",
            Prop::SideGrip => "side_grip",
            Prop::WheelFriction => "friction",
            Prop::WheelSideFriction => "side_friction",
            Prop::Field { path, .. } => match path.first() {
                Some(crate::fields::Step::Key(field)) => return field.clone(),
                _ => "",
            },
        };
        name.to_string()
    }
}

/// A value as the Inspector shows and edits it.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Number(f32),
    Whole(i64),
    Toggle(bool),
    Text(String),
    /// Two to four numbers.
    Vector(Vec<f32>),
    /// A colour as people pick them, in sRGB from 0 to 1.
    Color([f32; 3]),
    /// One of a list, by index.
    Choice(usize, Vec<String>),
    /// A reference to an Obj or a behaviour on one, by the Obj's name, picked
    /// from a menu.
    Obj(String),
    /// An asset, by its path, picked from a menu.
    Asset(String),
    /// A list's header: how many items it has. Its items follow as props.
    List(usize),
    /// A `[Serializable]` table's header. Its fields follow as props.
    Group,
    /// Shown, but not edited here.
    Fixed(String),
    /// Numbers along the way, edited on a small graph.
    Curve(voxear_core::curve::Curve),
    /// Colours along the way, linear, edited on a strip.
    Gradient(voxear_core::curve::Gradient),
    /// Which of X, Y and Z, ticked each on its own: the axes a body is held
    /// on.
    Axes([bool; 3]),
}

/// The components an Obj has, in the order the Inspector shows them. While
/// playing, its scripts are the running ones.
pub fn parts(world: &World, entity: Entity) -> Vec<Part> {
    let mut parts = Vec::new();
    if world.has::<MeshRenderer>(entity) {
        parts.push(Part::Renderer);
    }
    if world.has::<Light>(entity) {
        parts.push(Part::Light);
    }
    if world.has::<Camera>(entity) {
        parts.push(Part::Camera);
    }
    if world.has::<PostVolume>(entity) {
        parts.push(Part::PostVolume);
    }
    if world.has::<ReflectionProbe>(entity) {
        parts.push(Part::ReflectionProbe);
    }
    if world.has::<ReverbProbe>(entity) {
        parts.push(Part::ReverbProbe);
    }
    if world.has::<voxear_render::Lightmap>(entity) {
        parts.push(Part::Lightmap);
    }
    if world.has::<voxear_render::LightProbeGroup>(entity) {
        parts.push(Part::LightProbeGroup);
    }
    if world.has::<WindZone>(entity) {
        parts.push(Part::WindZone);
    }
    if world.has::<voxear_engine::voxel_ropes::VoxelRope>(entity) {
        parts.push(Part::VoxelRope);
    }
    if world.has::<ParticleSystem>(entity) {
        parts.push(Part::ParticleSystem);
    }
    if world.has::<ForceField>(entity) {
        parts.push(Part::ForceField);
    }
    if world.has::<voxear_render::Smoke>(entity) {
        parts.push(Part::Smoke);
    }
    if world.has::<voxear_engine::voxel_volumes::VoxelVolumeSource>(entity) {
        parts.push(Part::VoxelVolume);
    }
    if world.has::<voxear_render::Mist>(entity) {
        parts.push(Part::Mist);
    }
    if world.has::<voxear_render::UiPanel>(entity) {
        parts.push(Part::UiPanel);
    }
    if world.has::<voxear_engine::screen_ui::ScreenUi>(entity) {
        parts.push(Part::ScreenUi);
    }
    if world.has::<voxear_engine::localized_text::LocalizedText>(entity) {
        parts.push(Part::LocalizedText);
    }
    if world.has::<voxear_engine::map::Map>(entity) {
        parts.push(Part::Map);
    }
    if world.has::<voxear_engine::map::MapMarker>(entity) {
        parts.push(Part::MapMarker);
    }
    crate::heat_props::parts(world, entity, &mut parts);
    crate::storm_props::parts(world, entity, &mut parts);
    crate::nav_props::parts(world, entity, &mut parts);
    crate::nav_props::area_parts(world, entity, &mut parts);
    crate::nav_props::link_parts(world, entity, &mut parts);
    crate::fit_props::parts(world, entity, &mut parts);
    crate::fit_props::streams_parts(world, entity, &mut parts);
    crate::road_props::parts(world, entity, &mut parts);
    crate::world_props::parts(world, entity, &mut parts);
    crate::road_props::brush_parts(world, entity, &mut parts);
    if world.has::<voxear_engine::walkable_models::Walkable>(entity) {
        parts.push(Part::Walkable);
    }
    crate::nav_props::obstacle_parts(world, entity, &mut parts);
    crate::rig_props::parts(world, entity, &mut parts);
    crate::distortion_props::parts(world, entity, &mut parts);
    crate::decal_props::parts(world, entity, &mut parts);
    crate::two_d_props::parts(world, entity, &mut parts);
    crate::nav_props::crowd_parts(world, entity, &mut parts);
    if world.has::<voxear_engine::net::NetObject>(entity) {
        parts.push(Part::NetObject);
    }
    if world.has::<voxear_engine::animation::Animator>(entity) {
        parts.push(Part::Animator);
    }
    if world.has::<voxear_engine::animation::MobMotion>(entity) {
        parts.push(Part::MobMotion);
    }
    if world.has::<voxear_engine::block_mob::BlockMob>(entity) {
        parts.push(Part::BlockMob);
    }
    if world.has::<voxear_engine::animation::MotionMatcher>(entity) {
        parts.push(Part::MotionMatcher);
    }
    if world.has::<voxear_engine::animation::BoneAttachment>(entity) {
        parts.push(Part::BoneAttachment);
    }
    if world.has::<FirstPersonView>(entity) {
        parts.push(Part::FirstPersonView);
    }
    if world.has::<Gun>(entity) {
        parts.push(Part::Gun);
    }
    if world.has::<GunHolder>(entity) {
        parts.push(Part::GunHolder);
    }
    if world.has::<GunPart>(entity) {
        parts.push(Part::GunPart);
    }
    if world.has::<Ocean>(entity) {
        parts.push(Part::Ocean);
    }
    if world.has::<Pool>(entity) {
        parts.push(Part::Pool);
    }
    if world.has::<DryArea>(entity) {
        parts.push(Part::DryArea);
    }
    if world.has::<CaveShape>(entity) {
        parts.push(Part::CaveShape);
    }
    if world.has::<CaveExit>(entity) {
        parts.push(Part::CaveExit);
    }
    if world.has::<voxear_scene::Path>(entity) {
        parts.push(Part::Path);
    }
    if world.has::<Stream>(entity) {
        parts.push(Part::Stream);
    }
    if world.has::<voxear_engine::water::Buoyancy>(entity) {
        parts.push(Part::Buoyancy);
    }
    if world.has::<Seasons>(entity) {
        parts.push(Part::Seasons);
    }
    if world.has::<FoliageInteraction>(entity) {
        parts.push(Part::FoliageInteraction);
    }
    if world.has::<Foliage>(entity) {
        parts.push(Part::Foliage);
    }
    if world.has::<voxear_terrain::Terrain>(entity) {
        parts.push(Part::Terrain);
    }
    if world.has::<voxear_terrain::blocks::BlockWorld>(entity) {
        parts.push(Part::BlockWorld);
    }
    if world.has::<voxear_render::TrackMaker>(entity) {
        parts.push(Part::TrackMaker);
    }
    if world.has::<voxear_render::WaterWake>(entity) {
        parts.push(Part::WaterWake);
    }
    if world.has::<ModelSource>(entity) {
        parts.push(Part::Model);
    }
    if world.has::<AudioSource>(entity) {
        parts.push(Part::Audio);
    }
    if world.has::<AudioListener>(entity) {
        parts.push(Part::Listener);
    }
    if world.has::<LodGroup>(entity) {
        parts.push(Part::LodGroup);
    }
    if world.has::<Collider>(entity) {
        parts.push(Part::Collider);
    }
    if world.has::<Rigidbody>(entity) {
        parts.push(Part::Rigidbody);
    }
    if world.has::<CharacterController>(entity) {
        parts.push(Part::Character);
    }
    if world.has::<Joint>(entity) {
        parts.push(Part::Joint);
    }
    if world.has::<Portal>(entity) {
        parts.push(Part::Portal);
    }
    if world.has::<Collider2D>(entity) {
        parts.push(Part::Collider2D);
    }
    if world.has::<Rigidbody2D>(entity) {
        parts.push(Part::Rigidbody2D);
    }
    if world.has::<Vehicle>(entity) {
        parts.push(Part::Vehicle);
    }
    if world.has::<Wheel>(entity) {
        parts.push(Part::Wheel);
    }
    parts.extend(specs(world, entity).into_iter().map(|spec| Part::Behaviour(spec.type_name)));
    parts
}

/// An Obj's scripts, behaviours and C# components: the running ones while
/// playing, or in edit mode the same kept as data.
pub fn specs(world: &World, entity: Entity) -> Vec<BehaviourSpec> {
    let mut specs = match (world.get::<Behaviours>(entity), world.get::<EditBehaviours>(entity)) {
        (Some(running), _) => running.0.iter().map(|b| b.spec.clone()).collect(),
        (None, Some(kept)) => kept.0.clone(),
        (None, None) => Vec::new(),
    };
    specs.extend(world.get::<SceneComponents>(entity).into_iter().flat_map(|made| made.0.iter().cloned()));
    specs
}

/// The rows a 3D Audio Source's occlusion shows: none with it off, and the
/// radius only for a volumetric one.
fn occlusion_props(occlusion: SoundOcclusion) -> Vec<Prop> {
    match occlusion {
        SoundOcclusion::Off => Vec::new(),
        SoundOcclusion::Raycast => vec![Prop::Transmission, Prop::Pathing],
        SoundOcclusion::Volumetric => vec![Prop::OcclusionRadius, Prop::Transmission, Prop::Pathing],
    }
}

/// The values a component shows. A light shows only what its kind uses; a
/// script, the fields it declares, then any others its scene sets.
pub fn props(world: &World, entity: Entity, part: &Part, types: &ScriptTypes) -> Vec<Prop> {
    match part {
        Part::Renderer => vec![Prop::Mesh, Prop::Material, Prop::LodBias, Prop::Custom],
        Part::Terrain => crate::terrain_props::props(world, entity),
        Part::BlockWorld | Part::VoxelTerrain => crate::block_props::props(world, entity),
        Part::Light => world.get::<Light>(entity).map(crate::light_inspector::props).unwrap_or_default(),
        Part::Lightmap => vec![Prop::LightmapScale, Prop::LightmapCast, Prop::LightmapReceive],
        Part::LightProbeGroup => {
            let filled = world.get::<voxear_render::LightProbeGroup>(entity).is_some_and(|group| group.fill.is_some());
            let mut props = vec![Prop::ProbeGroupFill];
            if filled {
                props.push(Prop::ProbeGroupSpacing);
            }
            props.push(Prop::ProbeGroupCount);
            props
        }
        Part::Camera => {
            // A perspective camera's field of view, or an orthographic one's size.
            let ortho = world.get::<Camera>(entity).is_some_and(|c| c.projection == voxear_render::Projection::Orthographic);
            let shape = if ortho { Prop::OrthoSize } else { Prop::FieldOfView };
            let mut props = vec![Prop::Projection, shape, Prop::Near, Prop::Exposure];
            props.extend(crate::camera_props::props(world, entity));
            props.push(Prop::CameraFollows);
            props
        }
        Part::PostVolume => vec![Prop::VolumeShape, Prop::VolumeBlend, Prop::VolumeWeight, Prop::VolumePriority],
        Part::ReverbProbe => vec![Prop::ReverbSize, Prop::ReverbSpacing],
        Part::ReflectionProbe => {
            // Only a live probe is captured every so often.
            let live = world.get::<ReflectionProbe>(entity).is_some_and(|probe| probe.update == ProbeUpdate::Live);
            let mut props = vec![Prop::ProbeUpdate];
            if live {
                props.push(Prop::ProbeInterval);
            }
            props.extend([
                Prop::ProbeBlend,
                Prop::ProbeBoxProjection,
                Prop::ProbeIntensity,
                Prop::ProbeImportance,
                Prop::ProbeResolution,
                Prop::ProbeCaptureOffset,
            ]);
            props
        }
        Part::VoxelRope => vec![Prop::VoxelRopeHangs, Prop::VoxelRopeLength, Prop::VoxelRopeStrength],
        Part::WindZone => {
            // A Global one's gusts for the plants; a Sphere's or a Box's size over the sea.
            match world.get::<WindZone>(entity).map_or(WindShape::Global, |wind| wind.shape) {
                WindShape::Global => vec![
                    Prop::WindShape,
                    Prop::WindStrength,
                    Prop::WindGusts,
                    Prop::WindGustSize,
                    Prop::WindGustSpeed,
                    Prop::WindTurbulence,
                ],
                WindShape::Sphere => vec![Prop::WindShape, Prop::WindStrength, Prop::WindWidth, Prop::WindFalloff],
                WindShape::Box => vec![Prop::WindShape, Prop::WindStrength, Prop::WindSize, Prop::WindFalloff],
            }
        }
        Part::Smoke => vec![
            Prop::SmokeSize,
            Prop::SmokeCell,
            Prop::SmokeDensity,
            Prop::SmokeColor,
            Prop::SmokeSoftness,
            Prop::SmokeWisps,
            Prop::SmokeBillows,
            Prop::SmokeSelfShadow,
            Prop::SmokeSpread,
            Prop::SmokeLasts,
            Prop::SmokeFade,
            Prop::SmokeWind,
            Prop::SmokeSeed,
            Prop::SmokePlayOnStart,
        ],
        Part::ForceField => vec![Prop::ForceKind, Prop::ForceStrength, Prop::ForceRadius],
        Part::VoxelVolume => {
            let source = world.get::<voxear_engine::voxel_volumes::VoxelVolumeSource>(entity);
            let ground = source.is_some_and(|source| source.0.ground_on);
            let endless = source.is_some_and(|source| source.0.endless);
            let generated = endless && source.is_some_and(|source| source.0.generator.is_some());
            // The brush's rows first, under its tools, then each folded section's in turn.
            let mut props = Vec::new();
            if endless {
                props.extend(crate::voxel_brush::fields(world).into_iter().map(Prop::VoxelBrush));
            }
            props.extend([Prop::VoxelSize, Prop::VoxelsPerMetre, Prop::VoxelEndless]);
            if endless {
                props.extend([
                    Prop::VoxelReach,
                    Prop::VoxelDistance,
                    Prop::VoxelHorizon,
                    Prop::VoxelRingSize,
                    Prop::VoxelGenerator,
                ]);
            }
            if generated {
                props.extend([Prop::VoxelGeneratorFloor, Prop::VoxelGeneratorAt]);
            }
            props.push(Prop::VoxelGround);
            // A generator's ground has its own hills: the volume's ground gives it grass and flowers.
            if ground && !generated {
                props.extend([Prop::VoxelGroundHeight, Prop::VoxelHills, Prop::VoxelHillSpacing]);
            }
            if ground {
                props.extend([Prop::VoxelGrass, Prop::VoxelGrassHeight, Prop::VoxelFlowers, Prop::VoxelSeed]);
            }
            if endless {
                props.push(Prop::VoxelRegrow);
            }
            if generated {
                props.extend([Prop::VoxelSea, Prop::VoxelWater]);
            }
            let finishes = source.map_or(0, |source| source.0.finishes.len());
            props.extend(crate::voxel_growth_props::finish_rows(finishes).into_iter().map(Prop::VoxelGrowth));
            if endless {
                let kinds = source.map_or(0, |source| source.0.trees.len());
                for kind in 0..kinds {
                    props.extend([Prop::VoxelTreePlant(kind), Prop::VoxelTreesPerHectare(kind)]);
                    props.extend(crate::voxel_growth_props::tree_rows(kind).map(Prop::VoxelGrowth));
                }
                props.push(Prop::VoxelTreeAdd);
                props.push(Prop::VoxelFelled);
                let growth: Vec<Prop> = source
                    .map(|source| crate::voxel_growth_props::fields(&source.0).into_iter().map(Prop::VoxelGrowth).collect())
                    .unwrap_or_default();
                let (mobs, cover): (Vec<Prop>, Vec<Prop>) =
                    growth.into_iter().partition(|prop| crate::voxel_volume_panel::section(prop) == Some("Mobs"));
                props.extend(cover);
                props.push(Prop::VoxelRocks);
                if source.is_some_and(|source| source.0.rocks.is_some()) {
                    props.extend([
                        Prop::VoxelRockSpacing,
                        Prop::VoxelRockHowOften,
                        Prop::VoxelRockSize,
                        Prop::VoxelRockHeight,
                        Prop::VoxelRockDrift,
                        Prop::VoxelRockTurn,
                        Prop::VoxelRockEmbers,
                        Prop::VoxelMostRocks,
                        Prop::VoxelRockSeed,
                    ]);
                }
                props.extend([
                    Prop::VoxelAnchor,
                    Prop::VoxelStrain,
                    Prop::VoxelBuilt,
                    Prop::VoxelMostPieces,
                    Prop::VoxelPiecesInPlane,
                ]);
                props.push(Prop::VoxelImpacts);
                if source.is_some_and(|source| source.0.impacts) {
                    props.extend([Prop::VoxelCrushFrom, Prop::VoxelImpactStrength]);
                }
                props.push(Prop::VoxelDebris);
                if source.is_some_and(|source| source.0.debris.on) {
                    props.extend([Prop::VoxelDebrisAmount, Prop::VoxelMostDebris, Prop::VoxelDebrisLasts]);
                }
                props.extend(mobs);
            }
            // An endless volume's ground has no stamps yet.
            if !endless {
                props.push(Prop::VoxelStamps);
            }
            props
        }
        Part::Mist => vec![
            Prop::MistEmitting,
            Prop::MistWidth,
            Prop::MistDensity,
            Prop::MistColor,
            Prop::MistLinger,
            Prop::MistSeed,
        ],
        Part::UiPanel => vec![
            Prop::UiPanelDocument,
            Prop::UiPanelSize,
            Prop::UiPanelPixels,
            Prop::UiPanelFaceCamera,
            Prop::UiPanelTwoSided,
            Prop::UiPanelClickable,
        ],
        Part::ScreenUi => vec![Prop::ScreenUiDocument, Prop::ScreenUiOrder],
        // Its key, its element, then a field for each value the key's text names.
        Part::LocalizedText => {
            let mut props = vec![Prop::LocalizedKey, Prop::LocalizedElement];
            let key = world.get::<voxear_engine::localized_text::LocalizedText>(entity).map(|text| text.key.clone());
            let localization = world.resource::<voxear_engine::localization::Localization>();
            let words = key.and_then(|key| Some(localization?.find(&key)?.to_string())).unwrap_or_default();
            props.extend(voxear_localization::message::names(&words).into_iter().map(Prop::LocalizedValue));
            props
        }
        Part::Map => vec![
            Prop::MapMinimap,
            Prop::MapCorner,
            Prop::MapSize,
            Prop::MapZoom,
            Prop::MapTurns,
            Prop::MapRound,
            Prop::MapTilt,
            Prop::MapOpenAction,
            Prop::MapOpenZoom,
            Prop::MapOpenSize,
            Prop::MapOpenTilt,
            Prop::MapPointer,
            Prop::MapShows,
        ],
        Part::MapMarker => {
            vec![Prop::MarkerIcon, Prop::MarkerLabel, Prop::MarkerColor, Prop::MarkerShows, Prop::MarkerEdge]
        }
        Part::Climate | Part::HeatSource | Part::HeatZone | Part::HeatBody => {
            crate::heat_props::props(world, entity, part)
        }
        Part::Storms => crate::storm_props::props(world, entity),
        Part::NavAgent => crate::nav_props::props(world, entity),
        Part::NavArea => crate::nav_props::area_props(),
        Part::NavLink => crate::nav_props::link_props(),
        Part::GroundFit => crate::fit_props::props(world, entity),
        Part::StreamsWithGround => vec![Prop::WhenUnloaded],
        Part::Road => crate::road_props::road_props(world, entity),
        Part::AreaFill => crate::road_props::area_props(),
        Part::WorldArea | Part::AreaDefaults | Part::Route | Part::RouteStop => {
            crate::world_props::props(world, entity, part)
        }
        Part::Placement => crate::road_props::placement_props(),
        Part::PrefabBrush => crate::road_props::brush_props(world, entity),
        Part::Walkable => vec![Prop::WalkableDoor],
        Part::NavObstacle => crate::nav_props::obstacle_props(),
        Part::CameraRig => crate::rig_props::props(world, entity),
        Part::Distortion => crate::distortion_props::props(world, entity),
        Part::Decal => crate::decal_props::props(world, entity),
        Part::SpriteRenderer | Part::SpriteAnimator | Part::Grid | Part::Tilemap | Part::TilemapCollider2D | Part::Light2D | Part::ShadowCaster2D | Part::PixelPerfectCamera => {
            crate::two_d_props::props(world, entity, part)
        }
        Part::CrowdMember => crate::nav_props::crowd_props(),
        Part::NetObject => vec![Prop::NetPriority, Prop::NetRange],
        // With a graph, its parameters in place of the clip and its looping.
        Part::Animator => {
            let reference = world.get::<voxear_engine::animation::Animator>(entity).map(|a| a.graph.clone());
            let graph = animator_graph(world, &reference.unwrap_or_default());
            let mut props = vec![Prop::AnimatorGraph];
            if graph.is_none() {
                props.extend([Prop::AnimatorClip, Prop::AnimatorLooping]);
            }
            props.extend([Prop::AnimatorSpeed, Prop::AnimatorBlend, Prop::AnimatorRootMotion]);
            let parameters = graph.iter().flat_map(|graph| graph.parameters.iter());
            props.extend(parameters.map(|parameter| Prop::AnimatorParameter(parameter.name.clone())));
            props
        }
        Part::MobMotion => vec![
            Prop::MobLegSwing,
            Prop::MobArmSwing,
            Prop::MobStride,
            Prop::MobBounce,
            Prop::MobIdle,
            Prop::MobLookSpeed,
            Prop::MobLookLimit,
            Prop::MobLag,
        ],
        Part::BlockMob => vec![
            Prop::BlockMobSpeed,
            Prop::BlockMobTurnSpeed,
            Prop::BlockMobSwims,
            Prop::BlockMobOpensDoors,
            Prop::BlockMobClimbs,
            Prop::BlockMobWander,
        ],
        Part::MotionMatcher => vec![
            Prop::MatcherMotionSet,
            Prop::MatcherIdleSpeed,
            Prop::MatcherSearchEvery,
            Prop::MatcherBlend,
            Prop::MatcherTurnRate,
            Prop::MatcherTurnToMovement,
            Prop::MatcherLegTurn,
            Prop::MatcherMatchSpeed,
            Prop::MatcherRootMotion,
            Prop::MatcherFootLocking,
            Prop::MatcherSearchOn,
            Prop::MatcherDebug,
        ],
        Part::BoneAttachment => vec![Prop::AttachBone, Prop::AttachOffset, Prop::AttachTurn, Prop::AttachHide],
        Part::FirstPersonView => vec![
            Prop::ViewMouseLook,
            Prop::ViewSensitivity,
            Prop::ViewPitchLimits,
            Prop::ViewBob,
            Prop::ViewEyes,
            Prop::ViewTurnObj,
            Prop::ViewLean,
            Prop::ViewTwist,
            Prop::ViewHideHead,
        ],
        Part::Gun => vec![
            Prop::GunKind,
            Prop::GunHandling,
            Prop::GunMass,
            Prop::GunLength,
            Prop::GunFireRate,
            Prop::GunRecoil,
            Prop::GunGripAt,
            Prop::GunGripTurn,
            Prop::GunSupportAt,
            Prop::GunSupportTurn,
            Prop::GunRearSight,
            Prop::GunFrontSight,
            Prop::GunEyeRelief,
            Prop::GunAimFov,
            Prop::GunMuzzle,
            Prop::GunButt,
        ],
        Part::GunHolder => vec![
            Prop::HolderHip,
            Prop::HolderHipTurn,
            Prop::HolderShoulder,
            Prop::HolderAimTime,
            Prop::HolderSway,
            Prop::HolderBob,
            Prop::HolderBreathing,
            Prop::HolderWallCheck,
            Prop::HolderBaseOnly,
        ],
        Part::GunPart => vec![
            Prop::PartRole,
            Prop::PartBone,
            Prop::PartMotion,
            Prop::PartAxis,
            Prop::PartAmount,
            Prop::PartPivot,
            Prop::PartHandle,
            Prop::PartThenPull,
        ],
        Part::ParticleSystem => {
            let system = world.get::<ParticleSystem>(entity).copied().unwrap_or_default();
            // Playing an effect, its own settings are not used: only which effect, and what that shows to set.
            if system.effect.is_some() {
                let mut props = vec![Prop::ParticleEffect];
                props.extend(crate::particle_fx_props::props(world, entity, &system));
                return props;
            }
            let shape = system.shape;
            let mut props = vec![
                Prop::ParticleEffect,
                Prop::ParticleDuration,
                Prop::ParticleDelay,
                Prop::ParticleLooping,
                Prop::ParticleRate,
                Prop::ParticleBurst,
                Prop::ParticleEmitRoom,
                Prop::ParticleLifetime,
                Prop::ParticleSpeed,
                Prop::ParticleSpeedCurve,
                Prop::ParticleSize,
                Prop::ParticleSizeEnd,
                Prop::ParticleSizeCurve,
                Prop::ParticleColor,
                Prop::ParticleOpacity,
                Prop::ParticleColorEnd,
                Prop::ParticleOpacityEnd,
                Prop::ParticleColorGradient,
                Prop::ParticleOpacityCurve,
                Prop::ParticleIntensity,
                Prop::ParticleBlend,
                Prop::ParticleLit,
                Prop::ParticleMesh,
            ];
            if system.blend == ParticleBlend::Alpha && system.mesh.is_none() {
                let after_blend = props.iter().position(|row| *row == Prop::ParticleBlend).map_or(0, |at| at + 1);
                props.insert(after_blend, Prop::ParticleAnyOrder);
            }
            if system.mesh.is_some() {
                props.extend([Prop::ParticleCastShadows, Prop::ParticleMeshLodBias]);
            } else if system.blend != ParticleBlend::Distortion {
                props.push(Prop::ParticleShadowDensity);
            }
            // A distorting system bends the picture behind it in place of drawing colour.
            if system.blend == ParticleBlend::Distortion {
                props.extend([Prop::ParticleDistortionShape, Prop::ParticleDistortionStrength, Prop::ParticleDistortionSplit]);
                if matches!(system.distortion.shape, DistortionShape::Ring | DistortionShape::Ripple) {
                    props.push(Prop::ParticleDistortionWidth);
                }
            }
            // A mesh is drawn with its own material, whole: only a flat particle has a picture, soft edges and a
            // stretch along its way.
            if system.mesh.is_none() {
                props.extend([Prop::ParticleSoftness, Prop::ParticleTexture]);
                // How many pictures a project's picture holds; a built-in one knows.
                if matches!(system.texture, ParticleTexture::Asset(_)) {
                    props.push(Prop::ParticleTiles);
                    // Lit from six sides, when it is lit, or glowing by its temperature, by a second picture.
                    if system.lit || system.emission > 0.0 {
                        props.push(Prop::ParticleLightMap);
                    }
                }
                // A texture with maps from six sides: whether they light it, and how its temperature glows.
                let maps = match system.texture {
                    ParticleTexture::Builtin(builtin) => builtin == BuiltinTexture::Puff || BuiltinTexture::FLIPBOOKS.contains(&builtin),
                    ParticleTexture::Asset(_) => matches!(system.light_map, ParticleTexture::Asset(_)),
                };
                if maps && system.lit {
                    props.push(Prop::ParticleSixWay);
                }
                if maps && system.texture != ParticleTexture::Builtin(BuiltinTexture::Puff) {
                    props.push(Prop::ParticleEmission);
                    if system.emission > 0.0 {
                        props.push(Prop::ParticleEmissionRamp);
                    }
                }
                // A round dot looks the same however it is turned.
                if !system.texture.is_builtin(BuiltinTexture::Dot) {
                    props.push(Prop::ParticleAnimate);
                    // Motion vectors for a flipbook played through: a built-in one's own, a project's worked out
                    // or its own map.
                    let flipbook = match system.texture {
                        ParticleTexture::Builtin(builtin) => BuiltinTexture::FLIPBOOKS.contains(&builtin),
                        ParticleTexture::Asset(_) => true,
                    };
                    if flipbook && system.animate {
                        props.push(Prop::ParticleMotionVectors);
                        if system.motion_vectors {
                            if matches!(system.texture, ParticleTexture::Asset(_)) {
                                props.push(Prop::ParticleMotionMap);
                            }
                            props.push(Prop::ParticleMotionStrength);
                        }
                    }
                    props.push(Prop::ParticleUpright);
                }
                props.push(Prop::ParticleStretch);
                // Smoke and mist, put into the fog volume rather than drawn.
                if system.blend == ParticleBlend::Alpha && system.trails == ParticleTrails::Off {
                    props.push(Prop::ParticleFogVolume);
                }
            }
            props.push(Prop::ParticleTrails);
            // How wide its trails are only while it leaves any, and how long only a tail, as a ribbon is as long as
            // its particles live.
            props.extend(match system.trails {
                ParticleTrails::Off => vec![],
                ParticleTrails::Particles => vec![Prop::ParticleTrailTime, Prop::ParticleTrailWidth],
                // A picture along the ribbon, where it has one.
                ParticleTrails::Ribbon if system.texture.is_builtin(BuiltinTexture::Dot) => {
                    vec![Prop::ParticleTrailWidth]
                }
                ParticleTrails::Ribbon => vec![Prop::ParticleTrailWidth, Prop::ParticleRibbonPicture],
            });
            props.push(Prop::ParticleGraph);
            props.extend(crate::particle_fx_props::graph_props(world, &system));
            props.push(Prop::ParticleLight);
            // How far its light reaches only while it casts one.
            if system.light > 0.0 {
                props.push(Prop::ParticleLightRange);
            }
            props.push(Prop::ParticleShape);
            // Only what its shape uses.
            props.extend(match shape {
                EmitShape::Point => vec![],
                EmitShape::Sphere => vec![Prop::ParticleRadius],
                EmitShape::Cone => vec![Prop::ParticleRadius, Prop::ParticleAngle],
                EmitShape::Box => vec![Prop::ParticleBoxSize],
            });
            props.extend([Prop::ParticleGravity, Prop::ParticleDrag, Prop::ParticleSpin, Prop::ParticleSpace]);
            props.extend([Prop::ParticleWind, Prop::ParticleTurbulence]);
            // How wide its swirls are only while there are any.
            if system.turbulence > 0.0 {
                props.push(Prop::ParticleTurbulenceSize);
            }
            props.extend([Prop::ParticleForces, Prop::ParticleCollision]);
            // How they come off what they meet only while they meet anything.
            if system.collision != ParticleCollision::Off {
                props.extend([Prop::ParticleBounce, Prop::ParticleFriction, Prop::ParticleLifeLost, Prop::ParticleHitEvents]);
            }
            props.extend(crate::decal_props::particle_props(&system));
            props.extend([Prop::ParticleSheltered, Prop::ParticleSeed, Prop::ParticleSimulated]);
            props.extend([Prop::ParticleOffScreen, Prop::ParticleLodDistance, Prop::ParticleMaxDistance]);
            props.extend(crate::particle_fx_props::props(world, entity, &system));
            props
        }
        // The swell and wind only for Custom weather: the others set their own.
        Part::Ocean => {
            let custom = world.get::<Ocean>(entity).is_some_and(|ocean| ocean.weather == Weather::Custom);
            let mut props = vec![Prop::OceanWeather, Prop::OceanWindSource, Prop::OceanTransition];
            if custom {
                props.extend([Prop::OceanSwellWind, Prop::OceanSwellFetch, Prop::OceanWind, Prop::OceanFetch]);
            }
            props.extend([
                Prop::OceanWaveScale,
                Prop::OceanChoppiness,
                Prop::OceanDeep,
                Prop::OceanScatter,
                Prop::OceanFoam,
                Prop::OceanSpray,
                Prop::OceanClarity,
                Prop::OceanMurk,
                Prop::OceanShores,
                Prop::OceanFoamTrails,
                Prop::OceanFoam3d,
                Prop::OceanLightBending,
                Prop::OceanLightShafts,
                Prop::OceanWetLens,
                Prop::OceanFineRipples,
                Prop::OceanSpecks,
                Prop::OceanWetEdges,
            ]);
            props
        }
        // Water's colours only for water, lava's cooling only for lava.
        Part::Pool => {
            let water = world.get::<Pool>(entity).is_some_and(|pool| pool.liquid == Liquid::Water);
            let mut props = vec![Prop::PoolSize, Prop::PoolDepth, Prop::PoolLiquid];
            match water {
                true => props.extend([Prop::PoolWaves, Prop::PoolDeep, Prop::PoolScatter, Prop::PoolClarity, Prop::PoolMurk]),
                false => props.extend([Prop::PoolCooling, Prop::PoolGlow]),
            }
            props
        }
        Part::Path => vec![Prop::PathPoints, Prop::PathClosed],
        Part::Buoyancy => vec![Prop::BuoyancySubmerged, Prop::BuoyancyDrag, Prop::BuoyancyAngularDrag],
        Part::Stream => {
            let water = world.get::<Stream>(entity).is_some_and(|stream| stream.liquid == Liquid::Water);
            let mut props = vec![Prop::StreamLiquid, Prop::StreamDepth, Prop::StreamSpeed];
            match water {
                true => props.extend([Prop::StreamRapids, Prop::StreamDeep, Prop::StreamScatter, Prop::StreamClarity, Prop::StreamMurk]),
                false => props.extend([Prop::StreamCooling, Prop::StreamGlow]),
            }
            props
        }
        // Each shape's own measures: a box's three sides, a ball's width, a capsule's width and height.
        Part::DryArea => match world.get::<DryArea>(entity).map_or(DryShape::Box, |dry| dry.shape) {
            DryShape::Box => vec![Prop::DryShape, Prop::DrySize, Prop::DryBilge, Prop::DryBilgeOn],
            DryShape::Sphere => vec![Prop::DryShape, Prop::DryWidth, Prop::DryBilge, Prop::DryBilgeOn],
            DryShape::Capsule => {
                vec![Prop::DryShape, Prop::DryWidth, Prop::DryHeight, Prop::DryBilge, Prop::DryBilgeOn]
            }
            DryShape::Mesh => vec![Prop::DryShape, Prop::DryMesh, Prop::DryBilge, Prop::DryBilgeOn],
        },
        Part::CaveShape => vec![Prop::CaveForm, Prop::CaveMode, Prop::CaveSize, Prop::CaveChance, Prop::CaveMargin],
        Part::CaveExit => Vec::new(),
        // The look of the season the year is nearest, under the choice of it.
        Part::Seasons => {
            let season = world.get::<Seasons>(entity).map_or(Season::Summer, |seasons| seasons.season());
            vec![
                Prop::TimeOfYear,
                Prop::Season,
                Prop::SeasonColor(season),
                Prop::SeasonColorAmount(season),
                Prop::SeasonSnow(season),
                Prop::SeasonVariation,
                Prop::SeasonPatchSize,
                Prop::Dryness,
                Prop::DryColor,
                Prop::Wetness,
                Prop::GroundCover,
            ]
        }
        Part::FoliageInteraction => vec![Prop::PushRadius, Prop::PushStrength],
        Part::TrackMaker => vec![Prop::TrackWidth, Prop::TrackDepth],
        Part::WaterWake => vec![Prop::WakeSize, Prop::WakeStrength, Prop::WakeFoam],
        Part::Foliage => {
            let mut props = vec![Prop::FoliageDraw, Prop::FoliageFade, Prop::FoliageShadow, Prop::FoliageImpostors];
            if world.get::<Foliage>(entity).is_some_and(|f| f.impostors == Impostors::From) {
                props.push(Prop::FoliageImpostorDistance);
            }
            if world.get::<Foliage>(entity).is_some_and(|f| f.impostors != Impostors::Off) {
                props.push(Prop::FoliageVoxelImpostors);
            }
            props.extend([Prop::FoliageHealthy, Prop::FoliageDry, Prop::FoliageSpread]);
            crate::plants_props::props(world, entity, props)
        }
        Part::Model => {
            let mut props = vec![Prop::ModelAsset, Prop::ModelTint];
            // A mask's other tints, where a part's material has one.
            if world.get::<ModelRenderer>(entity).is_some_and(|drawn| drawn.masked) {
                props.extend([Prop::ModelTint2, Prop::ModelTint3]);
            }
            // A box model's sheet, which a picture of its layout can take the place of.
            if world.get::<ModelRenderer>(entity).is_some_and(|drawn| drawn.box_model) {
                props.push(Prop::ModelSheet);
            }
            props.extend([
                Prop::ModelGlow,
                Prop::ModelCustom,
                Prop::ModelFollow,
                Prop::ModelLodBias,
                Prop::ModelFarMesh,
                Prop::ModelParts,
            ]);
            let shapes = voxear_engine::model_renderers::shape_names(world, entity);
            props.extend(shapes.into_iter().map(Prop::ModelShape));
            props
        }
        Part::Audio => {
            let mut props =
                vec![Prop::Sound, Prop::SoundVolume, Prop::Pitch, Prop::Loop, Prop::PlayOnStart, Prop::SoundBus];
            props.push(Prop::SoundSpace);
            let source = world.get::<AudioSource>(entity).copied().unwrap_or_default();
            if source.space == SoundSpace::ThreeD {
                props.extend([Prop::MinDistance, Prop::MaxDistance, Prop::DopplerLevel, Prop::Occlusion]);
                props.extend(occlusion_props(source.occlusion));
                props.push(Prop::ReverbSend);
            }
            props
        }
        Part::Listener => Vec::new(),
        // A collider shows the sizes its shape uses; a mesh is the Obj's own, at its own middle.
        Part::Collider => {
            let shape = world.get::<Collider>(entity).map_or(ColliderShape::Box, |c| c.shape);
            let mut props = vec![Prop::ColliderShape];
            props.extend(match shape {
                ColliderShape::Box => vec![Prop::ColliderCenter, Prop::ColliderSize],
                ColliderShape::Sphere => vec![Prop::ColliderCenter, Prop::ColliderRadius],
                ColliderShape::Capsule => vec![Prop::ColliderCenter, Prop::ColliderRadius, Prop::ColliderHeight],
                ColliderShape::Mesh => vec![Prop::ColliderConvex],
            });
            props.extend([Prop::ColliderTrigger, Prop::Friction, Prop::Bounciness, Prop::AcousticMaterial]);
            props
        }
        Part::Rigidbody => {
            vec![
                Prop::Mass,
                Prop::Kinematic,
                Prop::UseGravity,
                Prop::Drag,
                Prop::AngularDrag,
                Prop::Continuous,
                Prop::Breaks,
                Prop::FreezePosition,
                Prop::FreezeRotation,
            ]
        }
        Part::Character => {
            vec![
                Prop::CharacterHeight,
                Prop::CharacterRadius,
                Prop::SlopeLimit,
                Prop::StepOffset,
                Prop::WaterPush,
                Prop::CharacterClimbs,
                Prop::CharacterClimbSpeed,
                Prop::CharacterFreezePosition,
                Prop::CharacterFreezeRotation,
            ]
        }
        // A joint shows the axis a hinge turns about, and limits for what has them.
        Part::Joint => {
            let joint = world.get::<Joint>(entity).copied().unwrap_or_default();
            let mut props = vec![Prop::JointKind, Prop::JointConnected, Prop::JointAnchor];
            if joint.kind == JointType::Hinge {
                props.push(Prop::JointAxis);
            }
            if matches!(joint.kind, JointType::Hinge | JointType::Distance) {
                props.push(Prop::JointLimited);
                if joint.limits.is_some() {
                    props.extend([Prop::JointMin, Prop::JointMax]);
                }
            }
            props
        }
        // A Portal shows its own view distance where it has one.
        Part::Portal => {
            let mut props = vec![Prop::PortalTo, Prop::PortalSize, Prop::PortalOpen, Prop::PortalMist];
            // Which layers' Objs go through it, a row for each the project names.
            let layers = world.resource::<voxear_scene::Layers>();
            for layer in 0..voxear_scene::LAYER_COUNT as u8 {
                let name = layers.map_or(if layer == 0 { "Default" } else { "" }, |layers| layers.name(layer));
                if !name.is_empty() {
                    props.push(Prop::PortalPass(layer, name.to_string()));
                }
            }
            props.push(Prop::PortalViewFrom);
            if world.get::<Portal>(entity).is_some_and(|portal| portal.view_distance.is_some()) {
                props.push(Prop::PortalViewDistance);
            }
            props.push(Prop::PortalLight);
            props
        }
        Part::Collider2D => {
            let shape = world.get::<Collider2D>(entity).map_or(ColliderShape2D::Box, |c| c.shape);
            let mut props = vec![Prop::Shape2D, Prop::Offset2D];
            props.extend(match shape {
                ColliderShape2D::Box => vec![Prop::Size2D],
                ColliderShape2D::Circle => vec![Prop::Radius2D],
                ColliderShape2D::Capsule => vec![Prop::Radius2D, Prop::Height2D],
            });
            props.extend([Prop::Trigger2D, Prop::Friction2D, Prop::Bounciness2D]);
            props
        }
        Part::Rigidbody2D => vec![
            Prop::Mass2D,
            Prop::Kinematic2D,
            Prop::GravityScale,
            Prop::Drag2D,
            Prop::AngularDrag2D,
            Prop::FixedRotation,
            Prop::Continuous2D,
        ],
        Part::Vehicle => vec![
            Prop::VehicleKind,
            Prop::MaxTorque,
            Prop::MinRpm,
            Prop::MaxRpm,
            Prop::Automatic,
            Prop::Gears,
            Prop::FirstGear,
            Prop::TopGear,
            Prop::AntiRoll,
            Prop::TorqueCurve,
            Prop::VehicleDebug,
        ],
        Part::Wheel => vec![
            Prop::WheelRadius,
            Prop::WheelWidth,
            Prop::Suspension,
            Prop::Spring,
            Prop::Damping,
            Prop::SteerAngle,
            Prop::Powered,
            Prop::WheelBrake,
            Prop::Handbrake,
            Prop::Grip,
            Prop::SideGrip,
            Prop::WheelFriction,
            Prop::WheelSideFriction,
        ],
        // Each level's Objs and a place to add another, then where it ends, which the last has only when the
        // group hides past it.
        Part::LodGroup => {
            let Some(group) = world.get::<LodGroup>(entity) else { return Vec::new() };
            let mut props = vec![Prop::LodMeasure];
            for (level, at) in group.levels.iter().enumerate() {
                props.extend((0..at.objs.len()).map(|index| Prop::LodObj(level, index)));
                props.push(Prop::LodAdd(level));
                if group.cull || level + 1 < group.levels.len() {
                    props.push(Prop::LodUntil(level));
                }
            }
            props.push(Prop::LodCull);
            props
        }
        Part::Behaviour(behaviour) => {
            let mut rows = Vec::new();
            let declared = types.behaviour(behaviour);
            for field in declared.into_iter().flat_map(|b| b.fields.iter()) {
                fields::expand(world, types, entity, behaviour, vec![Step::Key(field.name.clone())], &mut rows);
            }
            // Values the scene sets that the script does not declare, or before it is described.
            let spec = specs(world, entity).into_iter().find(|s| s.type_name == *behaviour);
            let unknown =
                spec.iter().flat_map(|s| s.fields.keys()).filter(|key| declared.is_none_or(|b| b.field(key).is_none()));
            rows.extend(unknown.map(|key| vec![Step::Key(key.clone())]).collect::<Vec<_>>());
            rows.into_iter().map(|path| Prop::Field { behaviour: behaviour.clone(), path }).collect()
        }
    }
}

/// What a prop's row says.
pub fn label(prop: &Prop) -> String {
    let label = match prop {
        Prop::Heat(field) => return crate::heat_props::label(*field),
        Prop::ParticleEffectField(field) => return crate::particle_fx_props::label(*field),
        Prop::ParticleGraphValue { name, .. } => return name.clone(),
        Prop::Storm(field) => return crate::storm_props::label(*field),
        Prop::Nav(field) => return crate::nav_props::label(*field),
        Prop::NavArea(field) => return crate::nav_props::area_label(*field),
        Prop::NavLink(field) => return crate::nav_props::link_label(*field),
        Prop::GroundFit(field) => return crate::fit_props::label(*field),
        Prop::WhenUnloaded => return "When Unloaded".into(),
        Prop::Road(field) => return crate::road_props::road_label(*field),
        Prop::AreaFill(field) => return crate::road_props::area_label(*field),
        Prop::World(field) => return crate::world_props::label(*field),
        Prop::Placement(field) => return crate::road_props::placement_label(*field),
        Prop::PrefabBrush(field) => return crate::road_props::brush_label(*field),
        Prop::VoxelBrush(field) => return crate::voxel_brush::label(*field).into(),
        Prop::VoxelGrowth(field) => return crate::voxel_growth_props::label(*field),
        Prop::WalkableDoor => return "Door".into(),
        Prop::NavObstacle(field) => return crate::nav_props::obstacle_label(*field),
        Prop::Rig(field) => return crate::rig_props::label(*field),
        Prop::Distortion(field) => return crate::distortion_props::label(*field),
        Prop::Decal(field) => return crate::decal_props::label(*field),
        Prop::TwoD(field) => return crate::two_d_props::label(*field),
        Prop::CrowdMember(field) => return crate::nav_props::crowd_label(*field),
        Prop::Terrain(field) => crate::terrain_props::label(*field),
        Prop::BlockWorld(field) => crate::block_props::label(*field),
        Prop::Plants(field) => crate::plants_props::label(*field),
        Prop::Mesh => "Mesh",
        Prop::Material => "Material",
        Prop::LodBias => "LOD Bias",
        Prop::Custom => "Custom",
        Prop::LightKind => "Type",
        Prop::LightAppearance => "Appearance",
        Prop::LightColor => "Colour",
        Prop::LightTemperature => "Temperature",
        Prop::Intensity => "Intensity",
        Prop::Range => "Range",
        Prop::SpotInner => "Inner angle",
        Prop::SpotOuter => "Outer angle",
        Prop::LightWidth => "Width",
        Prop::LightHeight => "Height",
        Prop::LightRadius => "Radius",
        Prop::LightLength => "Length",
        Prop::LightCookie => "Cookie",
        Prop::LightCookieSize => "Cookie size",
        Prop::LightProfile => "IES profile",
        Prop::LightShadows => "Shadows",
        Prop::LightSoftShadows => "Soft shadows",
        Prop::LightFarGlow => "Far glow",
        Prop::LightSoftness => "Shadow softness",
        Prop::LightShadowTint => "Shadow tint",
        Prop::LightBody => "Sky body",
        Prop::LightMode => "Mode",
        Prop::LightmapScale => "Scale in lightmap",
        Prop::LightmapCast => "Casts",
        Prop::LightmapReceive => "Receives",
        Prop::ProbeGroupFill => "Fill box",
        Prop::ProbeGroupSpacing => "Spacing",
        Prop::ProbeGroupCount => "Probes",
        Prop::VolumeShape => "Shape",
        Prop::VolumeBlend => "Blend distance",
        Prop::VolumeWeight => "Weight",
        Prop::VolumePriority => "Priority",
        Prop::ProbeUpdate => "Update",
        Prop::ProbeInterval => "Interval",
        Prop::ProbeBlend => "Blend Distance",
        Prop::ProbeBoxProjection => "Box Projection",
        Prop::ProbeIntensity => "Intensity",
        Prop::ProbeImportance => "Importance",
        Prop::ReverbSize => "Size",
        Prop::ReverbSpacing => "Spacing",
        Prop::ProbeResolution => "Resolution",
        Prop::ProbeCaptureOffset => "Capture Offset",
        Prop::VoxelRopeHangs => "Hangs",
        Prop::VoxelRopeLength => "Length",
        Prop::VoxelRopeStrength => "Strength",
        Prop::WindStrength => "Strength",
        Prop::WindGusts => "Gusts",
        Prop::WindGustSize => "Gust size",
        Prop::WindGustSpeed => "Gust speed",
        Prop::WindShape => "Shape",
        Prop::WindSize => "Size",
        Prop::WindWidth => "Width",
        Prop::WindFalloff => "Falloff",
        Prop::WindTurbulence => "Turbulence",
        Prop::ParticleDuration => "Duration",
        Prop::ParticleLooping => "Looping",
        Prop::ParticleRate => "Rate",
        Prop::ParticleBurst => "Burst",
        Prop::ParticleEmitRoom => "Emit Room",
        Prop::ParticleOffScreen => "Off Screen",
        Prop::ParticleLodDistance => "LOD Distance",
        Prop::ParticleMaxDistance => "Max Distance",
        Prop::ParticleLifetime => "Lifetime",
        Prop::ParticleSpeed => "Speed",
        Prop::ParticleSize => "Size",
        Prop::ParticleSizeEnd => "End Size",
        Prop::ParticleColor => "Colour",
        Prop::ParticleOpacity => "Opacity",
        Prop::ParticleColorEnd => "End Colour",
        Prop::ParticleOpacityEnd => "End Opacity",
        Prop::ParticleIntensity => "Intensity",
        Prop::ParticleBlend => "Blend",
        Prop::ParticleLit => "Lit",
        Prop::ParticleSoftness => "Softness",
        Prop::ParticleShape => "Shape",
        Prop::ParticleRadius => "Radius",
        Prop::ParticleAngle => "Angle",
        Prop::ParticleBoxSize => "Box Size",
        Prop::ParticleGravity => "Gravity",
        Prop::ParticleDrag => "Drag",
        Prop::ParticleSpin => "Spin",
        Prop::ParticleSeed => "Seed",
        Prop::ParticleSizeCurve => "Size Over Life",
        Prop::ParticleOpacityCurve => "Opacity Over Life",
        Prop::ParticleSpeedCurve => "Speed Over Life",
        Prop::ParticleColorGradient => "Colour Over Life",
        Prop::ParticleSpace => "Space",
        Prop::ParticleWind => "Wind",
        Prop::ParticleTurbulence => "Turbulence",
        Prop::ParticleTurbulenceSize => "Turbulence Size",
        Prop::ParticleCollision => "Collision",
        Prop::ParticleBounce => "Bounce",
        Prop::ParticleFriction => "Friction",
        Prop::ParticleLifeLost => "Life Lost",
        Prop::ParticleForces => "Forces",
        Prop::ParticleSimulated => "Simulated",
        Prop::ParticleEffect => "Effect",
        Prop::ParticleTexture => "Texture",
        Prop::ParticleTiles => "Tiles",
        Prop::ParticleAnimate => "Animate",
        Prop::ParticleMotionVectors => "Motion Vectors",
        Prop::ParticleMotionMap => "Motion Map",
        Prop::ParticleMotionStrength => "Motion Strength",
        Prop::ParticleStretch => "Stretch",
        Prop::ParticleDelay => "Delay",
        Prop::ParticleLightMap => "Light Map",
        Prop::ParticleLight => "Light",
        Prop::ParticleSixWay => "Six-Way Lighting",
        Prop::ParticleEmission => "Emission",
        Prop::ParticleEmissionRamp => "Emission Ramp",
        Prop::ParticleLightRange => "Light Range",
        Prop::ParticleMesh => "Mesh",
        Prop::ParticleCastShadows => "Cast Shadows",
        Prop::ParticleAnyOrder => "Any Order",
        Prop::ParticleMeshLodBias => "Mesh LOD Bias",
        Prop::ParticleShadowDensity => "Shadow Density",
        Prop::ParticleTrails => "Trails",
        Prop::ParticleTrailTime => "Trail Time",
        Prop::ParticleTrailWidth => "Trail Width",
        Prop::ParticleRibbonPicture => "Ribbon Picture",
        Prop::ParticleHitEvents => "Hit Events",
        Prop::ParticleSheltered => "Sheltered",
        Prop::ParticleUpright => "Upright",
        Prop::ParticleFogVolume => "Fog Volume",
        Prop::ParticleDistortionShape => "Distortion",
        Prop::ParticleDistortionStrength => "Strength",
        Prop::ParticleDistortionSplit => "Colour Split",
        Prop::ParticleDistortionWidth => "Ring Width",
        Prop::ParticleGraph => "Graph",
        Prop::ForceKind => "Kind",
        Prop::ForceStrength => "Strength",
        Prop::ForceRadius => "Radius",
        Prop::SmokeSize => "Size",
        Prop::SmokeCell => "Cell Size",
        Prop::SmokeDensity => "Density",
        Prop::SmokeColor => "Colour",
        Prop::SmokeSoftness => "Softness",
        Prop::SmokeWisps => "Wisps",
        Prop::SmokeBillows => "Billows",
        Prop::SmokeWind => "Wind",
        Prop::SmokeSelfShadow => "Self Shadow",
        Prop::SmokeSpread => "Spread Time",
        Prop::SmokeLasts => "Lasts",
        Prop::SmokeFade => "Disperse Time",
        Prop::SmokeSeed => "Seed",
        Prop::SmokePlayOnStart => "Play On Start",
        Prop::VoxelSize => "Size",
        Prop::VoxelsPerMetre => "Voxels a Metre",
        Prop::VoxelEndless => "Endless",
        Prop::VoxelReach => "Reach",
        Prop::VoxelDistance => "Distance",
        Prop::VoxelRingSize => "Ring Size",
        Prop::VoxelHorizon => "Horizon",
        Prop::VoxelGenerator => "Generator",
        Prop::VoxelGeneratorFloor => "Floor",
        Prop::VoxelGeneratorAt => "Offset",
        Prop::VoxelSea => "Sea",
        Prop::VoxelWater => "Water",
        Prop::VoxelFelled => "Felled",
        Prop::VoxelRegrow => "Regrow",
        Prop::VoxelRocks => "Rocks",
        Prop::VoxelRockSpacing => "Spacing",
        Prop::VoxelRockHowOften => "How Often",
        Prop::VoxelRockSize => "Size",
        Prop::VoxelRockHeight => "Height",
        Prop::VoxelRockDrift => "Drift",
        Prop::VoxelRockTurn => "Turn",
        Prop::VoxelRockEmbers => "Embers",
        Prop::VoxelMostRocks => "Most",
        Prop::VoxelRockSeed => "Seed",
        Prop::VoxelAnchor => "Anchor",
        Prop::VoxelStrain => "Strain",
        Prop::VoxelBuilt => "Built Of",
        Prop::VoxelMostPieces => "Most Pieces",
        Prop::VoxelPiecesInPlane => "Pieces In Plane",
        Prop::VoxelImpacts => "Impacts",
        Prop::VoxelCrushFrom => "Crush From (J)",
        Prop::VoxelImpactStrength => "Impact Strength",
        Prop::VoxelDebris => "Debris",
        Prop::VoxelDebrisAmount => "Debris Amount",
        Prop::VoxelMostDebris => "Most Debris",
        Prop::VoxelDebrisLasts => "Debris Lasts (s)",
        Prop::VoxelGround => "Own Ground",
        Prop::VoxelGroundHeight => "Ground Height",
        Prop::VoxelHills => "Hills",
        Prop::VoxelHillSpacing => "Hill Spacing",
        Prop::VoxelGrass => "Grass",
        Prop::VoxelGrassHeight => "Grass Height",
        Prop::VoxelFlowers => "Flowers",
        Prop::VoxelSeed => "Seed",
        Prop::VoxelStamps => "Stamps",
        Prop::VoxelTreePlant(0) => "Trees",
        Prop::VoxelTreePlant(_) => "",
        Prop::VoxelTreesPerHectare(_) => "A Hectare",
        Prop::VoxelTreeAdd => "Add Tree",
        Prop::MistEmitting => "Emitting",
        Prop::NetPriority => "Priority",
        Prop::NetRange => "Range",
        Prop::MistWidth => "Width",
        Prop::MistDensity => "Density",
        Prop::MistColor => "Colour",
        Prop::MistLinger => "Linger",
        Prop::MistSeed => "Seed",
        Prop::UiPanelDocument => "Document",
        Prop::UiPanelSize => "Size",
        Prop::UiPanelPixels => "Pixels per Metre",
        Prop::UiPanelFaceCamera => "Face Camera",
        Prop::UiPanelTwoSided => "Two Sided",
        Prop::UiPanelClickable => "Clickable",
        Prop::ScreenUiDocument => "Document",
        Prop::ScreenUiOrder => "Order",
        Prop::LocalizedKey => "Key",
        Prop::LocalizedElement => "Element",
        Prop::LocalizedValue(name) => return nice_name(name),
        Prop::MapMinimap => "Minimap",
        Prop::MapCorner => "Corner",
        Prop::MapSize => "Size",
        Prop::MapZoom => "Zoom",
        Prop::MapTurns => "Turn With View",
        Prop::MapRound => "Round",
        Prop::MapTilt => "Tilt",
        Prop::MapOpenZoom => "Map Zoom",
        Prop::MapOpenAction => "Open Map",
        Prop::MapShows => "Shows",
        Prop::MapOpenSize => "Map Size",
        Prop::MapOpenTilt => "Map Tilt",
        Prop::MapPointer => "Pointer Control",
        Prop::MarkerIcon => "Icon",
        Prop::MarkerLabel => "Label",
        Prop::MarkerColor => "Colour",
        Prop::MarkerShows => "Shows On",
        Prop::MarkerEdge => "Stay At Edge",
        Prop::AnimatorClip => "Clip",
        Prop::AnimatorSpeed => "Speed",
        Prop::AnimatorLooping => "Looping",
        Prop::AnimatorBlend => "Blend Time",
        Prop::AnimatorRootMotion => "Root Motion",
        Prop::AnimatorGraph => "Graph",
        Prop::AnimatorParameter(name) => return nice_name(name),
        Prop::MobLegSwing => "Leg Swing",
        Prop::MobArmSwing => "Arm Swing",
        Prop::MobStride => "Stride",
        Prop::MobBounce => "Bounce",
        Prop::MobIdle => "Idle",
        Prop::MobLookSpeed => "Look Speed",
        Prop::MobLookLimit => "Look Limit",
        Prop::MobLag => "Lag",
        Prop::BlockMobSpeed => "Speed",
        Prop::BlockMobTurnSpeed => "Turn Speed",
        Prop::BlockMobSwims => "Swims",
        Prop::BlockMobOpensDoors => "Opens Doors",
        Prop::BlockMobClimbs => "Climbs",
        Prop::BlockMobWander => "Wander",
        Prop::MatcherMotionSet => "Motion Set",
        Prop::MatcherRootMotion => "Root Motion",
        Prop::MatcherIdleSpeed => "Idle Speed",
        Prop::MatcherSearchEvery => "Search Every",
        Prop::MatcherBlend => "Blend Time",
        Prop::MatcherTurnRate => "Turn Rate",
        Prop::MatcherTurnToMovement => "Turn To Movement",
        Prop::MatcherLegTurn => "Leg Turn",
        Prop::MatcherMatchSpeed => "Match Speed",
        Prop::MatcherFootLocking => "Foot Locking",
        Prop::MatcherSearchOn => "Search On",
        Prop::MatcherDebug => "Debug",
        Prop::AttachBone => "Bone",
        Prop::AttachOffset => "Offset",
        Prop::AttachTurn => "Turn With Bone",
        Prop::AttachHide => "Hide Bone",
        Prop::ViewMouseLook => "Mouse Look",
        Prop::ViewSensitivity => "Sensitivity",
        Prop::ViewPitchLimits => "Tilt Limits",
        Prop::ViewBob => "Head Bob",
        Prop::ViewEyes => "Eyes",
        Prop::ViewTurnObj => "Turn Obj",
        Prop::ViewLean => "Lean",
        Prop::ViewTwist => "Twist",
        Prop::ViewHideHead => "Hide Head",
        Prop::GunKind => "Kind",
        Prop::GunHandling => "Handling",
        Prop::GunMass => "Mass",
        Prop::GunLength => "Length",
        Prop::GunFireRate => "Fire Rate",
        Prop::GunRecoil => "Recoil",
        Prop::GunGripAt => "Grip",
        Prop::GunGripTurn => "Grip Turn",
        Prop::GunSupportAt => "Support",
        Prop::GunSupportTurn => "Support Turn",
        Prop::GunRearSight => "Rear Sight",
        Prop::GunFrontSight => "Front Sight",
        Prop::GunEyeRelief => "Eye Relief",
        Prop::GunAimFov => "Aim FOV",
        Prop::GunMuzzle => "Muzzle",
        Prop::GunButt => "Butt",
        Prop::HolderHip => "Hip",
        Prop::HolderHipTurn => "Hip Turn",
        Prop::HolderShoulder => "Shoulder",
        Prop::HolderAimTime => "Aim Time",
        Prop::HolderSway => "Sway",
        Prop::HolderBob => "Bob",
        Prop::HolderBreathing => "Breathing",
        Prop::HolderWallCheck => "Wall Check",
        Prop::HolderBaseOnly => "Base Only",
        Prop::PartRole => "Role",
        Prop::PartBone => "Bone",
        Prop::PartMotion => "Moves",
        Prop::PartAxis => "Axis",
        Prop::PartAmount => "Amount",
        Prop::PartPivot => "Pivot",
        Prop::PartHandle => "Handle",
        Prop::PartThenPull => "Then Pull",
        Prop::OceanWeather => "Weather",
        Prop::OceanWindSource => "Wind Source",
        Prop::OceanTransition => "Transition",
        Prop::OceanSwellWind => "Swell wind",
        Prop::OceanSwellFetch => "Swell fetch",
        Prop::OceanWind => "Wind",
        Prop::OceanFetch => "Fetch",
        Prop::OceanChoppiness => "Choppiness",
        Prop::OceanWaveScale => "Wave scale",
        Prop::OceanDeep => "Deep",
        Prop::OceanScatter => "Scatter",
        Prop::OceanFoam => "Foam",
        Prop::OceanSpray => "Spray",
        Prop::OceanClarity => "Clarity",
        Prop::OceanMurk => "Murk",
        Prop::OceanShores => "Shores",
        Prop::OceanFoamTrails => "Foam Trails",
        Prop::OceanFoam3d => "3D Foam",
        Prop::OceanLightBending => "Light Bending",
        Prop::OceanLightShafts => "Light Shafts",
        Prop::OceanWetLens => "Wet Lens",
        Prop::OceanFineRipples => "Fine Ripples",
        Prop::OceanSpecks => "Specks",
        Prop::OceanWetEdges => "Wet Edges",
        Prop::PoolSize => "Size",
        Prop::PoolDepth => "Depth",
        Prop::PoolLiquid => "Liquid",
        Prop::PoolWaves => "Waves",
        Prop::PoolDeep => "Deep",
        Prop::PoolScatter => "Scatter",
        Prop::PoolClarity => "Clarity",
        Prop::PoolMurk => "Murk",
        Prop::PoolCooling | Prop::StreamCooling => "Cooling",
        Prop::PoolGlow | Prop::StreamGlow => "Glow",
        Prop::BuoyancySubmerged => "Submerged",
        Prop::BuoyancyDrag => "Drag",
        Prop::BuoyancyAngularDrag => "Angular drag",
        Prop::PathPoints => "Points",
        Prop::PathClosed => "Closed",
        Prop::StreamLiquid => "Liquid",
        Prop::StreamDepth => "Depth",
        Prop::StreamSpeed => "Speed",
        Prop::StreamRapids => "Rapids",
        Prop::StreamDeep => "Deep",
        Prop::StreamScatter => "Scatter",
        Prop::StreamClarity => "Clarity",
        Prop::StreamMurk => "Murk",
        Prop::DryShape => "Shape",
        Prop::DrySize => "Size",
        Prop::DryWidth => "Width",
        Prop::DryHeight => "Height",
        Prop::DryMesh => "Mesh",
        Prop::DryBilge => "Bilge",
        Prop::DryBilgeOn => "Bilge on",
        Prop::CaveForm => "Shape",
        Prop::CaveMode => "Mode",
        Prop::CaveSize => "Size",
        Prop::CaveChance => "Chance",
        Prop::CaveMargin => "Inner Margin",
        Prop::TimeOfYear => "Time of year",
        Prop::Season => "Season",
        Prop::SeasonColor(_) => "Colour",
        Prop::SeasonColorAmount(_) => "Colour amount",
        Prop::SeasonSnow(_) => "Snow",
        Prop::SeasonVariation => "Variation",
        Prop::SeasonPatchSize => "Patch size",
        Prop::Dryness => "Dryness",
        Prop::DryColor => "Dry colour",
        Prop::Wetness => "Wetness",
        Prop::GroundCover => "Ground and rocks",
        Prop::PushRadius => "Radius",
        Prop::PushStrength => "Strength",
        Prop::TrackWidth => "Width",
        Prop::TrackDepth => "Depth",
        Prop::WakeSize => "Size",
        Prop::WakeStrength => "Strength",
        Prop::WakeFoam => "Foam",
        Prop::FoliageDraw => "Draw distance",
        Prop::FoliageHealthy => "Healthy colour",
        Prop::FoliageDry => "Dry colour",
        Prop::FoliageSpread => "Colour patches",
        Prop::ModelAsset => "Model",
        Prop::ModelTint => "Tint",
        Prop::ModelTint2 => "Tint 2",
        Prop::ModelTint3 => "Tint 3",
        Prop::ModelFollow => "Follow parent",
        Prop::ModelFarMesh => "In far mesh",
        Prop::ModelSheet => "Sheet",
        Prop::ModelLodBias => "LOD bias",
        Prop::ModelGlow => "Glow",
        Prop::ModelCustom => "Custom",
        Prop::ModelParts => "Parts",
        Prop::ModelShape(name) => return name.clone(),
        Prop::FoliageFade => "Fade distance",
        Prop::FoliageShadow => "Shadow distance",
        Prop::FoliageImpostors => "Impostors",
        Prop::FoliageImpostorDistance => "Impostors from",
        Prop::FoliageVoxelImpostors => "Voxel impostors",
        Prop::Projection => "Projection",
        Prop::FieldOfView => "Field of view",
        Prop::OrthoSize => "Size",
        Prop::Near => "Near",
        Prop::Exposure => "Exposure",
        Prop::Sound => "Sound",
        Prop::SoundVolume => "Volume",
        Prop::Pitch => "Pitch",
        Prop::Loop => "Loop",
        Prop::PlayOnStart => "Play on start",
        Prop::SoundSpace => "Mode",
        Prop::MinDistance => "Min distance",
        Prop::MaxDistance => "Max distance",
        Prop::DopplerLevel => "Doppler level",
        Prop::Occlusion => "Occlusion",
        Prop::OcclusionRadius => "Occlusion radius",
        Prop::Transmission => "Transmission",
        Prop::Pathing => "Pathing",
        Prop::ReverbSend => "Reverb send",
        Prop::SoundBus => "Bus",
        Prop::LodMeasure => "Switch by",
        Prop::LodCull => "Culled",
        // The first of a level's Objs heads the list.
        Prop::LodObj(_, 0) => "Objs",
        Prop::LodObj(..) => "",
        Prop::LodAdd(_) => "Add Obj",
        Prop::LodUntil(_) => "Transition",
        Prop::ColliderShape => "Shape",
        Prop::ColliderCenter => "Center",
        Prop::ColliderSize => "Size",
        Prop::ColliderRadius | Prop::CharacterRadius => "Radius",
        Prop::ColliderHeight | Prop::CharacterHeight => "Height",
        Prop::ColliderConvex => "Convex",
        Prop::ColliderTrigger => "Is trigger",
        Prop::Friction => "Friction",
        Prop::Bounciness => "Bounciness",
        Prop::AcousticMaterial => "Acoustic material",
        Prop::Mass => "Mass",
        Prop::Kinematic => "Is kinematic",
        Prop::UseGravity => "Use gravity",
        Prop::Drag => "Drag",
        Prop::AngularDrag => "Angular drag",
        Prop::Continuous => "Continuous",
        Prop::Breaks => "Breaks",
        Prop::FreezePosition | Prop::CharacterFreezePosition => "Freeze position",
        Prop::FreezeRotation | Prop::CharacterFreezeRotation => "Freeze rotation",
        Prop::SlopeLimit => "Slope limit",
        Prop::StepOffset => "Step offset",
        Prop::WaterPush => "Water push",
        Prop::CharacterClimbs => "Climbs",
        Prop::CharacterClimbSpeed => "Climb speed",
        Prop::JointKind => "Type",
        Prop::JointConnected => "Connected",
        Prop::JointAnchor => "Anchor",
        Prop::JointAxis => "Axis",
        Prop::JointLimited => "Use limits",
        Prop::JointMin => "Min",
        Prop::JointMax => "Max",
        Prop::PortalTo => "Leads To",
        Prop::PortalSize => "Size",
        Prop::PortalOpen => "Open",
        Prop::PortalMist => "Mist",
        Prop::PortalPass(_, name) => return format!("Passes {name}"),
        Prop::CameraSees(_, name) => return format!("Sees {name}"),
        Prop::Camera(field) => return crate::camera_props::label(*field),
        Prop::PortalViewFrom => "View Distance",
        Prop::PortalViewDistance => "Distance",
        Prop::PortalLight => "Light",
        Prop::CameraFollows => "Follows",
        Prop::Shape2D => "Shape",
        Prop::Offset2D => "Offset",
        Prop::Size2D => "Size",
        Prop::Radius2D => "Radius",
        Prop::Height2D => "Height",
        Prop::Trigger2D => "Is trigger",
        Prop::Friction2D => "Friction",
        Prop::Bounciness2D => "Bounciness",
        Prop::Mass2D => "Mass",
        Prop::Kinematic2D => "Is kinematic",
        Prop::GravityScale => "Gravity scale",
        Prop::Drag2D => "Drag",
        Prop::AngularDrag2D => "Angular drag",
        Prop::FixedRotation => "Fixed rotation",
        Prop::Continuous2D => "Continuous",
        Prop::VehicleKind => "Kind",
        Prop::MaxTorque => "Max torque",
        Prop::MinRpm => "Min RPM",
        Prop::MaxRpm => "Max RPM",
        Prop::Automatic => "Automatic",
        Prop::Gears => "Gears",
        Prop::FirstGear => "First gear",
        Prop::TopGear => "Top gear",
        Prop::AntiRoll => "Anti-roll",
        Prop::TorqueCurve => "Torque by RPM",
        Prop::VehicleDebug => "Debug view",
        Prop::WheelRadius => "Radius",
        Prop::WheelWidth => "Width",
        Prop::Suspension => "Suspension",
        Prop::Spring => "Spring",
        Prop::Damping => "Damping",
        Prop::SteerAngle => "Steer angle",
        Prop::Powered => "Powered",
        Prop::WheelBrake => "Brake",
        Prop::Handbrake => "Handbrake",
        Prop::Grip => "Grip",
        Prop::SideGrip => "Side grip",
        Prop::WheelFriction => "Grip by slip",
        Prop::WheelSideFriction => "Side grip by angle",
        Prop::Field { path, .. } => {
            return match path.last() {
                Some(Step::Key(name)) => nice_name(name),
                Some(Step::Item(index)) => format!("Element {index}"),
                None => String::new(),
            };
        }
    };
    label.to_string()
}

/// The unit after a prop's value on an Obj, if it has one: a LOD Group's
/// transitions are a share of the screen or a distance.
pub fn unit_on(world: &World, entity: Entity, prop: &Prop) -> Option<&'static str> {
    match (prop, world.get::<LodGroup>(entity).map(|group| group.measure)) {
        (Prop::LodUntil(_), Some(LodMeasure::ScreenSize)) => Some("%"),
        (Prop::LodUntil(_), Some(LodMeasure::Distance)) => Some("m"),
        (Prop::SeasonPatchSize | Prop::FoliageSpread | Prop::FoliageImpostorDistance | Prop::NetRange, _) => Some("m"),
        (Prop::TrackWidth | Prop::TrackDepth | Prop::WakeSize, _) => Some("m"),
        (Prop::MapOpenSize, _) => Some("%"),
        (Prop::MapTilt | Prop::MapOpenTilt, _) => Some("°"),
        (Prop::MapSize, _) => Some("px"),
        (Prop::Terrain(field), _) => crate::terrain_props::unit(world, entity, *field),
        (Prop::BlockWorld(field), _) => crate::block_props::unit(*field),
        (Prop::Plants(field), _) => crate::plants_props::unit(*field),
        (Prop::PortalSize | Prop::PortalViewDistance, _) => Some("m"),
        (Prop::Heat(field), _) => crate::heat_props::unit(*field),
        (Prop::GroundFit(field), _) => crate::fit_props::unit(*field),
        (Prop::Road(field), _) => crate::road_props::road_unit(*field),
        (Prop::AreaFill(field), _) => crate::road_props::area_unit(*field),
        (Prop::World(field), _) => crate::world_props::unit(*field),
        (Prop::Placement(field), _) => crate::road_props::placement_unit(*field),
        (Prop::PrefabBrush(field), _) => crate::road_props::brush_unit(*field),
        (Prop::VoxelBrush(field), _) => crate::voxel_brush::unit(*field),
        (Prop::VoxelGrowth(field), _) => crate::voxel_growth_props::unit(*field),
        (Prop::Storm(field), _) => crate::storm_props::unit(*field),
        (Prop::Nav(field), _) => crate::nav_props::unit(*field),
        (Prop::NavArea(crate::nav_props::NavAreaField::Size), _) => Some("m"),
        (Prop::NavLink(crate::nav_props::NavLinkField::End | crate::nav_props::NavLinkField::Cost), _) => Some("m"),
        (
            Prop::NavObstacle(
                crate::nav_props::NavObstacleField::Size | crate::nav_props::NavObstacleField::MoveThreshold,
            ),
            _,
        ) => Some("m"),
        (Prop::NavObstacle(crate::nav_props::NavObstacleField::StillTime), _) => Some("s"),
        (Prop::Rig(field), _) => crate::rig_props::unit(*field),
        (Prop::Distortion(field), _) => crate::distortion_props::unit(*field),
        (Prop::Decal(field), _) => crate::decal_props::unit(*field),
        (Prop::TwoD(field), _) => crate::two_d_props::unit(*field),
        (Prop::Camera(field), _) => crate::camera_props::unit(*field),
        (Prop::JointMin | Prop::JointMax, _) => match world.get::<Joint>(entity)?.kind {
            JointType::Hinge => Some("°"),
            _ => Some("m"),
        },
        _ => None,
    }
}

/// How deep a value sits inside its script field: 0 for a field itself.
pub fn depth(prop: &Prop) -> usize {
    match prop {
        Prop::Field { path, .. } => path.len().saturating_sub(1),
        _ => 0,
    }
}

/// A component as an Obj gets it from Add Component: a grey cube, a point
/// light, a camera, an Audio Source with no sound yet, an Audio Listener, a
/// LOD Group with levels of the Objs inside it (see `lod_levels_inside`),
/// or a script (a behaviour or, as `types` tell, a C# component) with every
/// field as it starts.
pub fn add(
    game: &mut Game,
    renderer: Option<&mut Renderer>,
    entity: Entity,
    part: &Part,
    types: &ScriptTypes,
) -> anyhow::Result<()> {
    if *part == Part::Renderer {
        let renderer = renderer.ok_or_else(|| anyhow::anyhow!("meshes need the renderer"))?;
        let cube = game.content.parse(BUILTIN_MESHES[0].1)?;
        let mesh = game.content.mesh(renderer, &cube)?;
        let material = game.content.material(renderer, &MaterialSource::Inline(default_material()))?;
        game.engine.world.insert(entity, MeshRenderer::new(mesh, material));
        return Ok(());
    }
    if *part == Part::Foliage {
        // Small cubes scattered over ten metres, to swap for a plant of the project's.
        let renderer = renderer.ok_or_else(|| anyhow::anyhow!("foliage needs the renderer"))?;
        let scatter = ScatterData { size: [10.0, 10.0], density: 2.0, seed: 0, scale: [0.15, 0.3] };
        let data: FoliageData = toml::from_str(&format!("mesh = \"{}\"", BUILTIN_MESHES[0].1))?;
        let data = FoliageData { scatter: Some(scatter), ..data };
        let (foliage, plants, source) = voxear_engine::prefab::foliage(&mut game.content, renderer, &data)?;
        game.engine.world.insert(entity, foliage);
        game.engine.world.insert(entity, plants);
        game.engine.world.insert(entity, source);
        return Ok(());
    }
    if *part == Part::Terrain {
        return crate::terrain_props::add(game, renderer, entity);
    }
    if *part == Part::BlockWorld {
        return crate::block_props::add(game, renderer, entity, false);
    }
    if *part == Part::VoxelTerrain {
        return crate::block_props::add(game, renderer, entity, true);
    }
    if *part == Part::LodGroup {
        let group = LodGroup::of_levels(lod_levels_inside(game, entity));
        game.engine.world.insert(entity, group);
        return Ok(());
    }
    let world = &mut game.engine.world;
    match part {
        // A model is placed from the Project panel, so Add Component does not offer one.
        Part::Renderer
        | Part::LodGroup
        | Part::Foliage
        | Part::Terrain
        | Part::BlockWorld
        | Part::VoxelTerrain
        | Part::Model => {}
        Part::Light => {
            world.insert(entity, default_light(LightKind::Point));
        }
        Part::Camera => {
            world.insert(entity, Camera::default());
        }
        Part::Audio => {
            world.insert(entity, AudioSource::default());
        }
        Part::Listener => {
            world.insert(entity, AudioListener);
        }
        Part::Collider => {
            world.insert(entity, Collider::default());
        }
        Part::Rigidbody => {
            world.insert(entity, Rigidbody::default());
        }
        Part::Character => {
            world.insert(entity, CharacterController::default());
        }
        Part::Joint => {
            world.insert(entity, Joint::default());
        }
        Part::Portal => {
            world.insert(entity, Portal::default());
        }
        Part::Collider2D => {
            world.insert(entity, Collider2D::default());
        }
        Part::Rigidbody2D => {
            world.insert(entity, Rigidbody2D::default());
        }
        Part::Vehicle => {
            world.insert(entity, Vehicle::default());
        }
        Part::Wheel => {
            world.insert(entity, Wheel::default());
        }
        Part::PostVolume => {
            world.insert(entity, PostVolume::default());
        }
        Part::ReflectionProbe => {
            world.insert(entity, ReflectionProbe::default());
        }
        Part::ReverbProbe => {
            world.insert(entity, ReverbProbe::default());
        }
        Part::Lightmap => {
            world.insert(entity, voxear_render::Lightmap::default());
        }
        Part::LightProbeGroup => {
            world.insert(entity, voxear_render::LightProbeGroup::default());
        }
        Part::WindZone => {
            world.insert(entity, WindZone::default());
        }
        Part::VoxelRope => {
            world.insert(entity, voxear_engine::voxel_ropes::VoxelRope::default());
        }
        Part::ParticleSystem => {
            world.insert(entity, ParticleSystem::default());
        }
        Part::Smoke => {
            world.insert(entity, voxear_render::Smoke::default());
        }
        Part::VoxelVolume => {
            // A volume added here has its own ground and nothing stamped, so it needs nothing read from the project.
            let data = voxear_engine::voxel_volumes::VoxelVolumeData::default();
            world.insert(entity, voxear_render::VoxelVolume::default());
            world.insert(entity, voxear_engine::voxel_volumes::VoxelVolumeSource(data));
        }
        Part::ForceField => {
            world.insert(entity, ForceField::default());
        }
        Part::Mist => {
            world.insert(entity, voxear_render::Mist::default());
        }
        Part::UiPanel => {
            world.insert(entity, voxear_render::UiPanel::default());
        }
        Part::ScreenUi => {
            world.insert(entity, voxear_engine::screen_ui::ScreenUi::default());
        }
        Part::LocalizedText => {
            world.insert(entity, voxear_engine::localized_text::LocalizedText::default());
        }
        Part::Map => {
            world.insert(entity, voxear_engine::map::Map::default());
        }
        Part::MapMarker => {
            world.insert(entity, voxear_engine::map::MapMarker::default());
        }
        Part::Climate | Part::HeatSource | Part::HeatZone | Part::HeatBody => {
            crate::heat_props::add(world, entity, part);
        }
        Part::Storms => crate::storm_props::add(world, entity),
        Part::NavAgent => crate::nav_props::add(world, entity),
        Part::NavArea => crate::nav_props::area_add(world, entity),
        Part::NavLink => crate::nav_props::link_add(world, entity),
        Part::GroundFit => crate::fit_props::add(world, entity, None),
        Part::StreamsWithGround => drop(world.insert(entity, voxear_engine::ground_streaming::StreamsWithGround::default())),
        Part::Road => drop(world.insert(entity, voxear_engine::roads::Road::default())),
        Part::AreaFill => drop(world.insert(entity, voxear_engine::roads::AreaFill::default())),
        Part::WorldArea => drop(world.insert(entity, voxear_engine::world_areas::WorldArea::default())),
        Part::AreaDefaults => drop(world.insert(entity, voxear_engine::world_areas::AreaDefaults::default())),
        Part::Route => drop(world.insert(entity, voxear_engine::world_routes::Route::default())),
        Part::RouteStop => drop(world.insert(entity, voxear_engine::world_routes::RouteStop::default())),
        Part::Placement => drop(world.insert(entity, voxear_engine::prefab_placing::Placement::default())),
        Part::PrefabBrush => drop(world.insert(entity, voxear_engine::prefab_placing::PrefabBrush::default())),
        Part::Walkable => drop(world.insert(entity, voxear_engine::walkable_models::Walkable::default())),
        Part::NavObstacle => crate::nav_props::obstacle_add(world, entity),
        Part::CameraRig => crate::rig_props::add(world, entity),
        Part::Distortion => crate::distortion_props::add(world, entity),
        Part::Decal => crate::decal_props::add(world, entity),
        Part::SpriteRenderer | Part::SpriteAnimator | Part::Grid | Part::Tilemap | Part::TilemapCollider2D | Part::Light2D | Part::ShadowCaster2D | Part::PixelPerfectCamera => {
            crate::two_d_props::add(world, entity, part)
        }
        Part::CrowdMember => crate::nav_props::crowd_add(world, entity),
        Part::NetObject => {
            world.insert(entity, voxear_engine::net::NetObject::default());
        }
        Part::Animator => {
            world.insert(entity, voxear_engine::animation::Animator::default());
        }
        Part::MobMotion => {
            world.insert(entity, voxear_engine::animation::MobMotion::default());
        }
        Part::BlockMob => {
            // It walks with a Character Controller, so it is given one where it has none.
            if !world.has::<voxear_engine::physics::CharacterController>(entity) {
                world.insert(entity, voxear_engine::physics::CharacterController::default());
            }
            world.insert(entity, voxear_engine::block_mob::BlockMob::default());
        }
        Part::MotionMatcher => {
            world.insert(entity, voxear_engine::animation::MotionMatcher::default());
        }
        Part::BoneAttachment => {
            world.insert(entity, voxear_engine::animation::BoneAttachment::default());
        }
        Part::FirstPersonView => {
            world.insert(entity, FirstPersonView::default());
        }
        Part::Gun => {
            world.insert(entity, Gun::default());
        }
        Part::GunHolder => {
            world.insert(entity, GunHolder::default());
        }
        Part::GunPart => {
            world.insert(entity, GunPart::default());
        }
        Part::Ocean => {
            world.insert(entity, Ocean::default());
        }
        Part::Pool => {
            world.insert(entity, Pool::default());
        }
        Part::DryArea => {
            world.insert(entity, DryArea::default());
        }
        Part::CaveShape => {
            world.insert(entity, CaveShape::default());
        }
        Part::CaveExit => {
            world.insert(entity, CaveExit::default());
        }
        Part::Path => {
            world.insert(entity, voxear_scene::Path::default());
        }
        // Floating needs a body physics moves, and a shape for the water to push.
        Part::Buoyancy => {
            if !world.has::<Collider>(entity) {
                world.insert(entity, Collider::default());
            }
            if !world.has::<Rigidbody>(entity) {
                world.insert(entity, Rigidbody::default());
            }
            world.insert(entity, voxear_engine::water::Buoyancy::default());
        }
        // A Stream runs along a Path: one is added with it where the Obj has none.
        Part::Stream => {
            if !world.has::<voxear_scene::Path>(entity) {
                world.insert(entity, voxear_scene::Path::default());
            }
            world.insert(entity, Stream::default());
        }
        Part::Seasons => {
            world.insert(entity, Seasons::default());
        }
        Part::FoliageInteraction => {
            world.insert(entity, FoliageInteraction::default());
        }
        Part::TrackMaker => {
            world.insert(entity, voxear_render::TrackMaker::default());
        }
        Part::WaterWake => {
            world.insert(entity, voxear_render::WaterWake::default());
        }
        Part::Behaviour(name) => {
            let spec = if types.is_component(name) { BehaviourSpec::component(name) } else { BehaviourSpec::new(name) };
            match world.get_mut::<EditBehaviours>(entity) {
                Some(kept) => kept.0.push(spec),
                None => {
                    world.insert(entity, EditBehaviours(vec![spec]));
                }
            }
        }
    }
    Ok(())
}

/// Takes a component off an Obj.
pub fn remove(world: &mut World, entity: Entity, part: &Part) {
    match part {
        Part::Renderer => drop(world.remove::<MeshRenderer>(entity)),
        Part::Terrain => crate::terrain_props::remove(world, entity),
        Part::BlockWorld | Part::VoxelTerrain => crate::block_props::remove(world, entity),
        Part::Light => drop(world.remove::<Light>(entity)),
        Part::Camera => drop(world.remove::<Camera>(entity)),
        Part::PostVolume => drop(world.remove::<PostVolume>(entity)),
        Part::ReflectionProbe => {
            world.remove::<ReflectionProbe>(entity);
            world.remove::<voxear_render::ReflectionProbeBake>(entity);
        }
        Part::ReverbProbe => {
            world.remove::<ReverbProbe>(entity);
        }
        Part::Lightmap => {
            world.remove::<voxear_render::Lightmap>(entity);
            world.remove::<voxear_render::LightmapBake>(entity);
        }
        Part::LightProbeGroup => drop(world.remove::<voxear_render::LightProbeGroup>(entity)),
        Part::WindZone => drop(world.remove::<WindZone>(entity)),
        Part::VoxelRope => drop(world.remove::<voxear_engine::voxel_ropes::VoxelRope>(entity)),
        Part::Smoke => {
            world.remove::<voxear_render::Smoke>(entity);
            world.remove::<voxear_render::SmokeFill>(entity);
            world.remove::<voxear_render::SmokeCue>(entity);
        }
        Part::ForceField => drop(world.remove::<ForceField>(entity)),
        Part::VoxelVolume => voxear_engine::voxel_volumes::remove(world, entity),
        Part::Mist => {
            world.remove::<voxear_render::Mist>(entity);
            world.remove::<voxear_render::MistTrail>(entity);
        }
        Part::UiPanel => {
            world.remove::<voxear_render::UiPanel>(entity);
            world.remove::<voxear_engine::ui_panels::PanelDocument>(entity);
        }
        Part::ScreenUi => {
            world.remove::<voxear_engine::screen_ui::ScreenUi>(entity);
            world.remove::<voxear_engine::screen_ui::ScreenDocument>(entity);
        }
        Part::LocalizedText => drop(world.remove::<voxear_engine::localized_text::LocalizedText>(entity)),
        Part::Map => {
            world.remove::<voxear_engine::map::Map>(entity);
        }
        Part::MapMarker => {
            world.remove::<voxear_engine::map::MapMarker>(entity);
        }
        Part::Climate | Part::HeatSource | Part::HeatZone | Part::HeatBody => {
            crate::heat_props::remove(world, entity, part);
        }
        Part::Storms => crate::storm_props::remove(world, entity),
        Part::NavAgent => crate::nav_props::remove(world, entity),
        Part::NavArea => crate::nav_props::area_remove(world, entity),
        Part::NavLink => crate::nav_props::link_remove(world, entity),
        Part::GroundFit => crate::fit_props::remove(world, entity),
        Part::StreamsWithGround => drop(world.remove::<voxear_engine::ground_streaming::StreamsWithGround>(entity)),
        Part::Road => drop(world.remove::<voxear_engine::roads::Road>(entity)),
        Part::AreaFill => drop(world.remove::<voxear_engine::roads::AreaFill>(entity)),
        Part::WorldArea => drop(world.remove::<voxear_engine::world_areas::WorldArea>(entity)),
        Part::AreaDefaults => drop(world.remove::<voxear_engine::world_areas::AreaDefaults>(entity)),
        Part::Route => drop(world.remove::<voxear_engine::world_routes::Route>(entity)),
        Part::RouteStop => drop(world.remove::<voxear_engine::world_routes::RouteStop>(entity)),
        Part::Placement => drop(world.remove::<voxear_engine::prefab_placing::Placement>(entity)),
        Part::PrefabBrush => drop(world.remove::<voxear_engine::prefab_placing::PrefabBrush>(entity)),
        Part::Walkable => drop(world.remove::<voxear_engine::walkable_models::Walkable>(entity)),
        Part::NavObstacle => crate::nav_props::obstacle_remove(world, entity),
        Part::CameraRig => crate::rig_props::remove(world, entity),
        Part::Distortion => crate::distortion_props::remove(world, entity),
        Part::Decal => crate::decal_props::remove(world, entity),
        Part::SpriteRenderer | Part::SpriteAnimator | Part::Grid | Part::Tilemap | Part::TilemapCollider2D | Part::Light2D | Part::ShadowCaster2D | Part::PixelPerfectCamera => {
            crate::two_d_props::remove(world, entity, part)
        }
        Part::CrowdMember => crate::nav_props::crowd_remove(world, entity),
        Part::NetObject => {
            world.remove::<voxear_engine::net::NetObject>(entity);
        }
        Part::Animator => {
            world.remove::<voxear_engine::animation::Animator>(entity);
            world.remove::<voxear_engine::animation::AnimatorState>(entity);
            world.remove::<voxear_render::Pose>(entity);
        }
        Part::BlockMob => {
            world.remove::<voxear_engine::block_mob::BlockMob>(entity);
            world.remove::<voxear_engine::block_mob::BlockMobState>(entity);
        }
        Part::MobMotion => {
            world.remove::<voxear_engine::animation::MobMotion>(entity);
            world.remove::<voxear_engine::animation::MobMotionState>(entity);
            world.remove::<voxear_engine::animation::MobBones>(entity);
            world.remove::<voxear_render::Pose>(entity);
        }
        Part::MotionMatcher => {
            world.remove::<voxear_engine::animation::MotionMatcher>(entity);
            world.remove::<voxear_engine::animation::MotionMatcherState>(entity);
            world.remove::<voxear_render::Pose>(entity);
        }
        Part::BoneAttachment => {
            world.remove::<voxear_engine::animation::BoneAttachment>(entity);
        }
        Part::FirstPersonView => {
            world.remove::<FirstPersonView>(entity);
        }
        Part::Gun => {
            world.remove::<Gun>(entity);
        }
        Part::GunHolder => {
            world.remove::<GunHolder>(entity);
            world.remove::<voxear_engine::guns::GunHolderState>(entity);
        }
        Part::GunPart => {
            world.remove::<GunPart>(entity);
        }
        Part::ParticleSystem => {
            world.remove::<ParticleSystem>(entity);
            world.remove::<voxear_render::ParticlePlayback>(entity);
        }
        Part::Ocean => drop(world.remove::<Ocean>(entity)),
        Part::Pool => drop(world.remove::<Pool>(entity)),
        Part::DryArea => drop(world.remove::<DryArea>(entity)),
        Part::CaveShape => drop(world.remove::<CaveShape>(entity)),
        Part::CaveExit => drop(world.remove::<CaveExit>(entity)),
        Part::Path => drop(world.remove::<voxear_scene::Path>(entity)),
        Part::Stream => drop(world.remove::<Stream>(entity)),
        Part::Buoyancy => drop(world.remove::<voxear_engine::water::Buoyancy>(entity)),
        Part::Seasons => drop(world.remove::<Seasons>(entity)),
        Part::FoliageInteraction => drop(world.remove::<FoliageInteraction>(entity)),
        Part::TrackMaker => drop(world.remove::<voxear_render::TrackMaker>(entity)),
        Part::WaterWake => drop(world.remove::<voxear_render::WaterWake>(entity)),
        Part::Foliage => {
            world.remove::<Foliage>(entity);
            world.remove::<voxear_scene::Plants>(entity);
            drop(world.remove::<FoliageSource>(entity));
        }
        Part::Model => {
            world.remove::<ModelRenderer>(entity);
            drop(world.remove::<ModelSource>(entity));
        }
        Part::Audio => drop(world.remove::<AudioSource>(entity)),
        Part::Listener => drop(world.remove::<AudioListener>(entity)),
        Part::LodGroup => drop(world.remove::<LodGroup>(entity)),
        Part::Collider => drop(world.remove::<Collider>(entity)),
        Part::Rigidbody => drop(world.remove::<Rigidbody>(entity)),
        Part::Character => drop(world.remove::<CharacterController>(entity)),
        Part::Joint => drop(world.remove::<Joint>(entity)),
        Part::Portal => {
            world.remove::<voxear_render::PortalFar>(entity);
            drop(world.remove::<Portal>(entity));
            world.remove::<voxear_engine::portals::PortalInto>(entity);
        }
        Part::Collider2D => drop(world.remove::<Collider2D>(entity)),
        Part::Rigidbody2D => drop(world.remove::<Rigidbody2D>(entity)),
        Part::Vehicle => drop(world.remove::<Vehicle>(entity)),
        Part::Wheel => drop(world.remove::<Wheel>(entity)),
        Part::Behaviour(name) => {
            let Some(kept) = world.get_mut::<EditBehaviours>(entity) else { return };
            kept.0.retain(|spec| spec.type_name != *name);
            if kept.0.is_empty() {
                world.remove::<EditBehaviours>(entity);
            }
        }
    }
}

/// A prop's value now, or `None` when the Obj no longer has it. `types`
/// say what script fields hold and start as.
pub fn get(game: &Game, types: &ScriptTypes, entity: Entity, prop: &Prop) -> Option<Value> {
    let world = &game.engine.world;
    let light = || world.get::<Light>(entity);
    let camera = || world.get::<Camera>(entity);
    let audio = || world.get::<AudioSource>(entity);
    let lod = || world.get::<LodGroup>(entity);
    let collider = || world.get::<Collider>(entity);
    let body = || world.get::<Rigidbody>(entity);
    let character = || world.get::<CharacterController>(entity);
    let collider2d = || world.get::<Collider2D>(entity);
    let body2d = || world.get::<Rigidbody2D>(entity);
    let vehicle = || world.get::<Vehicle>(entity);
    let wheel = || world.get::<Wheel>(entity);
    Some(match prop {
        Prop::Terrain(field) => return crate::terrain_props::get(game, entity, *field),
        Prop::BlockWorld(field) => return crate::block_props::get(game, entity, *field),
        Prop::Plants(field) => return crate::plants_props::get(game, entity, *field),
        Prop::Heat(field) => return crate::heat_props::get(game, entity, *field),
        Prop::ParticleEffectField(field) => return crate::particle_fx_props::get(&game.engine.world, entity, *field),
        Prop::ParticleGraphValue { property, .. } => {
            return crate::particle_fx_props::graph_get(&game.engine.world, entity, *property);
        }
        Prop::Storm(field) => return crate::storm_props::get(game, entity, *field),
        Prop::Nav(field) => return crate::nav_props::get(game, entity, *field),
        Prop::NavArea(field) => return crate::nav_props::area_get(game, entity, *field),
        Prop::NavLink(field) => return crate::nav_props::link_get(game, entity, *field),
        Prop::GroundFit(field) => return crate::fit_props::get(game, entity, *field),
        Prop::WhenUnloaded => return crate::fit_props::streams_get(game, entity),
        Prop::Road(field) => return crate::road_props::road_get(game, entity, *field),
        Prop::AreaFill(field) => return crate::road_props::area_get(game, entity, *field),
        Prop::World(field) => return crate::world_props::get(game, entity, *field),
        Prop::Placement(field) => return crate::road_props::placement_get(game, entity, *field),
        Prop::PrefabBrush(field) => return crate::road_props::brush_get(game, entity, *field),
        Prop::VoxelBrush(field) => return Some(crate::voxel_brush::get(game, *field)),
        Prop::VoxelGrowth(field) => return crate::voxel_growth_props::get(game, entity, *field),
        Prop::WalkableDoor => {
            let walkable = game.engine.world.get::<voxear_engine::walkable_models::Walkable>(entity)?;
            return Some(Value::Toggle(walkable.door));
        }
        Prop::NavObstacle(field) => return crate::nav_props::obstacle_get(game, entity, *field),
        Prop::Rig(field) => return crate::rig_props::get(game, entity, *field),
        Prop::Distortion(field) => return crate::distortion_props::get(game, entity, *field),
        Prop::Decal(field) => return crate::decal_props::get(game, entity, *field),
        Prop::TwoD(field) => return crate::two_d_props::get(game, entity, *field),
        Prop::CrowdMember(field) => return crate::nav_props::crowd_get(game, entity, *field),
        Prop::Shape2D => {
            let shape = collider2d()?.shape;
            let index = ColliderShape2D::ALL.iter().position(|s| *s == shape).unwrap_or_default();
            Value::Choice(index, ColliderShape2D::ALL.iter().map(|s| s.label().to_string()).collect())
        }
        Prop::Offset2D => Value::Vector(collider2d()?.offset.to_vec()),
        Prop::Size2D => Value::Vector(collider2d()?.size.to_vec()),
        Prop::Radius2D => Value::Number(collider2d()?.radius),
        Prop::Height2D => Value::Number(collider2d()?.height),
        Prop::Trigger2D => Value::Toggle(collider2d()?.trigger),
        Prop::Friction2D => Value::Number(collider2d()?.friction),
        Prop::Bounciness2D => Value::Number(collider2d()?.bounciness),
        Prop::Mass2D => Value::Number(body2d()?.mass),
        Prop::Kinematic2D => Value::Toggle(body2d()?.kinematic),
        Prop::GravityScale => Value::Number(body2d()?.gravity_scale),
        Prop::Drag2D => Value::Number(body2d()?.drag),
        Prop::AngularDrag2D => Value::Number(body2d()?.angular_drag),
        Prop::FixedRotation => Value::Toggle(body2d()?.fixed_rotation),
        Prop::Continuous2D => Value::Toggle(body2d()?.continuous),
        Prop::VehicleKind => {
            let kind = vehicle()?.kind;
            let index = VehicleKind::ALL.iter().position(|k| *k == kind).unwrap_or_default();
            Value::Choice(index, VehicleKind::ALL.iter().map(|k| k.label().to_string()).collect())
        }
        Prop::MaxTorque => Value::Number(vehicle()?.max_torque),
        Prop::MinRpm => Value::Number(vehicle()?.min_rpm),
        Prop::MaxRpm => Value::Number(vehicle()?.max_rpm),
        Prop::Automatic => Value::Toggle(vehicle()?.automatic),
        Prop::Gears => Value::Number(vehicle()?.gears as f32),
        Prop::FirstGear => Value::Number(vehicle()?.first_gear),
        Prop::TopGear => Value::Number(vehicle()?.top_gear),
        Prop::AntiRoll => Value::Number(vehicle()?.anti_roll),
        Prop::TorqueCurve => Value::Curve(vehicle()?.torque_curve),
        Prop::VehicleDebug => Value::Toggle(vehicle()?.debug),
        Prop::WheelRadius => Value::Number(wheel()?.radius),
        Prop::WheelWidth => Value::Number(wheel()?.width),
        Prop::Suspension => Value::Number(wheel()?.suspension),
        Prop::Spring => Value::Number(wheel()?.spring),
        Prop::Damping => Value::Number(wheel()?.damping),
        Prop::SteerAngle => Value::Number(wheel()?.steer_angle),
        Prop::Powered => Value::Toggle(wheel()?.powered),
        Prop::WheelBrake => Value::Number(wheel()?.brake),
        Prop::Handbrake => Value::Number(wheel()?.handbrake),
        Prop::Grip => Value::Number(wheel()?.grip),
        Prop::SideGrip => Value::Number(wheel()?.side_grip),
        Prop::WheelFriction => Value::Curve(wheel()?.friction),
        Prop::WheelSideFriction => Value::Curve(wheel()?.side_friction),
        Prop::ColliderShape => {
            let shape = collider()?.shape;
            let index = ColliderShape::ALL.iter().position(|s| *s == shape).unwrap_or_default();
            Value::Choice(index, ColliderShape::ALL.iter().map(|s| s.label().to_string()).collect())
        }
        Prop::ColliderCenter => Value::Vector(collider()?.center.to_vec()),
        Prop::ColliderSize => Value::Vector(collider()?.size.to_vec()),
        Prop::ColliderRadius => Value::Number(collider()?.radius),
        Prop::ColliderHeight => Value::Number(collider()?.height),
        Prop::ColliderConvex => Value::Toggle(collider()?.convex),
        Prop::ColliderTrigger => Value::Toggle(collider()?.trigger),
        Prop::Friction => Value::Number(collider()?.friction),
        Prop::Bounciness => Value::Number(collider()?.bounciness),
        Prop::AcousticMaterial => {
            let acoustic = collider()?.acoustic;
            let index = Acoustic::ALL.iter().position(|a| *a == acoustic).unwrap_or_default();
            Value::Choice(index, Acoustic::ALL.iter().map(|a| a.label().to_string()).collect())
        }
        Prop::Mass => Value::Number(body()?.mass),
        Prop::Kinematic => Value::Toggle(body()?.kinematic),
        Prop::UseGravity => Value::Toggle(body()?.gravity),
        Prop::Drag => Value::Number(body()?.drag),
        Prop::AngularDrag => Value::Number(body()?.angular_drag),
        Prop::Continuous => Value::Toggle(body()?.continuous),
        Prop::Breaks => Value::Number(body()?.breaks),
        Prop::FreezePosition => Value::Axes(body()?.freeze_position.to_array()),
        Prop::FreezeRotation => Value::Axes(body()?.freeze_rotation.to_array()),
        Prop::CharacterFreezePosition => Value::Axes(character()?.freeze_position.to_array()),
        Prop::CharacterFreezeRotation => Value::Axes(character()?.freeze_rotation.to_array()),
        Prop::CharacterHeight => Value::Number(character()?.height),
        Prop::CharacterRadius => Value::Number(character()?.radius),
        Prop::SlopeLimit => Value::Number(character()?.slope_limit),
        Prop::StepOffset => Value::Number(character()?.step_offset),
        Prop::WaterPush => Value::Number(character()?.water_push),
        Prop::CharacterClimbs => Value::Toggle(character()?.climbs),
        Prop::CharacterClimbSpeed => Value::Number(character()?.climb_speed),
        Prop::JointKind => {
            let kind = world.get::<Joint>(entity)?.kind;
            let index = JointType::ALL.iter().position(|k| *k == kind).unwrap_or_default();
            Value::Choice(index, JointType::ALL.iter().map(|k| k.label().to_string()).collect())
        }
        Prop::JointConnected => {
            let connected = world.get::<Joint>(entity)?.connected;
            Value::Obj(connected.and_then(|obj| world.get::<Name>(obj)).map_or_else(|| "None".into(), |n| n.0.clone()))
        }
        // Into a dimension's file as its picker lists it; to another dimension's Portal with that dimension's name.
        Prop::PortalTo => {
            let to = world.get::<Portal>(entity)?.to.filter(|to| world.is_alive(*to));
            if let Some(into) = crate::dimension_views::into_of(game, entity) {
                return Some(Value::Obj(into.label()));
            }
            let named = to.and_then(|obj| Some((obj, world.get::<Name>(obj)?.0.clone())));
            let here = voxear_scene::dimension_of(world, entity);
            Value::Obj(match named {
                Some((obj, name)) if voxear_scene::dimension_of(world, obj) != here => {
                    let far = voxear_scene::dimension_of(world, obj);
                    format!("{name} · {}", voxear_engine::dimensions::name_of(world, &game.content, far))
                }
                Some((_, name)) => name,
                None => "None".into(),
            })
        }
        Prop::PortalSize => Value::Vector(world.get::<Portal>(entity)?.size.to_array().to_vec()),
        Prop::PortalOpen => Value::Toggle(world.get::<Portal>(entity)?.open),
        Prop::PortalPass(layer, _) => Value::Toggle(world.get::<Portal>(entity)?.passes & (1 << layer) != 0),
        Prop::CameraSees(layer, _) => Value::Toggle(voxear_render::sees_layer(camera()?.layers, *layer)),
        Prop::Camera(field) => return crate::camera_props::get(game, entity, *field),
        Prop::PortalMist => Value::Color(srgb(world.get::<Portal>(entity)?.mist.to_array()).map(round3)),
        Prop::PortalViewFrom => {
            let own = world.get::<Portal>(entity)?.view_distance.is_some();
            Value::Choice(usize::from(own), vec!["Project".into(), "Own".into()])
        }
        Prop::PortalViewDistance => Value::Number(world.get::<Portal>(entity)?.view_distance?),
        Prop::PortalLight => Value::Number(world.get::<Portal>(entity)?.light),
        Prop::CameraFollows => {
            world.get::<Camera>(entity)?;
            let follows = world.get::<voxear_render::CameraFollows>(entity).map(|follows| follows.0);
            Value::Obj(follows.and_then(|obj| world.get::<Name>(obj)).map_or_else(|| "None".into(), |n| n.0.clone()))
        }
        Prop::JointAnchor => Value::Vector(world.get::<Joint>(entity)?.anchor.to_vec()),
        Prop::JointAxis => Value::Vector(world.get::<Joint>(entity)?.axis.to_vec()),
        Prop::JointLimited => Value::Toggle(world.get::<Joint>(entity)?.limits.is_some()),
        Prop::JointMin => Value::Number(world.get::<Joint>(entity)?.limits?[0]),
        Prop::JointMax => Value::Number(world.get::<Joint>(entity)?.limits?[1]),
        Prop::Mesh => {
            let reference = game.content.mesh_ref(world.get::<MeshRenderer>(entity)?.mesh)?.to_string();
            match BUILTIN_MESHES.iter().find(|(_, r)| *r == reference) {
                Some((label, _)) => Value::Asset(label.to_string()),
                None => Value::Asset(mesh_label(game, &reference)),
            }
        }
        Prop::Material => {
            let source = game.content.material_source(world.get::<MeshRenderer>(entity)?.material)?;
            let builtin = |reference: &voxear_assets::AssetRef| {
                BUILTIN_MATERIALS.iter().find(|(_, r)| *r == reference.to_string()).map(|(label, _)| label.to_string())
            };
            Value::Asset(match source {
                MaterialSource::Inline(data) if *data == default_material() => "Default".into(),
                MaterialSource::Asset(reference) if builtin(reference).is_some() => builtin(reference).unwrap_or_default(),
                MaterialSource::Asset(reference) => reference
                    .guid()
                    .and_then(|guid| game.content.db().get(guid))
                    .map_or_else(|| reference.to_string(), |e| e.path.clone()),
                MaterialSource::Inline(_) => "Custom".into(),
            })
        }
        Prop::LightKind => {
            let kind = light()?.kind;
            let index = LIGHT_KIND_ORDER.iter().position(|&known| known == kind).unwrap_or(0);
            Value::Choice(index, LIGHT_KINDS.iter().map(|k| k.to_string()).collect())
        }
        Prop::LodBias => Value::Number(world.get::<MeshRenderer>(entity)?.lod_bias),
        Prop::Custom => Value::Vector(world.get::<MeshRenderer>(entity)?.custom.to_vec()),
        Prop::LightColor => Value::Color(srgb(light()?.color.to_array()).map(round3)),
        Prop::LightAppearance => {
            let index = usize::from(light()?.temperature.is_some());
            Value::Choice(index, LIGHT_APPEARANCES.iter().map(|a| a.to_string()).collect())
        }
        Prop::LightTemperature => Value::Number(light()?.temperature?),
        Prop::Intensity => Value::Number(light()?.intensity),
        Prop::Range => Value::Number(light()?.range),
        Prop::SpotInner => Value::Number(light()?.spot_inner_degrees),
        Prop::SpotOuter => Value::Number(light()?.spot_outer_degrees),
        Prop::LightWidth => Value::Number(light()?.width),
        Prop::LightHeight => Value::Number(light()?.height),
        Prop::LightRadius => Value::Number(light()?.radius),
        Prop::LightLength => Value::Number(light()?.length),
        Prop::LightCookie => Value::Asset(guid_label(game, light()?.cookie.and_then(|t| game.content.picture_guid(t)))),
        Prop::LightCookieSize => Value::Number(light()?.cookie_size),
        Prop::ModelAsset => Value::Asset(path_of(game, &world.get::<ModelSource>(entity)?.0.model)?),
        Prop::ModelTint => Value::Color(model_tint(world, entity, 0)?.map(round3)),
        Prop::ModelTint2 => Value::Color(model_tint(world, entity, 1)?.map(round3)),
        Prop::ModelTint3 => Value::Color(model_tint(world, entity, 2)?.map(round3)),
        Prop::ModelFollow => Value::Toggle(world.get::<ModelSource>(entity)?.0.follow_parent),
        Prop::ModelFarMesh => Value::Toggle(world.get::<ModelSource>(entity)?.0.far_mesh),
        Prop::ModelSheet => {
            let sheet = world.get::<ModelSource>(entity)?.0.sheet.clone();
            Value::Asset(guid_label(game, sheet.and_then(|sheet| game.content.parse(&sheet).ok()?.guid())))
        }
        Prop::ModelLodBias => Value::Number(world.get::<ModelRenderer>(entity)?.lod_bias),
        Prop::ModelGlow => Value::Number(match world.get::<ModelRenderer>(entity) {
            Some(drawn) => drawn.glow,
            None => world.get::<ModelSource>(entity)?.0.glow,
        }),
        Prop::ModelCustom => Value::Vector(
            match world.get::<ModelRenderer>(entity) {
                Some(drawn) => drawn.custom,
                None => world.get::<ModelSource>(entity)?.0.custom,
            }
            .to_vec(),
        ),
        Prop::ModelParts => Value::Fixed(world.get::<ModelRenderer>(entity)?.parts.len().to_string()),
        Prop::ModelShape(name) => Value::Number(voxear_engine::model_renderers::shape_weight(world, entity, name)),
        Prop::LightSoftness => Value::Number(light()?.softness),
        Prop::LightShadows => Value::Toggle(light()?.shadows),
        Prop::LightSoftShadows => Value::Toggle(light()?.soft_shadows),
        Prop::LightFarGlow => Value::Toggle(light()?.far_glow),
        Prop::LightShadowTint => Value::Color(srgb(light()?.shadow_tint.to_array()).map(round3)),
        Prop::LightMode => {
            let mode = light()?.mode;
            let index = voxear_render::LightMode::ALL.iter().position(|&known| known == mode).unwrap_or(1);
            Value::Choice(index, LIGHT_MODES.iter().map(|m| m.to_string()).collect())
        }
        Prop::LightmapScale => Value::Number(world.get::<voxear_render::Lightmap>(entity)?.scale),
        Prop::LightmapCast => Value::Toggle(world.get::<voxear_render::Lightmap>(entity)?.cast),
        Prop::LightmapReceive => Value::Toggle(world.get::<voxear_render::Lightmap>(entity)?.receive),
        Prop::ProbeGroupFill => Value::Toggle(world.get::<voxear_render::LightProbeGroup>(entity)?.fill.is_some()),
        Prop::ProbeGroupSpacing => {
            Value::Number(world.get::<voxear_render::LightProbeGroup>(entity)?.fill.map_or(2.0, |fill| fill.spacing))
        }
        Prop::ProbeGroupCount => {
            let group = world.get::<voxear_render::LightProbeGroup>(entity)?;
            let matrix = world.get::<voxear_scene::WorldTransform>(entity).map_or_else(
                || world.get::<voxear_scene::Transform>(entity).map_or(voxear_core::math::Mat4::IDENTITY, |t| t.matrix()),
                |placed| placed.0,
            );
            Value::Fixed(group.probes(&matrix).len().to_string())
        }
        Prop::LightBody => {
            let body = light()?.body;
            let index = SKY_BODY_ORDER.iter().position(|&known| known == body).unwrap_or(0);
            Value::Choice(index, SKY_BODIES.iter().map(|b| b.to_string()).collect())
        }
        Prop::LightProfile => {
            Value::Asset(guid_label(game, light()?.profile.and_then(|t| game.content.light_profile_guid(t))))
        }
        Prop::VolumeShape => {
            let shape = world.get::<PostVolume>(entity)?.shape;
            let index = VOLUME_SHAPE_ORDER.iter().position(|&known| known == shape).unwrap_or(0);
            Value::Choice(index, VOLUME_SHAPES.iter().map(|k| k.to_string()).collect())
        }
        Prop::VolumeBlend => Value::Number(world.get::<PostVolume>(entity)?.blend_distance),
        Prop::VolumeWeight => Value::Number(world.get::<PostVolume>(entity)?.weight),
        Prop::VolumePriority => Value::Number(world.get::<PostVolume>(entity)?.priority as f32),
        Prop::ProbeUpdate
        | Prop::ProbeInterval
        | Prop::ProbeBlend
        | Prop::ProbeBoxProjection
        | Prop::ProbeIntensity
        | Prop::ProbeImportance
        | Prop::ProbeResolution
        | Prop::ProbeCaptureOffset => probe_value(world.get::<ReflectionProbe>(entity)?, prop)?,
        Prop::ReverbSize => Value::Vector(world.get::<ReverbProbe>(entity)?.size.to_vec()),
        Prop::ReverbSpacing => Value::Number(world.get::<ReverbProbe>(entity)?.spacing),
        Prop::VoxelRopeHangs => Value::Vector(world.get::<voxear_engine::voxel_ropes::VoxelRope>(entity)?.hangs.to_vec()),
        Prop::VoxelRopeLength => Value::Number(world.get::<voxear_engine::voxel_ropes::VoxelRope>(entity)?.length),
        Prop::VoxelRopeStrength => Value::Number(world.get::<voxear_engine::voxel_ropes::VoxelRope>(entity)?.strength),
        Prop::WindStrength => Value::Number(world.get::<WindZone>(entity)?.strength),
        Prop::WindGusts => Value::Number(world.get::<WindZone>(entity)?.gusts),
        Prop::WindGustSize => Value::Number(world.get::<WindZone>(entity)?.gust_size),
        Prop::WindGustSpeed => Value::Number(world.get::<WindZone>(entity)?.gust_speed),
        Prop::WindShape => {
            let shape = world.get::<WindZone>(entity)?.shape;
            let index = WindShape::ALL.iter().position(|s| *s == shape).unwrap_or(0);
            Value::Choice(index, WindShape::ALL.iter().map(|s| s.name().to_string()).collect())
        }
        Prop::WindSize => Value::Vector(world.get::<WindZone>(entity)?.size.to_vec()),
        Prop::WindWidth => Value::Number(world.get::<WindZone>(entity)?.size[0]),
        Prop::WindFalloff => Value::Number(world.get::<WindZone>(entity)?.falloff),
        Prop::WindTurbulence => Value::Number(world.get::<WindZone>(entity)?.turbulence),
        // Which settings have it simulated, its graph only when the graph has an Update.
        Prop::ParticleSimulated => {
            let graphs = world.resource::<voxear_render::ParticleGraphs>();
            Value::Fixed(match world.get::<ParticleSystem>(entity)?.simulated_by(graphs) {
                needs if needs.is_empty() => "No".into(),
                needs => needs.join(", "),
            })
        }
        Prop::ParticleGraph => Value::Asset(guid_label(game, world.get::<ParticleSystem>(entity)?.graph)),
        Prop::ParticleDuration
        | Prop::ParticleLooping
        | Prop::ParticleRate
        | Prop::ParticleBurst
        | Prop::ParticleEmitRoom
        | Prop::ParticleOffScreen
        | Prop::ParticleLodDistance
        | Prop::ParticleMaxDistance
        | Prop::ParticleLifetime
        | Prop::ParticleSpeed
        | Prop::ParticleSize
        | Prop::ParticleSizeEnd
        | Prop::ParticleColor
        | Prop::ParticleOpacity
        | Prop::ParticleColorEnd
        | Prop::ParticleOpacityEnd
        | Prop::ParticleIntensity
        | Prop::ParticleBlend
        | Prop::ParticleLit
        | Prop::ParticleSoftness
        | Prop::ParticleShape
        | Prop::ParticleRadius
        | Prop::ParticleAngle
        | Prop::ParticleBoxSize
        | Prop::ParticleGravity
        | Prop::ParticleDrag
        | Prop::ParticleSpin
        | Prop::ParticleSeed
        | Prop::ParticleSizeCurve
        | Prop::ParticleOpacityCurve
        | Prop::ParticleSpeedCurve
        | Prop::ParticleColorGradient
        | Prop::ParticleSpace
        | Prop::ParticleWind
        | Prop::ParticleTurbulence
        | Prop::ParticleTurbulenceSize
        | Prop::ParticleCollision
        | Prop::ParticleBounce
        | Prop::ParticleFriction
        | Prop::ParticleLifeLost
        | Prop::ParticleForces
        | Prop::ParticleTiles
        | Prop::ParticleAnimate
        | Prop::ParticleMotionVectors
        | Prop::ParticleMotionStrength
        | Prop::ParticleCastShadows
        | Prop::ParticleAnyOrder
        | Prop::ParticleMeshLodBias
        | Prop::ParticleShadowDensity
        | Prop::ParticleStretch
        | Prop::ParticleDelay
        | Prop::ParticleLight
        | Prop::ParticleSixWay
        | Prop::ParticleEmission
        | Prop::ParticleEmissionRamp
        | Prop::ParticleLightRange
        | Prop::ParticleTrails
        | Prop::ParticleTrailTime
        | Prop::ParticleTrailWidth
        | Prop::ParticleRibbonPicture
        | Prop::ParticleHitEvents
        | Prop::ParticleSheltered
        | Prop::ParticleUpright
        | Prop::ParticleFogVolume
        | Prop::ParticleDistortionShape
        | Prop::ParticleDistortionStrength
        | Prop::ParticleDistortionSplit
        | Prop::ParticleDistortionWidth => particle_value(world.get::<ParticleSystem>(entity)?, prop)?,
        Prop::ParticleMesh => Value::Asset(match world.get::<ParticleSystem>(entity)?.mesh {
            None => "None".into(),
            Some(ParticleMesh::Builtin(mesh)) => mesh.name().into(),
            Some(ParticleMesh::Asset(guid)) => guid_label(game, Some(guid)),
        }),
        Prop::ParticleLightMap => Value::Asset(match world.get::<ParticleSystem>(entity)?.light_map {
            ParticleTexture::Builtin(_) => "None".into(),
            ParticleTexture::Asset(guid) => guid_label(game, Some(guid)),
        }),
        Prop::ParticleMotionMap => Value::Asset(match world.get::<ParticleSystem>(entity)?.motion_map {
            ParticleTexture::Builtin(_) => "Worked Out".into(),
            ParticleTexture::Asset(guid) => guid_label(game, Some(guid)),
        }),
        Prop::ParticleEffect => Value::Asset(match world.get::<ParticleSystem>(entity)?.effect {
            None => "None".into(),
            Some(EffectRef::Builtin(starter)) => starter.name().into(),
            Some(EffectRef::Asset(guid)) => guid_label(game, Some(guid)),
        }),
        Prop::ParticleTexture => Value::Asset(match world.get::<ParticleSystem>(entity)?.texture {
            ParticleTexture::Builtin(texture) => texture.name().into(),
            ParticleTexture::Asset(guid) => guid_label(game, Some(guid)),
        }),
        Prop::ForceKind => {
            let kind = world.get::<ForceField>(entity)?.kind;
            let index = ForceKind::ALL.iter().position(|k| *k == kind).unwrap_or(0);
            Value::Choice(index, ForceKind::ALL.iter().map(|k| k.name().to_string()).collect())
        }
        Prop::ForceStrength => Value::Number(world.get::<ForceField>(entity)?.strength),
        Prop::ForceRadius => Value::Number(world.get::<ForceField>(entity)?.radius),
        Prop::SmokeSize
        | Prop::SmokeCell
        | Prop::SmokeDensity
        | Prop::SmokeColor
        | Prop::SmokeSoftness
        | Prop::SmokeWisps
        | Prop::SmokeBillows
        | Prop::SmokeWind
        | Prop::SmokeSelfShadow
        | Prop::SmokeSpread
        | Prop::SmokeLasts
        | Prop::SmokeFade
        | Prop::SmokeSeed
        | Prop::SmokePlayOnStart => smoke_value(world.get::<voxear_render::Smoke>(entity)?, prop)?,
        Prop::VoxelSize
        | Prop::VoxelsPerMetre
        | Prop::VoxelEndless
        | Prop::VoxelReach
        | Prop::VoxelDistance
        | Prop::VoxelRingSize
        | Prop::VoxelHorizon
        | Prop::VoxelSea
        | Prop::VoxelWater
        | Prop::VoxelFelled
        | Prop::VoxelRegrow
        | Prop::VoxelRocks
        | Prop::VoxelRockSpacing
        | Prop::VoxelRockHowOften
        | Prop::VoxelRockSize
        | Prop::VoxelRockHeight
        | Prop::VoxelRockDrift
        | Prop::VoxelRockTurn
        | Prop::VoxelRockEmbers
        | Prop::VoxelMostRocks
        | Prop::VoxelRockSeed
        | Prop::VoxelAnchor
        | Prop::VoxelStrain
        | Prop::VoxelBuilt
        | Prop::VoxelMostPieces
        | Prop::VoxelPiecesInPlane
        | Prop::VoxelImpacts
        | Prop::VoxelCrushFrom
        | Prop::VoxelImpactStrength
        | Prop::VoxelDebris
        | Prop::VoxelDebrisAmount
        | Prop::VoxelMostDebris
        | Prop::VoxelDebrisLasts
        | Prop::VoxelGround
        | Prop::VoxelGroundHeight
        | Prop::VoxelHills
        | Prop::VoxelHillSpacing
        | Prop::VoxelGrass
        | Prop::VoxelGrassHeight
        | Prop::VoxelFlowers
        | Prop::VoxelSeed
        | Prop::VoxelStamps => {
            voxel_value(&world.get::<voxear_engine::voxel_volumes::VoxelVolumeSource>(entity)?.0, prop)?
        }
        Prop::VoxelGenerator => {
            let source = world.get::<voxear_engine::voxel_volumes::VoxelVolumeSource>(entity)?;
            let reference = source.0.generator.as_deref();
            Value::Asset(guid_label(game, reference.and_then(|r| game.content.parse(r).ok()?.guid())))
        }
        Prop::VoxelTreePlant(kind) => {
            let source = world.get::<voxear_engine::voxel_volumes::VoxelVolumeSource>(entity)?;
            let reference = source.0.trees.get(*kind)?.plant.as_str();
            Value::Asset(guid_label(game, game.content.parse(reference).ok().and_then(|parsed| parsed.guid())))
        }
        Prop::VoxelTreesPerHectare(kind) => {
            let source = world.get::<voxear_engine::voxel_volumes::VoxelVolumeSource>(entity)?;
            Value::Number(source.0.trees.get(*kind)?.per_hectare)
        }
        Prop::VoxelTreeAdd => {
            world.get::<voxear_engine::voxel_volumes::VoxelVolumeSource>(entity)?;
            Value::Asset("None".into())
        }
        // The floor the volume is made with: the one it says, or the one worked out from its generator.
        Prop::VoxelGeneratorFloor => {
            let source = world.get::<voxear_engine::voxel_volumes::VoxelVolumeSource>(entity)?;
            let made =
                world.get::<voxear_render::VoxelVolume>(entity).and_then(|v| v.generator.as_ref().map(|g| g.floor));
            Value::Number(source.0.generator_floor.or(made).unwrap_or(0.0))
        }
        Prop::VoxelGeneratorAt => {
            let source = world.get::<voxear_engine::voxel_volumes::VoxelVolumeSource>(entity)?;
            Value::Vector(source.0.generator_at.to_vec())
        }
        Prop::MistEmitting
        | Prop::MistWidth
        | Prop::MistDensity
        | Prop::MistColor
        | Prop::MistLinger
        | Prop::MistSeed => mist_value(world.get::<voxear_render::Mist>(entity)?, prop)?,
        Prop::UiPanelDocument => {
            let document = world.get::<voxear_render::UiPanel>(entity)?.document;
            Value::Asset(document.and_then(|guid| game.content.db().get(guid)).map_or("None".into(), |e| e.path.clone()))
        }
        Prop::UiPanelSize => Value::Vector(world.get::<voxear_render::UiPanel>(entity)?.size.to_vec()),
        Prop::ScreenUiDocument => {
            let document = world.get::<voxear_engine::screen_ui::ScreenUi>(entity)?.document;
            Value::Asset(document.and_then(|guid| game.content.db().get(guid)).map_or("None".into(), |e| e.path.clone()))
        }
        Prop::ScreenUiOrder => Value::Whole(i64::from(world.get::<voxear_engine::screen_ui::ScreenUi>(entity)?.order)),
        Prop::LocalizedKey => {
            let key = &world.get::<voxear_engine::localized_text::LocalizedText>(entity)?.key;
            Value::Asset(if key.is_empty() { "None".into() } else { key.clone() })
        }
        Prop::LocalizedElement => {
            let element = world.get::<voxear_engine::localized_text::LocalizedText>(entity)?.element.clone();
            let mut options = vec![FIRST_LABEL.to_string()];
            options.extend(document_text_elements(game, entity));
            if !element.is_empty() && !options.contains(&element) {
                options.push(element.clone());
            }
            Value::Choice(options.iter().position(|name| *name == element).unwrap_or(0), options)
        }
        Prop::LocalizedValue(name) => {
            let text = world.get::<voxear_engine::localized_text::LocalizedText>(entity)?;
            Value::Text(text.values.get(name).cloned().unwrap_or_default())
        }
        Prop::MapMinimap => Value::Toggle(world.get::<voxear_engine::map::Map>(entity)?.minimap),
        Prop::MapCorner => {
            use voxear_engine::map::MapCorner;
            let corner = world.get::<voxear_engine::map::Map>(entity)?.corner;
            let index = MapCorner::ALL.iter().position(|c| *c == corner).unwrap_or(0);
            Value::Choice(index, MapCorner::ALL.iter().map(|c| c.name().to_string()).collect())
        }
        Prop::MapSize => Value::Number(world.get::<voxear_engine::map::Map>(entity)?.size),
        Prop::MapZoom => map_zoom(world.get::<voxear_engine::map::Map>(entity)?.zoom),
        Prop::MapTurns => Value::Toggle(world.get::<voxear_engine::map::Map>(entity)?.turns),
        Prop::MapRound => Value::Toggle(world.get::<voxear_engine::map::Map>(entity)?.round),
        Prop::MapTilt => Value::Number(world.get::<voxear_engine::map::Map>(entity)?.tilt),
        Prop::MapOpenZoom => map_zoom(world.get::<voxear_engine::map::Map>(entity)?.map_zoom),
        Prop::MapOpenAction => {
            let action = world.get::<voxear_engine::map::Map>(entity)?.open_action.clone();
            let names = world.resource::<voxear_engine::ActionNames>();
            Value::Asset(action.map_or("None".to_string(), |id| names.map_or(id.clone(), |names| names.label(&id))))
        }
        Prop::MapOpenSize => Value::Number(round3(world.get::<voxear_engine::map::Map>(entity)?.map_size * 100.0)),
        Prop::MapOpenTilt => Value::Number(world.get::<voxear_engine::map::Map>(entity)?.map_tilt),
        Prop::MapPointer => Value::Toggle(world.get::<voxear_engine::map::Map>(entity)?.pointer_control),
        Prop::MapShows => {
            use voxear_engine::map::MapShows;
            let shows = world.get::<voxear_engine::map::Map>(entity)?.shows;
            let index = MapShows::ALL.iter().position(|s| *s == shows).unwrap_or(0);
            Value::Choice(index, MapShows::ALL.iter().map(|s| s.name().to_string()).collect())
        }
        Prop::MarkerIcon => {
            use voxear_engine::map::MapIcon;
            let icon = world.get::<voxear_engine::map::MapMarker>(entity)?.icon;
            let index = MapIcon::ALL.iter().position(|i| *i == icon).unwrap_or(0);
            Value::Choice(index, MapIcon::ALL.iter().map(|i| i.name().to_string()).collect())
        }
        Prop::MarkerLabel => Value::Text(world.get::<voxear_engine::map::MapMarker>(entity)?.label.clone()),
        Prop::MarkerColor => Value::Color(world.get::<voxear_engine::map::MapMarker>(entity)?.color.map(round3)),
        Prop::MarkerShows => {
            use voxear_engine::map::MarkerShows;
            let shows = world.get::<voxear_engine::map::MapMarker>(entity)?.shows;
            let index = MarkerShows::ALL.iter().position(|s| *s == shows).unwrap_or(0);
            Value::Choice(index, MarkerShows::ALL.iter().map(|s| s.name().to_string()).collect())
        }
        Prop::MarkerEdge => Value::Toggle(world.get::<voxear_engine::map::MapMarker>(entity)?.stays_at_edge),
        Prop::UiPanelPixels => Value::Number(world.get::<voxear_render::UiPanel>(entity)?.pixels_per_metre),
        Prop::UiPanelFaceCamera => Value::Toggle(world.get::<voxear_render::UiPanel>(entity)?.face_camera),
        Prop::UiPanelTwoSided => Value::Toggle(world.get::<voxear_render::UiPanel>(entity)?.two_sided),
        Prop::UiPanelClickable => Value::Toggle(world.get::<voxear_render::UiPanel>(entity)?.clickable),
        Prop::NetPriority => Value::Number(world.get::<voxear_engine::net::NetObject>(entity)?.priority),
        Prop::NetRange => Value::Number(world.get::<voxear_engine::net::NetObject>(entity)?.range),
        Prop::AnimatorClip => {
            Value::Asset(clip_label(game, &world.get::<voxear_engine::animation::Animator>(entity)?.clip))
        }
        Prop::AnimatorSpeed => Value::Number(world.get::<voxear_engine::animation::Animator>(entity)?.speed),
        Prop::AnimatorLooping => Value::Toggle(world.get::<voxear_engine::animation::Animator>(entity)?.looping),
        Prop::AnimatorBlend => Value::Number(world.get::<voxear_engine::animation::Animator>(entity)?.blend),
        Prop::AnimatorRootMotion => Value::Toggle(world.get::<voxear_engine::animation::Animator>(entity)?.root_motion),
        Prop::AnimatorGraph => {
            let graph = &world.get::<voxear_engine::animation::Animator>(entity)?.graph;
            let guid = game.content.parse(graph).ok().and_then(|reference| reference.guid());
            Value::Asset(guid.and_then(|guid| game.content.db().get(guid)).map_or("None".into(), |e| e.path.clone()))
        }
        Prop::AnimatorParameter(name) => {
            let animator = world.get::<voxear_engine::animation::Animator>(entity)?;
            let graph = animator_graph(world, &animator.graph)?;
            let parameter = &graph.parameters[graph.parameter(name)?];
            let value = animator.parameters.get(name).copied().unwrap_or_else(|| parameter.start());
            match parameter.kind {
                voxear_engine::animation::ParameterKind::Number => Value::Number(value),
                _ => Value::Toggle(value != 0.0),
            }
        }
        Prop::MobLegSwing => Value::Number(world.get::<voxear_engine::animation::MobMotion>(entity)?.leg_swing),
        Prop::MobArmSwing => Value::Number(world.get::<voxear_engine::animation::MobMotion>(entity)?.arm_swing),
        Prop::MobStride => Value::Number(world.get::<voxear_engine::animation::MobMotion>(entity)?.stride),
        Prop::MobBounce => Value::Number(world.get::<voxear_engine::animation::MobMotion>(entity)?.bounce),
        Prop::MobIdle => Value::Number(world.get::<voxear_engine::animation::MobMotion>(entity)?.idle),
        Prop::MobLookSpeed => Value::Number(world.get::<voxear_engine::animation::MobMotion>(entity)?.look_speed),
        Prop::MobLookLimit => Value::Number(world.get::<voxear_engine::animation::MobMotion>(entity)?.look_limit),
        Prop::MobLag => Value::Number(world.get::<voxear_engine::animation::MobMotion>(entity)?.lag),
        Prop::BlockMobSpeed => Value::Number(world.get::<voxear_engine::block_mob::BlockMob>(entity)?.speed),
        Prop::BlockMobTurnSpeed => Value::Number(world.get::<voxear_engine::block_mob::BlockMob>(entity)?.turn_speed),
        Prop::BlockMobSwims => Value::Toggle(world.get::<voxear_engine::block_mob::BlockMob>(entity)?.swims),
        Prop::BlockMobOpensDoors => Value::Toggle(world.get::<voxear_engine::block_mob::BlockMob>(entity)?.opens_doors),
        Prop::BlockMobClimbs => Value::Toggle(world.get::<voxear_engine::block_mob::BlockMob>(entity)?.climbs),
        Prop::BlockMobWander => Value::Number(world.get::<voxear_engine::block_mob::BlockMob>(entity)?.wander),
        Prop::AttachBone => {
            // The parent's model's bones, none first.
            let attachment = world.get::<voxear_engine::animation::BoneAttachment>(entity)?;
            let parent = world.get::<voxear_scene::Parent>(entity).map(|parent| parent.0);
            let model = parent
                .and_then(|p| world.get::<voxear_render::ModelRenderer>(p))
                .and_then(|m| m.animation.clone());
            let mut names = vec!["None".to_string()];
            names.extend(model.iter().flat_map(|a| a.skeleton.bones.iter().map(|bone| bone.name.clone())));
            let index = names.iter().skip(1).position(|name| *name == attachment.bone).map_or(0, |i| i + 1);
            Value::Choice(index, names)
        }
        Prop::AttachOffset => Value::Vector(world.get::<BoneAttachment>(entity)?.offset.to_vec()),
        Prop::AttachTurn => Value::Toggle(world.get::<voxear_engine::animation::BoneAttachment>(entity)?.turn),
        Prop::AttachHide => Value::Toggle(world.get::<voxear_engine::animation::BoneAttachment>(entity)?.hide),
        Prop::ViewMouseLook => Value::Toggle(world.get::<FirstPersonView>(entity)?.mouse_look),
        Prop::ViewSensitivity => Value::Number(world.get::<FirstPersonView>(entity)?.sensitivity),
        Prop::ViewPitchLimits => Value::Vector(world.get::<FirstPersonView>(entity)?.pitch_limits.to_vec()),
        Prop::ViewBob => Value::Number(world.get::<FirstPersonView>(entity)?.bob),
        Prop::ViewEyes => Value::Vector(world.get::<FirstPersonView>(entity)?.eyes.to_vec()),
        Prop::ViewTurnObj => Value::Toggle(world.get::<FirstPersonView>(entity)?.turn_obj),
        Prop::ViewLean => Value::Number(world.get::<FirstPersonView>(entity)?.lean),
        Prop::ViewTwist => Value::Number(world.get::<FirstPersonView>(entity)?.twist),
        Prop::ViewHideHead => Value::Toggle(world.get::<FirstPersonView>(entity)?.hide_head),
        Prop::GunKind => {
            let kind = world.get::<Gun>(entity)?.kind;
            let at = GunKind::ALL.iter().position(|k| *k == kind).unwrap_or(0);
            Value::Choice(at, GunKind::ALL.iter().map(|k| k.title().to_string()).collect())
        }
        Prop::GunMass => Value::Number(world.get::<Gun>(entity)?.mass),
        Prop::GunLength => Value::Number(world.get::<Gun>(entity)?.length),
        Prop::GunFireRate => Value::Number(world.get::<Gun>(entity)?.fire_rate),
        Prop::GunRecoil => Value::Number(world.get::<Gun>(entity)?.recoil),
        Prop::GunGripAt => Value::Vector(world.get::<Gun>(entity)?.grip.position.to_vec()),
        Prop::GunGripTurn => Value::Vector(world.get::<Gun>(entity)?.grip.rotation.to_vec()),
        Prop::GunSupportAt => Value::Vector(world.get::<Gun>(entity)?.support.position.to_vec()),
        Prop::GunSupportTurn => Value::Vector(world.get::<Gun>(entity)?.support.rotation.to_vec()),
        Prop::GunRearSight => Value::Vector(world.get::<Gun>(entity)?.rear_sight.to_vec()),
        Prop::GunFrontSight => Value::Vector(world.get::<Gun>(entity)?.front_sight.to_vec()),
        Prop::GunEyeRelief => Value::Number(world.get::<Gun>(entity)?.eye_relief),
        Prop::GunAimFov => Value::Number(world.get::<Gun>(entity)?.aim_fov),
        Prop::GunMuzzle => Value::Vector(world.get::<Gun>(entity)?.muzzle.to_vec()),
        Prop::GunButt => Value::Vector(world.get::<Gun>(entity)?.butt.to_vec()),
        Prop::HolderHip => Value::Vector(world.get::<GunHolder>(entity)?.hip.to_vec()),
        Prop::HolderHipTurn => Value::Vector(world.get::<GunHolder>(entity)?.hip_turn.to_vec()),
        Prop::HolderShoulder => Value::Vector(world.get::<GunHolder>(entity)?.shoulder.to_vec()),
        Prop::HolderAimTime => Value::Number(world.get::<GunHolder>(entity)?.aim_time),
        Prop::HolderSway => Value::Number(world.get::<GunHolder>(entity)?.sway),
        Prop::HolderBob => Value::Number(world.get::<GunHolder>(entity)?.bob),
        Prop::HolderBreathing => Value::Number(world.get::<GunHolder>(entity)?.breathing),
        Prop::HolderWallCheck => Value::Toggle(world.get::<GunHolder>(entity)?.wall_check),
        Prop::HolderBaseOnly => Value::Toggle(world.get::<GunHolder>(entity)?.base_only),
        Prop::PartRole => {
            let role = world.get::<GunPart>(entity)?.role;
            let at = PART_ROLES.iter().position(|(r, _)| *r == role).unwrap_or(0);
            Value::Choice(at, PART_ROLES.iter().map(|(_, name)| name.to_string()).collect())
        }
        Prop::PartBone => {
            // The gun's model's bones, none first: a part on a bone moves the bone.
            let part = world.get::<GunPart>(entity)?;
            let mut names = vec!["None".to_string()];
            names.extend(parent_bones(world, entity));
            let index = names.iter().skip(1).position(|name| *name == part.bone).map_or(0, |i| i + 1);
            Value::Choice(index, names)
        }
        Prop::PartMotion => {
            let turns = matches!(world.get::<GunPart>(entity)?.motion, PartMotion::Turn { .. });
            Value::Choice(usize::from(turns), vec!["Slide".into(), "Turn".into()])
        }
        Prop::PartAxis => Value::Vector(match world.get::<GunPart>(entity)?.motion {
            PartMotion::Slide { axis, .. } | PartMotion::Turn { axis, .. } => axis.to_vec(),
        }),
        Prop::PartAmount => Value::Number(match world.get::<GunPart>(entity)?.motion {
            PartMotion::Slide { travel, .. } => travel,
            PartMotion::Turn { angle, .. } => angle,
        }),
        Prop::PartPivot => Value::Vector(match world.get::<GunPart>(entity)?.motion {
            PartMotion::Turn { pivot, .. } => pivot.to_vec(),
            PartMotion::Slide { .. } => vec![0.0; 3],
        }),
        Prop::PartHandle => Value::Vector(world.get::<GunPart>(entity)?.handle.to_vec()),
        Prop::PartThenPull => Value::Number(match world.get::<GunPart>(entity)?.then {
            Some(PartMotion::Slide { travel, .. }) => travel,
            _ => 0.0,
        }),
        Prop::GunHandling => {
            let handling = &world.get::<Gun>(entity)?.handling;
            let guid = game.content.parse(handling).ok().and_then(|reference| reference.guid());
            Value::Asset(guid.and_then(|guid| game.content.db().get(guid)).map_or("None".into(), |e| e.path.clone()))
        }
        Prop::MatcherMotionSet => {
            let set = &world.get::<voxear_engine::animation::MotionMatcher>(entity)?.motion_set;
            let guid = game.content.parse(set).ok().and_then(|reference| reference.guid());
            Value::Asset(guid.and_then(|guid| game.content.db().get(guid)).map_or("None".into(), |e| e.path.clone()))
        }
        Prop::MatcherIdleSpeed
        | Prop::MatcherSearchEvery
        | Prop::MatcherBlend
        | Prop::MatcherTurnRate
        | Prop::MatcherTurnToMovement
            | Prop::MatcherLegTurn
        | Prop::MatcherMatchSpeed
        | Prop::MatcherRootMotion
        | Prop::MatcherFootLocking
        | Prop::MatcherDebug
        | Prop::MatcherSearchOn => {
            matcher_value(world.get::<voxear_engine::animation::MotionMatcher>(entity)?, prop)?
        }
        Prop::OceanWeather => {
            let weather = world.get::<Ocean>(entity)?.weather;
            let index = Weather::ALL.iter().position(|w| *w == weather).unwrap_or(0);
            Value::Choice(index, Weather::ALL.iter().map(|w| w.name().to_string()).collect())
        }
        Prop::OceanWindSource => {
            let source = world.get::<Ocean>(entity)?.wind_source;
            let index = WindSource::ALL.iter().position(|w| *w == source).unwrap_or(0);
            Value::Choice(index, WindSource::ALL.iter().map(|w| w.name().to_string()).collect())
        }
        Prop::OceanTransition => Value::Number(world.get::<Ocean>(entity)?.transition),
        Prop::OceanSwellWind => Value::Number(world.get::<Ocean>(entity)?.swell_wind),
        Prop::OceanSwellFetch => Value::Number(world.get::<Ocean>(entity)?.swell_fetch),
        Prop::OceanWind => Value::Number(world.get::<Ocean>(entity)?.wind),
        Prop::OceanFetch => Value::Number(world.get::<Ocean>(entity)?.fetch),
        Prop::OceanChoppiness => Value::Number(world.get::<Ocean>(entity)?.choppiness),
        Prop::OceanWaveScale => Value::Number(world.get::<Ocean>(entity)?.wave_scale),
        Prop::OceanDeep => Value::Color(world.get::<Ocean>(entity)?.deep.map(round3)),
        Prop::OceanScatter => Value::Color(world.get::<Ocean>(entity)?.scatter.map(round3)),
        Prop::OceanFoam => Value::Number(world.get::<Ocean>(entity)?.foam),
        Prop::OceanSpray => Value::Number(world.get::<Ocean>(entity)?.spray),
        Prop::OceanClarity => Value::Color(world.get::<Ocean>(entity)?.clarity.map(round3)),
        Prop::OceanMurk => Value::Number(world.get::<Ocean>(entity)?.murk),
        Prop::OceanShores => Value::Toggle(world.get::<Ocean>(entity)?.shores),
        Prop::OceanFoamTrails => Value::Toggle(world.get::<Ocean>(entity)?.foam_trails),
        Prop::OceanFoam3d => Value::Toggle(world.get::<Ocean>(entity)?.foam_3d),
        Prop::OceanLightBending => Value::Toggle(world.get::<Ocean>(entity)?.light_bending),
        Prop::OceanLightShafts => Value::Toggle(world.get::<Ocean>(entity)?.light_shafts),
        Prop::OceanWetLens => Value::Toggle(world.get::<Ocean>(entity)?.wet_lens),
        Prop::OceanFineRipples => Value::Toggle(world.get::<Ocean>(entity)?.fine_ripples),
        Prop::OceanSpecks => Value::Toggle(world.get::<Ocean>(entity)?.specks),
        Prop::OceanWetEdges => Value::Toggle(world.get::<Ocean>(entity)?.wet_edges),
        Prop::PoolSize => Value::Vector(world.get::<Pool>(entity)?.size.to_vec()),
        Prop::PoolDepth => Value::Number(world.get::<Pool>(entity)?.depth),
        Prop::PoolLiquid => {
            let liquid = world.get::<Pool>(entity)?.liquid;
            let index = Liquid::ALL.iter().position(|l| *l == liquid).unwrap_or(0);
            Value::Choice(index, Liquid::ALL.iter().map(|l| l.name().to_string()).collect())
        }
        Prop::PoolWaves => Value::Number(world.get::<Pool>(entity)?.waves),
        Prop::PoolDeep => Value::Color(world.get::<Pool>(entity)?.deep.map(round3)),
        Prop::PoolScatter => Value::Color(world.get::<Pool>(entity)?.scatter.map(round3)),
        Prop::PoolClarity => Value::Color(world.get::<Pool>(entity)?.clarity.map(round3)),
        Prop::PoolMurk => Value::Number(world.get::<Pool>(entity)?.murk),
        Prop::PoolCooling => Value::Number(world.get::<Pool>(entity)?.cooling),
        Prop::PoolGlow => Value::Number(world.get::<Pool>(entity)?.glow),
        Prop::PathPoints => Value::Fixed(world.get::<voxear_scene::Path>(entity)?.points.len().to_string()),
        Prop::PathClosed => Value::Toggle(world.get::<voxear_scene::Path>(entity)?.closed),
        Prop::StreamLiquid => {
            let liquid = world.get::<Stream>(entity)?.liquid;
            let index = Liquid::ALL.iter().position(|l| *l == liquid).unwrap_or(0);
            Value::Choice(index, Liquid::ALL.iter().map(|l| l.name().to_string()).collect())
        }
        Prop::StreamDepth => Value::Number(world.get::<Stream>(entity)?.depth),
        Prop::StreamSpeed => Value::Number(world.get::<Stream>(entity)?.speed),
        Prop::StreamRapids => Value::Number(world.get::<Stream>(entity)?.rapids),
        Prop::StreamDeep => Value::Color(world.get::<Stream>(entity)?.deep.map(round3)),
        Prop::StreamScatter => Value::Color(world.get::<Stream>(entity)?.scatter.map(round3)),
        Prop::StreamClarity => Value::Color(world.get::<Stream>(entity)?.clarity.map(round3)),
        Prop::StreamMurk => Value::Number(world.get::<Stream>(entity)?.murk),
        Prop::StreamCooling => Value::Number(world.get::<Stream>(entity)?.cooling),
        Prop::StreamGlow => Value::Number(world.get::<Stream>(entity)?.glow),
        Prop::BuoyancySubmerged => Value::Number(world.get::<voxear_engine::water::Buoyancy>(entity)?.submerged),
        Prop::BuoyancyDrag => Value::Number(world.get::<voxear_engine::water::Buoyancy>(entity)?.drag),
        Prop::BuoyancyAngularDrag => Value::Number(world.get::<voxear_engine::water::Buoyancy>(entity)?.angular_drag),
        Prop::DryShape => {
            let shape = world.get::<DryArea>(entity)?.shape;
            let index = DryShape::ALL.iter().position(|s| *s == shape).unwrap_or(0);
            Value::Choice(index, DryShape::ALL.iter().map(|s| s.name().to_string()).collect())
        }
        Prop::DrySize => Value::Vector(world.get::<DryArea>(entity)?.size.to_vec()),
        Prop::CaveForm => {
            let form = world.get::<CaveShape>(entity)?.shape;
            let index = RoomForm::ALL.iter().position(|known| *known == form).unwrap_or(0);
            Value::Choice(index, CAVE_FORMS.iter().map(|name| name.to_string()).collect())
        }
        Prop::CaveMode => {
            let fill = world.get::<CaveShape>(entity)?.mode == CaveMode::Fill;
            Value::Choice(usize::from(fill), CAVE_MODES.iter().map(|name| name.to_string()).collect())
        }
        Prop::CaveSize => Value::Vector(world.get::<CaveShape>(entity)?.size.to_vec()),
        Prop::CaveChance => Value::Number(world.get::<CaveShape>(entity)?.chance),
        Prop::CaveMargin => Value::Number(world.get::<CaveShape>(entity)?.margin),
        Prop::DryWidth => Value::Number(world.get::<DryArea>(entity)?.size[0]),
        Prop::DryHeight => Value::Number(world.get::<DryArea>(entity)?.size[1]),
        Prop::DryBilge => Value::Number(world.get::<DryArea>(entity)?.bilge),
        Prop::DryBilgeOn => Value::Toggle(world.get::<DryArea>(entity)?.bilge_on),
        Prop::DryMesh => Value::Asset(match world.get::<DryArea>(entity)?.mesh {
            None => OWN_MESH.into(),
            Some(mesh) => {
                let reference = game.content.mesh_ref(mesh)?.to_string();
                match BUILTIN_MESHES.iter().find(|(_, r)| *r == reference) {
                    Some((label, _)) => label.to_string(),
                    None => mesh_label(game, &reference),
                }
            }
        }),
        Prop::TimeOfYear => Value::Number(round3(world.get::<Seasons>(entity)?.time_of_year)),
        Prop::Season => {
            let season = world.get::<Seasons>(entity)?.season();
            Value::Choice(season as usize, Season::ALL.iter().map(|s| s.name().to_string()).collect())
        }
        Prop::SeasonColor(season) => Value::Color(world.get::<Seasons>(entity)?.look(*season).color.map(round3)),
        Prop::SeasonColorAmount(season) => Value::Number(world.get::<Seasons>(entity)?.look(*season).color_amount),
        Prop::SeasonSnow(season) => Value::Number(world.get::<Seasons>(entity)?.look(*season).snow),
        Prop::SeasonVariation => Value::Number(world.get::<Seasons>(entity)?.variation),
        Prop::SeasonPatchSize => Value::Number(world.get::<Seasons>(entity)?.patch_size),
        Prop::Dryness => Value::Number(world.get::<Seasons>(entity)?.dryness),
        Prop::DryColor => Value::Color(world.get::<Seasons>(entity)?.dry_color.map(round3)),
        Prop::Wetness => Value::Number(world.get::<Seasons>(entity)?.wetness),
        Prop::GroundCover => Value::Number(world.get::<Seasons>(entity)?.ground_cover),
        Prop::PushRadius => Value::Number(world.get::<FoliageInteraction>(entity)?.radius),
        Prop::PushStrength => Value::Number(world.get::<FoliageInteraction>(entity)?.strength),
        Prop::TrackWidth => Value::Number(world.get::<voxear_render::TrackMaker>(entity)?.width),
        Prop::TrackDepth => Value::Number(world.get::<voxear_render::TrackMaker>(entity)?.depth),
        Prop::WakeSize => Value::Number(world.get::<voxear_render::WaterWake>(entity)?.size),
        Prop::WakeStrength => Value::Number(world.get::<voxear_render::WaterWake>(entity)?.strength),
        Prop::WakeFoam => Value::Number(world.get::<voxear_render::WaterWake>(entity)?.foam),
        Prop::FoliageDraw => Value::Number(world.get::<Foliage>(entity)?.draw_distance),
        Prop::FoliageHealthy => Value::Color(world.get::<Foliage>(entity)?.healthy_color.map(round3)),
        Prop::FoliageDry => Value::Color(world.get::<Foliage>(entity)?.dry_color.map(round3)),
        Prop::FoliageSpread => Value::Number(world.get::<Foliage>(entity)?.color_spread),
        Prop::FoliageFade => Value::Number(world.get::<Foliage>(entity)?.fade_distance),
        Prop::FoliageShadow => Value::Number(world.get::<Foliage>(entity)?.shadow_distance),
        Prop::FoliageImpostors => {
            let impostors = world.get::<Foliage>(entity)?.impostors;
            let index = Impostors::ALL.iter().position(|i| *i == impostors).unwrap_or(0);
            Value::Choice(index, Impostors::ALL.iter().map(|i| i.name().to_string()).collect())
        }
        Prop::FoliageImpostorDistance => Value::Number(world.get::<Foliage>(entity)?.impostor_distance),
        Prop::FoliageVoxelImpostors => Value::Toggle(world.get::<Foliage>(entity)?.voxel_impostors),
        Prop::Projection => {
            let projection = camera()?.projection;
            let index = voxear_render::Projection::ALL.iter().position(|p| *p == projection).unwrap_or(0);
            Value::Choice(index, voxear_render::Projection::ALL.iter().map(|p| p.name().to_string()).collect())
        }
        Prop::FieldOfView => Value::Number(camera()?.fov_y_degrees),
        Prop::OrthoSize => Value::Number(camera()?.size),
        Prop::Near => Value::Number(camera()?.near),
        Prop::Exposure => Value::Number(camera()?.exposure),
        Prop::Sound => Value::Asset(match audio()?.sound.and_then(|id| game.content.sound_guid(id)) {
            Some(guid) => game.content.db().get(guid).map_or_else(|| guid.to_string(), |e| e.path.clone()),
            None => "None".into(),
        }),
        Prop::SoundVolume => Value::Number(audio()?.volume),
        Prop::Pitch => Value::Number(audio()?.pitch),
        Prop::Loop => Value::Toggle(audio()?.looping),
        Prop::PlayOnStart => Value::Toggle(audio()?.play_on_start),
        Prop::SoundSpace => {
            let index = usize::from(audio()?.space == SoundSpace::TwoD);
            Value::Choice(index, SOUND_SPACES.iter().map(|k| k.to_string()).collect())
        }
        Prop::MinDistance => Value::Number(audio()?.min_distance),
        Prop::MaxDistance => Value::Number(audio()?.max_distance),
        Prop::DopplerLevel => Value::Number(audio()?.doppler),
        Prop::Occlusion => {
            let occlusion = audio()?.occlusion;
            let index = SoundOcclusion::ALL.iter().position(|o| *o == occlusion).unwrap_or_default();
            Value::Choice(index, SoundOcclusion::ALL.iter().map(|o| o.label().to_string()).collect())
        }
        Prop::OcclusionRadius => Value::Number(audio()?.occlusion_radius),
        Prop::Transmission => Value::Toggle(audio()?.transmission),
        Prop::Pathing => Value::Toggle(audio()?.pathing),
        Prop::ReverbSend => Value::Number(audio()?.reverb_send),
        Prop::SoundBus => {
            let index = usize::from(audio()?.bus == AudioBus::Music);
            Value::Choice(index, AUDIO_BUSES.iter().map(|k| k.to_string()).collect())
        }
        Prop::LodMeasure => {
            let index = usize::from(lod()?.measure == LodMeasure::Distance);
            Value::Choice(index, LOD_MEASURES.iter().map(|k| k.to_string()).collect())
        }
        Prop::LodCull => Value::Toggle(lod()?.cull),
        Prop::LodObj(level, index) => {
            let obj = *lod()?.levels.get(*level)?.objs.get(*index)?;
            Value::Obj(world.get::<Name>(obj).map_or_else(|| "None".into(), |n| n.0.clone()))
        }
        Prop::LodAdd(level) => {
            lod()?.levels.get(*level)?;
            Value::Obj("None".into())
        }
        // Screen sizes show as percentages, and distances in metres.
        Prop::LodUntil(level) => {
            let group = lod()?;
            let until = group.levels.get(*level)?.until;
            Value::Number(match group.measure {
                LodMeasure::ScreenSize => (until * 1e4).round() / 1e2,
                LodMeasure::Distance => (until * 1e2).round() / 1e2,
            })
        }
        Prop::Field { behaviour, path } => {
            specs(world, entity).iter().find(|s| s.type_name == *behaviour)?;
            fields::get(game, types, entity, behaviour, path)
        }
    })
}

/// Sets a prop. Returns whether anything changed.
pub fn set(
    game: &mut Game,
    renderer: Option<&mut Renderer>,
    types: &ScriptTypes,
    entity: Entity,
    prop: &Prop,
    value: Value,
) -> bool {
    if get(game, types, entity, prop).as_ref() == Some(&value) {
        return false;
    }
    let mut renderer = renderer;
    let changed = match (prop, value) {
        (Prop::Camera(field), Value::Obj(label)) if crate::camera_props::picks_obj(*field) => {
            let choice = choices(game, types, entity, prop).into_iter().find(|(l, _)| *l == label);
            choice.is_some_and(|(_, choice)| pick(game, renderer.as_deref_mut(), types, entity, prop, &choice))
        }
        (Prop::Camera(field), value) => crate::camera_props::set(game, entity, *field, value),
        (Prop::Rig(field), Value::Obj(label)) if crate::rig_props::picks_obj(*field) => {
            let choice = choices(game, types, entity, prop).into_iter().find(|(l, _)| *l == label);
            choice.is_some_and(|(_, choice)| pick(game, renderer.as_deref_mut(), types, entity, prop, &choice))
        }
        (Prop::CameraSees(layer, _), Value::Toggle(on)) => with(&mut game.engine.world, entity, |camera: &mut Camera| {
            camera.layers = if on { camera.layers | 1 << layer } else { camera.layers & !(1 << layer) };
        }),
        // A mesh, material, sound or level's Obj kept after play comes back by its name, as its list has it.
        (
            Prop::Mesh
            | Prop::DryMesh
            | Prop::Material
            | Prop::Sound
            | Prop::LightCookie
            | Prop::LightProfile
            | Prop::ModelSheet
            | Prop::UiPanelDocument
            | Prop::ScreenUiDocument
            | Prop::MapOpenAction
            | Prop::LocalizedKey,
            Value::Asset(label),
        )
        | (
            Prop::LodObj(..) | Prop::LodAdd(_) | Prop::JointConnected | Prop::PortalTo | Prop::CameraFollows,
            Value::Obj(label),
        ) => {
            let choice = choices(game, types, entity, prop).into_iter().find(|(l, _)| *l == label);
            choice.is_some_and(|(_, choice)| pick(game, renderer.as_deref_mut(), types, entity, prop, &choice))
        }
        (Prop::Field { behaviour, path }, value) => {
            fields::set(&mut game.engine.world, types, entity, behaviour, path, &value)
        }
        (Prop::Terrain(field), Value::Asset(label)) if crate::terrain_props::is_picked(*field) => {
            let choice = crate::terrain_props::choices(game, *field).into_iter().find(|(l, _)| *l == label);
            let renderer = renderer.as_deref_mut();
            choice.is_some_and(|(_, choice)| crate::terrain_props::pick(game, renderer, entity, *field, &choice))
        }
        (Prop::Terrain(field), value) => crate::terrain_props::set(game, entity, *field, value),
        (Prop::BlockWorld(field), Value::Asset(label)) if crate::block_props::is_picked(*field) => {
            let choice = crate::block_props::choices(game, *field).into_iter().find(|(l, _)| *l == label);
            let renderer = renderer.as_deref_mut();
            choice.is_some_and(|(_, choice)| crate::block_props::pick(game, renderer, entity, *field, &choice))
        }
        (Prop::BlockWorld(field), value) => {
            crate::block_props::set(game, renderer.as_deref_mut(), entity, *field, value)
        }
        (Prop::Plants(field), Value::Asset(label)) if crate::plants_props::is_picked(*field) => {
            let choice = crate::plants_props::choices(game, *field).into_iter().find(|(l, _)| *l == label);
            choice.is_some_and(|(_, choice)| crate::plants_props::pick(game, entity, *field, &choice))
        }
        (Prop::Plants(field), value) => crate::plants_props::set(game, entity, *field, value),
        (Prop::Heat(field), Value::Asset(label)) if crate::heat_props::is_picked(*field) => {
            let choice = crate::heat_props::choices(game, *field).into_iter().find(|(l, _)| *l == label);
            choice.is_some_and(|(_, choice)| crate::heat_props::pick(game, entity, *field, &choice))
        }
        (Prop::Heat(field), value) => crate::heat_props::set(game, entity, *field, value),
        (Prop::ParticleEffectField(field), value) => {
            crate::particle_fx_props::set(&mut game.engine.world, entity, *field, value)
        }
        (Prop::ParticleGraphValue { property, .. }, value) => {
            crate::particle_fx_props::graph_set(&mut game.engine.world, entity, *property, value)
        }
        (Prop::GroundFit(field), Value::Asset(label)) if crate::fit_props::is_picked(*field) => {
            let choice = crate::fit_props::choices(game, *field).into_iter().find(|(l, _)| *l == label);
            choice.is_some_and(|(_, choice)| crate::fit_props::pick(game, entity, *field, &choice))
        }
        (Prop::GroundFit(field), value) => crate::fit_props::set(game, entity, *field, value),
        (Prop::WhenUnloaded, value) => crate::fit_props::streams_set(game, entity, value),
        (Prop::Road(field), Value::Asset(label)) if crate::road_props::road_picked(*field) => {
            let choice = crate::road_props::block_choices(game).into_iter().find(|(l, _)| *l == label);
            choice.is_some_and(|(_, choice)| crate::road_props::road_pick(game, entity, *field, &choice))
        }
        (Prop::Road(field), value) => crate::road_props::road_set(game, entity, *field, value),
        (Prop::AreaFill(field), Value::Asset(label)) if crate::road_props::area_picked(*field) => {
            let choice = crate::road_props::block_choices(game).into_iter().find(|(l, _)| *l == label);
            choice.is_some_and(|(_, choice)| crate::road_props::area_pick(game, entity, *field, &choice))
        }
        (Prop::AreaFill(field), value) => crate::road_props::area_set(game, entity, *field, value),
        (Prop::World(field), Value::Asset(label)) if crate::world_props::is_picked(*field) => {
            let choice = crate::world_props::choices(game, types, *field).into_iter().find(|(l, _)| *l == label);
            choice.is_some_and(|(_, choice)| crate::world_props::pick(game, entity, *field, &choice))
        }
        (Prop::World(field), value) => crate::world_props::set(game, entity, *field, value),
        (Prop::Placement(field), value) => crate::road_props::placement_set(game, entity, *field, value),
        (Prop::PrefabBrush(field), Value::Asset(label)) if crate::road_props::brush_picked(*field) => {
            let choice = crate::road_props::prefab_choices(game).into_iter().find(|(l, _)| *l == label);
            choice.is_some_and(|(_, choice)| crate::road_props::brush_pick(game, entity, *field, &choice))
        }
        (Prop::PrefabBrush(field), value) => crate::road_props::brush_set(game, entity, *field, value),
        (Prop::VoxelBrush(field), Value::Asset(label)) if crate::voxel_brush::is_picked(*field) => {
            let choice = crate::voxel_brush::choices(game).into_iter().find(|(l, _)| *l == label);
            choice.is_some_and(|(_, choice)| crate::voxel_brush::pick(game, &choice))
        }
        (Prop::VoxelBrush(field), value) => crate::voxel_brush::set(&mut game.engine.world, *field, value),
        (Prop::VoxelGrowth(field), Value::Asset(label)) if crate::voxel_growth_props::is_picked(*field) => {
            let choice = crate::voxel_growth_props::choices(game, types, *field).into_iter().find(|(l, _)| *l == label);
            choice.is_some_and(|(_, choice)| crate::voxel_growth_props::pick(game, entity, *field, &choice))
        }
        (Prop::VoxelGrowth(field), value) => crate::voxel_growth_props::set(game, entity, *field, value),
        (Prop::WalkableDoor, Value::Toggle(on)) => {
            let walkable = game.engine.world.get_mut::<voxear_engine::walkable_models::Walkable>(entity);
            walkable.map(|walkable| walkable.door = on).is_some()
        }
        // How many trees of a kind to a hectare: the volume made again, as its trees are read from the project.
        (Prop::VoxelTreesPerHectare(kind), Value::Number(n)) => {
            use voxear_engine::voxel_volumes::VoxelVolumeSource;
            let world = &mut game.engine.world;
            let Some(mut data) = world.get::<VoxelVolumeSource>(entity).map(|source| source.0.clone()) else {
                return false;
            };
            let Some(trees) = data.trees.get_mut(*kind) else { return false };
            trees.per_hectare = n.clamp(0.0, 400.0);
            voxear_engine::voxel_volumes::set(&mut game.content, &mut game.engine.world, entity, data);
            true
        }
        (Prop::Storm(field), value) => crate::storm_props::set(game, entity, *field, value),
        (Prop::Nav(field), value) => crate::nav_props::set(game, entity, *field, value),
        (Prop::NavArea(field), value) => crate::nav_props::area_set(game, entity, *field, value),
        (Prop::NavLink(field), value) => crate::nav_props::link_set(game, entity, *field, value),
        (Prop::NavObstacle(field), value) => crate::nav_props::obstacle_set(game, entity, *field, value),
        (Prop::Rig(field), value) => crate::rig_props::set(game, entity, *field, value),
        (Prop::Distortion(field), value) => crate::distortion_props::set(game, entity, *field, value),
        (Prop::Decal(field), value) => crate::decal_props::set(game, entity, *field, value),
        (Prop::TwoD(field), value) => crate::two_d_props::set(game, entity, *field, value),
        (Prop::CrowdMember(field), value) => crate::nav_props::crowd_set(game, entity, *field, value),
        (prop, value) => set_component(&mut game.engine.world, entity, prop, value),
    };
    if changed && matches!(prop, Prop::DryShape | Prop::DryMesh | Prop::Mesh) {
        dry_bounds(game, renderer.as_deref(), entity);
    }
    changed
}

/// Keeps a mesh Dry Area's box, which scripts asking about water take as its
/// inside, round the mesh it now has: its own, or its Mesh Renderer's.
fn dry_bounds(game: &mut Game, renderer: Option<&Renderer>, entity: Entity) {
    let world = &game.engine.world;
    let Some(dry) = world.get::<DryArea>(entity) else { return };
    let mesh = dry.mesh.or(world.get::<MeshRenderer>(entity).map(|drawn| drawn.mesh));
    let bounds = mesh.zip(renderer).and_then(|(mesh, renderer)| renderer.mesh_bounds(mesh)).map(|(low, high)| [low, high]);
    if let Some(dry) = game.engine.world.get_mut::<DryArea>(entity) {
        dry.bounds = bounds;
    }
}

/// Takes a script field back to what the script starts it as.
pub fn reset_field(world: &mut World, entity: Entity, prop: &Prop) -> bool {
    let Prop::Field { behaviour, path } = prop else { return false };
    fields::reset(world, entity, behaviour, path)
}

/// Points a reference at what was picked for it. A mesh or material is
/// loaded for the renderer.
pub fn pick(
    game: &mut Game,
    renderer: Option<&mut Renderer>,
    types: &ScriptTypes,
    entity: Entity,
    prop: &Prop,
    choice: &Pick,
) -> bool {
    if let Prop::Terrain(field) = prop {
        return crate::terrain_props::pick(game, renderer, entity, *field, choice);
    }
    if let Prop::BlockWorld(field) = prop {
        return crate::block_props::pick(game, renderer, entity, *field, choice);
    }
    if let Prop::Plants(field) = prop {
        return crate::plants_props::pick(game, entity, *field, choice);
    }
    if let Prop::Heat(field) = prop {
        return crate::heat_props::pick(game, entity, *field, choice);
    }
    if let Prop::TwoD(field) = prop {
        return crate::two_d_props::pick(game, entity, *field, choice);
    }
    if let (Prop::Decal(field), Pick::Asset(choice)) = (prop, choice) {
        return crate::decal_props::pick(game, entity, *field, choice.as_ref());
    }
    if let Prop::GroundFit(field) = prop {
        return crate::fit_props::pick(game, entity, *field, choice);
    }
    if let Prop::Road(field) = prop {
        return crate::road_props::road_pick(game, entity, *field, choice);
    }
    if let Prop::PrefabBrush(field) = prop {
        return crate::road_props::brush_pick(game, entity, *field, choice);
    }
    if let Prop::VoxelBrush(field) = prop
        && crate::voxel_brush::is_picked(*field)
    {
        return crate::voxel_brush::pick(game, choice);
    }
    if let Prop::VoxelGrowth(field) = prop
        && crate::voxel_growth_props::is_picked(*field)
    {
        return crate::voxel_growth_props::pick(game, entity, *field, choice);
    }
    if let Prop::AreaFill(field) = prop {
        return crate::road_props::area_pick(game, entity, *field, choice);
    }
    if let Prop::World(field) = prop {
        return crate::world_props::pick(game, entity, *field, choice);
    }
    match (prop, choice) {
        (Prop::Mesh, Pick::Asset(Some(reference))) => {
            let Some(renderer) = renderer else { return false };
            // A model picked whole, not loaded when the list was made, gives its first mesh.
            let reference = match first_mesh(game, renderer, reference) {
                Some(part) => part,
                None => reference.clone(),
            };
            let Ok(mesh) = game.content.parse(&reference).and_then(|r| game.content.mesh(renderer, &r)) else {
                return false;
            };
            with(&mut game.engine.world, entity, |r: &mut MeshRenderer| r.mesh = mesh)
        }
        (Prop::DryMesh, Pick::Asset(None)) => with(&mut game.engine.world, entity, |d: &mut DryArea| d.mesh = None),
        (Prop::DryMesh, Pick::Asset(Some(reference))) => {
            let Some(renderer) = renderer else { return false };
            let reference = match first_mesh(game, renderer, reference) {
                Some(part) => part,
                None => reference.clone(),
            };
            let Ok(mesh) = game.content.parse(&reference).and_then(|r| game.content.mesh(renderer, &r)) else {
                return false;
            };
            with(&mut game.engine.world, entity, |d: &mut DryArea| d.mesh = Some(mesh))
        }
        (Prop::ModelAsset, Pick::Asset(Some(path))) => {
            let Some(renderer) = renderer else { return false };
            let Some(source) = game.engine.world.get::<ModelSource>(entity).cloned() else { return false };
            // Another model's nodes are other parts, so what this Obj changed of the last one goes.
            let data = ModelData { model: path.clone(), parts: Vec::new(), ..source.0 };
            match voxear_engine::prefab::model_renderer(&mut game.content, renderer, &data) {
                Ok(drawn) => {
                    let world = &mut game.engine.world;
                    let kept = world.get::<ModelRenderer>(entity).map(|r| (r.lod_bias, r.tints));
                    let (lod_bias, tints) = kept.unwrap_or((data.lod_bias, data.tints()));
                    world.insert(entity, ModelRenderer { lod_bias, tints, ..drawn });
                    world.insert(entity, ModelSource(data));
                    true
                }
                Err(error) => {
                    tracing::error!("{error:#}");
                    false
                }
            }
        }
        (Prop::ModelSheet, Pick::Asset(path)) => {
            let Some(renderer) = renderer else { return false };
            let Some(source) = game.engine.world.get::<ModelSource>(entity).cloned() else { return false };
            let sheet = match path {
                Some(path) => match game.content.db().guid_of(path) {
                    Some(guid) => Some(guid.to_string()),
                    None => return false,
                },
                None => None,
            };
            let data = ModelData { sheet, ..source.0 };
            let world = &mut game.engine.world;
            match voxear_engine::model_renderers::redraw(world, &mut game.content, Some(renderer), entity, data) {
                Ok(()) => true,
                Err(error) => {
                    tracing::error!("{error:#}");
                    false
                }
            }
        }
        (Prop::Material, Pick::Asset(path)) => {
            let Some(renderer) = renderer else { return false };
            let source = match path {
                None => MaterialSource::Inline(default_material()),
                Some(path) => match game.content.parse(path) {
                    Ok(reference) => MaterialSource::Asset(reference),
                    Err(_) => return false,
                },
            };
            let Ok(material) = game.content.material(renderer, &source) else { return false };
            with(&mut game.engine.world, entity, |r: &mut MeshRenderer| r.material = material)
        }
        (Prop::LightCookie | Prop::LightProfile, Pick::Asset(path)) => {
            let Some(renderer) = renderer else { return false };
            let texture = match path {
                None => None,
                Some(path) => {
                    let loaded = game.content.parse(path).and_then(|reference| match prop {
                        Prop::LightCookie => game.content.cookie(renderer, &reference),
                        _ => game.content.light_profile(renderer, &reference),
                    });
                    match loaded {
                        Ok(texture) => Some(texture),
                        Err(error) => {
                            tracing::error!("{error:#}");
                            return false;
                        }
                    }
                }
            };
            let cookie = *prop == Prop::LightCookie;
            with(&mut game.engine.world, entity, |light: &mut Light| match cookie {
                true => light.cookie = texture,
                false => light.profile = texture,
            })
        }
        (Prop::ParticleEffect, Pick::Asset(choice)) => {
            // A starter by its reference, or one of the project's effects by its path.
            let effect = match choice {
                None => None,
                Some(path) => match path.parse::<EffectRef>().ok().filter(|effect| matches!(effect, EffectRef::Builtin(_))) {
                    Some(starter) => Some(starter),
                    None => match game.content.parse(path).ok().and_then(|reference| reference.guid()) {
                        Some(guid) => Some(EffectRef::Asset(guid)),
                        None => return false,
                    },
                },
            };
            // Played from its start, so one that plays once is seen.
            game.engine.world.remove::<voxear_render::ParticlePlayback>(entity);
            with(&mut game.engine.world, entity, |system: &mut ParticleSystem| system.effect = effect)
        }
        (Prop::ParticleTexture, Pick::Asset(choice)) => {
            let builtin = |path: &String| BuiltinTexture::from_reference(path).map(ParticleTexture::Builtin);
            let texture = match choice {
                None => ParticleTexture::default(),
                Some(path) => match builtin(path) {
                    Some(texture) => texture,
                    None => match game.content.parse(path).ok().and_then(|reference| reference.guid()) {
                        Some(guid) => ParticleTexture::Asset(guid),
                        None => return false,
                    },
                },
            };
            with(&mut game.engine.world, entity, |system: &mut ParticleSystem| system.texture = texture)
        }
        (Prop::ParticleMesh, Pick::Asset(choice)) => {
            // A built-in mesh by its reference, or one of the project's models by its path.
            let mesh = match choice {
                None => None,
                Some(path) => match BuiltinMesh::from_reference(path) {
                    Some(mesh) => Some(ParticleMesh::Builtin(mesh)),
                    None => match game.content.parse(path).ok().and_then(|reference| reference.guid()) {
                        Some(guid) => Some(ParticleMesh::Asset(guid)),
                        None => return false,
                    },
                },
            };
            with(&mut game.engine.world, entity, |system: &mut ParticleSystem| system.mesh = mesh)
        }
        // A plant for a kind of tree, or none to take the kind away; or a plant to add as one more kind.
        (Prop::VoxelTreePlant(_) | Prop::VoxelTreeAdd, Pick::Asset(choice)) => {
            use voxear_engine::voxel_volumes::{VoxelTreesData, VoxelVolumeSource};
            let plant = match choice {
                None => None,
                Some(path) => {
                    let guid = game.content.parse(path).ok().and_then(|reference| reference.guid());
                    let kind = guid.and_then(|guid| game.content.db().get(guid)).map(|entry| entry.kind);
                    if kind != Some(AssetKind::Plant) {
                        return false;
                    }
                    Some(path.clone())
                }
            };
            let world = &mut game.engine.world;
            let Some(mut data) = world.get::<VoxelVolumeSource>(entity).map(|source| source.0.clone()) else {
                return false;
            };
            match (prop, plant) {
                (Prop::VoxelTreePlant(kind), None) if *kind < data.trees.len() => drop(data.trees.remove(*kind)),
                (Prop::VoxelTreePlant(kind), Some(plant)) if *kind < data.trees.len() => {
                    data.trees[*kind].plant = plant
                }
                (Prop::VoxelTreeAdd, Some(plant)) => {
                    data.trees.push(VoxelTreesData { plant, ..VoxelTreesData::default() })
                }
                _ => return false,
            }
            voxear_engine::voxel_volumes::set(&mut game.content, &mut game.engine.world, entity, data);
            true
        }
        (Prop::VoxelGenerator, Pick::Asset(choice)) => {
            // One of the project's world generators or worlds of blocks, or none for the volume's own ground.
            use voxear_engine::voxel_volumes::VoxelVolumeSource;
            let generator = match choice {
                None => None,
                Some(path) => {
                    let guid = game.content.parse(path).ok().and_then(|reference| reference.guid());
                    let kind = guid.and_then(|guid| game.content.db().get(guid)).map(|entry| entry.kind);
                    if kind != Some(AssetKind::WorldGen) && kind != Some(AssetKind::BlockWorld) {
                        return false;
                    }
                    Some(path.clone())
                }
            };
            let world = &mut game.engine.world;
            let Some(mut data) = world.get::<VoxelVolumeSource>(entity).map(|source| source.0.clone()) else {
                return false;
            };
            // A generator of its own is laid where its ground stands: its floor worked out again.
            if generator != data.generator {
                data.generator_floor = None;
            }
            data.generator = generator;
            voxear_engine::voxel_volumes::set(&mut game.content, &mut game.engine.world, entity, data);
            true
        }
        (Prop::ParticleGraph, Pick::Asset(choice)) => {
            // One of the project's particle graphs, not a shader or a sub-graph.
            let graph = match choice {
                None => None,
                Some(path) => {
                    let Some(guid) = game.content.parse(path).ok().and_then(|reference| reference.guid()) else {
                        return false;
                    };
                    if !game.content.shaders().particle_graphs.iter().any(|graph| graph.guid == guid) {
                        return false;
                    }
                    Some(guid)
                }
            };
            with(&mut game.engine.world, entity, |system: &mut ParticleSystem| system.graph = graph)
        }
        (Prop::ParticleLightMap, Pick::Asset(choice)) => {
            let map = match choice {
                None => ParticleTexture::default(),
                Some(path) => match game.content.parse(path).ok().and_then(|reference| reference.guid()) {
                    Some(guid) => ParticleTexture::Asset(guid),
                    None => return false,
                },
            };
            with(&mut game.engine.world, entity, |system: &mut ParticleSystem| system.light_map = map)
        }
        (Prop::ParticleMotionMap, Pick::Asset(choice)) => {
            let map = match choice {
                None => ParticleTexture::default(),
                Some(path) => match game.content.parse(path).ok().and_then(|reference| reference.guid()) {
                    Some(guid) => ParticleTexture::Asset(guid),
                    None => return false,
                },
            };
            with(&mut game.engine.world, entity, |system: &mut ParticleSystem| system.motion_map = map)
        }
        (Prop::GunHandling, Pick::Asset(choice)) => {
            let handling = match choice {
                None => String::new(),
                Some(path) => match game.content.parse(path) {
                    Ok(reference) => reference.to_string(),
                    Err(_) => return false,
                },
            };
            with(&mut game.engine.world, entity, |gun: &mut Gun| gun.handling = handling)
        }
        (Prop::UiPanelDocument, Pick::Asset(choice)) => {
            let document = match choice {
                None => None,
                Some(path) => match game.content.parse(path).map(|reference| reference.guid()) {
                    Ok(Some(guid)) => Some(guid),
                    _ => return false,
                },
            };
            with(&mut game.engine.world, entity, |panel: &mut voxear_render::UiPanel| panel.document = document)
        }
        (Prop::ScreenUiDocument, Pick::Asset(choice)) => {
            let document = match choice {
                None => None,
                Some(path) => match game.content.parse(path).map(|reference| reference.guid()) {
                    Ok(Some(guid)) => Some(guid),
                    _ => return false,
                },
            };
            with(&mut game.engine.world, entity, |screen: &mut voxear_engine::screen_ui::ScreenUi| screen.document = document)
        }
        (Prop::LocalizedKey, Pick::Key(choice)) => {
            let key = choice.clone().unwrap_or_default();
            with(&mut game.engine.world, entity, |text: &mut voxear_engine::localized_text::LocalizedText| text.key = key)
        }
        (Prop::MapOpenAction, Pick::Key(choice)) => {
            with(&mut game.engine.world, entity, |map: &mut voxear_engine::map::Map| map.open_action = choice.clone())
        }
        (Prop::MatcherMotionSet, Pick::Asset(choice)) => {
            let set = match choice {
                None => String::new(),
                Some(path) => match game.content.parse(path) {
                    Ok(reference) => reference.to_string(),
                    Err(_) => return false,
                },
            };
            let put = |matcher: &mut voxear_engine::animation::MotionMatcher| matcher.motion_set = set;
            with(&mut game.engine.world, entity, put)
        }
        (Prop::AnimatorGraph, Pick::Asset(choice)) => {
            let graph = match choice {
                None => String::new(),
                Some(path) => match game.content.parse(path) {
                    Ok(reference) => reference.to_string(),
                    Err(_) => return false,
                },
            };
            let put = |animator: &mut voxear_engine::animation::Animator| {
                animator.graph = graph;
                animator.parameters.clear();
            };
            with(&mut game.engine.world, entity, put)
        }
        (Prop::AnimatorClip, Pick::Asset(choice)) => {
            let clip = match choice {
                None => String::new(),
                Some(choice) => match clip_reference(game, choice) {
                    Some(reference) => reference,
                    None => return false,
                },
            };
            let set = |animator: &mut voxear_engine::animation::Animator| animator.clip = clip;
            with(&mut game.engine.world, entity, set)
        }
        (Prop::Sound, Pick::Asset(path)) => {
            let sound = match path {
                None => None,
                Some(path) => match game.content.parse(path).and_then(|r| game.content.sound(&r)) {
                    Ok(sound) => Some(sound),
                    Err(error) => {
                        tracing::error!("{error:#}");
                        return false;
                    }
                },
            };
            with(&mut game.engine.world, entity, |source: &mut AudioSource| source.sound = sound)
        }
        // None takes an Obj out of its level; another takes its place, leaving any level it was in.
        (Prop::LodObj(level, index), Pick::Obj(obj)) => with(&mut game.engine.world, entity, |group: &mut LodGroup| {
            let Some(was) = group.levels.get(*level).and_then(|at| at.objs.get(*index)).copied() else { return };
            group.levels[*level].objs.retain(|&o| o != was);
            if let Some(obj) = obj {
                group.put(*level, &[*obj]);
            }
        }),
        (Prop::LodAdd(level), Pick::Obj(Some(obj))) => {
            with(&mut game.engine.world, entity, |group: &mut LodGroup| group.put(*level, &[*obj]))
        }
        // The Portal picked leads back, unless it already leads somewhere: two join both ways from one pick.
        (Prop::PortalTo, Pick::Obj(obj)) => {
            let world = &mut game.engine.world;
            world.remove::<voxear_engine::portals::PortalInto>(entity);
            let to = obj.filter(|&obj| obj != entity && world.has::<Portal>(obj));
            if let Some(other) = to.and_then(|to| world.get_mut::<Portal>(to)).filter(|other| other.to.is_none()) {
                other.to = Some(entity);
            }
            with(world, entity, |portal: &mut Portal| portal.to = to)
        }
        // Into a Portal of a dimension's file: linked as the game makes that dimension.
        (Prop::PortalTo, Pick::Portal(far)) => {
            let world = &mut game.engine.world;
            if !world.has::<Portal>(entity) {
                return false;
            }
            let portal = voxear_engine::lod_groups::FileRef::new(&far.portal);
            let link = voxear_engine::portals::DimensionLink { dimension: far.file.clone(), portal };
            world.insert(entity, voxear_engine::portals::PortalInto(link));
            with(world, entity, |portal: &mut Portal| portal.to = None)
        }
        (Prop::Camera(field), Pick::Obj(obj)) => {
            crate::camera_props::pick_obj(&mut game.engine.world, entity, *field, *obj)
        }
        (Prop::Rig(field), Pick::Obj(obj)) => crate::rig_props::pick_obj(&mut game.engine.world, entity, *field, *obj),
        (Prop::CameraFollows, Pick::Obj(obj)) => {
            let world = &mut game.engine.world;
            match obj.filter(|&obj| obj != entity) {
                Some(follows) => world.insert(entity, voxear_render::CameraFollows(follows)),
                None => world.remove::<voxear_render::CameraFollows>(entity).is_some(),
            }
        }
        // None holds it to the world.
        (Prop::JointConnected, Pick::Obj(obj)) => {
            let obj = obj.filter(|&obj| obj != entity);
            with(&mut game.engine.world, entity, |joint: &mut Joint| joint.connected = obj)
        }
        // A clip field keeps a clip as the Animator's does: a model file picked whole gives its first clip.
        (Prop::Field { behaviour, path }, Pick::Asset(Some(choice)))
            if fields::kind_at(types, behaviour, path) == Some(voxear_engine::script_types::FieldKind::Clip) =>
        {
            let Some(clip) = clip_reference(game, choice) else { return false };
            fields::pick(&mut game.engine.world, types, entity, behaviour, path, &Pick::Asset(Some(clip)))
        }
        (Prop::Field { behaviour, path }, choice) => {
            fields::pick(&mut game.engine.world, types, entity, behaviour, path, choice)
        }
        _ => false,
    }
}

/// Whether a prop is a script's clip field, which takes a clip or a model
/// file with clips dropped on it, as the Animator's clip does.
pub fn takes_clips(types: &ScriptTypes, prop: &Prop) -> bool {
    let Prop::Field { behaviour, path } = prop else { return false };
    fields::kind_at(types, behaviour, path) == Some(voxear_engine::script_types::FieldKind::Clip)
}

/// The Obj a reference that is not a script field points at, as a LOD
/// Group's level's.
pub fn obj_target(world: &World, entity: Entity, prop: &Prop) -> Option<Entity> {
    match prop {
        Prop::LodObj(level, index) => world.get::<LodGroup>(entity)?.levels.get(*level)?.objs.get(*index).copied(),
        Prop::JointConnected => world.get::<Joint>(entity)?.connected,
        Prop::PortalTo => world.get::<Portal>(entity)?.to,
        Prop::CameraFollows => world.get::<voxear_render::CameraFollows>(entity).map(|follows| follows.0),
        Prop::Camera(field) => crate::camera_props::picked(world, entity, *field),
        Prop::Rig(field) => crate::rig_props::picked(world, entity, *field),
        _ => None,
    }
}

/// The Objs directly inside an Obj, in the order the Hierarchy shows them.
pub fn children(game: &Game, entity: Entity) -> Vec<Entity> {
    let world = &game.engine.world;
    let mut inside: Vec<Entity> = world
        .query_ref::<(Entity, &Parent)>()
        .into_iter()
        .filter(|(_, parent)| parent.0 == entity)
        .map(|(child, _)| child)
        .collect();
    let order: Vec<Entity> = game.levels.scene_order().into_iter().flat_map(|(.., objs)| objs).collect();
    inside.sort_by_key(|child| (order.iter().position(|e| e == child).unwrap_or(usize::MAX), child.index()));
    inside
}

/// The levels Add Component gives a LOD Group, from the Objs directly
/// inside its Obj, in the Hierarchy's order: those named as a model's LODs
/// are (`Rock_LOD0`, `Rock_LOD1`) in the level of their number, and the rest
/// share a level with those of the same name, as a model's parts often do,
/// a level for each name.
pub fn lod_levels_inside(game: &Game, entity: Entity) -> Vec<Vec<Entity>> {
    let world = &game.engine.world;
    let name = |obj: Entity| world.get::<Name>(obj).map_or_else(String::new, |n| n.0.clone());
    let inside = children(game, entity);
    let numbered: Vec<(Entity, u32)> =
        inside.iter().filter_map(|&obj| voxear_render::lod_of(&name(obj)).map(|(_, level)| (obj, level))).collect();
    if !numbered.is_empty() {
        let deepest = numbered.iter().map(|&(_, level)| level as usize).max().unwrap_or(0);
        let mut levels = vec![Vec::new(); deepest + 1];
        for (obj, level) in numbered {
            levels[level as usize].push(obj);
        }
        levels.retain(|level| !level.is_empty());
        return levels;
    }
    let mut names: Vec<(String, Vec<Entity>)> = Vec::new();
    for obj in inside {
        let named = name(obj);
        match names.iter_mut().find(|(n, _)| *n == named) {
            Some((_, objs)) => objs.push(obj),
            None => names.push((named, vec![obj])),
        }
    }
    names.into_iter().map(|(_, objs)| objs).collect()
}

/// Puts Objs in a LOD Group's level, as dropping them on it does, each
/// leaving any other level it was in. Only Objs inside the group's Obj.
pub fn put_in_lod_level(game: &mut Game, entity: Entity, level: usize, objs: &[Entity]) -> bool {
    let inside = descendants(game, entity);
    let objs: Vec<Entity> = objs.iter().copied().filter(|obj| inside.contains(obj)).collect();
    !objs.is_empty() && with(&mut game.engine.world, entity, |group: &mut LodGroup| group.put(level, &objs))
}

/// Every Obj inside an Obj, at any depth, each before what is inside it,
/// in the order the Hierarchy shows them.
pub fn descendants(game: &Game, entity: Entity) -> Vec<Entity> {
    let mut found = Vec::new();
    for child in children(game, entity) {
        found.push(child);
        found.extend(descendants(game, child));
    }
    found
}

/// Puts a new level into a LOD Group before the level at `at`, or after the
/// last, showing the first Obj inside the group's Obj that no level shows
/// yet. Before a level, it takes the nearer half of that level's part of
/// the bar, as Unity's Insert Before does.
pub fn insert_lod_level(game: &mut Game, entity: Entity, at: usize) -> bool {
    let inside = children(game, entity);
    with(&mut game.engine.world, entity, |group: &mut LodGroup| {
        let obj = inside.into_iter().find(|child| group.levels.iter().all(|level| !level.objs.contains(child)));
        let at = at.min(group.levels.len());
        let until = match (group.levels.get(at), group.measure) {
            (None, _) => group.next_until(),
            (Some(level), LodMeasure::ScreenSize) => {
                let above = at.checked_sub(1).map_or(1.0, |before| group.levels[before].until);
                (above + level.until) * 0.5
            }
            (Some(level), LodMeasure::Distance) => {
                let nearer = at.checked_sub(1).map_or(0.0, |before| group.levels[before].until);
                (nearer + level.until) * 0.5
            }
        };
        group.levels.insert(at, LodLevel { objs: obj.into_iter().collect(), until });
    })
}

/// Says where each LOD of a Mesh Renderer's mesh ends, as a share of the
/// screen's height, or lets the engine switch them again.
pub fn set_lod_transitions(world: &mut World, entity: Entity, ends: Option<[f32; MAX_TRANSITIONS]>) -> bool {
    with(world, entity, |renderer: &mut MeshRenderer| renderer.lod_transitions = ends)
}

/// Makes a Mesh Renderer draw one LOD of its mesh at every distance, or
/// leaves the LOD to the distance again.
pub fn set_forced_lod(world: &mut World, entity: Entity, lod: Option<u8>) -> bool {
    with(world, entity, |renderer: &mut MeshRenderer| renderer.forced_lod = lod)
}

/// Takes the level at `at` out of a LOD Group.
pub fn delete_lod_level(world: &mut World, entity: Entity, at: usize) -> bool {
    with(world, entity, |group: &mut LodGroup| {
        if at < group.levels.len() {
            group.levels.remove(at);
        }
    })
}

/// Moves where a LOD Group's level ends, in the group's own terms: a share
/// of the screen from 0 to 1, or metres.
pub fn set_lod_until(world: &mut World, entity: Entity, at: usize, until: f32) -> bool {
    with(world, entity, |group: &mut LodGroup| {
        if let Some(level) = group.levels.get_mut(at) {
            level.until = until;
        }
    })
}

/// What a reference can point at, each with what it is called: for a Mesh,
/// the built-in meshes, then each mesh of the project's models, or the
/// model whole where it is not loaded yet, and the one it has; the default
/// and the project's materials for a Material; and for a script field, the
/// Objs or assets of its kind. Nothing comes first where a reference can be
/// empty.
pub fn choices(game: &Game, types: &ScriptTypes, entity: Entity, prop: &Prop) -> Vec<(String, Pick)> {
    match prop {
        Prop::Terrain(field) => return crate::terrain_props::choices(game, *field),
        Prop::BlockWorld(field) => return crate::block_props::choices(game, *field),
        Prop::Plants(field) => return crate::plants_props::choices(game, *field),
        Prop::Heat(field) => return crate::heat_props::choices(game, *field),
        Prop::Decal(_) => return crate::decal_props::picks(game),
        Prop::TwoD(field) if crate::two_d_props::picks(*field) => return crate::two_d_props::choices(game, *field),
        Prop::GroundFit(field) => return crate::fit_props::choices(game, *field),
        Prop::Road(field) if crate::road_props::road_picked(*field) => {
            return crate::road_props::block_choices(game);
        }
        Prop::PrefabBrush(field) if crate::road_props::brush_picked(*field) => {
            return crate::road_props::prefab_choices(game);
        }
        Prop::VoxelBrush(field) if crate::voxel_brush::is_picked(*field) => return crate::voxel_brush::choices(game),
        Prop::VoxelGrowth(field) if crate::voxel_growth_props::is_picked(*field) => {
            return crate::voxel_growth_props::choices(game, types, *field);
        }
        Prop::AreaFill(field) if crate::road_props::area_picked(*field) => {
            return crate::road_props::block_choices(game);
        }
        Prop::World(field) if crate::world_props::is_picked(*field) => {
            return crate::world_props::choices(game, types, *field);
        }
        // The Obj's own Mesh Renderer's first, then any mesh.
        Prop::DryMesh => {
            let mut found = vec![(OWN_MESH.to_string(), Pick::Asset(None))];
            found.extend(BUILTIN_MESHES.iter().map(|(label, r)| (label.to_string(), Pick::Asset(Some(r.to_string())))));
            found.extend(model_meshes(game));
            let mesh = game.engine.world.get::<DryArea>(entity).and_then(|d| d.mesh);
            let reference = mesh.and_then(|mesh| game.content.mesh_ref(mesh)).map(|r| r.to_string());
            if let Some(reference) = reference.filter(|r| !found.iter().any(|(_, pick)| matches!(pick, Pick::Asset(Some(p)) if p == r))) {
                found.push((mesh_label(game, &reference), Pick::Asset(Some(reference))));
            }
            return found;
        }
        Prop::Mesh => {
            let mut found = mesh_choices(game);
            let mesh = game.engine.world.get::<MeshRenderer>(entity).map(|r| r.mesh);
            let reference = mesh.and_then(|mesh| game.content.mesh_ref(mesh)).map(|r| r.to_string());
            let listed = |reference: &str| {
                let parsed = game.content.parse(reference).ok();
                found.iter().any(|(_, pick)| matches!(pick, Pick::Asset(Some(r)) if game.content.parse(r).ok() == parsed))
            };
            if let Some(reference) = reference.filter(|r| !listed(r)) {
                found.push((mesh_label(game, &reference), Pick::Asset(Some(reference))));
            }
            return found;
        }
        Prop::Material => {
            let mut found = vec![("Default".to_string(), Pick::Asset(None))];
            found.extend(BUILTIN_MATERIALS.iter().map(|(label, r)| (label.to_string(), Pick::Asset(Some(r.to_string())))));
            found.extend(material_assets(game).into_iter().map(|path| (path.clone(), Pick::Asset(Some(path)))));
            return found;
        }
        Prop::Sound => {
            let kind = voxear_engine::script_types::FieldKind::Asset { asset: "Voxear.Sound".into() };
            return fields::asset_choices(game, types, &kind);
        }
        Prop::MatcherMotionSet => return fields::assets_of(game, Some(AssetKind::MotionSet)),
        Prop::AnimatorGraph => return fields::assets_of(game, Some(AssetKind::AnimationGraph)),
        Prop::UiPanelDocument | Prop::ScreenUiDocument => return fields::assets_of(game, Some(AssetKind::Ui)),
        Prop::MapOpenAction => return fields::action_choices(game),
        Prop::LocalizedKey => return fields::key_choices(game),
        Prop::GunHandling => return fields::assets_of(game, Some(AssetKind::GunHandling)),
        Prop::ParticleEffect => {
            // None, the starters, then the project's own.
            let mut found = vec![("None".to_string(), Pick::Asset(None))];
            found.extend(Starter::ALL.map(|starter| (starter.name().to_string(), Pick::Asset(Some(starter.reference())))));
            found.extend(fields::assets_of(game, Some(AssetKind::Particles)).into_iter().skip(1));
            return found;
        }
        Prop::ParticleLightMap => return fields::assets_of(game, Some(AssetKind::Texture)),
        Prop::ParticleMotionMap => {
            // None worked out from the pictures, the first; then the project's pictures.
            let mut found = vec![("Worked Out".to_string(), Pick::Asset(None))];
            found.extend(fields::assets_of(game, Some(AssetKind::Texture)).into_iter().skip(1));
            return found;
        }
        Prop::VoxelGenerator => {
            // The project's world generators, then its worlds of blocks, whose ground generators it can run.
            let mut found = fields::assets_of(game, Some(AssetKind::WorldGen));
            found.extend(fields::assets_of(game, Some(AssetKind::BlockWorld)).into_iter().skip(1));
            return found;
        }
        Prop::VoxelTreePlant(_) | Prop::VoxelTreeAdd => return fields::assets_of(game, Some(AssetKind::Plant)),
        Prop::ParticleGraph => {
            // None, then the project's particle graphs by their paths.
            let mut paths: Vec<String> =
                game.content.shaders().particle_graphs.iter().map(|graph| graph.path.clone()).collect();
            paths.sort();
            let mut found = vec![("None".to_string(), Pick::Asset(None))];
            found.extend(paths.into_iter().map(|path| (path.clone(), Pick::Asset(Some(path)))));
            return found;
        }
        Prop::ParticleMesh => {
            // None, the built-in ones, then the project's models.
            let mut found = vec![("None".to_string(), Pick::Asset(None))];
            found.extend(BuiltinMesh::ALL.map(|mesh| (mesh.name().to_string(), Pick::Asset(Some(mesh.reference())))));
            found.extend(fields::assets_of(game, Some(AssetKind::Model)).into_iter().skip(1));
            return found;
        }
        Prop::ParticleTexture => {
            // The built-in ones, the Dot first, then the project's pictures.
            let builtin = BuiltinTexture::ALL.map(|texture| (texture.name().to_string(), Pick::Asset(Some(texture.reference()))));
            let mut found = builtin.to_vec();
            found.extend(fields::assets_of(game, Some(AssetKind::Texture)).into_iter().skip(1));
            return found;
        }
        Prop::AnimatorClip => {
            let mut found = vec![("None".to_string(), Pick::Asset(None))];
            found.extend(model_clips(game));
            return found;
        }
        Prop::LightCookie => return fields::assets_of(game, Some(AssetKind::Texture)),
        Prop::LightProfile => return fields::assets_of(game, Some(AssetKind::LightProfile)),
        Prop::ModelAsset => return fields::assets_of(game, Some(AssetKind::Model)),
        Prop::ModelSheet => return fields::assets_of(game, Some(AssetKind::Texture)),
        // A level shows Objs inside the group's Obj, at any depth: those not in it already, each in another
        // level saying which, as picking it moves it here.
        // A Portal leads to another: every other Obj with one. A camera follows any Obj.
        // A Portal leads to another of its own dimension, or into a Portal of a dimension's file.
        Prop::Camera(field) if crate::camera_props::picks_obj(*field) => {
            let world = &game.engine.world;
            let mut found: Vec<(String, Pick)> = crate::camera_props::obj_choices(world, entity, *field)
                .into_iter()
                .filter_map(|obj| Some((world.get::<Name>(obj)?.0.clone(), Pick::Obj(Some(obj)))))
                .collect();
            found.sort_by(|a, b| a.0.cmp(&b.0));
            found.insert(0, ("None".to_string(), Pick::Obj(None)));
            return found;
        }
        Prop::Rig(field) if crate::rig_props::picks_obj(*field) => {
            let world = &game.engine.world;
            let mut found: Vec<(String, Pick)> = crate::rig_props::obj_choices(world, entity, *field)
                .into_iter()
                .filter_map(|obj| Some((world.get::<Name>(obj)?.0.clone(), Pick::Obj(Some(obj)))))
                .collect();
            found.sort_by(|a, b| a.0.cmp(&b.0));
            found.insert(0, ("None".to_string(), Pick::Obj(None)));
            return found;
        }
        Prop::PortalTo | Prop::CameraFollows => {
            let world = &game.engine.world;
            let mut found = vec![("None".to_string(), Pick::Obj(None))];
            let named = world.query_ref::<(Entity, &Name)>().without::<voxear_scene::Destroying>();
            let here = voxear_scene::dimension_of(world, entity);
            let mut others: Vec<(String, Pick)> = named
                .into_iter()
                .filter(|(other, _)| *other != entity && !world.has::<voxear_scene::EditorOnly>(*other))
                .filter(|(other, _)| {
                    *prop == Prop::CameraFollows
                        || (world.has::<Portal>(*other) && voxear_scene::dimension_of(world, *other) == here)
                })
                .map(|(other, name)| (name.0.clone(), Pick::Obj(Some(other))))
                .collect();
            others.sort_by(|a, b| a.0.cmp(&b.0));
            found.extend(others);
            if *prop == Prop::PortalTo {
                let own = game.levels.place_of(entity);
                let files = crate::dimension_views::file_portals_of(game).into_iter();
                let itself = |far: &crate::dimension_views::FilePortal| {
                    own.as_ref().is_some_and(|(scene, path)| (*scene, path) == (far.dimension, &far.portal))
                };
                let files = files.filter(|far| !itself(far));
                found.extend(files.map(|far| (far.label(), Pick::Portal(far))));
            }
            return found;
        }
        // A joint holds to an Obj physics moves: every other with a Rigidbody, or the world.
        Prop::JointConnected => {
            let world = &game.engine.world;
            let mut found = vec![("None".to_string(), Pick::Obj(None))];
            let bodies = world.query_ref::<(Entity, &Rigidbody, &Name)>().without::<voxear_scene::Destroying>();
            let mut others: Vec<(String, Pick)> = bodies
                .into_iter()
                .filter(|(other, ..)| *other != entity && !world.has::<voxear_scene::EditorOnly>(*other))
                .map(|(other, _, name)| (name.0.clone(), Pick::Obj(Some(other))))
                .collect();
            others.sort_by(|a, b| a.0.cmp(&b.0));
            found.extend(others);
            return found;
        }
        Prop::LodObj(level, _) | Prop::LodAdd(level) => {
            let world = &game.engine.world;
            let group = world.get::<LodGroup>(entity);
            let mut found = vec![("None".to_string(), Pick::Obj(None))];
            for inside in descendants(game, entity) {
                let name = world.get::<Name>(inside).map_or_else(|| "Obj".into(), |n| n.0.clone());
                let label = match group.and_then(|group| group.level_of(inside)) {
                    Some(at) if at == *level => continue,
                    Some(at) => format!("{name} · LOD {at}"),
                    None => name,
                };
                found.push((label, Pick::Obj(Some(inside))));
            }
            return found;
        }
        _ => {}
    }
    let Prop::Field { behaviour, path } = prop else { return Vec::new() };
    match fields::kind_at(types, behaviour, path) {
        Some(
            kind @ (voxear_engine::script_types::FieldKind::Asset { .. }
            | voxear_engine::script_types::FieldKind::Ref { .. }),
        ) => fields::asset_choices(game, types, &kind),
        Some(voxear_engine::script_types::FieldKind::Localized) => fields::key_choices(game),
        Some(voxear_engine::script_types::FieldKind::Action) => fields::action_choices(game),
        // As the Animator's clip picks one: each clip of the model files read, each file not read yet whole.
        Some(voxear_engine::script_types::FieldKind::Clip) => {
            let mut found = vec![("None".to_string(), Pick::Asset(None))];
            found.extend(model_clips(game));
            found
        }
        Some(kind) => fields::obj_choices(game, types, entity, &kind),
        None => fields::obj_choices(game, types, entity, &voxear_engine::script_types::FieldKind::Obj),
    }
}

/// Why a reference cannot take what was dropped on it.
pub fn why_not(game: &Game, types: &ScriptTypes, entity: Entity, prop: &Prop, choice: &Pick) -> String {
    if let Prop::LodObj(..) | Prop::LodAdd(_) = prop {
        return "A LOD Group's levels take Objs inside its Obj".to_string();
    }
    if *prop == Prop::JointConnected {
        return "A joint holds to another Obj with a Rigidbody".to_string();
    }
    if *prop == Prop::PortalTo {
        return "A Portal leads to another Obj with a Portal, or one in a dimension's file".to_string();
    }
    let Prop::Field { behaviour, path } = prop else {
        return format!("The {} takes a {} from its list", label(prop), title(types, prop));
    };
    let kind = fields::kind_at(types, behaviour, path).unwrap_or(voxear_engine::script_types::FieldKind::Obj);
    fields::why_not(game, types, entity, &kind, choice)
}

/// What a reference takes, as its picker's title says: "Material",
/// "Prefab", "Spinner" or "Obj".
/// The meshes a mesh's picker offers: the built-in shapes, then each part
/// of the project's models.
pub(crate) fn mesh_choices(game: &Game) -> Vec<(String, Pick)> {
    let mut found: Vec<(String, Pick)> =
        BUILTIN_MESHES.iter().map(|(label, r)| (label.to_string(), Pick::Asset(Some(r.to_string())))).collect();
    found.extend(model_meshes(game));
    found
}

/// What a Localized Text's Element shows with none picked: the document's
/// first label.
const FIRST_LABEL: &str = "First label";

/// The names of the elements that show text in the document of an Obj's UI
/// Panel or Screen UI, as its file writes them, for a Localized Text to pick.
fn document_text_elements(game: &Game, entity: Entity) -> Vec<String> {
    let world = &game.engine.world;
    let panel = world.get::<voxear_render::UiPanel>(entity).and_then(|panel| panel.document);
    let screen = || world.get::<voxear_engine::screen_ui::ScreenUi>(entity).and_then(|screen| screen.document);
    let Some(entry) = panel.or_else(screen).and_then(|guid| game.content.db().get(guid)) else { return Vec::new() };
    let markup = std::fs::read_to_string(game.content.db().file(&entry.path)).unwrap_or_default();
    voxear_ui::markup::text_element_names(&markup).unwrap_or_default()
}

pub fn title(types: &ScriptTypes, prop: &Prop) -> String {
    match prop {
        Prop::Mesh | Prop::DryMesh => "Mesh".into(),
        Prop::Material => "Material".into(),
        Prop::Sound => "Sound".into(),
        Prop::LightCookie | Prop::ModelSheet => "Texture".into(),
        Prop::LightProfile => "IES profile".into(),
        Prop::UiPanelDocument | Prop::ScreenUiDocument => "UI Document".into(),
        Prop::MapOpenAction => "Input Action".into(),
        Prop::LocalizedKey => "String Key".into(),
        Prop::LodObj(..) | Prop::LodAdd(_) => "Obj".into(),
        Prop::JointConnected => "Rigidbody".into(),
        Prop::PortalTo => "Portal".into(),
        Prop::CameraFollows => "Obj".into(),
        Prop::Camera(crate::camera_props::CameraField::Over) => "Camera".into(),
        Prop::Camera(_) => "Obj".into(),
        Prop::Rig(_) => "Obj".into(),
        Prop::Terrain(field) if crate::terrain_props::is_picked(*field) => crate::terrain_props::label(*field).into(),
        Prop::BlockWorld(field) if crate::block_props::is_picked(*field) => {
            crate::block_props::takes_name(*field).into()
        }
        Prop::Plants(field) if crate::plants_props::is_picked(*field) => {
            crate::plants_props::takes_name(*field).into()
        }
        Prop::Heat(field) if crate::heat_props::is_picked(*field) => crate::heat_props::takes_name(*field).into(),
        Prop::GroundFit(field) if crate::fit_props::is_picked(*field) => crate::fit_props::takes_name(*field).into(),
        Prop::Road(field) if crate::road_props::road_picked(*field) => "Block".into(),
        Prop::PrefabBrush(field) if crate::road_props::brush_picked(*field) => "Prefab".into(),
        Prop::VoxelBrush(field) if crate::voxel_brush::is_picked(*field) => "Voxel Print".into(),
        Prop::VoxelGrowth(field) if crate::voxel_growth_props::is_picked(*field) => {
            crate::voxel_growth_props::takes_name(*field).into()
        }
        Prop::AreaFill(field) if crate::road_props::area_picked(*field) => "Block".into(),
        Prop::World(field) if crate::world_props::is_picked(*field) => crate::world_props::takes_name(*field).into(),
        Prop::Field { behaviour, path } => fields::kind_at(types, behaviour, path)
            .map_or_else(|| "Obj".into(), |kind| fields::takes(&kind).to_string()),
        _ => String::new(),
    }
}

/// Adds an item to a list, or takes one out.
pub fn add_item(world: &mut World, types: &ScriptTypes, entity: Entity, list: &Prop) -> bool {
    let Prop::Field { behaviour, path } = list else { return false };
    fields::add_item(world, types, entity, behaviour, path)
}

pub fn remove_item(world: &mut World, types: &ScriptTypes, entity: Entity, item: &Prop) -> bool {
    let Prop::Field { behaviour, path } = item else { return false };
    fields::remove_item(world, types, entity, behaviour, path)
}

/// Moves a list's item to where another of the same list is, as dropping
/// one onto the other does. False when they are not of one list.
pub fn move_item(world: &mut World, types: &ScriptTypes, entity: Entity, item: &Prop, onto: &Prop) -> bool {
    let (Prop::Field { behaviour, path }, Prop::Field { behaviour: other, path: target }) = (item, onto) else {
        return false;
    };
    let (Some((Step::Item(from), list)), Some((Step::Item(to), same))) = (path.split_last(), target.split_last())
    else {
        return false;
    };
    behaviour == other
        && list == same
        && from != to
        && fields::move_item(world, types, entity, behaviour, list, *from, *to)
}

/// Whether a script's value is inside `outer`, as an item's fields are
/// inside the item.
pub fn within(value: &Prop, outer: &Prop) -> bool {
    let (Prop::Field { behaviour, path }, Prop::Field { behaviour: of, path: outside }) = (value, outer) else {
        return false;
    };
    behaviour == of && path.len() > outside.len() && path.starts_with(outside)
}

/// Whether a prop is an item of a list, which can be taken out.
pub fn is_item(prop: &Prop) -> bool {
    matches!(prop, Prop::Field { path, .. } if matches!(path.last(), Some(Step::Item(_))))
}

/// Lights, cameras and Audio Sources, whose values are plain numbers,
/// switches and choices on the component.
fn set_component(world: &mut World, entity: Entity, prop: &Prop, value: Value) -> bool {
    let three = |values: &[f32]| [0, 1, 2].map(|at| values.get(at).copied().unwrap_or_default());
    let two = |values: &[f32]| [0, 1].map(|at| values.get(at).copied().unwrap_or_default());
    match (prop, value) {
        (Prop::Shape2D, Value::Choice(index, _)) => with(world, entity, |c: &mut Collider2D| {
            c.shape = ColliderShape2D::ALL[index.min(ColliderShape2D::ALL.len() - 1)];
        }),
        (Prop::Offset2D, Value::Vector(v)) => with(world, entity, |c: &mut Collider2D| c.offset = two(&v)),
        (Prop::Size2D, Value::Vector(v)) => {
            with(world, entity, |c: &mut Collider2D| c.size = two(&v).map(|side| side.max(0.001)))
        }
        (Prop::Radius2D, Value::Number(n)) => with(world, entity, |c: &mut Collider2D| c.radius = n.max(0.001)),
        (Prop::Height2D, Value::Number(n)) => with(world, entity, |c: &mut Collider2D| c.height = n.max(0.001)),
        (Prop::Trigger2D, Value::Toggle(on)) => with(world, entity, |c: &mut Collider2D| c.trigger = on),
        (Prop::Friction2D, Value::Number(n)) => with(world, entity, |c: &mut Collider2D| c.friction = n.max(0.0)),
        (Prop::Bounciness2D, Value::Number(n)) => {
            with(world, entity, |c: &mut Collider2D| c.bounciness = n.clamp(0.0, 1.0))
        }
        (Prop::Mass2D, Value::Number(n)) => with(world, entity, |b: &mut Rigidbody2D| b.mass = n.max(0.001)),
        (Prop::Kinematic2D, Value::Toggle(on)) => with(world, entity, |b: &mut Rigidbody2D| b.kinematic = on),
        (Prop::GravityScale, Value::Number(n)) => with(world, entity, |b: &mut Rigidbody2D| b.gravity_scale = n),
        (Prop::Drag2D, Value::Number(n)) => with(world, entity, |b: &mut Rigidbody2D| b.drag = n.max(0.0)),
        (Prop::AngularDrag2D, Value::Number(n)) => {
            with(world, entity, |b: &mut Rigidbody2D| b.angular_drag = n.max(0.0))
        }
        (Prop::FixedRotation, Value::Toggle(on)) => with(world, entity, |b: &mut Rigidbody2D| b.fixed_rotation = on),
        (Prop::Continuous2D, Value::Toggle(on)) => with(world, entity, |b: &mut Rigidbody2D| b.continuous = on),
        (Prop::VehicleKind, Value::Choice(index, _)) => with(world, entity, |v: &mut Vehicle| {
            v.kind = VehicleKind::ALL[index.min(VehicleKind::ALL.len() - 1)];
        }),
        (Prop::MaxTorque, Value::Number(n)) => with(world, entity, |v: &mut Vehicle| v.max_torque = n.max(0.0)),
        (Prop::MinRpm, Value::Number(n)) => with(world, entity, |v: &mut Vehicle| v.min_rpm = n.clamp(0.0, v.max_rpm)),
        (Prop::MaxRpm, Value::Number(n)) => with(world, entity, |v: &mut Vehicle| v.max_rpm = n.max(v.min_rpm)),
        (Prop::Automatic, Value::Toggle(on)) => with(world, entity, |v: &mut Vehicle| v.automatic = on),
        (Prop::Gears, Value::Number(n)) => {
            with(world, entity, |v: &mut Vehicle| v.gears = n.round().clamp(1.0, 10.0) as u32)
        }
        (Prop::FirstGear, Value::Number(n)) => with(world, entity, |v: &mut Vehicle| v.first_gear = n.max(0.1)),
        (Prop::TopGear, Value::Number(n)) => with(world, entity, |v: &mut Vehicle| v.top_gear = n.max(0.1)),
        (Prop::AntiRoll, Value::Number(n)) => with(world, entity, |v: &mut Vehicle| v.anti_roll = n.max(0.0)),
        (Prop::TorqueCurve, Value::Curve(curve)) => with(world, entity, |v: &mut Vehicle| v.torque_curve = curve),
        (Prop::VehicleDebug, Value::Toggle(on)) => with(world, entity, |v: &mut Vehicle| v.debug = on),
        (Prop::WheelRadius, Value::Number(n)) => with(world, entity, |w: &mut Wheel| w.radius = n.max(0.01)),
        (Prop::WheelWidth, Value::Number(n)) => with(world, entity, |w: &mut Wheel| w.width = n.max(0.01)),
        (Prop::Suspension, Value::Number(n)) => with(world, entity, |w: &mut Wheel| w.suspension = n.max(0.01)),
        (Prop::Spring, Value::Number(n)) => with(world, entity, |w: &mut Wheel| w.spring = n.max(0.01)),
        (Prop::Damping, Value::Number(n)) => with(world, entity, |w: &mut Wheel| w.damping = n.max(0.0)),
        (Prop::SteerAngle, Value::Number(n)) => with(world, entity, |w: &mut Wheel| w.steer_angle = n.clamp(0.0, 90.0)),
        (Prop::Powered, Value::Toggle(on)) => with(world, entity, |w: &mut Wheel| w.powered = on),
        (Prop::WheelBrake, Value::Number(n)) => with(world, entity, |w: &mut Wheel| w.brake = n.max(0.0)),
        (Prop::Handbrake, Value::Number(n)) => with(world, entity, |w: &mut Wheel| w.handbrake = n.max(0.0)),
        (Prop::Grip, Value::Number(n)) => with(world, entity, |w: &mut Wheel| w.grip = n.max(0.0)),
        (Prop::SideGrip, Value::Number(n)) => with(world, entity, |w: &mut Wheel| w.side_grip = n.max(0.0)),
        (Prop::WheelFriction, Value::Curve(curve)) => with(world, entity, |w: &mut Wheel| w.friction = curve),
        (Prop::WheelSideFriction, Value::Curve(curve)) => with(world, entity, |w: &mut Wheel| w.side_friction = curve),
        (Prop::ColliderShape, Value::Choice(index, _)) => with(world, entity, |c: &mut Collider| {
            c.shape = ColliderShape::ALL[index.min(ColliderShape::ALL.len() - 1)];
        }),
        (Prop::ColliderCenter, Value::Vector(v)) => with(world, entity, |c: &mut Collider| c.center = three(&v)),
        (Prop::ColliderSize, Value::Vector(v)) => {
            with(world, entity, |c: &mut Collider| c.size = three(&v).map(|side| side.max(0.001)))
        }
        (Prop::ColliderRadius, Value::Number(n)) => with(world, entity, |c: &mut Collider| c.radius = n.max(0.001)),
        (Prop::ColliderHeight, Value::Number(n)) => with(world, entity, |c: &mut Collider| c.height = n.max(0.001)),
        (Prop::ColliderConvex, Value::Toggle(on)) => with(world, entity, |c: &mut Collider| c.convex = on),
        (Prop::ColliderTrigger, Value::Toggle(on)) => with(world, entity, |c: &mut Collider| c.trigger = on),
        (Prop::Friction, Value::Number(n)) => with(world, entity, |c: &mut Collider| c.friction = n.max(0.0)),
        (Prop::Bounciness, Value::Number(n)) => {
            with(world, entity, |c: &mut Collider| c.bounciness = n.clamp(0.0, 1.0))
        }
        (Prop::AcousticMaterial, Value::Choice(index, _)) => with(world, entity, |c: &mut Collider| {
            c.acoustic = Acoustic::ALL[index.min(Acoustic::ALL.len() - 1)];
        }),
        (Prop::Mass, Value::Number(n)) => with(world, entity, |b: &mut Rigidbody| b.mass = n.max(0.001)),
        (Prop::Kinematic, Value::Toggle(on)) => with(world, entity, |b: &mut Rigidbody| b.kinematic = on),
        (Prop::UseGravity, Value::Toggle(on)) => with(world, entity, |b: &mut Rigidbody| b.gravity = on),
        (Prop::Drag, Value::Number(n)) => with(world, entity, |b: &mut Rigidbody| b.drag = n.max(0.0)),
        (Prop::AngularDrag, Value::Number(n)) => with(world, entity, |b: &mut Rigidbody| b.angular_drag = n.max(0.0)),
        (Prop::Continuous, Value::Toggle(on)) => with(world, entity, |b: &mut Rigidbody| b.continuous = on),
        (Prop::Breaks, Value::Number(n)) => with(world, entity, |b: &mut Rigidbody| b.breaks = n.clamp(0.0, 100.0)),
        (Prop::FreezePosition, Value::Axes(axes)) => {
            with(world, entity, |b: &mut Rigidbody| b.freeze_position = Axes::from_array(axes))
        }
        (Prop::FreezeRotation, Value::Axes(axes)) => {
            with(world, entity, |b: &mut Rigidbody| b.freeze_rotation = Axes::from_array(axes))
        }
        (Prop::CharacterFreezePosition, Value::Axes(axes)) => {
            with(world, entity, |c: &mut CharacterController| c.freeze_position = Axes::from_array(axes))
        }
        (Prop::CharacterFreezeRotation, Value::Axes(axes)) => {
            with(world, entity, |c: &mut CharacterController| c.freeze_rotation = Axes::from_array(axes))
        }
        (Prop::CharacterHeight, Value::Number(n)) => {
            with(world, entity, |c: &mut CharacterController| c.height = n.max(c.radius * 2.0))
        }
        (Prop::CharacterRadius, Value::Number(n)) => {
            with(world, entity, |c: &mut CharacterController| c.radius = n.clamp(0.01, c.height * 0.5))
        }
        (Prop::SlopeLimit, Value::Number(n)) => {
            with(world, entity, |c: &mut CharacterController| c.slope_limit = n.clamp(0.0, 90.0))
        }
        (Prop::WaterPush, Value::Number(n)) => {
            with(world, entity, |c: &mut CharacterController| c.water_push = n.max(0.0))
        }
        (Prop::CharacterClimbs, Value::Toggle(on)) => with(world, entity, |c: &mut CharacterController| c.climbs = on),
        (Prop::CharacterClimbSpeed, Value::Number(n)) => {
            with(world, entity, |c: &mut CharacterController| c.climb_speed = n.max(0.0))
        }
        (Prop::StepOffset, Value::Number(n)) => {
            with(world, entity, |c: &mut CharacterController| c.step_offset = n.max(0.0))
        }
        (Prop::JointKind, Value::Choice(index, _)) => with(world, entity, |joint: &mut Joint| {
            joint.kind = JointType::ALL[index.min(JointType::ALL.len() - 1)];
        }),
        (Prop::PortalSize, Value::Vector(v)) => with(world, entity, |portal: &mut Portal| {
            let side = |at: usize| v.get(at).copied().unwrap_or(1.0).max(0.1);
            portal.size = voxear_core::math::Vec2::new(side(0), side(1));
        }),
        (Prop::PortalOpen, Value::Toggle(on)) => with(world, entity, |portal: &mut Portal| portal.open = on),
        (Prop::PortalPass(layer, _), Value::Toggle(on)) => with(world, entity, |portal: &mut Portal| {
            portal.passes = if on { portal.passes | 1 << layer } else { portal.passes & !(1 << layer) };
        }),
        (Prop::PortalMist, Value::Color(color)) => with(world, entity, |portal: &mut Portal| {
            portal.mist = Vec3::from(linear(color.map(|c| c.clamp(0.0, 1.0))));
        }),
        // Its own starts at the project's.
        (Prop::PortalViewFrom, Value::Choice(index, _)) => {
            let project = world.resource::<voxear_render::portals::PortalQuality>().copied().unwrap_or_default();
            with(world, entity, |portal: &mut Portal| {
                portal.view_distance = (index == 1).then(|| portal.view_distance.unwrap_or(project.view_distance));
            })
        }
        (Prop::PortalViewDistance, Value::Number(n)) => {
            with(world, entity, |portal: &mut Portal| portal.view_distance = Some(n.max(0.0)))
        }
        (Prop::PortalLight, Value::Number(n)) => with(world, entity, |portal: &mut Portal| {
            portal.light = n.clamp(0.0, voxear_engine::portals::MOST_LIGHT);
        }),
        (Prop::JointAnchor, Value::Vector(v)) => with(world, entity, |joint: &mut Joint| joint.anchor = three(&v)),
        (Prop::JointAxis, Value::Vector(v)) => with(world, entity, |joint: &mut Joint| joint.axis = three(&v)),
        // Limits start as a door's quarter turn, or a rope from no length to two metres.
        (Prop::JointLimited, Value::Toggle(on)) => with(world, entity, |joint: &mut Joint| {
            let start = if joint.kind == JointType::Hinge { [0.0, 90.0] } else { [0.0, 2.0] };
            joint.limits = on.then(|| joint.limits.unwrap_or(start));
        }),
        (Prop::JointMin, Value::Number(n)) => with(world, entity, |joint: &mut Joint| {
            if let Some(limits) = &mut joint.limits {
                limits[0] = n;
            }
        }),
        (Prop::JointMax, Value::Number(n)) => with(world, entity, |joint: &mut Joint| {
            if let Some(limits) = &mut joint.limits {
                limits[1] = n;
            }
        }),
        (Prop::LightKind, Value::Choice(index, _)) => with(world, entity, |light: &mut Light| {
            let kind = LIGHT_KIND_ORDER[index.min(LIGHT_KIND_ORDER.len() - 1)];
            // What the old kind did not use starts as a new light of this kind has it.
            let fresh = default_light(kind);
            light.kind = kind;
            if light.range <= 0.0 {
                light.range = fresh.range;
            }
            if light.spot_outer_degrees <= 0.0 {
                (light.spot_inner_degrees, light.spot_outer_degrees) =
                    (fresh.spot_inner_degrees, fresh.spot_outer_degrees);
            }
            if light.width <= 0.0 || light.height <= 0.0 {
                (light.width, light.height) = (fresh.width, fresh.height);
            }
            if light.radius <= 0.0 {
                light.radius = fresh.radius;
            }
            if light.length <= 0.0 {
                light.length = fresh.length;
            }
        }),
        (Prop::LightColor, Value::Color(color)) => {
            with(world, entity, |light: &mut Light| light.color = Vec3::from(linear(color.map(|c| c.clamp(0.0, 1.0)))))
        }
        (Prop::LightAppearance, Value::Choice(index, _)) => with(world, entity, |light: &mut Light| {
            // Daylight to start from, which leaves the colour as it was.
            light.temperature = (index == 1).then(|| light.temperature.unwrap_or(DAYLIGHT_KELVIN));
        }),
        (Prop::LightTemperature, Value::Number(n)) => {
            with(world, entity, |light: &mut Light| light.temperature = Some(n.clamp(1000.0, 20000.0)))
        }
        (Prop::Intensity, Value::Number(n)) => with(world, entity, |light: &mut Light| light.intensity = n.max(0.0)),
        (Prop::Range, Value::Number(n)) => with(world, entity, |light: &mut Light| light.range = n.max(0.0)),
        (Prop::SpotInner, Value::Number(n)) => {
            with(world, entity, |light: &mut Light| light.spot_inner_degrees = n.clamp(0.0, light.spot_outer_degrees))
        }
        (Prop::SpotOuter, Value::Number(n)) => {
            with(world, entity, |light: &mut Light| light.spot_outer_degrees = n.clamp(light.spot_inner_degrees, 179.0))
        }
        (Prop::LightWidth, Value::Number(n)) => with(world, entity, |light: &mut Light| light.width = n.max(0.0)),
        (Prop::LightHeight, Value::Number(n)) => with(world, entity, |light: &mut Light| light.height = n.max(0.0)),
        (Prop::LightRadius, Value::Number(n)) => with(world, entity, |light: &mut Light| light.radius = n.max(0.0)),
        (Prop::LightLength, Value::Number(n)) => with(world, entity, |light: &mut Light| light.length = n.max(0.0)),
        (Prop::LightShadowTint, Value::Color(color)) => with(world, entity, |light: &mut Light| {
            light.shadow_tint = Vec3::from(linear(color.map(|c| c.clamp(0.0, 1.0))));
        }),
        (Prop::LightBody, Value::Choice(index, _)) => with(world, entity, |light: &mut Light| {
            light.body = SKY_BODY_ORDER[index.min(SKY_BODY_ORDER.len() - 1)];
        }),
        (Prop::LightMode, Value::Choice(index, _)) => with(world, entity, |light: &mut Light| {
            light.mode = voxear_render::LightMode::ALL[index.min(voxear_render::LightMode::ALL.len() - 1)];
        }),
        (Prop::LightmapScale, Value::Number(n)) => {
            with(world, entity, |lightmap: &mut voxear_render::Lightmap| lightmap.scale = n.clamp(0.0, 64.0))
        }
        (Prop::LightmapCast, Value::Toggle(on)) => with(world, entity, |lightmap: &mut voxear_render::Lightmap| lightmap.cast = on),
        (Prop::LightmapReceive, Value::Toggle(on)) => {
            with(world, entity, |lightmap: &mut voxear_render::Lightmap| lightmap.receive = on)
        }
        (Prop::ProbeGroupFill, Value::Toggle(on)) => with(world, entity, |group: &mut voxear_render::LightProbeGroup| {
            group.fill = on.then(|| group.fill.unwrap_or_default());
        }),
        (Prop::ProbeGroupSpacing, Value::Number(n)) => with(world, entity, |group: &mut voxear_render::LightProbeGroup| {
            group.fill = Some(voxear_render::ProbeFill { spacing: n.clamp(0.1, 100.0) });
        }),
        (Prop::LightShadows, Value::Toggle(on)) => with(world, entity, |light: &mut Light| light.shadows = on),
        (Prop::LightSoftShadows, Value::Toggle(on)) => with(world, entity, |light: &mut Light| light.soft_shadows = on),
        (Prop::LightFarGlow, Value::Toggle(on)) => with(world, entity, |light: &mut Light| light.far_glow = on),
        (Prop::LightSoftness, Value::Number(n)) => {
            with(world, entity, |light: &mut Light| light.softness = n.clamp(0.0, 20.0))
        }
        (Prop::LightCookieSize, Value::Number(n)) => {
            with(world, entity, |light: &mut Light| light.cookie_size = n.max(0.01))
        }
        (Prop::VolumeShape, Value::Choice(index, _)) => with(world, entity, |volume: &mut PostVolume| {
            volume.shape = VOLUME_SHAPE_ORDER[index.min(VOLUME_SHAPE_ORDER.len() - 1)];
        }),
        (Prop::VolumeBlend, Value::Number(n)) => {
            with(world, entity, |volume: &mut PostVolume| volume.blend_distance = n.max(0.0))
        }
        (Prop::VolumeWeight, Value::Number(n)) => {
            with(world, entity, |volume: &mut PostVolume| volume.weight = n.clamp(0.0, 1.0))
        }
        (Prop::VoxelRopeHangs, Value::Vector(v)) if v.len() == 3 => {
            with(world, entity, |rope: &mut voxear_engine::voxel_ropes::VoxelRope| rope.hangs = [v[0], v[1], v[2]].map(|m| m.clamp(-1000.0, 1000.0)))
        }
        (Prop::VoxelRopeLength, Value::Number(n)) => {
            with(world, entity, |rope: &mut voxear_engine::voxel_ropes::VoxelRope| rope.length = n.clamp(0.0, 1000.0))
        }
        (Prop::VoxelRopeStrength, Value::Number(n)) => {
            with(world, entity, |rope: &mut voxear_engine::voxel_ropes::VoxelRope| rope.strength = n.clamp(0.0, 1.0e9))
        }
        (Prop::WindStrength, Value::Number(n)) => with(world, entity, |wind: &mut WindZone| wind.strength = n.max(0.0)),
        (Prop::WindGusts, Value::Number(n)) => with(world, entity, |wind: &mut WindZone| wind.gusts = n.max(0.0)),
        (Prop::WindGustSize, Value::Number(n)) => with(world, entity, |wind: &mut WindZone| wind.gust_size = n.max(0.1)),
        (Prop::WindGustSpeed, Value::Number(n)) => with(world, entity, |wind: &mut WindZone| wind.gust_speed = n),
        (Prop::WindShape, Value::Choice(index, _)) => {
            let shape = WindShape::ALL.get(index).copied().unwrap_or_default();
            with(world, entity, |wind: &mut WindZone| wind.shape = shape)
        }
        (Prop::WindSize, Value::Vector(v)) if v.len() == 3 => {
            with(world, entity, |wind: &mut WindZone| wind.size = [v[0], v[1], v[2]].map(|s| s.max(0.01)))
        }
        (Prop::WindWidth, Value::Number(n)) => with(world, entity, |wind: &mut WindZone| wind.size[0] = n.max(0.01)),
        (Prop::WindFalloff, Value::Number(n)) => with(world, entity, |wind: &mut WindZone| wind.falloff = n.max(0.01)),
        (Prop::ModelLodBias, Value::Number(n)) => {
            with(world, entity, |model: &mut ModelRenderer| model.lod_bias = n.clamp(-4.0, 4.0))
        }
        (Prop::ModelGlow, Value::Number(n)) => {
            voxear_engine::model_renderers::set_glow(world, entity, n);
            true
        }
        (Prop::ModelCustom, Value::Vector(v)) if v.len() == 4 => {
            voxear_engine::model_renderers::set_custom(world, entity, [v[0], v[1], v[2], v[3]]);
            true
        }
        (Prop::ModelShape(name), Value::Number(n)) => {
            voxear_engine::model_renderers::set_shape(world, entity, name, n);
            true
        }
        (Prop::ModelTint, Value::Color(color)) => set_model_tint(world, entity, 0, color),
        (Prop::ModelTint2, Value::Color(color)) => set_model_tint(world, entity, 1, color),
        (Prop::ModelTint3, Value::Color(color)) => set_model_tint(world, entity, 2, color),
        (Prop::ModelFollow, Value::Toggle(on)) => {
            with(world, entity, |source: &mut ModelSource| source.0.follow_parent = on)
        }
        (Prop::ModelFarMesh, Value::Toggle(on)) => {
            with(world, entity, |source: &mut ModelSource| source.0.far_mesh = on)
        }
        (Prop::FoliageHealthy, Value::Color(color)) => {
            with(world, entity, |f: &mut Foliage| f.healthy_color = color.map(|c| c.clamp(0.0, 1.0)))
        }
        (Prop::FoliageDry, Value::Color(color)) => {
            with(world, entity, |f: &mut Foliage| f.dry_color = color.map(|c| c.clamp(0.0, 1.0)))
        }
        (Prop::FoliageSpread, Value::Number(n)) => with(world, entity, |f: &mut Foliage| f.color_spread = n.max(0.1)),
        (Prop::FoliageDraw, Value::Number(n)) => with(world, entity, |f: &mut Foliage| f.draw_distance = n.max(0.0)),
        (Prop::FoliageFade, Value::Number(n)) => with(world, entity, |f: &mut Foliage| f.fade_distance = n.max(0.0)),
        (Prop::FoliageImpostors, Value::Choice(index, _)) => {
            let impostors = Impostors::ALL.get(index).copied().unwrap_or_default();
            with(world, entity, |f: &mut Foliage| f.impostors = impostors)
        }
        (Prop::FoliageImpostorDistance, Value::Number(n)) => {
            with(world, entity, |f: &mut Foliage| f.impostor_distance = n.max(0.0))
        }
        (Prop::FoliageVoxelImpostors, Value::Toggle(on)) => {
            with(world, entity, |f: &mut Foliage| f.voxel_impostors = on)
        }
        (Prop::FoliageShadow, Value::Number(n)) => {
            with(world, entity, |f: &mut Foliage| f.shadow_distance = n.max(0.0))
        }
        (Prop::PushRadius, Value::Number(n)) => {
            with(world, entity, |push: &mut FoliageInteraction| push.radius = n.max(0.01))
        }
        (Prop::WakeSize, Value::Number(n)) => {
            with(world, entity, |wake: &mut voxear_render::WaterWake| wake.size = n.clamp(0.0, 100.0))
        }
        (Prop::WakeStrength, Value::Number(n)) => {
            with(world, entity, |wake: &mut voxear_render::WaterWake| wake.strength = n.clamp(0.0, 10.0))
        }
        (Prop::WakeFoam, Value::Number(n)) => {
            with(world, entity, |wake: &mut voxear_render::WaterWake| wake.foam = n.clamp(0.0, 10.0))
        }
        (Prop::TrackWidth, Value::Number(n)) => {
            with(world, entity, |maker: &mut voxear_render::TrackMaker| maker.width = n.clamp(0.01, 20.0))
        }
        (Prop::TrackDepth, Value::Number(n)) => {
            with(world, entity, |maker: &mut voxear_render::TrackMaker| maker.depth = n.clamp(0.0, 2.0))
        }
        (Prop::PushStrength, Value::Number(n)) => {
            with(world, entity, |push: &mut FoliageInteraction| push.strength = n.max(0.0))
        }
        (Prop::WindTurbulence, Value::Number(n)) => {
            with(world, entity, |wind: &mut WindZone| wind.turbulence = n.max(0.0))
        }
        (prop, value) if prop.part() == Part::Smoke => {
            with(world, entity, |smoke: &mut voxear_render::Smoke| set_smoke(smoke, prop, value))
        }
        (prop, value) if prop.part() == Part::VoxelVolume => set_voxel_volume(world, entity, prop, value),
        (Prop::AnimatorSpeed, Value::Number(n)) => {
            with(world, entity, |animator: &mut voxear_engine::animation::Animator| animator.speed = n.clamp(-10.0, 10.0))
        }
        (Prop::AnimatorLooping, Value::Toggle(on)) => with(world, entity, |animator: &mut voxear_engine::animation::Animator| animator.looping = on),
        (Prop::AnimatorBlend, Value::Number(n)) => {
            with(world, entity, |animator: &mut voxear_engine::animation::Animator| animator.blend = n.clamp(0.0, 5.0))
        }
        (Prop::AnimatorRootMotion, Value::Toggle(on)) => {
            with(world, entity, |animator: &mut voxear_engine::animation::Animator| animator.root_motion = on)
        }
        (Prop::AnimatorParameter(name), Value::Number(n)) => with(world, entity, |a: &mut voxear_engine::animation::Animator| {
            a.parameters.insert(name.clone(), n);
        }),
        (Prop::AnimatorParameter(name), Value::Toggle(on)) => with(world, entity, |a: &mut voxear_engine::animation::Animator| {
            a.parameters.insert(name.clone(), if on { 1.0 } else { 0.0 });
        }),
        (Prop::MobLegSwing, Value::Number(n)) => with(world, entity, |m: &mut voxear_engine::animation::MobMotion| m.leg_swing = n.clamp(0.0, 90.0)),
        (Prop::MobArmSwing, Value::Number(n)) => with(world, entity, |m: &mut voxear_engine::animation::MobMotion| m.arm_swing = n.clamp(0.0, 120.0)),
        (Prop::MobStride, Value::Number(n)) => with(world, entity, |m: &mut voxear_engine::animation::MobMotion| m.stride = n.clamp(0.0, 20.0)),
        (Prop::MobBounce, Value::Number(n)) => with(world, entity, |m: &mut voxear_engine::animation::MobMotion| m.bounce = n.clamp(0.0, 5.0)),
        (Prop::MobIdle, Value::Number(n)) => with(world, entity, |m: &mut voxear_engine::animation::MobMotion| m.idle = n.clamp(0.0, 5.0)),
        (Prop::MobLookSpeed, Value::Number(n)) => with(world, entity, |m: &mut voxear_engine::animation::MobMotion| m.look_speed = n.clamp(0.0, 60.0)),
        (Prop::MobLookLimit, Value::Number(n)) => with(world, entity, |m: &mut voxear_engine::animation::MobMotion| m.look_limit = n.clamp(0.0, 180.0)),
        (Prop::MobLag, Value::Number(n)) => with(world, entity, |m: &mut voxear_engine::animation::MobMotion| m.lag = n.clamp(0.0, 5.0)),
        (Prop::BlockMobSpeed, Value::Number(n)) => with(world, entity, |m: &mut voxear_engine::block_mob::BlockMob| m.speed = n.clamp(0.0, 50.0)),
        (Prop::BlockMobTurnSpeed, Value::Number(n)) => with(world, entity, |m: &mut voxear_engine::block_mob::BlockMob| m.turn_speed = n.clamp(0.0, 3600.0)),
        (Prop::BlockMobSwims, Value::Toggle(on)) => with(world, entity, |m: &mut voxear_engine::block_mob::BlockMob| m.swims = on),
        (Prop::BlockMobOpensDoors, Value::Toggle(on)) => {
            with(world, entity, |m: &mut voxear_engine::block_mob::BlockMob| m.opens_doors = on)
        }
        (Prop::BlockMobClimbs, Value::Toggle(on)) => with(world, entity, |m: &mut voxear_engine::block_mob::BlockMob| m.climbs = on),
        (Prop::BlockMobWander, Value::Number(n)) => with(world, entity, |m: &mut voxear_engine::block_mob::BlockMob| m.wander = n.clamp(0.0, 1000.0)),
        (Prop::AttachBone, Value::Choice(index, _)) => {
            let parent = world.get::<voxear_scene::Parent>(entity).map(|parent| parent.0);
            let model = parent
                .and_then(|p| world.get::<voxear_render::ModelRenderer>(p))
                .and_then(|m| m.animation.clone());
            let name = index.checked_sub(1).and_then(|i| model?.skeleton.bones.get(i).map(|bone| bone.name.clone()));
            with(world, entity, |attachment: &mut BoneAttachment| attachment.bone = name.unwrap_or_default())
        }
        (Prop::AttachOffset, Value::Vector(v)) if v.len() == 3 => {
            with(world, entity, |attachment: &mut BoneAttachment| attachment.offset = [v[0], v[1], v[2]])
        }
        (Prop::AttachTurn, Value::Toggle(on)) => with(world, entity, |it: &mut BoneAttachment| it.turn = on),
        (Prop::AttachHide, Value::Toggle(on)) => with(world, entity, |it: &mut BoneAttachment| it.hide = on),
        (Prop::ViewMouseLook, Value::Toggle(on)) => with(world, entity, |it: &mut FirstPersonView| it.mouse_look = on),
        (Prop::ViewSensitivity, Value::Number(n)) => {
            with(world, entity, |it: &mut FirstPersonView| it.sensitivity = n.max(0.0))
        }
        (Prop::ViewPitchLimits, Value::Vector(v)) if v.len() == 2 => {
            with(world, entity, |it: &mut FirstPersonView| it.pitch_limits = [v[0].clamp(-90.0, 0.0), v[1].clamp(0.0, 90.0)])
        }
        (Prop::ViewBob, Value::Number(n)) => with(world, entity, |it: &mut FirstPersonView| it.bob = n.clamp(0.0, 1.0)),
        (Prop::ViewEyes, Value::Vector(v)) if v.len() == 3 => {
            with(world, entity, |it: &mut FirstPersonView| it.eyes = [v[0], v[1], v[2]])
        }
        (Prop::ViewTurnObj, Value::Toggle(on)) => with(world, entity, |it: &mut FirstPersonView| it.turn_obj = on),
        (Prop::ViewLean, Value::Number(n)) => with(world, entity, |it: &mut FirstPersonView| it.lean = n.clamp(0.0, 1.0)),
        (Prop::ViewTwist, Value::Number(n)) => with(world, entity, |it: &mut FirstPersonView| it.twist = n.clamp(0.0, 1.0)),
        (Prop::ViewHideHead, Value::Toggle(on)) => with(world, entity, |it: &mut FirstPersonView| it.hide_head = on),
        // A kind fills in its typical numbers and sockets, and keeps the handling picked.
        (Prop::GunKind, Value::Choice(index, _)) => {
            let kind = GunKind::ALL.get(index).copied().unwrap_or_default();
            with(world, entity, |gun: &mut Gun| {
                *gun = Gun { handling: std::mem::take(&mut gun.handling), ..Gun::preset(kind) }
            })
        }
        (Prop::GunMass, Value::Number(n)) => with(world, entity, |gun: &mut Gun| gun.mass = n.max(0.1)),
        (Prop::GunLength, Value::Number(n)) => with(world, entity, |gun: &mut Gun| gun.length = n.max(0.05)),
        (Prop::GunFireRate, Value::Number(n)) => with(world, entity, |gun: &mut Gun| gun.fire_rate = n.max(1.0)),
        (Prop::GunRecoil, Value::Number(n)) => with(world, entity, |gun: &mut Gun| gun.recoil = n.max(0.0)),
        (Prop::GunEyeRelief, Value::Number(n)) => with(world, entity, |gun: &mut Gun| gun.eye_relief = n.max(0.0)),
        (Prop::GunAimFov, Value::Number(n)) => with(world, entity, |gun: &mut Gun| gun.aim_fov = n.clamp(0.0, 120.0)),
        (
            Prop::GunGripAt
            | Prop::GunGripTurn
            | Prop::GunSupportAt
            | Prop::GunSupportTurn
            | Prop::GunRearSight
            | Prop::GunFrontSight
            | Prop::GunMuzzle
            | Prop::GunButt,
            Value::Vector(v),
        ) if v.len() == 3 => {
            let v = [v[0], v[1], v[2]];
            with(world, entity, |gun: &mut Gun| match prop {
                Prop::GunGripAt => gun.grip.position = v,
                Prop::GunGripTurn => gun.grip.rotation = v,
                Prop::GunSupportAt => gun.support.position = v,
                Prop::GunSupportTurn => gun.support.rotation = v,
                Prop::GunRearSight => gun.rear_sight = v,
                Prop::GunFrontSight => gun.front_sight = v,
                Prop::GunButt => gun.butt = v,
                _ => gun.muzzle = v,
            })
        }
        (Prop::HolderHip, Value::Vector(v)) if v.len() == 3 => {
            with(world, entity, |holder: &mut GunHolder| holder.hip = [v[0], v[1], v[2]])
        }
        (Prop::HolderShoulder, Value::Vector(v)) if v.len() == 3 => {
            with(world, entity, |holder: &mut GunHolder| holder.shoulder = [v[0], v[1], v[2]])
        }
        (Prop::HolderHipTurn, Value::Vector(v)) if v.len() == 3 => {
            with(world, entity, |holder: &mut GunHolder| holder.hip_turn = [v[0], v[1], v[2]])
        }
        (Prop::HolderAimTime, Value::Number(n)) => with(world, entity, |h: &mut GunHolder| h.aim_time = n.max(0.02)),
        (Prop::HolderSway, Value::Number(n)) => with(world, entity, |h: &mut GunHolder| h.sway = n.max(0.0)),
        (Prop::HolderBob, Value::Number(n)) => with(world, entity, |h: &mut GunHolder| h.bob = n.max(0.0)),
        (Prop::HolderBreathing, Value::Number(n)) => with(world, entity, |h: &mut GunHolder| h.breathing = n.max(0.0)),
        (Prop::HolderWallCheck, Value::Toggle(on)) => with(world, entity, |h: &mut GunHolder| h.wall_check = on),
        (Prop::HolderBaseOnly, Value::Toggle(on)) => with(world, entity, |h: &mut GunHolder| h.base_only = on),
        // A role moves as most such parts do, from where its handle is.
        (Prop::PartRole, Value::Choice(index, _)) => {
            let role = PART_ROLES.get(index).map_or(PartRole::Bolt, |(role, _)| *role);
            with(world, entity, |part: &mut GunPart| {
                *part = GunPart { bone: std::mem::take(&mut part.bone), ..GunPart::of(role, part.handle) }
            })
        }
        (Prop::PartBone, Value::Choice(index, _)) => {
            let name = index.checked_sub(1).and_then(|i| parent_bones(world, entity).get(i).cloned());
            with(world, entity, |part: &mut GunPart| part.bone = name.unwrap_or_default())
        }
        (Prop::PartMotion, Value::Choice(index, _)) => with(world, entity, |part: &mut GunPart| {
            let axis = match part.motion {
                PartMotion::Slide { axis, .. } | PartMotion::Turn { axis, .. } => axis,
            };
            part.motion = match index {
                0 => PartMotion::Slide { axis, travel: 0.08 },
                _ => PartMotion::Turn { axis, pivot: part.handle, angle: 60.0 },
            };
        }),
        (Prop::PartAxis, Value::Vector(v)) if v.len() == 3 => with(world, entity, |part: &mut GunPart| match &mut part.motion {
            PartMotion::Slide { axis, .. } | PartMotion::Turn { axis, .. } => *axis = [v[0], v[1], v[2]],
        }),
        (Prop::PartAmount, Value::Number(n)) => with(world, entity, |part: &mut GunPart| match &mut part.motion {
            PartMotion::Slide { travel, .. } => *travel = n,
            PartMotion::Turn { angle, .. } => *angle = n,
        }),
        (Prop::PartPivot, Value::Vector(v)) if v.len() == 3 => with(world, entity, |part: &mut GunPart| {
            if let PartMotion::Turn { pivot, .. } = &mut part.motion {
                *pivot = [v[0], v[1], v[2]];
            }
        }),
        (Prop::PartHandle, Value::Vector(v)) if v.len() == 3 => {
            with(world, entity, |part: &mut GunPart| part.handle = [v[0], v[1], v[2]])
        }
        (Prop::PartThenPull, Value::Number(n)) => with(world, entity, |part: &mut GunPart| {
            part.then = (n > 0.0).then_some(PartMotion::Slide { axis: [0.0, 0.0, -1.0], travel: n });
        }),
        (prop, value) if prop.part() == Part::MotionMatcher => {
            let set = |matcher: &mut voxear_engine::animation::MotionMatcher| set_matcher(matcher, prop, value);
            with(world, entity, set)
        }
        (Prop::ForceKind, Value::Choice(index, _)) => {
            let kind = ForceKind::ALL.get(index).copied().unwrap_or_default();
            with(world, entity, |field: &mut ForceField| field.kind = kind)
        }
        (Prop::ForceStrength, Value::Number(n)) => with(world, entity, |field: &mut ForceField| field.strength = n),
        (Prop::ForceRadius, Value::Number(n)) => {
            with(world, entity, |field: &mut ForceField| field.radius = n.max(0.0))
        }
        (prop, value) if prop.part() == Part::Mist => {
            with(world, entity, |mist: &mut voxear_render::Mist| set_mist(mist, prop, value))
        }
        (prop, value) if prop.part() == Part::ReflectionProbe => {
            with(world, entity, |probe: &mut ReflectionProbe| set_probe(probe, prop, value))
        }
        (prop, value) if prop.part() == Part::UiPanel => {
            with(world, entity, |panel: &mut voxear_render::UiPanel| set_panel(panel, prop, value))
        }
        (prop, value) if prop.part() == Part::Map => {
            with(world, entity, |map: &mut voxear_engine::map::Map| set_map(map, prop, value))
        }
        (prop, value) if prop.part() == Part::MapMarker => {
            with(world, entity, |marker: &mut voxear_engine::map::MapMarker| set_marker(marker, prop, value))
        }
        (Prop::LocalizedElement, Value::Choice(index, options)) => {
            let element = options.get(index).filter(|_| index > 0).cloned().unwrap_or_default();
            with(world, entity, |text: &mut voxear_engine::localized_text::LocalizedText| text.element = element)
        }
        (Prop::LocalizedValue(name), Value::Text(value)) => {
            with(world, entity, |text: &mut voxear_engine::localized_text::LocalizedText| match value.is_empty() {
                true => drop(text.values.remove(name.as_str())),
                false => drop(text.values.insert(name.clone(), value)),
            })
        }
        (Prop::ScreenUiOrder, Value::Whole(order)) => {
            let order = order.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            with(world, entity, |screen: &mut voxear_engine::screen_ui::ScreenUi| screen.order = order)
        }
        (Prop::NetPriority, Value::Number(n)) => {
            with(world, entity, |net: &mut voxear_engine::net::NetObject| net.priority = n.max(0.0))
        }
        (Prop::NetRange, Value::Number(n)) => {
            with(world, entity, |net: &mut voxear_engine::net::NetObject| net.range = n.max(0.0))
        }
        (prop, value) if prop.part() == Part::ParticleSystem => {
            with(world, entity, |system: &mut ParticleSystem| set_particle(system, prop, value))
        }
        (Prop::OceanWeather, Value::Choice(index, _)) => {
            let weather = Weather::ALL.get(index).copied().unwrap_or_default();
            with(world, entity, |ocean: &mut Ocean| ocean.weather = weather)
        }
        (Prop::OceanWindSource, Value::Choice(index, _)) => {
            let source = WindSource::ALL.get(index).copied().unwrap_or_default();
            with(world, entity, |ocean: &mut Ocean| ocean.wind_source = source)
        }
        (Prop::OceanTransition, Value::Number(n)) => with(world, entity, |o: &mut Ocean| o.transition = n.clamp(0.0, 600.0)),
        (Prop::OceanSwellWind, Value::Number(n)) => with(world, entity, |o: &mut Ocean| o.swell_wind = n.clamp(0.1, 40.0)),
        (Prop::OceanSwellFetch, Value::Number(n)) => with(world, entity, |o: &mut Ocean| o.swell_fetch = n.clamp(0.1, 2000.0)),
        (Prop::OceanWind, Value::Number(n)) => with(world, entity, |o: &mut Ocean| o.wind = n.clamp(0.1, 40.0)),
        (Prop::OceanFetch, Value::Number(n)) => with(world, entity, |o: &mut Ocean| o.fetch = n.clamp(0.1, 2000.0)),
        (Prop::OceanChoppiness, Value::Number(n)) => with(world, entity, |o: &mut Ocean| o.choppiness = n.clamp(0.0, 1.5)),
        (Prop::OceanWaveScale, Value::Number(n)) => with(world, entity, |o: &mut Ocean| o.wave_scale = n.clamp(0.0, 4.0)),
        (Prop::OceanDeep, Value::Color(color)) => with(world, entity, |o: &mut Ocean| o.deep = color.map(|c| c.clamp(0.0, 1.0))),
        (Prop::OceanScatter, Value::Color(color)) => {
            with(world, entity, |o: &mut Ocean| o.scatter = color.map(|c| c.clamp(0.0, 1.0)))
        }
        (Prop::OceanFoam, Value::Number(n)) => with(world, entity, |o: &mut Ocean| o.foam = n.clamp(0.0, 1.0)),
        (Prop::OceanSpray, Value::Number(n)) => with(world, entity, |o: &mut Ocean| o.spray = n.clamp(0.0, 2.0)),
        (Prop::OceanClarity, Value::Color(color)) => {
            with(world, entity, |o: &mut Ocean| o.clarity = color.map(|c| c.clamp(0.0, 1.0)))
        }
        (Prop::OceanMurk, Value::Number(n)) => with(world, entity, |o: &mut Ocean| o.murk = n.clamp(0.0, 20.0)),
        (Prop::OceanShores, Value::Toggle(on)) => with(world, entity, |o: &mut Ocean| o.shores = on),
        (Prop::OceanFoamTrails, Value::Toggle(on)) => with(world, entity, |o: &mut Ocean| o.foam_trails = on),
        (Prop::OceanFoam3d, Value::Toggle(on)) => with(world, entity, |o: &mut Ocean| o.foam_3d = on),
        (Prop::OceanLightBending, Value::Toggle(on)) => with(world, entity, |o: &mut Ocean| o.light_bending = on),
        (Prop::OceanLightShafts, Value::Toggle(on)) => with(world, entity, |o: &mut Ocean| o.light_shafts = on),
        (Prop::OceanWetLens, Value::Toggle(on)) => with(world, entity, |o: &mut Ocean| o.wet_lens = on),
        (Prop::OceanFineRipples, Value::Toggle(on)) => with(world, entity, |o: &mut Ocean| o.fine_ripples = on),
        (Prop::OceanSpecks, Value::Toggle(on)) => with(world, entity, |o: &mut Ocean| o.specks = on),
        (Prop::OceanWetEdges, Value::Toggle(on)) => with(world, entity, |o: &mut Ocean| o.wet_edges = on),
        (Prop::PoolSize, Value::Vector(v)) if v.len() == 2 => {
            with(world, entity, |p: &mut Pool| p.size = [v[0].max(0.1), v[1].max(0.1)])
        }
        (Prop::PoolDepth, Value::Number(n)) => with(world, entity, |p: &mut Pool| p.depth = n.max(0.01)),
        (Prop::PoolLiquid, Value::Choice(index, _)) => {
            let liquid = Liquid::ALL.get(index).copied().unwrap_or_default();
            with(world, entity, |p: &mut Pool| p.liquid = liquid)
        }
        (Prop::PoolWaves, Value::Number(n)) => with(world, entity, |p: &mut Pool| p.waves = n.clamp(0.0, 2.0)),
        (Prop::PoolDeep, Value::Color(color)) => with(world, entity, |p: &mut Pool| p.deep = color.map(|c| c.clamp(0.0, 1.0))),
        (Prop::PoolScatter, Value::Color(color)) => {
            with(world, entity, |p: &mut Pool| p.scatter = color.map(|c| c.clamp(0.0, 1.0)))
        }
        (Prop::PoolClarity, Value::Color(color)) => {
            with(world, entity, |p: &mut Pool| p.clarity = color.map(|c| c.clamp(0.0, 1.0)))
        }
        (Prop::PoolMurk, Value::Number(n)) => with(world, entity, |p: &mut Pool| p.murk = n.clamp(0.0, 20.0)),
        (Prop::PoolCooling, Value::Number(n)) => with(world, entity, |p: &mut Pool| p.cooling = n.clamp(0.1, 3600.0)),
        (Prop::PoolGlow, Value::Number(n)) => with(world, entity, |p: &mut Pool| p.glow = n.clamp(0.0, 20.0)),
        (Prop::PathClosed, Value::Toggle(on)) => with(world, entity, |p: &mut voxear_scene::Path| p.closed = on),
        (Prop::StreamLiquid, Value::Choice(index, _)) => {
            let liquid = Liquid::ALL.get(index).copied().unwrap_or_default();
            with(world, entity, |s: &mut Stream| s.liquid = liquid)
        }
        (Prop::StreamDepth, Value::Number(n)) => with(world, entity, |s: &mut Stream| s.depth = n.clamp(0.01, 100.0)),
        (Prop::StreamSpeed, Value::Number(n)) => with(world, entity, |s: &mut Stream| s.speed = n.clamp(0.0, 20.0)),
        (Prop::StreamRapids, Value::Number(n)) => with(world, entity, |s: &mut Stream| s.rapids = n.clamp(0.001, 10.0)),
        (Prop::StreamDeep, Value::Color(color)) => with(world, entity, |s: &mut Stream| s.deep = color.map(|c| c.clamp(0.0, 1.0))),
        (Prop::StreamScatter, Value::Color(color)) => {
            with(world, entity, |s: &mut Stream| s.scatter = color.map(|c| c.clamp(0.0, 1.0)))
        }
        (Prop::StreamClarity, Value::Color(color)) => {
            with(world, entity, |s: &mut Stream| s.clarity = color.map(|c| c.clamp(0.0, 1.0)))
        }
        (Prop::StreamMurk, Value::Number(n)) => with(world, entity, |s: &mut Stream| s.murk = n.clamp(0.0, 20.0)),
        (Prop::StreamCooling, Value::Number(n)) => with(world, entity, |s: &mut Stream| s.cooling = n.clamp(0.1, 3600.0)),
        (Prop::StreamGlow, Value::Number(n)) => with(world, entity, |s: &mut Stream| s.glow = n.clamp(0.0, 20.0)),
        (Prop::BuoyancySubmerged, Value::Number(n)) => {
            with(world, entity, |b: &mut voxear_engine::water::Buoyancy| b.submerged = n.clamp(0.01, 2.0))
        }
        (Prop::BuoyancyDrag, Value::Number(n)) => with(world, entity, |b: &mut voxear_engine::water::Buoyancy| b.drag = n.clamp(0.0, 10.0)),
        (Prop::BuoyancyAngularDrag, Value::Number(n)) => {
            with(world, entity, |b: &mut voxear_engine::water::Buoyancy| b.angular_drag = n.clamp(0.0, 10.0))
        }
        (Prop::DryShape, Value::Choice(index, _)) => {
            let shape = DryShape::ALL.get(index).copied().unwrap_or_default();
            with(world, entity, |d: &mut DryArea| d.shape = shape)
        }
        (Prop::DrySize, Value::Vector(v)) if v.len() == 3 => {
            with(world, entity, |d: &mut DryArea| d.size = [v[0].max(0.01), v[1].max(0.01), v[2].max(0.01)])
        }
        (Prop::DryWidth, Value::Number(n)) => with(world, entity, |d: &mut DryArea| d.size[0] = n.max(0.01)),
        (Prop::DryHeight, Value::Number(n)) => with(world, entity, |d: &mut DryArea| d.size[1] = n.max(0.01)),
        (Prop::DryBilge, Value::Number(n)) => with(world, entity, |d: &mut DryArea| d.bilge = n.max(0.0)),
        (Prop::DryBilgeOn, Value::Toggle(on)) => with(world, entity, |d: &mut DryArea| d.bilge_on = on),
        (Prop::CaveForm, Value::Choice(index, _)) => {
            let form = RoomForm::ALL.get(index).copied().unwrap_or_default();
            with(world, entity, |c: &mut CaveShape| c.shape = form)
        }
        (Prop::CaveMode, Value::Choice(index, _)) => {
            let mode = if index == 1 { CaveMode::Fill } else { CaveMode::Carve };
            with(world, entity, |c: &mut CaveShape| c.mode = mode)
        }
        (Prop::CaveSize, Value::Vector(v)) if v.len() == 3 => {
            with(world, entity, |c: &mut CaveShape| c.size = [v[0].max(0.01), v[1].max(0.01), v[2].max(0.01)])
        }
        (Prop::CaveChance, Value::Number(n)) => with(world, entity, |c: &mut CaveShape| c.chance = n.clamp(0.0, 1.0)),
        (Prop::CaveMargin, Value::Number(n)) => with(world, entity, |c: &mut CaveShape| c.margin = n.max(0.0)),
        (Prop::TimeOfYear, Value::Number(n)) => {
            with(world, entity, |seasons: &mut Seasons| seasons.time_of_year = n.rem_euclid(4.0))
        }
        (Prop::Season, Value::Choice(index, _)) => {
            with(world, entity, |seasons: &mut Seasons| seasons.set(Season::ALL[index.min(3)]))
        }
        (Prop::SeasonColor(season), Value::Color(color)) => {
            with(world, entity, |seasons: &mut Seasons| seasons.look_mut(*season).color = color.map(|c| c.clamp(0.0, 1.0)))
        }
        (Prop::SeasonColorAmount(season), Value::Number(n)) => {
            with(world, entity, |seasons: &mut Seasons| seasons.look_mut(*season).color_amount = n.clamp(0.0, 1.0))
        }
        (Prop::SeasonSnow(season), Value::Number(n)) => {
            with(world, entity, |seasons: &mut Seasons| seasons.look_mut(*season).snow = n.clamp(0.0, 1.0))
        }
        (Prop::SeasonVariation, Value::Number(n)) => {
            with(world, entity, |seasons: &mut Seasons| seasons.variation = n.clamp(0.0, 1.0))
        }
        (Prop::SeasonPatchSize, Value::Number(n)) => {
            with(world, entity, |seasons: &mut Seasons| seasons.patch_size = n.max(0.1))
        }
        (Prop::Dryness, Value::Number(n)) => with(world, entity, |seasons: &mut Seasons| seasons.dryness = n.clamp(0.0, 1.0)),
        (Prop::DryColor, Value::Color(color)) => {
            with(world, entity, |seasons: &mut Seasons| seasons.dry_color = color.map(|c| c.clamp(0.0, 1.0)))
        }
        (Prop::Wetness, Value::Number(n)) => with(world, entity, |seasons: &mut Seasons| seasons.wetness = n.clamp(0.0, 1.0)),
        (Prop::GroundCover, Value::Number(n)) => {
            with(world, entity, |seasons: &mut Seasons| seasons.ground_cover = n.clamp(0.0, 1.0))
        }
        (Prop::VolumePriority, Value::Number(n)) => {
            with(world, entity, |volume: &mut PostVolume| volume.priority = n.round() as i32)
        }
        (Prop::Projection, Value::Choice(index, _)) => with(world, entity, |camera: &mut Camera| {
            camera.projection = voxear_render::Projection::ALL[index.min(voxear_render::Projection::ALL.len() - 1)]
        }),
        (Prop::OrthoSize, Value::Number(n)) => with(world, entity, |camera: &mut Camera| camera.size = n.max(0.01)),
        (Prop::FieldOfView, Value::Number(n)) => {
            with(world, entity, |camera: &mut Camera| camera.fov_y_degrees = n.clamp(1.0, 179.0))
        }
        (Prop::Near, Value::Number(n)) => with(world, entity, |camera: &mut Camera| camera.near = n.max(0.001)),
        (Prop::Exposure, Value::Number(n)) => with(world, entity, |camera: &mut Camera| camera.exposure = n.max(0.0)),
        (Prop::SoundVolume, Value::Number(n)) => with(world, entity, |a: &mut AudioSource| a.volume = n.max(0.0)),
        (Prop::Pitch, Value::Number(n)) => with(world, entity, |a: &mut AudioSource| a.pitch = n.clamp(0.05, 4.0)),
        (Prop::Loop, Value::Toggle(on)) => with(world, entity, |a: &mut AudioSource| a.looping = on),
        (Prop::PlayOnStart, Value::Toggle(on)) => with(world, entity, |a: &mut AudioSource| a.play_on_start = on),
        (Prop::SoundSpace, Value::Choice(index, _)) => with(world, entity, |a: &mut AudioSource| {
            a.space = if index == 1 { SoundSpace::TwoD } else { SoundSpace::ThreeD };
        }),
        (Prop::MinDistance, Value::Number(n)) => {
            with(world, entity, |a: &mut AudioSource| a.min_distance = n.clamp(0.0, a.max_distance))
        }
        (Prop::MaxDistance, Value::Number(n)) => {
            with(world, entity, |a: &mut AudioSource| a.max_distance = n.max(a.min_distance))
        }
        (Prop::DopplerLevel, Value::Number(n)) => {
            with(world, entity, |a: &mut AudioSource| a.doppler = n.clamp(0.0, 5.0))
        }
        (Prop::Occlusion, Value::Choice(index, _)) => with(world, entity, |a: &mut AudioSource| {
            a.occlusion = SoundOcclusion::ALL[index.min(SoundOcclusion::ALL.len() - 1)];
        }),
        (Prop::OcclusionRadius, Value::Number(n)) => {
            with(world, entity, |a: &mut AudioSource| a.occlusion_radius = n.max(0.01))
        }
        (Prop::Transmission, Value::Toggle(on)) => with(world, entity, |a: &mut AudioSource| a.transmission = on),
        (Prop::Pathing, Value::Toggle(on)) => with(world, entity, |a: &mut AudioSource| a.pathing = on),
        (Prop::ReverbSend, Value::Number(n)) => {
            with(world, entity, |a: &mut AudioSource| a.reverb_send = n.clamp(0.0, 1.0))
        }
        (Prop::ReverbSize, Value::Vector(v)) if v.len() == 3 => {
            with(world, entity, |probe: &mut ReverbProbe| probe.size = [v[0], v[1], v[2]].map(|s| s.max(0.0)))
        }
        (Prop::ReverbSpacing, Value::Number(n)) => {
            with(world, entity, |probe: &mut ReverbProbe| probe.spacing = n.clamp(0.25, 64.0))
        }
        (Prop::SoundBus, Value::Choice(index, _)) => with(world, entity, |a: &mut AudioSource| {
            a.bus = if index == 1 { AudioBus::Music } else { AudioBus::Effects };
        }),
        (Prop::LodBias, Value::Number(n)) => with(world, entity, |r: &mut MeshRenderer| r.lod_bias = n.clamp(-8.0, 8.0)),
        (Prop::Custom, Value::Vector(v)) if v.len() == 4 => {
            with(world, entity, |r: &mut MeshRenderer| r.custom = voxear_render::gpu_custom([v[0], v[1], v[2], v[3]]))
        }
        (Prop::LodMeasure, Value::Choice(index, _)) => with(world, entity, |group: &mut LodGroup| {
            group.set_measure(if index == 1 { LodMeasure::Distance } else { LodMeasure::ScreenSize });
        }),
        (Prop::LodCull, Value::Toggle(on)) => with(world, entity, |group: &mut LodGroup| group.cull = on),
        (Prop::LodUntil(level), Value::Number(n)) => with(world, entity, |group: &mut LodGroup| {
            let measure = group.measure;
            if let Some(at) = group.levels.get_mut(*level) {
                at.until = match measure {
                    LodMeasure::ScreenSize => (n / 100.0).clamp(0.0, 1.0),
                    LodMeasure::Distance => n.max(0.0),
                };
            }
        }),
        _ => false,
    }
}

/// Changes a component, if the Obj has it.
/// A volume's floating rocks, made as they come where it has none.
fn rocks_of(data: &mut voxear_engine::voxel_volumes::VoxelVolumeData) -> &mut voxear_render::VoxelRocks {
    data.rocks.get_or_insert_with(Default::default)
}

/// A Voxel Volume's field as the Inspector shows it.
fn voxel_value(data: &voxear_engine::voxel_volumes::VoxelVolumeData, prop: &Prop) -> Option<Value> {
    let ground = &data.ground;
    Some(match prop {
        Prop::VoxelSize => Value::Vector(data.size.to_vec()),
        Prop::VoxelsPerMetre => Value::Whole(i64::from(data.voxels_per_metre)),
        Prop::VoxelEndless => Value::Toggle(data.endless),
        Prop::VoxelReach => Value::Number(data.reach),
        Prop::VoxelDistance => Value::Number(data.distance),
        Prop::VoxelRingSize => Value::Number(data.ring_size),
        Prop::VoxelHorizon => Value::Number(data.horizon),
        Prop::VoxelSea => Value::Toggle(data.sea),
        Prop::VoxelWater => Value::Choice(
            voxear_render::VoxelWaterLook::ALL.iter().position(|&look| look == data.water).unwrap_or(0),
            voxear_render::VoxelWaterLook::ALL.iter().map(|look| look.name().to_string()).collect(),
        ),
        Prop::VoxelFelled => Value::Choice(
            voxear_render::VoxelFelled::ALL.iter().position(|&felled| felled == data.felled).unwrap_or(0),
            voxear_render::VoxelFelled::ALL.iter().map(|felled| felled.name().to_string()).collect(),
        ),
        Prop::VoxelRegrow => Value::Number(data.regrow),
        Prop::VoxelRocks => Value::Toggle(data.rocks.is_some()),
        Prop::VoxelRockSpacing => Value::Number(data.rocks?.spacing),
        Prop::VoxelRockHowOften => Value::Number(data.rocks?.how_often),
        Prop::VoxelRockSize => Value::Vector(data.rocks?.size.to_vec()),
        Prop::VoxelRockHeight => Value::Vector(data.rocks?.height.to_vec()),
        Prop::VoxelRockDrift => Value::Number(data.rocks?.drift),
        Prop::VoxelRockTurn => Value::Number(data.rocks?.turn),
        Prop::VoxelRockEmbers => Value::Number(data.rocks?.embers),
        Prop::VoxelMostRocks => Value::Whole(i64::from(data.rocks?.most)),
        Prop::VoxelRockSeed => Value::Whole(i64::from(data.rocks?.seed)),
        Prop::VoxelAnchor => Value::Choice(
            voxear_render::VoxelAnchor::ALL.iter().position(|&anchor| anchor == data.anchor).unwrap_or(0),
            voxear_render::VoxelAnchor::ALL.iter().map(|anchor| anchor.name().to_string()).collect(),
        ),
        Prop::VoxelStrain => Value::Choice(
            voxear_render::VoxelStrain::ALL.iter().position(|&strain| strain == data.strain).unwrap_or(0),
            voxear_render::VoxelStrain::ALL.iter().map(|strain| strain.name().to_string()).collect(),
        ),
        Prop::VoxelBuilt => Value::Choice(
            voxear_render::VoxelStuff::ALL.iter().position(|&stuff| stuff == data.built).unwrap_or(0),
            voxear_render::VoxelStuff::ALL.iter().map(|stuff| stuff.name().to_string()).collect(),
        ),
        Prop::VoxelMostPieces => Value::Number(data.most_pieces as f32),
        Prop::VoxelPiecesInPlane => Value::Toggle(data.felling.in_plane),
        Prop::VoxelImpacts => Value::Toggle(data.impacts),
        Prop::VoxelCrushFrom => Value::Number(data.crush_from),
        Prop::VoxelImpactStrength => Value::Number(data.impact_strength),
        Prop::VoxelDebris => Value::Toggle(data.debris.on),
        Prop::VoxelDebrisAmount => Value::Number(data.debris.amount),
        Prop::VoxelMostDebris => Value::Number(data.debris.most as f32),
        Prop::VoxelDebrisLasts => Value::Number(data.debris.lasts),
        Prop::VoxelGround => Value::Toggle(data.ground_on),
        Prop::VoxelGroundHeight => Value::Number(ground.height),
        Prop::VoxelHills => Value::Number(ground.hills),
        Prop::VoxelHillSpacing => Value::Number(ground.hill_spacing),
        Prop::VoxelGrass => Value::Number(ground.grass),
        Prop::VoxelGrassHeight => Value::Number(ground.grass_height),
        Prop::VoxelFlowers => Value::Number(ground.flowers),
        Prop::VoxelSeed => Value::Whole(i64::from(ground.seed)),
        Prop::VoxelStamps => Value::Fixed(match data.stamps.len() {
            1 => "1 box model".to_string(),
            stamps => format!("{stamps} box models"),
        }),
        _ => return None,
    })
}

/// Sets a Voxel Volume's field from the Inspector, kept within what it can
/// be, in how its scene writes it and in what is drawn, whose stamps stay.
fn set_voxel_volume(world: &mut World, entity: Entity, prop: &Prop, value: Value) -> bool {
    use voxear_engine::voxel_volumes::VoxelVolumeSource;
    let Some(source) = world.get_mut::<VoxelVolumeSource>(entity) else { return false };
    let data = &mut source.0;
    let ground = &mut data.ground;
    match (prop, value) {
        (Prop::VoxelSize, Value::Vector(v)) if v.len() == 3 => {
            data.size = [v[0], v[1], v[2]].map(|metres| metres.clamp(0.25, 1024.0));
        }
        (Prop::VoxelsPerMetre, Value::Whole(n)) => {
            data.voxels_per_metre = n.clamp(1, i64::from(voxear_render::MOST_VOXELS_A_METRE)) as u32;
        }
        (Prop::VoxelEndless, Value::Toggle(on)) => data.endless = on,
        (Prop::VoxelReach, Value::Number(n)) => data.reach = n.clamp(4.0, 512.0),
        (Prop::VoxelDistance, Value::Number(n)) => data.distance = n.clamp(0.0, 65536.0),
        (Prop::VoxelRingSize, Value::Number(n)) => data.ring_size = n.clamp(1.0, 4.0),
        (Prop::VoxelHorizon, Value::Number(n)) => data.horizon = n.clamp(0.0, 65536.0),
        (Prop::VoxelSea, Value::Toggle(on)) => data.sea = on,
        (Prop::VoxelWater, Value::Choice(index, _)) => {
            data.water = voxear_render::VoxelWaterLook::ALL.get(index).copied().unwrap_or_default();
        }
        (Prop::VoxelFelled, Value::Choice(index, _)) => {
            data.felled = voxear_render::VoxelFelled::ALL.get(index).copied().unwrap_or_default();
        }
        (Prop::VoxelRegrow, Value::Number(n)) => data.regrow = n.clamp(0.0, 1.0e6),
        (Prop::VoxelRocks, Value::Toggle(on)) => data.rocks = on.then(|| data.rocks.unwrap_or_default()),
        (Prop::VoxelRockSpacing, Value::Number(n)) => rocks_of(data).spacing = n.clamp(8.0, 2048.0),
        (Prop::VoxelRockHowOften, Value::Number(n)) => rocks_of(data).how_often = n.clamp(0.0, 1.0),
        (Prop::VoxelRockSize, Value::Vector(v)) if v.len() >= 2 => {
            rocks_of(data).size = [v[0].clamp(0.5, 400.0), v[1].clamp(v[0].clamp(0.5, 400.0), 400.0)];
        }
        (Prop::VoxelRockHeight, Value::Vector(v)) if v.len() >= 2 => {
            rocks_of(data).height = [v[0].clamp(0.0, 1000.0), v[1].clamp(v[0].clamp(0.0, 1000.0), 1000.0)];
        }
        (Prop::VoxelRockDrift, Value::Number(n)) => rocks_of(data).drift = n.clamp(0.0, 100.0),
        (Prop::VoxelRockTurn, Value::Number(n)) => rocks_of(data).turn = n.clamp(-90.0, 90.0),
        (Prop::VoxelRockEmbers, Value::Number(n)) => rocks_of(data).embers = n.clamp(0.0, 1.0),
        (Prop::VoxelMostRocks, Value::Whole(n)) => rocks_of(data).most = n.clamp(0, voxear_render::MOST_ROCKS as i64) as u32,
        (Prop::VoxelRockSeed, Value::Whole(n)) => rocks_of(data).seed = n.clamp(0, i64::from(u32::MAX)) as u32,
        (Prop::VoxelAnchor, Value::Choice(index, _)) => {
            data.anchor = voxear_render::VoxelAnchor::ALL.get(index).copied().unwrap_or_default();
        }
        (Prop::VoxelStrain, Value::Choice(index, _)) => {
            data.strain = voxear_render::VoxelStrain::ALL.get(index).copied().unwrap_or_default();
        }
        (Prop::VoxelBuilt, Value::Choice(index, _)) => {
            data.built = voxear_render::VoxelStuff::ALL.get(index).copied().unwrap_or_default();
        }
        (Prop::VoxelMostPieces, Value::Number(n)) => data.most_pieces = n.round().clamp(0.0, 48.0) as u32,
        (Prop::VoxelPiecesInPlane, Value::Toggle(on)) => data.felling.in_plane = on,
        (Prop::VoxelImpacts, Value::Toggle(on)) => data.impacts = on,
        (Prop::VoxelCrushFrom, Value::Number(n)) => data.crush_from = n.clamp(0.0, 1.0e9),
        (Prop::VoxelImpactStrength, Value::Number(n)) => data.impact_strength = n.clamp(0.01, 1000.0),
        (Prop::VoxelDebris, Value::Toggle(on)) => data.debris.on = on,
        (Prop::VoxelDebrisAmount, Value::Number(n)) => data.debris.amount = n.clamp(0.0, 8.0),
        (Prop::VoxelMostDebris, Value::Number(n)) => {
            data.debris.most = n.round().clamp(0.0, voxear_render::VoxelDebris::LARGEST as f32) as u32;
        }
        (Prop::VoxelDebrisLasts, Value::Number(n)) => data.debris.lasts = n.clamp(0.1, 120.0),
        (Prop::VoxelGeneratorFloor, Value::Number(n)) => data.generator_floor = Some(n.clamp(-100_000.0, 100_000.0)),
        (Prop::VoxelGeneratorAt, Value::Vector(v)) if v.len() == 2 => {
            data.generator_at = [v[0], v[1]].map(|metres| metres.clamp(-1.0e7, 1.0e7));
        }
        (Prop::VoxelGround, Value::Toggle(on)) => data.ground_on = on,
        (Prop::VoxelGroundHeight, Value::Number(n)) => ground.height = n.clamp(-1024.0, 1024.0),
        (Prop::VoxelHills, Value::Number(n)) => ground.hills = n.clamp(0.0, 1024.0),
        (Prop::VoxelHillSpacing, Value::Number(n)) => ground.hill_spacing = n.clamp(0.5, 4096.0),
        (Prop::VoxelGrass, Value::Number(n)) => ground.grass = n.clamp(0.0, 1.0),
        (Prop::VoxelGrassHeight, Value::Number(n)) => ground.grass_height = n.clamp(0.0, 8.0),
        (Prop::VoxelFlowers, Value::Number(n)) => ground.flowers = n.clamp(0.0, 1.0),
        (Prop::VoxelSeed, Value::Whole(n)) => ground.seed = n.clamp(0, i64::from(u32::MAX)) as u32,
        _ => return false,
    }
    let data = data.clone();
    with(world, entity, |volume: &mut voxear_render::VoxelVolume| {
        volume.size = data.size.into();
        volume.voxels_per_metre = data.voxels_per_metre;
        volume.finishes = data.finishes.clone();
        volume.ground = data.ground_on.then_some(data.ground);
        volume.endless = data.endless;
        volume.reach = data.reach;
        volume.distance = data.distance;
        volume.sea = data.sea;
        volume.water = data.water;
        volume.felled = data.felled;
        volume.regrow = data.regrow;
        volume.debris = data.debris.kept();
        volume.rocks = data.rocks.filter(|_| data.endless);
        if let Some(generator) = &mut volume.generator {
            generator.at = data.generator_at;
            generator.floor = data.generator_floor.unwrap_or(generator.floor);
        }
    })
}

/// A Smoke's field as the Inspector shows it, its colour in sRGB.
fn smoke_value(smoke: &voxear_render::Smoke, prop: &Prop) -> Option<Value> {
    Some(match prop {
        Prop::SmokeSize => Value::Number(smoke.size),
        Prop::SmokeCell => Value::Number(smoke.cell),
        Prop::SmokeDensity => Value::Number(smoke.density),
        Prop::SmokeColor => Value::Color(srgb(smoke.color).map(round3)),
        Prop::SmokeSoftness => Value::Number(smoke.softness),
        Prop::SmokeWisps => Value::Number(smoke.wisps),
        Prop::SmokeBillows => Value::Number(smoke.billows),
        Prop::SmokeWind => Value::Number(smoke.wind),
        Prop::SmokeSelfShadow => Value::Number(smoke.self_shadow),
        Prop::SmokeSpread => Value::Number(smoke.spread),
        Prop::SmokeLasts => Value::Number(smoke.lasts),
        Prop::SmokeFade => Value::Number(smoke.fade),
        Prop::SmokeSeed => Value::Whole(i64::from(smoke.seed)),
        Prop::SmokePlayOnStart => Value::Toggle(smoke.play_on_start),
        _ => return None,
    })
}

/// Sets a Smoke's field from the Inspector, kept within what it can be.
fn set_smoke(smoke: &mut voxear_render::Smoke, prop: &Prop, value: Value) {
    match (prop, value) {
        (Prop::SmokeSize, Value::Number(n)) => smoke.size = n.clamp(0.1, 30.0),
        (Prop::SmokeCell, Value::Number(n)) => smoke.cell = n.clamp(0.1, 2.0),
        (Prop::SmokeDensity, Value::Number(n)) => smoke.density = n.max(0.0),
        (Prop::SmokeColor, Value::Color(c)) => smoke.color = linear(c.map(|c| c.clamp(0.0, 1.0))),
        (Prop::SmokeSoftness, Value::Number(n)) => smoke.softness = n.clamp(0.0, 1.0),
        (Prop::SmokeWisps, Value::Number(n)) => smoke.wisps = n.clamp(0.0, 1.0),
        (Prop::SmokeBillows, Value::Number(n)) => smoke.billows = n.clamp(0.0, 1.0),
        (Prop::SmokeWind, Value::Number(n)) => smoke.wind = n.clamp(0.0, 1.0),
        (Prop::SmokeSelfShadow, Value::Number(n)) => smoke.self_shadow = n.clamp(0.0, 1.0),
        (Prop::SmokeSpread, Value::Number(n)) => smoke.spread = n.max(0.0),
        (Prop::SmokeLasts, Value::Number(n)) => smoke.lasts = n.max(0.0),
        (Prop::SmokeFade, Value::Number(n)) => smoke.fade = n.max(0.0),
        (Prop::SmokeSeed, Value::Whole(n)) => smoke.seed = n.clamp(0, i64::from(u32::MAX)) as u32,
        (Prop::SmokePlayOnStart, Value::Toggle(on)) => smoke.play_on_start = on,
        _ => {}
    }
}

/// A Mist's field as the Inspector shows it, its colour in sRGB.
fn mist_value(mist: &voxear_render::Mist, prop: &Prop) -> Option<Value> {
    Some(match prop {
        Prop::MistEmitting => Value::Toggle(mist.emitting),
        Prop::MistWidth => Value::Number(mist.width),
        Prop::MistDensity => Value::Number(mist.density),
        Prop::MistColor => Value::Color(srgb(mist.color).map(round3)),
        Prop::MistLinger => Value::Number(mist.linger),
        Prop::MistSeed => Value::Whole(i64::from(mist.seed)),
        _ => return None,
    })
}

/// Sets a UI Panel's field from the Inspector, kept within what it can be.
/// The zooms a map can show, "1:1" to "1:64", with the one of `zoom`
/// blocks to a cell picked.
fn map_zoom(zoom: u32) -> Value {
    let zooms: Vec<String> = (0..7).map(|level| format!("1:{}", 1 << level)).collect();
    Value::Choice(zoom.max(1).ilog2().min(6) as usize, zooms)
}

fn set_map(map: &mut voxear_engine::map::Map, prop: &Prop, value: Value) {
    use voxear_engine::map::MapCorner;
    match (prop, value) {
        (Prop::MapMinimap, Value::Toggle(on)) => map.minimap = on,
        (Prop::MapCorner, Value::Choice(index, _)) => map.corner = MapCorner::ALL.get(index).copied().unwrap_or_default(),
        (Prop::MapSize, Value::Number(n)) => map.size = n.clamp(120.0, 1024.0),
        (Prop::MapZoom, Value::Choice(index, _)) => map.zoom = 1 << index.min(6),
        (Prop::MapTurns, Value::Toggle(on)) => map.turns = on,
        (Prop::MapRound, Value::Toggle(on)) => map.round = on,
        (Prop::MapTilt, Value::Number(n)) => map.tilt = n.clamp(20.0, 90.0),
        (Prop::MapOpenZoom, Value::Choice(index, _)) => map.map_zoom = 1 << index.min(6),
        // Its size is shown as a percentage of the screen's height.
        (Prop::MapOpenSize, Value::Number(n)) => map.map_size = (n / 100.0).clamp(0.1, 3.0),
        (Prop::MapOpenTilt, Value::Number(n)) => map.map_tilt = n.clamp(20.0, 90.0),
        (Prop::MapPointer, Value::Toggle(on)) => map.pointer_control = on,
        (Prop::MapShows, Value::Choice(index, _)) => {
            map.shows = voxear_engine::map::MapShows::ALL.get(index).copied().unwrap_or_default();
        }
        _ => {}
    }
}

fn set_marker(marker: &mut voxear_engine::map::MapMarker, prop: &Prop, value: Value) {
    use voxear_engine::map::{MapIcon, MarkerShows};
    match (prop, value) {
        (Prop::MarkerIcon, Value::Choice(index, _)) => marker.icon = MapIcon::ALL.get(index).copied().unwrap_or_default(),
        (Prop::MarkerLabel, Value::Text(label)) => marker.label = label,
        (Prop::MarkerColor, Value::Color(color)) => marker.color = color,
        (Prop::MarkerShows, Value::Choice(index, _)) => {
            marker.shows = MarkerShows::ALL.get(index).copied().unwrap_or_default();
        }
        (Prop::MarkerEdge, Value::Toggle(on)) => marker.stays_at_edge = on,
        _ => {}
    }
}

fn set_panel(panel: &mut voxear_render::UiPanel, prop: &Prop, value: Value) {
    match (prop, value) {
        (Prop::UiPanelSize, Value::Vector(size)) if size.len() == 2 => {
            panel.size = [size[0].max(0.01), size[1].max(0.01)];
        }
        (Prop::UiPanelPixels, Value::Number(n)) => panel.pixels_per_metre = n.clamp(1.0, 10_000.0),
        (Prop::UiPanelFaceCamera, Value::Toggle(on)) => panel.face_camera = on,
        (Prop::UiPanelTwoSided, Value::Toggle(on)) => panel.two_sided = on,
        (Prop::UiPanelClickable, Value::Toggle(on)) => panel.clickable = on,
        _ => {}
    }
}

/// A Reflection Probe's field as the Inspector shows it.
fn probe_value(probe: &ReflectionProbe, prop: &Prop) -> Option<Value> {
    Some(match prop {
        Prop::ProbeUpdate => {
            let index = PROBE_UPDATE_ORDER.iter().position(|&known| known == probe.update).unwrap_or(0);
            Value::Choice(index, PROBE_UPDATES.iter().map(|u| u.to_string()).collect())
        }
        Prop::ProbeInterval => Value::Number(probe.interval),
        Prop::ProbeBlend => Value::Number(probe.blend_distance),
        Prop::ProbeBoxProjection => Value::Toggle(probe.box_projection),
        Prop::ProbeIntensity => Value::Number(probe.intensity),
        Prop::ProbeImportance => Value::Whole(i64::from(probe.importance)),
        Prop::ProbeResolution => {
            let index = ProbeResolution::ALL.iter().position(|&known| known == probe.resolution).unwrap_or(1);
            Value::Choice(index, PROBE_RESOLUTIONS.iter().map(|r| r.to_string()).collect())
        }
        Prop::ProbeCaptureOffset => Value::Vector(probe.capture_offset.to_array().to_vec()),
        _ => return None,
    })
}

/// Sets a Reflection Probe's field from the Inspector, kept within what it
/// can be.
fn set_probe(probe: &mut ReflectionProbe, prop: &Prop, value: Value) {
    match (prop, value) {
        (Prop::ProbeUpdate, Value::Choice(index, _)) => {
            probe.update = PROBE_UPDATE_ORDER[index.min(PROBE_UPDATE_ORDER.len() - 1)];
        }
        (Prop::ProbeInterval, Value::Number(n)) => probe.interval = n.clamp(0.0, 3600.0),
        (Prop::ProbeBlend, Value::Number(n)) => probe.blend_distance = n.max(0.0),
        (Prop::ProbeBoxProjection, Value::Toggle(on)) => probe.box_projection = on,
        (Prop::ProbeIntensity, Value::Number(n)) => probe.intensity = n.max(0.0),
        (Prop::ProbeImportance, Value::Whole(n)) => {
            probe.importance = n.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        }
        (Prop::ProbeImportance, Value::Number(n)) => probe.importance = n.round() as i32,
        (Prop::ProbeResolution, Value::Choice(index, _)) => {
            probe.resolution = ProbeResolution::ALL[index.min(ProbeResolution::ALL.len() - 1)];
        }
        (Prop::ProbeCaptureOffset, Value::Vector(v)) if v.len() >= 3 => {
            probe.capture_offset = voxear_core::math::Vec3::new(v[0], v[1], v[2]);
        }
        _ => {}
    }
}

/// Sets a Mist's field from the Inspector, kept within what it can be.
fn set_mist(mist: &mut voxear_render::Mist, prop: &Prop, value: Value) {
    match (prop, value) {
        (Prop::MistEmitting, Value::Toggle(on)) => mist.emitting = on,
        (Prop::MistWidth, Value::Number(n)) => mist.width = n.clamp(0.05, 10.0),
        (Prop::MistDensity, Value::Number(n)) => mist.density = n.max(0.0),
        (Prop::MistColor, Value::Color(c)) => mist.color = linear(c.map(|c| c.clamp(0.0, 1.0))),
        (Prop::MistLinger, Value::Number(n)) => mist.linger = n.clamp(0.05, 30.0),
        (Prop::MistSeed, Value::Whole(n)) => mist.seed = n.clamp(0, i64::from(u32::MAX)) as u32,
        _ => {}
    }
}

/// A Motion Matcher's field as the Inspector shows it.
fn matcher_value(matcher: &voxear_engine::animation::MotionMatcher, prop: &Prop) -> Option<Value> {
    Some(match prop {
        Prop::MatcherTurnToMovement => Value::Toggle(matcher.turn_to_movement),
        Prop::MatcherMatchSpeed => Value::Toggle(matcher.match_speed),
        Prop::MatcherRootMotion => Value::Toggle(matcher.root_motion),
        Prop::MatcherFootLocking => Value::Toggle(matcher.foot_locking),
        Prop::MatcherDebug => Value::Toggle(matcher.debug),
        Prop::MatcherSearchOn => {
            use voxear_engine::animation::SearchOn;
            let index = SearchOn::ALL.iter().position(|on| *on == matcher.search_on).unwrap_or_default();
            Value::Choice(index, SearchOn::ALL.iter().map(|on| on.label().to_string()).collect())
        }
        _ => Value::Number(*matcher_number(&mut matcher.clone(), prop)?),
    })
}

/// Sets a Motion Matcher's field from the Inspector, kept within what it
/// can be.
fn set_matcher(matcher: &mut voxear_engine::animation::MotionMatcher, prop: &Prop, value: Value) {
    let (low, high) = match prop {
        Prop::MatcherIdleSpeed => (0.0, 5.0),
        Prop::MatcherSearchEvery => (0.02, 1.0),
        Prop::MatcherBlend => (0.0, 2.0),
        Prop::MatcherLegTurn => (0.0, 180.0),
        _ => (0.0, 3600.0),
    };
    match (prop, value) {
        (Prop::MatcherTurnToMovement, Value::Toggle(on)) => matcher.turn_to_movement = on,
        (Prop::MatcherMatchSpeed, Value::Toggle(on)) => matcher.match_speed = on,
        (Prop::MatcherRootMotion, Value::Toggle(on)) => matcher.root_motion = on,
        (Prop::MatcherFootLocking, Value::Toggle(on)) => matcher.foot_locking = on,
        (Prop::MatcherDebug, Value::Toggle(on)) => matcher.debug = on,
        (Prop::MatcherSearchOn, Value::Choice(index, _)) => {
            matcher.search_on = voxear_engine::animation::SearchOn::ALL.get(index).copied().unwrap_or_default();
        }
        (_, Value::Number(n)) => {
            if let Some(field) = matcher_number(matcher, prop) {
                *field = n.clamp(low, high);
            }
        }
        _ => {}
    }
}

/// A Motion Matcher's number a prop shows.
fn matcher_number<'a>(matcher: &'a mut voxear_engine::animation::MotionMatcher, prop: &Prop) -> Option<&'a mut f32> {
    Some(match prop {
        Prop::MatcherIdleSpeed => &mut matcher.idle_speed,
        Prop::MatcherSearchEvery => &mut matcher.search_every,
        Prop::MatcherBlend => &mut matcher.blend,
        Prop::MatcherTurnRate => &mut matcher.turn_rate,
        Prop::MatcherLegTurn => &mut matcher.leg_turn,
        _ => return None,
    })
}

/// A Particle System's field as the Inspector shows it: its colours in sRGB,
/// their opacity apart.
fn particle_value(system: &ParticleSystem, prop: &Prop) -> Option<Value> {
    let choice = |index: usize, names: Vec<&str>| Value::Choice(index, names.into_iter().map(String::from).collect());
    let color = |c: [f32; 4]| Value::Color(srgb([c[0], c[1], c[2]]).map(round3));
    Some(match prop {
        Prop::ParticleDuration => Value::Number(system.duration),
        Prop::ParticleLooping => Value::Toggle(system.looping),
        Prop::ParticleRate => Value::Number(system.rate),
        Prop::ParticleBurst => Value::Whole(i64::from(system.burst)),
        Prop::ParticleEmitRoom => Value::Whole(i64::from(system.emit_room)),
        Prop::ParticleOffScreen => {
            let modes = voxear_render::OffScreen::ALL;
            let index = modes.iter().position(|mode| *mode == system.off_screen).unwrap_or(0);
            choice(index, modes.iter().map(|mode| mode.name()).collect())
        }
        Prop::ParticleLodDistance => Value::Number(system.lod_distance),
        Prop::ParticleMaxDistance => Value::Number(system.max_distance),
        Prop::ParticleLifetime => Value::Vector(system.lifetime.to_vec()),
        Prop::ParticleSpeed => Value::Vector(system.speed.to_vec()),
        Prop::ParticleSize => Value::Vector(system.size.to_vec()),
        Prop::ParticleSizeEnd => Value::Number(system.size_end),
        Prop::ParticleColor => color(system.color),
        Prop::ParticleOpacity => Value::Number(round3(system.color[3])),
        Prop::ParticleColorEnd => color(system.color_end),
        Prop::ParticleOpacityEnd => Value::Number(round3(system.color_end[3])),
        Prop::ParticleIntensity => Value::Number(system.intensity),
        Prop::ParticleBlend => {
            let index = ParticleBlend::ALL.iter().position(|b| *b == system.blend).unwrap_or(0);
            choice(index, ParticleBlend::ALL.iter().map(|b| b.name()).collect())
        }
        Prop::ParticleLit => Value::Toggle(system.lit),
        Prop::ParticleSoftness => Value::Number(system.softness),
        Prop::ParticleShape => {
            let index = EmitShape::ALL.iter().position(|s| *s == system.shape).unwrap_or(0);
            choice(index, EmitShape::ALL.iter().map(|s| s.name()).collect())
        }
        Prop::ParticleRadius => Value::Number(system.radius),
        Prop::ParticleAngle => Value::Number(system.angle),
        Prop::ParticleBoxSize => Value::Vector(system.box_size.to_vec()),
        Prop::ParticleGravity => Value::Number(system.gravity),
        Prop::ParticleDrag => Value::Number(system.drag),
        Prop::ParticleSpin => Value::Number(system.spin),
        Prop::ParticleSeed => Value::Whole(i64::from(system.seed)),
        Prop::ParticleSizeCurve => Value::Curve(system.size_curve),
        Prop::ParticleOpacityCurve => Value::Curve(system.opacity_curve),
        Prop::ParticleSpeedCurve => Value::Curve(system.speed_curve),
        Prop::ParticleColorGradient => Value::Gradient(system.color_gradient),
        Prop::ParticleSpace => {
            let index = ParticleSpace::ALL.iter().position(|s| *s == system.space).unwrap_or(0);
            choice(index, ParticleSpace::ALL.iter().map(|s| s.name()).collect())
        }
        Prop::ParticleWind => Value::Number(system.wind),
        Prop::ParticleTurbulence => Value::Number(system.turbulence),
        Prop::ParticleTurbulenceSize => Value::Number(system.turbulence_size),
        Prop::ParticleCollision => {
            let index = ParticleCollision::ALL.iter().position(|c| *c == system.collision).unwrap_or(0);
            choice(index, ParticleCollision::ALL.iter().map(|c| c.name()).collect())
        }
        Prop::ParticleBounce => Value::Number(system.bounce),
        Prop::ParticleFriction => Value::Number(system.friction),
        Prop::ParticleLifeLost => Value::Number(system.life_lost),
        Prop::ParticleForces => Value::Number(system.forces),
        Prop::ParticleTiles => Value::Vector(system.tiles.map(|n| n as f32).to_vec()),
        Prop::ParticleAnimate => Value::Toggle(system.animate),
        Prop::ParticleMotionVectors => Value::Toggle(system.motion_vectors),
        Prop::ParticleMotionStrength => Value::Number(system.motion_strength),
        Prop::ParticleCastShadows => Value::Toggle(system.cast_shadows),
        Prop::ParticleAnyOrder => Value::Toggle(system.any_order),
        Prop::ParticleMeshLodBias => Value::Number(system.mesh_lod_bias),
        Prop::ParticleShadowDensity => Value::Number(system.shadow_density),
        Prop::ParticleStretch => Value::Number(system.stretch),
        Prop::ParticleDelay => Value::Number(system.delay),
        Prop::ParticleLight => Value::Number(system.light),
        Prop::ParticleSixWay => Value::Toggle(system.six_way),
        Prop::ParticleEmission => Value::Number(system.emission),
        Prop::ParticleEmissionRamp => Value::Gradient(system.emission_ramp),
        Prop::ParticleLightRange => Value::Number(system.light_range),
        Prop::ParticleTrails => {
            let index = ParticleTrails::ALL.iter().position(|t| *t == system.trails).unwrap_or(0);
            choice(index, ParticleTrails::ALL.iter().map(|t| t.name()).collect())
        }
        Prop::ParticleTrailTime => Value::Number(system.trail_time),
        Prop::ParticleTrailWidth => Value::Number(system.trail_width),
        Prop::ParticleRibbonPicture => {
            let index = RibbonPicture::ALL.iter().position(|p| *p == system.ribbon_picture).unwrap_or(0);
            choice(index, RibbonPicture::ALL.iter().map(|p| p.name()).collect())
        }
        Prop::ParticleHitEvents => Value::Toggle(system.hit_events),
        Prop::ParticleSheltered => Value::Toggle(system.sheltered),
        Prop::ParticleUpright => Value::Toggle(system.upright),
        Prop::ParticleFogVolume => Value::Toggle(system.fog_volume),
        Prop::ParticleDistortionShape => {
            let index = DistortionShape::ALL.iter().position(|s| *s == system.distortion.shape).unwrap_or(0);
            choice(index, DistortionShape::ALL.iter().map(|s| s.name()).collect())
        }
        Prop::ParticleDistortionStrength => Value::Number(system.distortion.strength),
        Prop::ParticleDistortionSplit => Value::Number(system.distortion.split),
        Prop::ParticleDistortionWidth => Value::Number(system.distortion.width),
        // Which settings have its particles kept and stepped on the GPU, rather than worked out from their age.
        Prop::ParticleSimulated => Value::Fixed(match system.simulated_for() {
            needs if needs.is_empty() => "No".into(),
            needs => needs.join(", "),
        }),
        _ => return None,
    })
}

/// Sets a Particle System's field from the Inspector, kept within what it
/// can be.
fn set_particle(system: &mut ParticleSystem, prop: &Prop, value: Value) {
    let pair = |v: &[f32], least: f32| [v[0].max(least), v[1].max(least)];
    let whole = |n: i64| n.clamp(0, i64::from(u32::MAX)) as u32;
    let rgb = |c: [f32; 3], alpha: f32| {
        let [r, g, b] = linear(c.map(|c| c.clamp(0.0, 1.0)));
        [r, g, b, alpha]
    };
    match (prop, value) {
        (Prop::ParticleDuration, Value::Number(n)) => system.duration = n.max(0.01),
        (Prop::ParticleLooping, Value::Toggle(on)) => system.looping = on,
        (Prop::ParticleRate, Value::Number(n)) => system.rate = n.max(0.0),
        (Prop::ParticleBurst, Value::Whole(n)) => system.burst = whole(n),
        (Prop::ParticleEmitRoom, Value::Whole(n)) => system.emit_room = whole(n).min(65536),
        (Prop::ParticleOffScreen, Value::Choice(index, _)) => {
            system.off_screen = voxear_render::OffScreen::ALL.get(index).copied().unwrap_or_default();
        }
        (Prop::ParticleLodDistance, Value::Number(n)) => system.lod_distance = n.max(0.0),
        (Prop::ParticleMaxDistance, Value::Number(n)) => system.max_distance = n.max(0.0),
        (Prop::ParticleLifetime, Value::Vector(v)) if v.len() == 2 => system.lifetime = pair(&v, 0.01),
        (Prop::ParticleSpeed, Value::Vector(v)) if v.len() == 2 => system.speed = [v[0], v[1]],
        (Prop::ParticleSize, Value::Vector(v)) if v.len() == 2 => system.size = pair(&v, 0.0),
        (Prop::ParticleSizeEnd, Value::Number(n)) => system.size_end = n.max(0.0),
        (Prop::ParticleColor, Value::Color(c)) => system.color = rgb(c, system.color[3]),
        (Prop::ParticleOpacity, Value::Number(n)) => system.color[3] = n.clamp(0.0, 1.0),
        (Prop::ParticleColorEnd, Value::Color(c)) => system.color_end = rgb(c, system.color_end[3]),
        (Prop::ParticleOpacityEnd, Value::Number(n)) => system.color_end[3] = n.clamp(0.0, 1.0),
        (Prop::ParticleIntensity, Value::Number(n)) => system.intensity = n.max(0.0),
        (Prop::ParticleBlend, Value::Choice(index, _)) => {
            system.blend = ParticleBlend::ALL.get(index).copied().unwrap_or_default();
        }
        (Prop::ParticleLit, Value::Toggle(on)) => system.lit = on,
        (Prop::ParticleSoftness, Value::Number(n)) => system.softness = n.max(0.0),
        (Prop::ParticleShape, Value::Choice(index, _)) => {
            system.shape = EmitShape::ALL.get(index).copied().unwrap_or_default();
        }
        (Prop::ParticleRadius, Value::Number(n)) => system.radius = n.max(0.0),
        (Prop::ParticleAngle, Value::Number(n)) => system.angle = n.clamp(0.0, 180.0),
        (Prop::ParticleBoxSize, Value::Vector(v)) if v.len() == 3 => {
            system.box_size = [v[0], v[1], v[2]].map(|s| s.max(0.0));
        }
        (Prop::ParticleGravity, Value::Number(n)) => system.gravity = n,
        (Prop::ParticleDrag, Value::Number(n)) => system.drag = n.max(0.0),
        (Prop::ParticleSpin, Value::Number(n)) => system.spin = n,
        (Prop::ParticleSeed, Value::Whole(n)) => system.seed = whole(n),
        (Prop::ParticleSizeCurve, Value::Curve(curve)) => system.size_curve = curve,
        (Prop::ParticleOpacityCurve, Value::Curve(curve)) => system.opacity_curve = curve,
        (Prop::ParticleSpeedCurve, Value::Curve(curve)) => system.speed_curve = curve,
        (Prop::ParticleColorGradient, Value::Gradient(gradient)) => system.color_gradient = gradient,
        (Prop::ParticleSpace, Value::Choice(index, _)) => {
            system.space = ParticleSpace::ALL.get(index).copied().unwrap_or_default();
        }
        (Prop::ParticleWind, Value::Number(n)) => system.wind = n.max(0.0),
        (Prop::ParticleTurbulence, Value::Number(n)) => system.turbulence = n.max(0.0),
        (Prop::ParticleTurbulenceSize, Value::Number(n)) => system.turbulence_size = n.max(0.01),
        (Prop::ParticleCollision, Value::Choice(index, _)) => {
            system.collision = ParticleCollision::ALL.get(index).copied().unwrap_or_default();
        }
        (Prop::ParticleBounce, Value::Number(n)) => system.bounce = n.clamp(0.0, 1.0),
        (Prop::ParticleFriction, Value::Number(n)) => system.friction = n.clamp(0.0, 1.0),
        (Prop::ParticleLifeLost, Value::Number(n)) => system.life_lost = n.clamp(0.0, 1.0),
        (Prop::ParticleForces, Value::Number(n)) => system.forces = n.max(0.0),
        (Prop::ParticleTiles, Value::Vector(v)) if v.len() == 2 => {
            system.tiles = [v[0], v[1]].map(|n| n.round().clamp(1.0, 64.0) as u32);
        }
        (Prop::ParticleAnimate, Value::Toggle(on)) => system.animate = on,
        (Prop::ParticleMotionVectors, Value::Toggle(on)) => system.motion_vectors = on,
        (Prop::ParticleMotionStrength, Value::Number(n)) => system.motion_strength = n.clamp(0.0, 4.0),
        (Prop::ParticleCastShadows, Value::Toggle(on)) => system.cast_shadows = on,
        (Prop::ParticleAnyOrder, Value::Toggle(on)) => system.any_order = on,
        (Prop::ParticleMeshLodBias, Value::Number(n)) => system.mesh_lod_bias = n.clamp(0.0, 8.0),
        (Prop::ParticleShadowDensity, Value::Number(n)) => system.shadow_density = n.clamp(0.0, 1.0),
        (Prop::ParticleStretch, Value::Number(n)) => system.stretch = n.max(0.0),
        (Prop::ParticleDelay, Value::Number(n)) => system.delay = n.max(0.0),
        (Prop::ParticleLight, Value::Number(n)) => system.light = n.max(0.0),
        (Prop::ParticleSixWay, Value::Toggle(on)) => system.six_way = on,
        (Prop::ParticleEmission, Value::Number(n)) => system.emission = n.max(0.0),
        (Prop::ParticleEmissionRamp, Value::Gradient(gradient)) => system.emission_ramp = gradient,
        (Prop::ParticleLightRange, Value::Number(n)) => system.light_range = n.max(0.0),
        (Prop::ParticleTrails, Value::Choice(index, _)) => {
            system.trails = ParticleTrails::ALL.get(index).copied().unwrap_or_default();
        }
        (Prop::ParticleTrailTime, Value::Number(n)) => system.trail_time = n.max(0.01),
        (Prop::ParticleTrailWidth, Value::Number(n)) => system.trail_width = n.max(0.0),
        (Prop::ParticleRibbonPicture, Value::Choice(index, _)) => {
            system.ribbon_picture = RibbonPicture::ALL.get(index).copied().unwrap_or_default();
        }
        (Prop::ParticleHitEvents, Value::Toggle(on)) => system.hit_events = on,
        (Prop::ParticleSheltered, Value::Toggle(on)) => system.sheltered = on,
        (Prop::ParticleUpright, Value::Toggle(on)) => system.upright = on,
        (Prop::ParticleFogVolume, Value::Toggle(on)) => system.fog_volume = on,
        (Prop::ParticleDistortionShape, Value::Choice(index, _)) => {
            system.distortion.shape = DistortionShape::ALL.get(index).copied().unwrap_or_default();
        }
        (Prop::ParticleDistortionStrength, Value::Number(n)) => system.distortion.strength = n.clamp(-2.0, 2.0),
        (Prop::ParticleDistortionSplit, Value::Number(n)) => system.distortion.split = n.clamp(0.0, 4.0),
        (Prop::ParticleDistortionWidth, Value::Number(n)) => system.distortion.width = n.clamp(0.01, 1.0),
        _ => {}
    }
}

fn with<T: voxear_ecs::Component>(world: &mut World, entity: Entity, change: impl FnOnce(&mut T)) -> bool {
    let Some(component) = world.get_mut::<T>(entity) else { return false };
    change(component);
    true
}

/// One of the tints an Obj's model is drawn with: its Model Renderer's, or
/// as its scene wrote it where nothing draws it.
fn model_tint(world: &World, entity: Entity, slot: usize) -> Option<[f32; 3]> {
    match world.get::<ModelRenderer>(entity) {
        Some(drawn) => drawn.tints.get(slot).copied(),
        None => world.get::<ModelSource>(entity)?.0.tints().get(slot).copied(),
    }
}

fn set_model_tint(world: &mut World, entity: Entity, slot: usize, color: [f32; 3]) -> bool {
    let color = color.map(|channel| channel.clamp(0.0, 1.0));
    if let Some(drawn) = world.get_mut::<ModelRenderer>(entity) {
        let Some(tint) = drawn.tints.get_mut(slot) else { return false };
        *tint = color;
        return true;
    }
    let Some(source) = world.get_mut::<ModelSource>(entity) else { return false };
    source.0.set_tint(slot, color)
}

/// Every `.material` asset in the project, by path.
fn material_assets(game: &Game) -> Vec<String> {
    let mut paths: Vec<String> =
        game.content.db().entries().filter(|e| e.kind == AssetKind::Material).map(|e| e.path.clone()).collect();
    paths.sort();
    paths
}

/// Each clip of the project's model files that have been read, by its name,
/// and each file not read yet whole, as a clip field picks from them.
/// Listing them reads nothing, so a picker opens at once.
pub(crate) fn model_clips(game: &Game) -> Vec<(String, Pick)> {
    let db = game.content.db();
    let models = db.entries().filter(|e| e.kind == AssetKind::Model);
    let mut models: Vec<_> = models.map(|e| (e.path.clone(), e.guid)).collect();
    models.sort();
    let mut found = Vec::new();
    for (path, guid) in models {
        match game.content.known_clips(guid) {
            Some(clips) => {
                let reference = |clip: &String| format!("{path}#{CLIP_PART}{clip}");
                found.extend(clips.iter().map(|clip| (clip.clone(), Pick::Asset(Some(reference(clip))))));
            }
            None => found.push((file_name(&path).to_string(), Pick::Asset(Some(path)))),
        }
    }
    found
}

/// A clip picked, as the reference a clip field keeps: the file's GUID and
/// the clip, `…#clip:Walk_Loop`. A file picked whole gives its first clip,
/// reading it. `None` for a file without clips.
pub(crate) fn clip_reference(game: &mut Game, choice: &str) -> Option<String> {
    let reference = game.content.parse(choice).ok()?;
    if reference.part().is_some() {
        return Some(reference.to_string());
    }
    let guid = reference.guid()?;
    let first = game.content.clip_file(guid)?.clips.first()?.name.clone();
    Some(format!("{guid}#{CLIP_PART}{first}"))
}

/// A clip as a field shows it: its name, then its file, `Walk_Loop ·
/// Walks.glb`; "None" for none.
pub(crate) fn clip_label(game: &Game, reference: &str) -> String {
    if reference.is_empty() {
        return "None".into();
    }
    let Some((file, clip)) = reference.split_once(&format!("#{CLIP_PART}")) else { return reference.to_string() };
    let path = game.content.parse(file).ok().and_then(|r| r.guid()).and_then(|guid| game.content.db().get(guid));
    format!("{clip} · {}", file_name(path.map_or(file, |entry| entry.path.as_str())))
}

/// Whether a prop is a Gun's socket, which can be put on a bone.
pub(crate) fn on_bones(prop: &Prop) -> bool {
    matches!(
        prop,
        Prop::GunGripAt
            | Prop::GunSupportAt
            | Prop::GunRearSight
            | Prop::GunFrontSight
            | Prop::GunMuzzle
            | Prop::GunButt
    )
}

/// The bones of the animated model `entity` draws, none for one that draws
/// none.
pub(crate) fn model_bones(world: &World, entity: Entity) -> Vec<String> {
    let model = world.get::<voxear_render::ModelRenderer>(entity).and_then(|m| m.animation.clone());
    model.map_or_else(Vec::new, |model| model.skeleton.bones.iter().map(|bone| bone.name.clone()).collect())
}

/// Where the bone at `bone` of the model `entity` draws is at rest, in the
/// model's space.
pub(crate) fn bone_place(world: &World, entity: Entity, bone: usize) -> Option<[f32; 3]> {
    let model = world.get::<voxear_render::ModelRenderer>(entity)?.animation.clone()?;
    let rest = model.skeleton.model_matrices(&model.skeleton.rest());
    Some(rest.get(bone)?.w_axis.truncate().to_array())
}

/// The bones of the model the parent of `entity` draws, none for a parent
/// that draws no animated model.
fn parent_bones(world: &World, entity: Entity) -> Vec<String> {
    let parent = world.get::<voxear_scene::Parent>(entity).map(|parent| parent.0);
    let model = parent.and_then(|p| world.get::<voxear_render::ModelRenderer>(p)).and_then(|m| m.animation.clone());
    model.map_or_else(Vec::new, |model| model.skeleton.bones.iter().map(|bone| bone.name.clone()).collect())
}

/// The bones of a clip's skeleton, when its file has been read; none
/// before.
pub(crate) fn clip_bones(game: &Game, reference: &str) -> Vec<String> {
    let guid = game.content.parse(reference).ok().and_then(|parsed| parsed.guid());
    let animation = guid.and_then(|guid| game.content.known_clip_file(guid));
    animation.map_or_else(Vec::new, |animation| animation.skeleton.bones.iter().map(|bone| bone.name.clone()).collect())
}

/// Each mesh of the project's models that is loaded, by the name its model
/// gives it, and each model not loaded yet whole, by its file, as a Mesh
/// picks from them. Listing them loads nothing, so a picker opens at once
/// however many models a project has.
fn model_meshes(game: &Game) -> Vec<(String, Pick)> {
    let db = game.content.db();
    let mut models: Vec<_> = db.entries().filter(|e| e.kind == AssetKind::Model).map(|e| (e.path.clone(), e.guid)).collect();
    models.sort();
    let mut found = Vec::new();
    for (path, guid) in models {
        let Some(nodes) = game.content.loaded_model(guid) else {
            found.push((file_name(&path).to_string(), Pick::Asset(Some(path))));
            continue;
        };
        let mut parts: Vec<&str> = Vec::new();
        for node in nodes {
            if parts.contains(&node.mesh_part.as_str()) {
                continue;
            }
            parts.push(&node.mesh_part);
            let reference = format!("{path}#{}", node.mesh_part);
            found.push((mesh_label(game, &reference), Pick::Asset(Some(reference))));
        }
    }
    found
}

/// The first mesh of a model picked whole, `Models/Gate.fbx#mesh0.0`,
/// loading it; `None` for a reference to a part already, or not a model.
fn first_mesh(game: &mut Game, renderer: &mut Renderer, reference: &str) -> Option<String> {
    if reference.contains('#') || reference.starts_with("builtin:") {
        return None;
    }
    let guid = game.content.db().guid_of(reference)?;
    let part = game.content.model(renderer, guid).ok()?.first()?.mesh_part.clone();
    Some(format!("{reference}#{part}"))
}

/// A model's mesh as fields and pickers name it: the name the model gives
/// the part, then the part, `Gate #mesh0.3`, which tells apart the parts of
/// a model that gives several the same name; or, for a model not loaded,
/// its file and the part.
pub(crate) fn mesh_label(game: &Game, reference: &str) -> String {
    let Some((asset, part)) = reference.split_once('#') else { return asset_label(game, reference) };
    let guid = game.content.parse(asset).ok().and_then(|r| r.guid());
    let nodes = guid.and_then(|guid| game.content.loaded_model(guid));
    let name = nodes.and_then(|nodes| nodes.iter().find(|node| node.mesh_part == part)).map(|node| node.name.as_str());
    match name.filter(|name| !name.is_empty()) {
        Some(name) => format!("{name} #{part}"),
        None => asset_label(game, reference),
    }
}

/// An asset reference by the name of its file: `Pyramid.gltf #mesh0.0`.
fn asset_label(game: &Game, reference: &str) -> String {
    let (asset, part) = reference.split_once('#').unwrap_or((reference, ""));
    let path = game
        .content
        .parse(asset)
        .ok()
        .and_then(|r| r.guid())
        .and_then(|g| game.content.db().get(g))
        .map(|e| e.path.clone());
    let name = path.as_deref().map_or(asset, file_name);
    if part.is_empty() { name.to_string() } else { format!("{name} #{part}") }
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

pub use voxear_engine::script_types::nice_name;

fn round3(value: f32) -> f32 {
    (value * 1000.0).round() / 1000.0
}

/// Whether the Obj's behaviour of this type is enabled, as its tick shows
/// it: while playing, as its `Enabled` says; while editing, as the scene
/// starts it. None for a C# component, which has no tick.
pub fn behaviour_enabled(game: &Game, entity: Entity, type_name: &str) -> Option<bool> {
    let world = &game.engine.world;
    if let Some(running) = world.get::<Behaviours>(entity) {
        let attached = running.0.iter().find(|b| b.spec.type_name == type_name)?;
        return Some(game.engine.is_behaviour_enabled(attached.handle));
    }
    let kept = world.get::<EditBehaviours>(entity)?;
    kept.0.iter().find(|spec| spec.type_name == type_name && !spec.component).map(|spec| spec.enabled)
}

/// Enables or disables the Obj's behaviour of this type, as its tick does.
/// While playing it gets OnDisable, or OnEnable, before the next frame's
/// updates; while editing, the scene starts it so.
pub fn set_behaviour_enabled(game: &mut Game, entity: Entity, type_name: &str, enabled: bool) {
    let world = &mut game.engine.world;
    let running = world.get::<Behaviours>(entity).map(|running| running.0.iter().find(|b| b.spec.type_name == type_name));
    match running {
        Some(Some(attached)) => {
            let handle = attached.handle;
            game.engine.set_behaviour_enabled(handle, enabled);
        }
        Some(None) => {}
        None => {
            let Some(kept) = world.get_mut::<EditBehaviours>(entity) else { return };
            if let Some(spec) = kept.0.iter_mut().find(|spec| spec.type_name == type_name && !spec.component) {
                spec.enabled = enabled;
            }
        }
    }
}

/// Moves a script `by` places among the Obj's scripts, as their order runs
/// and saves. In edit mode only: running behaviours keep their order.
pub fn move_behaviour(world: &mut World, entity: Entity, type_name: &str, by: isize) {
    let Some(behaviours) = world.get_mut::<EditBehaviours>(entity) else { return };
    let Some(at) = behaviours.0.iter().position(|spec| spec.type_name == type_name) else { return };
    let to = at as isize + by;
    if (0..behaviours.0.len() as isize).contains(&to) {
        behaviours.0.swap(at, to as usize);
    }
}

/// Locks a component for designers, showing them none of its values until
/// some are chosen, or unlocks it.
pub fn set_locked(world: &mut World, entity: Entity, part: &Part, locked: bool) {
    let mut locks = world.get::<Locks>(entity).cloned().unwrap_or_default();
    if locked {
        locks.0.entry(part.lock_key()).or_default();
    } else {
        locks.0.remove(&part.lock_key());
    }
    put_locks(world, entity, locks);
}

/// Shows one of a locked component's values to designers, or hides it.
pub fn show_to_designers(world: &mut World, entity: Entity, prop: &Prop, shown: bool) {
    let mut locks = world.get::<Locks>(entity).cloned().unwrap_or_default();
    let Some(fields) = locks.0.get_mut(&prop.part().lock_key()) else { return };
    let key = prop.lock_key();
    fields.retain(|field| *field != key);
    if shown {
        fields.push(key);
        fields.sort();
    }
    put_locks(world, entity, locks);
}

fn put_locks(world: &mut World, entity: Entity, locks: Locks) {
    if locks.0.is_empty() {
        world.remove::<Locks>(entity);
    } else {
        world.insert(entity, locks);
    }
}

/// An asset by GUID as a field shows it: its path, or "None".
pub(crate) fn guid_label(game: &Game, guid: Option<voxear_assets::AssetGuid>) -> String {
    match guid {
        Some(guid) => game.content.db().get(guid).map_or_else(|| guid.to_string(), |e| e.path.clone()),
        None => "None".into(),
    }
}

/// The project's file an asset reference is to: a path, a GUID, or either
/// with a part (`Sponza.gltf#mesh0.0`), whose file is the model's.
pub fn path_of(game: &Game, reference: &str) -> Option<String> {
    let asset = reference.split('#').next().unwrap_or(reference);
    let guid = game.content.parse(asset).ok().and_then(|r| r.guid())?;
    game.content.db().get(guid).map(|entry| entry.path.clone())
}

/// The project's file a prop of `entity` names, when it names one: a mesh's
/// model or file, a material's file, a sound, a cookie or an IES profile.
pub fn asset_path(game: &Game, entity: Entity, prop: &Prop) -> Option<String> {
    let world = &game.engine.world;
    match prop {
        Prop::Mesh => path_of(game, &game.content.mesh_ref(world.get::<MeshRenderer>(entity)?.mesh)?.to_string()),
        Prop::DryMesh => path_of(game, &game.content.mesh_ref(world.get::<DryArea>(entity)?.mesh?)?.to_string()),
        Prop::Material => match game.content.material_source(world.get::<MeshRenderer>(entity)?.material)? {
            MaterialSource::Asset(reference) => path_of(game, &reference.to_string()),
            MaterialSource::Inline(_) => None,
        },
        // The rest show their file's path.
        _ => match get(game, &ScriptTypes::default(), entity, prop)? {
            Value::Asset(path) => game.content.db().guid_of(&path).map(|_| path),
            _ => None,
        },
    }
}

/// A season's table in a Seasons, as scene files write it.
fn season_key(season: Season) -> &'static str {
    match season {
        Season::Spring => "spring",
        Season::Summer => "summer",
        Season::Autumn => "autumn",
        Season::Winter => "winter",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Localized Text shows its key, its element and a field for each
    /// value its key's text names; and the vehicle's curves and debug view
    /// show beside their other settings.
    #[test]
    fn a_localized_text_offers_a_field_for_each_value_its_key_names() {
        use voxear_engine::{localization::Localization, localized_text::LocalizedText};
        let mut world = World::new();
        let mut localization = Localization::new(&["en".into()]);
        let table = "[[entry]]\nkey = \"loot\"\nen = \"{player} found {count, plural, one {# coin} other {# coins}}\"\n";
        localization.add_table(&voxear_engine::localization::StringTable::parse(table).unwrap());
        world.insert_resource(localization);
        let sign = world.spawn_empty();
        world.insert(sign, LocalizedText { key: "loot".into(), ..LocalizedText::default() });
        let types = ScriptTypes::default();
        assert!(parts(&world, sign).contains(&Part::LocalizedText));
        let shown = props(&world, sign, &Part::LocalizedText, &types);
        let values = [Prop::LocalizedValue("player".into()), Prop::LocalizedValue("count".into())];
        assert_eq!(shown, [&[Prop::LocalizedKey, Prop::LocalizedElement][..], &values].concat());
        assert_eq!(Prop::LocalizedValue("count".into()).lock_key(), "values.count");
        assert_eq!(label(&Prop::LocalizedValue("player".into())), "Player");

        let car = world.spawn_empty();
        world.insert(car, Vehicle::default());
        world.insert(car, Wheel::default());
        let vehicle = props(&world, car, &Part::Vehicle, &types);
        assert!(vehicle.ends_with(&[Prop::TorqueCurve, Prop::VehicleDebug]), "{vehicle:?}");
        let wheel = props(&world, car, &Part::Wheel, &types);
        assert!(wheel.ends_with(&[Prop::WheelFriction, Prop::WheelSideFriction]), "{wheel:?}");
    }

    /// A gun drawn by a skinned model of two bones, its bolt 4.5 cm up,
    /// with a part under it: the part's Bone menu and the sockets' Put on
    /// items offer the model's bones, and a socket put on the bolt goes
    /// where it is.
    #[test]
    fn a_guns_parts_and_sockets_are_offered_its_models_bones() {
        use std::sync::Arc;
        use voxear_render::{Bone, BonePose, ModelAnimation, ModelRenderer, Skeleton};
        let at = |translation| BonePose { translation, ..BonePose::default() };
        let skeleton = Skeleton {
            bones: vec![
                Bone { name: "Root".into(), parent: None, rest: at(voxear_core::math::Vec3::ZERO) },
                Bone { name: "bolt".into(), parent: Some(0), rest: at(voxear_core::math::Vec3::new(0.0, 0.045, 0.04)) },
            ],
        };
        let animation = Arc::new(ModelAnimation { skeleton, skins: Vec::new(), clips: Vec::new() });
        let mut world = World::new();
        let model = ModelRenderer { animation: Some(animation), ..ModelRenderer::new(Vec::new()) };
        let gun = world.spawn((voxear_scene::Transform::IDENTITY, model));
        let part = world.spawn((voxear_scene::Transform::IDENTITY, voxear_scene::Parent(gun), GunPart::default()));
        assert_eq!(parent_bones(&world, part), ["Root", "bolt"]);
        assert_eq!(model_bones(&world, gun), ["Root", "bolt"]);
        assert_eq!(bone_place(&world, gun, 1), Some([0.0, 0.045, 0.04]));
        assert!(on_bones(&Prop::GunRearSight) && !on_bones(&Prop::GunMass));
    }

    /// A Voxel Volume's ground settings show only while it has ground, and a
    /// change in the Inspector reaches what is drawn as well as what is saved.
    #[test]
    fn a_voxel_volumes_ground_shows_only_while_on_and_a_change_reaches_what_is_drawn() {
        use voxear_engine::voxel_volumes::{VoxelVolumeData, VoxelVolumeSource};
        let mut world = World::new();
        let volume = world.spawn_empty();
        world.insert(volume, voxear_render::VoxelVolume::default());
        world.insert(volume, VoxelVolumeSource(VoxelVolumeData::default()));
        let types = ScriptTypes::default();
        assert!(parts(&world, volume).contains(&Part::VoxelVolume));
        assert!(props(&world, volume, &Part::VoxelVolume, &types).contains(&Prop::VoxelGrass));
        assert!(set_voxel_volume(&mut world, volume, &Prop::VoxelsPerMetre, Value::Whole(500)));
        assert_eq!(world.get::<voxear_render::VoxelVolume>(volume).unwrap().voxels_per_metre, 64);
        assert_eq!(world.get::<VoxelVolumeSource>(volume).unwrap().0.voxels_per_metre, 64);
        assert!(set_voxel_volume(&mut world, volume, &Prop::VoxelGround, Value::Toggle(false)));
        assert!(world.get::<voxear_render::VoxelVolume>(volume).unwrap().ground.is_none());
        assert!(!props(&world, volume, &Part::VoxelVolume, &types).contains(&Prop::VoxelGrass));
        let source = &world.get::<VoxelVolumeSource>(volume).unwrap().0;
        assert_eq!(voxel_value(source, &Prop::VoxelStamps), Some(Value::Fixed("0 box models".into())));
        // An endless one shows how far it reaches, and has no stamps.
        assert!(set_voxel_volume(&mut world, volume, &Prop::VoxelEndless, Value::Toggle(true)));
        let shown = props(&world, volume, &Part::VoxelVolume, &types);
        assert!(shown.contains(&Prop::VoxelReach) && !shown.contains(&Prop::VoxelStamps), "{shown:?}");
        assert!(world.get::<voxear_render::VoxelVolume>(volume).unwrap().endless);
        // It may name a generator; with one, its floor and offset show, and its own hills do not.
        assert!(shown.contains(&Prop::VoxelGenerator) && !shown.contains(&Prop::VoxelGeneratorFloor), "{shown:?}");
        world.get_mut::<VoxelVolumeSource>(volume).unwrap().0.generator = Some("Worlds/Hills.worldgen".into());
        let shown = props(&world, volume, &Part::VoxelVolume, &types);
        assert!(shown.contains(&Prop::VoxelGeneratorFloor) && shown.contains(&Prop::VoxelGeneratorAt), "{shown:?}");
        assert!(set_voxel_volume(&mut world, volume, &Prop::VoxelGround, Value::Toggle(true)));
        let shown = props(&world, volume, &Part::VoxelVolume, &types);
        assert!(!shown.contains(&Prop::VoxelHills) && shown.contains(&Prop::VoxelGrass), "{shown:?}");
        assert!(set_voxel_volume(&mut world, volume, &Prop::VoxelGeneratorFloor, Value::Number(42.0)));
        assert!(set_voxel_volume(&mut world, volume, &Prop::VoxelGeneratorAt, Value::Vector(vec![10.0, -5.0])));
        let data = &world.get::<VoxelVolumeSource>(volume).unwrap().0;
        assert_eq!((data.generator_floor, data.generator_at), (Some(42.0), [10.0, -5.0]));
        // Its generator's sea is on until turned off.
        let voxels = data.water == voxear_render::VoxelWaterLook::Voxels;
        assert!(shown.contains(&Prop::VoxelSea) && data.sea, "{shown:?}");
        assert!(set_voxel_volume(&mut world, volume, &Prop::VoxelSea, Value::Toggle(false)));
        assert!(!world.get::<voxear_render::VoxelVolume>(volume).unwrap().sea);
        // Its rivers voxels of water until drawn smooth.
        assert!(shown.contains(&Prop::VoxelWater) && voxels, "{shown:?}");
        assert!(set_voxel_volume(&mut world, volume, &Prop::VoxelWater, Value::Choice(0, Vec::new())));
        let drawn = world.get::<voxear_render::VoxelVolume>(volume).unwrap().water;
        assert_eq!(drawn, voxear_render::VoxelWaterLook::Smooth);
        // What its felled trees become, bodies until stamped, and its cut grass, never growing back until given a time.
        assert!(shown.contains(&Prop::VoxelFelled) && shown.contains(&Prop::VoxelRegrow), "{shown:?}");
        assert!(set_voxel_volume(&mut world, volume, &Prop::VoxelFelled, Value::Choice(1, Vec::new())));
        assert!(set_voxel_volume(&mut world, volume, &Prop::VoxelRegrow, Value::Number(120.0)));
        let made = world.get::<voxear_render::VoxelVolume>(volume).unwrap();
        assert_eq!((made.felled, made.regrow), (voxear_render::VoxelFelled::Stamped, 120.0));
        // Floating rocks: off until turned on, then their rows show and each changes the rocks drawn.
        assert!(shown.contains(&Prop::VoxelRocks) && !shown.contains(&Prop::VoxelRockSize), "{shown:?}");
        assert!(set_voxel_volume(&mut world, volume, &Prop::VoxelRocks, Value::Toggle(true)));
        let shown = props(&world, volume, &Part::VoxelVolume, &types);
        assert!(shown.contains(&Prop::VoxelRockSize) && shown.contains(&Prop::VoxelMostRocks), "{shown:?}");
        assert!(set_voxel_volume(&mut world, volume, &Prop::VoxelRockSize, Value::Vector(vec![5.0, 90.0])));
        assert!(set_voxel_volume(&mut world, volume, &Prop::VoxelMostRocks, Value::Whole(400)));
        let rocks = world.get::<voxear_render::VoxelVolume>(volume).unwrap().rocks.expect("rocks");
        assert_eq!((rocks.size, rocks.most), ([5.0, 90.0], voxear_render::MOST_ROCKS as u32));
        assert_eq!(Prop::VoxelRockSize.lock_key(), "rock_size");
        // Its trees: a row of a plant and how many to a hectare for each kind, then one to add another.
        assert!(shown.contains(&Prop::VoxelTreeAdd) && !shown.contains(&Prop::VoxelTreePlant(0)), "{shown:?}");
        let oaks =
            voxear_engine::voxel_volumes::VoxelTreesData {
                plant: "Plants/Oak.voxplant".into(),
                per_hectare: 30.0,
                ..Default::default()
            };
        world.get_mut::<VoxelVolumeSource>(volume).unwrap().0.trees = vec![oaks.clone(), oaks];
        let shown = props(&world, volume, &Part::VoxelVolume, &types);
        let rows = [Prop::VoxelTreePlant(0), Prop::VoxelTreesPerHectare(0), Prop::VoxelTreePlant(1)];
        let all = rows.iter().all(|row| shown.contains(row)) && shown.contains(&Prop::VoxelTreesPerHectare(1));
        assert!(all, "{shown:?}");
        assert_eq!(label(&Prop::VoxelTreePlant(0)), "Trees");
        // Each kind's areas follow its density; then its cover and its mobs, each with a row to add one more.
        use crate::voxel_growth_props::GrowthField as G;
        let after = shown.iter().position(|row| *row == Prop::VoxelTreesPerHectare(0)).unwrap();
        assert_eq!(shown[after + 1..after + 3], [Prop::VoxelGrowth(G::TreeWithin(0)), Prop::VoxelGrowth(G::TreeNever(0))]);
        assert!(shown.contains(&Prop::VoxelGrowth(G::CoverAdd)) && shown.contains(&Prop::VoxelGrowth(G::MobAdd)));
        world.get_mut::<VoxelVolumeSource>(volume).unwrap().0.cover =
            vec![voxear_engine::voxel_volumes::VoxelCoverData::of(voxear_render::VoxelCoverKind::Wheat)];
        let shown = props(&world, volume, &Part::VoxelVolume, &types);
        assert!(shown.contains(&Prop::VoxelGrowth(G::CoverSoil(0))) && shown.contains(&Prop::VoxelGrowth(G::CoverWithin(0))));
        assert_eq!([label(&Prop::VoxelGrowth(G::CoverKind(0))), label(&Prop::VoxelGrowth(G::TreeNever(0)))], ["Cover", "Not Within"]);
        // Its finishes, in a section of their own: none at first, matte; one row to add one, then a finish's rows.
        let (add, first) = (Prop::VoxelGrowth(G::FinishAdd), Prop::VoxelGrowth(G::FinishMaterial(0)));
        assert!(shown.contains(&add) && !shown.contains(&first));
        assert_eq!(crate::voxel_volume_panel::section(&add), Some("Finish"));
        let snow = voxear_render::VoxelMaterial::Snow;
        let polished = voxear_render::VoxelFinish { material: snow, ..Default::default() };
        world.get_mut::<VoxelVolumeSource>(volume).unwrap().0.finishes = vec![polished];
        let shown = props(&world, volume, &Part::VoxelVolume, &types);
        let rows = [G::FinishMaterial(0), G::FinishRoughness(0), G::FinishReflectivity(0), G::FinishAdd];
        assert!(rows.iter().all(|row| shown.contains(&Prop::VoxelGrowth(*row))), "{shown:?}");
        assert_eq!(Prop::VoxelGrowth(G::FinishReflectivity(0)).lock_key(), "finish_reflectivity");
        assert_eq!(label(&Prop::VoxelGrowth(G::FinishMaterial(0))), "Shines");
    }

    /// A Camera shows its projection, then its field of view while it is
    /// perspective and its size while it is orthographic, as `projection`
    /// and `size` for tools.
    #[test]
    fn a_camera_shows_its_field_of_view_or_its_size_by_its_projection() {
        let mut world = World::new();
        let eye = world.spawn((voxear_scene::Transform::IDENTITY, Camera::default()));
        let types = ScriptTypes::default();
        let shown = props(&world, eye, &Part::Camera, &types);
        assert_eq!(shown[..2], [Prop::Projection, Prop::FieldOfView]);
        world.get_mut::<Camera>(eye).unwrap().projection = voxear_render::Projection::Orthographic;
        let shown = props(&world, eye, &Part::Camera, &types);
        assert_eq!(shown[..2], [Prop::Projection, Prop::OrthoSize]);
        assert!(!shown.contains(&Prop::FieldOfView));
        assert_eq!([Prop::Projection.lock_key(), Prop::OrthoSize.lock_key()], ["projection", "size"]);
        assert_eq!([label(&Prop::Projection), label(&Prop::OrthoSize)], ["Projection", "Size"]);
    }

    #[test]
    fn field_names_read_as_unity_shows_them() {
        assert_eq!(nice_name("degreesPerSecond"), "Degrees Per Second");
        assert_eq!(nice_name("rare_chance"), "Rare Chance");
        assert_eq!(nice_name("_speed"), "Speed");
        assert_eq!(nice_name("Level"), "Level");
        assert_eq!(nice_name("lamp2"), "Lamp 2");
    }

    #[test]
    fn seasons_show_the_look_of_the_season_picked() {
        let mut world = World::new();
        let entity = world.spawn((Seasons::default(),));
        let types = ScriptTypes::default();
        let shown = |world: &World| props(world, entity, &Part::Seasons, &types);
        assert!(shown(&world).contains(&Prop::SeasonColor(Season::Summer)), "summer's look, where the year starts");
        assert!(set_component(&mut world, entity, &Prop::Season, Value::Choice(2, Vec::new())));
        assert_eq!(world.get::<Seasons>(entity).unwrap().time_of_year, 2.0, "picking autumn turns the year to it");
        assert!(shown(&world).contains(&Prop::SeasonSnow(Season::Autumn)), "and shows autumn's look");
        assert!(set_component(&mut world, entity, &Prop::SeasonColorAmount(Season::Autumn), Value::Number(0.4)));
        assert_eq!(world.get::<Seasons>(entity).unwrap().autumn.color_amount, 0.4);
        assert_eq!(Prop::SeasonColorAmount(Season::Autumn).lock_key(), "autumn.color_amount");
    }

    #[test]
    fn a_particle_systems_rows_follow_its_shape_and_its_colours_show_in_srgb() {
        let mut world = World::new();
        let entity = world.spawn((ParticleSystem::default(),));
        let types = ScriptTypes::default();
        let shown = |world: &World| props(world, entity, &Part::ParticleSystem, &types);
        assert!(shown(&world).contains(&Prop::ParticleAngle), "a Cone's angle");
        assert!(set_component(&mut world, entity, &Prop::ParticleShape, Value::Choice(3, Vec::new())));
        assert_eq!(world.get::<ParticleSystem>(entity).unwrap().shape, EmitShape::Box);
        assert!(shown(&world).contains(&Prop::ParticleBoxSize) && !shown(&world).contains(&Prop::ParticleAngle));
        // Mid grey as picked is a fifth of white's light, and keeps its opacity.
        assert!(set_component(&mut world, entity, &Prop::ParticleOpacity, Value::Number(0.25)));
        assert!(set_component(&mut world, entity, &Prop::ParticleColor, Value::Color([0.5; 3])));
        let color = world.get::<ParticleSystem>(entity).unwrap().color;
        assert!((color[0] - 0.214).abs() < 0.01 && color[3] == 0.25, "{color:?}");
        assert!(set_component(&mut world, entity, &Prop::ParticleLifetime, Value::Vector(vec![-1.0, 4.0])));
        assert_eq!(world.get::<ParticleSystem>(entity).unwrap().lifetime, [0.01, 4.0], "never less than a moment");
        assert!(set_component(&mut world, entity, &Prop::ParticleBurst, Value::Whole(12)));
        assert_eq!(get_particle(&world, entity, Prop::ParticleBurst), Some(Value::Whole(12)));
        assert!(set_component(&mut world, entity, &Prop::ParticleEmitRoom, Value::Whole(-5)));
        assert_eq!(get_particle(&world, entity, Prop::ParticleEmitRoom), Some(Value::Whole(0)));
        assert!(set_component(&mut world, entity, &Prop::ParticleOffScreen, Value::Choice(1, Vec::new())));
        assert!(set_component(&mut world, entity, &Prop::ParticleMaxDistance, Value::Number(-3.0)));
        let system = *world.get::<ParticleSystem>(entity).unwrap();
        assert_eq!((system.off_screen, system.max_distance), (voxear_render::OffScreen::Sleep, 0.0));
        assert_eq!(Prop::ParticleOpacityEnd.lock_key(), "color_end");
    }

    #[test]
    fn a_particle_system_playing_an_effect_shows_only_which_and_a_texture_brings_its_rows() {
        let mut world = World::new();
        let entity = world.spawn((ParticleSystem::default(),));
        let types = ScriptTypes::default();
        let shown = |world: &World| props(world, entity, &Part::ParticleSystem, &types);
        assert_eq!(shown(&world)[0], Prop::ParticleEffect, "which effect comes first");
        assert!(!shown(&world).contains(&Prop::ParticleAnimate), "the Dot has no pictures to play through");
        assert!(set_component(&mut world, entity, &Prop::ParticleStretch, Value::Number(0.05)));
        assert!(set_component(&mut world, entity, &Prop::ParticleDelay, Value::Number(-1.0)));
        let puff = ParticleTexture::Builtin(BuiltinTexture::Puff);
        world.get_mut::<ParticleSystem>(entity).unwrap().texture = puff;
        assert!(shown(&world).contains(&Prop::ParticleAnimate) && !shown(&world).contains(&Prop::ParticleTiles));
        // The Puff's four shapes are no flipbook: no motion vectors for them; the Billow's are.
        assert!(set_component(&mut world, entity, &Prop::ParticleAnimate, Value::Toggle(true)));
        assert!(!shown(&world).contains(&Prop::ParticleMotionVectors));
        world.get_mut::<ParticleSystem>(entity).unwrap().texture = ParticleTexture::Builtin(BuiltinTexture::Billow);
        assert!(set_component(&mut world, entity, &Prop::ParticleMotionVectors, Value::Toggle(true)));
        assert!(shown(&world).contains(&Prop::ParticleMotionStrength) && !shown(&world).contains(&Prop::ParticleMotionMap));
        assert!(set_component(&mut world, entity, &Prop::ParticleMotionStrength, Value::Number(9.0)));
        let system = world.get::<ParticleSystem>(entity).unwrap();
        assert!(system.motion_vectors && system.motion_strength == 4.0, "at most four times as far");
        let system = world.get_mut::<ParticleSystem>(entity).unwrap();
        (system.texture, system.animate, system.motion_vectors) = (puff, false, false);
        assert!(set_component(&mut world, entity, &Prop::ParticleUpright, Value::Toggle(true)));
        assert!(world.get::<ParticleSystem>(entity).unwrap().upright, "flames stand up");
        // Alpha flat particles can be put into the fog volume; added light cannot.
        assert!(shown(&world).contains(&Prop::ParticleFogVolume));
        assert!(set_component(&mut world, entity, &Prop::ParticleFogVolume, Value::Toggle(true)));
        assert!(world.get::<ParticleSystem>(entity).unwrap().fog_volume, "mist in the fog");
        world.get_mut::<ParticleSystem>(entity).unwrap().blend = ParticleBlend::Additive;
        assert!(!shown(&world).contains(&Prop::ParticleFogVolume), "added light is not fog");
        world.get_mut::<ParticleSystem>(entity).unwrap().blend = ParticleBlend::Alpha;
        world.get_mut::<ParticleSystem>(entity).unwrap().texture = ParticleTexture::Asset(voxear_assets::AssetGuid::new_random());
        assert!(shown(&world).contains(&Prop::ParticleTiles), "a picture is told how many it holds");
        assert!(set_component(&mut world, entity, &Prop::ParticleTiles, Value::Vector(vec![4.4, 0.0])));
        let system = *world.get::<ParticleSystem>(entity).unwrap();
        assert_eq!((system.stretch, system.delay, system.tiles), (0.05, 0.0, [4, 1]));
        // A lit picture can be lit from six sides; and how far its light reaches shows once it casts one.
        assert!(shown(&world).contains(&Prop::ParticleLightMap) && !shown(&world).contains(&Prop::ParticleLightRange));
        assert!(set_component(&mut world, entity, &Prop::ParticleLight, Value::Number(6.0)));
        assert!(shown(&world).contains(&Prop::ParticleLightRange));
        world.get_mut::<ParticleSystem>(entity).unwrap().lit = false;
        assert!(!shown(&world).contains(&Prop::ParticleLightMap), "one that is not lit has no use for it");
        // A six-way flipbook: whether its maps light it, how bright its fire glows, and then by which ramp.
        let fireball = ParticleTexture::Builtin(BuiltinTexture::Fireball);
        world.get_mut::<ParticleSystem>(entity).unwrap().texture = fireball;
        assert!(shown(&world).contains(&Prop::ParticleEmission) && !shown(&world).contains(&Prop::ParticleSixWay));
        world.get_mut::<ParticleSystem>(entity).unwrap().lit = true;
        assert!(shown(&world).contains(&Prop::ParticleSixWay) && !shown(&world).contains(&Prop::ParticleEmissionRamp));
        assert!(set_component(&mut world, entity, &Prop::ParticleEmission, Value::Number(-2.0)));
        assert_eq!(world.get::<ParticleSystem>(entity).unwrap().emission, 0.0, "never less than none");
        assert!(set_component(&mut world, entity, &Prop::ParticleEmission, Value::Number(6.0)));
        assert!(set_component(&mut world, entity, &Prop::ParticleSixWay, Value::Toggle(false)));
        assert!(shown(&world).contains(&Prop::ParticleEmissionRamp));
        let ramp = voxear_core::curve::Gradient::new(&[[0.0, 0.0, 0.0, 0.0], [1.0, 0.2, 0.5, 1.0]]);
        assert!(set_component(&mut world, entity, &Prop::ParticleEmissionRamp, Value::Gradient(ramp)));
        let system = *world.get::<ParticleSystem>(entity).unwrap();
        assert_eq!((system.six_way, system.emission, system.emission_ramp), (false, 6.0, ramp));
        world.get_mut::<ParticleSystem>(entity).unwrap().texture = puff;
        world.get_mut::<ParticleSystem>(entity).unwrap().lit = false;
        // Trails bring how wide they are, and a tail how long; a mesh has no use for a picture's rows.
        assert!(!shown(&world).contains(&Prop::ParticleTrailWidth));
        assert!(set_component(&mut world, entity, &Prop::ParticleTrails, Value::Choice(2, Vec::new())));
        assert_eq!(world.get::<ParticleSystem>(entity).unwrap().trails, ParticleTrails::Ribbon);
        assert!(shown(&world).contains(&Prop::ParticleTrailWidth) && !shown(&world).contains(&Prop::ParticleTrailTime));
        // A ribbon with a picture lays it along itself.
        let pictured = !world.get::<ParticleSystem>(entity).unwrap().texture.is_builtin(BuiltinTexture::Dot);
        assert_eq!(shown(&world).contains(&Prop::ParticleRibbonPicture), pictured);
        assert!(set_component(&mut world, entity, &Prop::ParticleRibbonPicture, Value::Choice(2, Vec::new())));
        assert_eq!(world.get::<ParticleSystem>(entity).unwrap().ribbon_picture, RibbonPicture::Tile);
        assert!(set_component(&mut world, entity, &Prop::ParticleTrails, Value::Choice(1, Vec::new())));
        assert!(shown(&world).contains(&Prop::ParticleTrailTime));
        assert!(set_component(&mut world, entity, &Prop::ParticleTrailTime, Value::Number(-2.0)));
        assert_eq!(world.get::<ParticleSystem>(entity).unwrap().trail_time, 0.01);
        assert!(world.get::<ParticleSystem>(entity).unwrap().simulated_for().contains(&"Trails"));
        // Alpha and flat, blended in any order if asked.
        assert!(shown(&world).contains(&Prop::ParticleAnyOrder));
        assert!(set_component(&mut world, entity, &Prop::ParticleAnyOrder, Value::Toggle(true)));
        assert!(world.get::<ParticleSystem>(entity).unwrap().blends_in_any_order());
        // Flat, its shadow's density, 0 to 1.
        assert!(shown(&world).contains(&Prop::ParticleShadowDensity));
        assert!(set_component(&mut world, entity, &Prop::ParticleShadowDensity, Value::Number(3.0)));
        assert_eq!(world.get::<ParticleSystem>(entity).unwrap().shadow_density, 1.0);
        world.get_mut::<ParticleSystem>(entity).unwrap().mesh = Some(ParticleMesh::Builtin(BuiltinMesh::Chunk));
        let rows = shown(&world);
        assert!(rows.contains(&Prop::ParticleMesh) && rows.contains(&Prop::ParticleTrails));
        assert!(rows.contains(&Prop::ParticleCastShadows) && rows.contains(&Prop::ParticleMeshLodBias));
        assert!(set_component(&mut world, entity, &Prop::ParticleCastShadows, Value::Toggle(false)));
        assert!(set_component(&mut world, entity, &Prop::ParticleMeshLodBias, Value::Number(-1.0)));
        let system = world.get::<ParticleSystem>(entity).unwrap();
        assert!(!system.cast_shadows && system.mesh_lod_bias == 0.0, "no shadows, and the whole mesh however far");
        assert!(!rows.contains(&Prop::ParticleShadowDensity), "a mesh casts whole or not at all");
        assert!(!rows.contains(&Prop::ParticleAnyOrder), "meshes hide one another by depth");
        assert!(![Prop::ParticleTexture, Prop::ParticleTiles, Prop::ParticleStretch, Prop::ParticleSoftness].iter().any(|row| rows.contains(row)));
        world.get_mut::<ParticleSystem>(entity).unwrap().effect = Some(EffectRef::Builtin(Starter::Explosion));
        assert_eq!(shown(&world), [Prop::ParticleEffect], "its own settings are not used");
    }

    #[test]
    fn a_reverb_probe_shows_its_box_and_spacing_and_an_audio_source_its_reverb_send() {
        let mut world = World::new();
        let entity = world.spawn(());
        let types = ScriptTypes::default();
        world.insert(entity, ReverbProbe::default());
        assert!(parts(&world, entity).contains(&Part::ReverbProbe));
        assert_eq!(props(&world, entity, &Part::ReverbProbe, &types), [Prop::ReverbSize, Prop::ReverbSpacing]);
        assert!(set_component(&mut world, entity, &Prop::ReverbSize, Value::Vector(vec![20.0, -1.0, 8.0])));
        assert!(set_component(&mut world, entity, &Prop::ReverbSpacing, Value::Number(0.0)));
        assert_eq!(*world.get::<ReverbProbe>(entity).unwrap(), ReverbProbe { size: [20.0, 0.0, 8.0], spacing: 0.25 });
        world.insert(entity, AudioSource { space: SoundSpace::ThreeD, ..AudioSource::default() });
        assert!(props(&world, entity, &Part::Audio, &types).contains(&Prop::ReverbSend));
        assert!(set_component(&mut world, entity, &Prop::ReverbSend, Value::Number(2.0)));
        assert_eq!(world.get::<AudioSource>(entity).unwrap().reverb_send, 1.0, "never more than all of it");
    }

    #[test]
    fn a_dry_areas_bilge_shows_its_depth_and_whether_it_is_on() {
        let mut world = World::new();
        let hold = world.spawn(DryArea { bilge: 1.0, ..DryArea::default() });
        let types = ScriptTypes::default();
        let shown = props(&world, hold, &Part::DryArea, &types);
        assert!(shown.ends_with(&[Prop::DryBilge, Prop::DryBilgeOn]), "{shown:?}");
        assert_eq!((label(&Prop::DryBilgeOn).as_str(), Prop::DryBilgeOn.lock_key().as_str()), ("Bilge on", "bilge_on"));
        assert!(set_component(&mut world, hold, &Prop::DryBilgeOn, Value::Toggle(false)));
        let area = *world.get::<DryArea>(hold).unwrap();
        assert_eq!((area.bilge, area.bilge_on), (1.0, false), "its depth kept");
    }

    #[test]
    fn a_smoke_shows_its_wind_and_takes_it_within_none_to_all() {
        let mut world = World::new();
        let cloud = world.spawn(voxear_render::Smoke::default());
        let types = ScriptTypes::default();
        assert!(props(&world, cloud, &Part::Smoke, &types).contains(&Prop::SmokeWind));
        assert_eq!((label(&Prop::SmokeWind).as_str(), Prop::SmokeWind.lock_key().as_str()), ("Wind", "wind"));
        assert!(set_component(&mut world, cloud, &Prop::SmokeWind, Value::Number(3.0)));
        assert_eq!(world.get::<voxear_render::Smoke>(cloud).unwrap().wind, 1.0, "never more than the air");
    }

    #[test]
    fn a_force_field_shows_its_kind_strength_and_radius() {
        let mut world = World::new();
        let entity = world.spawn(());
        let types = ScriptTypes::default();
        assert!(!parts(&world, entity).contains(&Part::ForceField));
        world.insert(entity, ForceField::default());
        assert!(parts(&world, entity).contains(&Part::ForceField));
        let shown = props(&world, entity, &Part::ForceField, &types);
        assert_eq!(shown, [Prop::ForceKind, Prop::ForceStrength, Prop::ForceRadius]);
        assert!(set_component(&mut world, entity, &Prop::ForceKind, Value::Choice(2, Vec::new())));
        assert!(set_component(&mut world, entity, &Prop::ForceRadius, Value::Number(-1.0)));
        let field = *world.get::<ForceField>(entity).unwrap();
        assert_eq!((field.kind, field.radius), (ForceKind::Vortex, 0.0), "never less than no reach");
        assert_eq!(Prop::ForceRadius.lock_key(), "radius");
    }

    #[test]
    fn a_map_and_a_map_marker_show_their_settings_and_take_them_within_what_a_map_can_show() {
        use voxear_engine::map::{Map, MapCorner, MapIcon, MapMarker, MarkerShows};
        let mut world = World::new();
        let entity = world.spawn((Map::default(), MapMarker::default()));
        let types = ScriptTypes::default();
        let found = parts(&world, entity);
        assert!(found.contains(&Part::Map) && found.contains(&Part::MapMarker));
        let shown = props(&world, entity, &Part::Map, &types);
        assert_eq!(shown[..3], [Prop::MapMinimap, Prop::MapCorner, Prop::MapSize]);
        assert_eq!(shown[shown.len() - 6..shown.len() - 4], [Prop::MapOpenAction, Prop::MapOpenZoom]);
        assert_eq!(shown[shown.len() - 4..], [Prop::MapOpenSize, Prop::MapOpenTilt, Prop::MapPointer, Prop::MapShows]);
        // The opened map's size is a percentage of the screen's height.
        assert!(set_component(&mut world, entity, &Prop::MapOpenSize, Value::Number(140.0)));
        assert!(set_component(&mut world, entity, &Prop::MapPointer, Value::Toggle(false)));
        let map = world.get::<Map>(entity).unwrap().clone();
        assert_eq!((map.map_size, map.pointer_control), (1.4, false));
        assert!(set_component(&mut world, entity, &Prop::MapShows, Value::Choice(1, Vec::new())));
        assert_eq!(world.get::<Map>(entity).unwrap().shows, voxear_engine::map::MapShows::Explored);
        // A zoom is picked from the zooms a map has, 1:1 to 1:64.
        assert!(set_component(&mut world, entity, &Prop::MapZoom, Value::Choice(3, Vec::new())));
        assert!(set_component(&mut world, entity, &Prop::MapCorner, Value::Choice(2, Vec::new())));
        assert!(set_component(&mut world, entity, &Prop::MapSize, Value::Number(9000.0)));
        assert!(set_component(&mut world, entity, &Prop::MapTilt, Value::Number(5.0)));
        let map = world.get::<Map>(entity).unwrap().clone();
        assert_eq!((map.zoom, map.corner, map.size, map.tilt), (8, MapCorner::BottomLeft, 1024.0, 20.0));
        assert_eq!(map_zoom(8), Value::Choice(3, (0..7).map(|level| format!("1:{}", 1 << level)).collect()));

        let shown = props(&world, entity, &Part::MapMarker, &types);
        assert_eq!(shown, [Prop::MarkerIcon, Prop::MarkerLabel, Prop::MarkerColor, Prop::MarkerShows, Prop::MarkerEdge]);
        assert!(set_component(&mut world, entity, &Prop::MarkerIcon, Value::Choice(2, Vec::new())));
        assert!(set_component(&mut world, entity, &Prop::MarkerLabel, Value::Text("Oakrest".into())));
        assert!(set_component(&mut world, entity, &Prop::MarkerShows, Value::Choice(2, Vec::new())));
        assert!(set_component(&mut world, entity, &Prop::MarkerColor, Value::Color([0.1, 0.2, 0.3])));
        let marker = world.get::<MapMarker>(entity).unwrap().clone();
        assert_eq!((marker.icon, marker.label.as_str(), marker.shows), (MapIcon::Town, "Oakrest", MarkerShows::Map));
        assert_eq!(marker.color, [0.1, 0.2, 0.3]);
        assert_eq!(Prop::MapOpenAction.lock_key().as_str(), "open_action");
        assert_eq!(Prop::MarkerEdge.lock_key().as_str(), "stays_at_edge");
    }

    #[test]
    fn a_particle_system_says_which_settings_have_it_simulated() {
        let mut world = World::new();
        let entity = world.spawn((ParticleSystem::default(),));
        let types = ScriptTypes::default();
        let shown = |world: &World| props(world, entity, &Part::ParticleSystem, &types);
        assert_eq!(get_particle(&world, entity, Prop::ParticleSimulated), Some(Value::Fixed("No".into())));
        assert!(!shown(&world).contains(&Prop::ParticleTurbulenceSize), "no swirls, so no size for them");
        assert!(set_component(&mut world, entity, &Prop::ParticleTurbulence, Value::Number(1.5)));
        assert!(set_component(&mut world, entity, &Prop::ParticleSpace, Value::Choice(1, Vec::new())));
        assert_eq!(world.get::<ParticleSystem>(entity).unwrap().space, voxear_render::ParticleSpace::World);
        assert!(shown(&world).contains(&Prop::ParticleTurbulenceSize));
        let simulated = get_particle(&world, entity, Prop::ParticleSimulated);
        assert_eq!(simulated, Some(Value::Fixed("Space, Turbulence".into())));
        assert!(set_component(&mut world, entity, &Prop::ParticleWind, Value::Number(-2.0)));
        assert_eq!(world.get::<ParticleSystem>(entity).unwrap().wind, 0.0, "never less than none");
        // How they bounce shows only once they meet something.
        assert!(!shown(&world).contains(&Prop::ParticleBounce));
        assert!(set_component(&mut world, entity, &Prop::ParticleCollision, Value::Choice(1, Vec::new())));
        assert!(shown(&world).contains(&Prop::ParticleBounce) && shown(&world).contains(&Prop::ParticleLifeLost));
        assert!(set_component(&mut world, entity, &Prop::ParticleHitEvents, Value::Toggle(true)));
        assert!(world.get::<ParticleSystem>(entity).unwrap().hit_events);
        assert!(set_component(&mut world, entity, &Prop::ParticleBounce, Value::Number(3.0)));
        assert_eq!(world.get::<ParticleSystem>(entity).unwrap().bounce, 1.0, "never faster than it came");
        let simulated = get_particle(&world, entity, Prop::ParticleSimulated);
        assert_eq!(simulated, Some(Value::Fixed("Space, Turbulence, Collision".into())));
        // The ground and the scene's rays, past the depth, by their names in the menu.
        let Some(Value::Choice(_, names)) = get_particle(&world, entity, Prop::ParticleCollision) else { panic!() };
        assert_eq!(names, ["Off", "Depth", "Ground", "Rays"]);
        assert!(set_component(&mut world, entity, &Prop::ParticleCollision, Value::Choice(3, Vec::new())));
        assert_eq!(world.get::<ParticleSystem>(entity).unwrap().collision, ParticleCollision::Rays);
        assert!(shown(&world).contains(&Prop::ParticleBounce));
    }

    fn get_particle(world: &World, entity: Entity, prop: Prop) -> Option<Value> {
        particle_value(world.get::<ParticleSystem>(entity)?, &prop)
    }

    #[test]
    fn a_foliages_impostor_distance_shows_only_when_it_is_its_own() {
        let mut world = World::new();
        let foliage = Foliage {
            mesh: voxear_render::MeshHandle(0),
            material: voxear_render::MaterialHandle(0),
            draw_distance: 200.0,
            fade_distance: 5.0,
            shadow_distance: 30.0,
            healthy_color: [1.0; 3],
            dry_color: [1.0; 3],
            color_spread: 8.0,
            impostors: Impostors::Auto,
            impostor_distance: 60.0,
            voxel_impostors: true,
        };
        let entity = world.spawn((foliage,));
        let types = ScriptTypes::default();
        let shown = |world: &World| props(world, entity, &Part::Foliage, &types);
        assert!(shown(&world).contains(&Prop::FoliageImpostors));
        assert!(!shown(&world).contains(&Prop::FoliageImpostorDistance), "Auto chooses its own distance");
        assert!(set_component(&mut world, entity, &Prop::FoliageImpostors, Value::Choice(2, Vec::new())));
        assert_eq!(world.get::<Foliage>(entity).unwrap().impostors, Impostors::From);
        assert!(shown(&world).contains(&Prop::FoliageImpostorDistance), "From distance shows the distance");
        assert!(set_component(&mut world, entity, &Prop::FoliageImpostorDistance, Value::Number(-4.0)));
        assert_eq!(world.get::<Foliage>(entity).unwrap().impostor_distance, 0.0, "never nearer than the camera");
        assert!(shown(&world).contains(&Prop::FoliageVoxelImpostors));
        assert!(set_component(&mut world, entity, &Prop::FoliageVoxelImpostors, Value::Toggle(false)));
        assert!(!world.get::<Foliage>(entity).unwrap().voxel_impostors);
        assert!(set_component(&mut world, entity, &Prop::FoliageImpostors, Value::Choice(1, Vec::new())));
        assert!(!shown(&world).contains(&Prop::FoliageVoxelImpostors), "no impostors, none of cubes");
    }
}
