//! Particles: a Particle System on an Obj sends out soft dots of light or
//! colour, sparks, smoke, spray or dust, drawn after glass by
//! `shaders/particles.slang`.
//!
//! A system runs one of two ways, whichever its settings need, and is
//! drawn the same either way. While where a particle is depends on nothing
//! but its age, every particle is worked out where it is drawn from its
//! system's settings, its own number and how long the system has been
//! going, with nothing kept between frames. A particle's slot comes round
//! again once its last particle has died, so a system costs the same however
//! long it runs, every machine draws the same particles, and they move with
//! their Obj. Once a setting needs more (the wind, turbulence, particles
//! that stay behind in the world as their Obj moves on, that meet what
//! stands in their way or are thrown about by forces), the system is
//! simulated: its particles are kept on the GPU and stepped each frame (see
//! `particle_sim`). [`ParticleSystem::simulated_for`] says which, and why.
//!
//! Particles may leave trails, a tail each along the way it has come or one
//! ribbon through them all ([`ParticleTrails`]), drawn as strips with the
//! particles' own pixels; and a system may draw each particle as a mesh
//! (`particle_meshes`), in a pass of its own before the flat ones that draws
//! into the depth as well, so meshes hide one another and what is behind
//! them.

use serde::{Deserialize, Serialize};
use voxear_core::curve::{Curve, Gradient};
use voxear_core::math::{Mat4, Vec3};
use voxear_ecs::{Component, Entity, World};
use voxear_scene::{Destroying, Transform, WorldTransform};

use voxear_rhi::vk;

use crate::{
    effects::{EffectRef, ParticleEffects, ParticleTexture},
    gpu::{GpuParticleSystem, Push},
    graph::{BufferAccess, BufferId, FrameGraph, ImageAccess, ImageId},
    particle_meshes::{MeshDraw, ParticleMesh},
    passes::{attachment, begin_rendering, bind},
    pipelines::Pipelines,
};

/// The most particle systems a frame draws, the nearest the camera.
pub const MAX_PARTICLE_SYSTEMS: usize = 256;
/// The most particles one system has alive at once, while it is not
/// simulated.
pub const MAX_PARTICLES: u32 = 16384;
/// The most particles one simulated system has alive at once.
pub const MAX_SIMULATED_PARTICLES: u32 = 1 << 20;

/// Where a Particle System's particles start from, and which way they go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmitShape {
    /// From its Obj's middle, every way.
    Point,
    /// From inside a ball, outwards.
    Sphere,
    /// From a disc, up its Obj's Y, spreading out to its angle.
    #[default]
    Cone,
    /// From inside a box, up its Obj's Y.
    Box,
}

impl EmitShape {
    pub const ALL: [Self; 4] = [Self::Point, Self::Sphere, Self::Cone, Self::Box];

    /// As the editor shows it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Point => "Point",
            Self::Sphere => "Sphere",
            Self::Cone => "Cone",
            Self::Box => "Box",
        }
    }
}

/// What a Particle System's particles move in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParticleSpace {
    /// Its Obj's own space: they move and turn with it, as a torch's flame
    /// stays on the torch.
    #[default]
    Local,
    /// The world: once out they stay where they are as the Obj moves on, as
    /// the smoke a torch leaves behind it.
    World,
}

impl ParticleSpace {
    pub const ALL: [Self; 2] = [Self::Local, Self::World];

    fn is_local(&self) -> bool {
        *self == Self::Local
    }

    /// As the editor shows it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Local => "Local",
            Self::World => "World",
        }
    }
}

/// What a Particle System's particles meet on their way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParticleCollision {
    /// Nothing: they pass through everything.
    #[default]
    Off,
    /// What the main view sees, by its depth: the cheapest, and right for
    /// sparks, rain and debris in front of the player. What is out of view
    /// or hidden behind something stops nothing.
    Depth,
    /// The ground and the colliders on it, in view or not: heightmap
    /// Terrains, the blocks of a world of blocks round the camera, and the
    /// nearest Box, Sphere and Capsule colliders. For what falls behind
    /// the player or round a corner: shell cases, rubble, rain.
    Ground,
    /// The scene's triangles, by a ray along each particle's way each step:
    /// everything drawn, in view or not, meshes too. The dearest, and
    /// capped at [`crate::MAX_PARTICLE_RAYS`] particles a frame among every
    /// system; those past it meet nothing that frame.
    Rays,
}

impl ParticleCollision {
    pub const ALL: [Self; 4] = [Self::Off, Self::Depth, Self::Ground, Self::Rays];

    fn is_off(&self) -> bool {
        *self == Self::Off
    }

    /// As the editor shows it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Depth => "Depth",
            Self::Ground => "Ground",
            Self::Rays => "Rays",
        }
    }
}

/// What a Particle System's particles leave behind them as they go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParticleTrails {
    #[default]
    Off,
    /// Each particle draws a tail along the way it has come, narrowing and
    /// fading to its end: sparks, embers, shooting stars.
    Particles,
    /// The particles are joined into one ribbon in the order they were sent
    /// out, and not drawn themselves: the streak behind a spell, a blade or
    /// a rocket, from a system in the World space on an Obj that moves.
    Ribbon,
}

impl ParticleTrails {
    pub const ALL: [Self; 3] = [Self::Off, Self::Particles, Self::Ribbon];

    fn is_off(&self) -> bool {
        *self == Self::Off
    }

    /// As the editor shows it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Particles => "Particles",
            Self::Ribbon => "Ribbon",
        }
    }
}

/// How a Particle System's texture is laid along its ribbon, the
/// picture's left to right running along it and its top to bottom across.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RibbonPicture {
    /// No picture: soft at its edges, coloured as its particles are.
    #[default]
    Off,
    /// Once along its whole length, from its Obj to its oldest end, riding
    /// with the particles as they age: a comet's tail, a sword's swing.
    Stretch,
    /// Once between each particle and the next, repeating along it: a
    /// chain, footprints, a lightning bolt's links.
    Tile,
}

impl RibbonPicture {
    pub const ALL: [Self; 3] = [Self::Off, Self::Stretch, Self::Tile];

    fn is_off(&self) -> bool {
        *self == Self::Off
    }

    /// As the editor shows it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Stretch => "Stretch",
            Self::Tile => "Tile",
        }
    }
}

/// How many points of its way a particle with a trail keeps
/// (`PARTICLE_TRAIL_POINTS` in the shaders), and how many particles' room
/// in the pool they take, three points to a particle's.
pub const TRAIL_POINTS: u32 = 15;
pub const TRAIL_ROOM: u32 = 5;

/// How a Particle System's particles show over what is behind them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParticleBlend {
    /// Covering it as much as they are opaque: smoke, dust, spray.
    #[default]
    Alpha,
    /// Adding their light to it: sparks, fire, magic.
    Additive,
    /// Drawing no colour, but bending the picture behind them and splitting
    /// its colours, as their Distortion settings say: shockwaves, heat,
    /// warping magic.
    Distortion,
}

impl ParticleBlend {
    pub const ALL: [Self; 3] = [Self::Alpha, Self::Additive, Self::Distortion];

    /// As the editor shows it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Alpha => "Alpha",
            Self::Additive => "Additive",
            Self::Distortion => "Distortion",
        }
    }
}

/// A source of particles, sent out from its Obj's shape at a steady rate
/// and in a burst each time it starts over, each living a while, flying
/// out, falling and slowing, growing or shrinking and changing colour as it
/// ages. Ranges are `[least, most]`, each particle somewhere between.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ParticleSystem {
    /// How long one round lasts, in seconds; it starts over after it when it
    /// loops, and stops sending out particles when it does not.
    pub duration: f32,
    pub looping: bool,
    /// How many particles it sends out each second.
    pub rate: f32,
    /// How many it sends out at once as each round starts.
    pub burst: u32,
    /// Room for particles sent out at a place by `emit`, on top of its own:
    /// as many as may be out at once. Emitting into a system with none
    /// gives it room, which starts its particles over once.
    #[serde(skip_serializing_if = "is_no_room")]
    pub emit_room: u32,
    /// How long each lives, in seconds.
    pub lifetime: [f32; 2],
    /// How fast each sets out, in metres a second.
    pub speed: [f32; 2],
    /// How wide each is as it starts, in metres.
    pub size: [f32; 2],
    /// How wide each is as it dies, against how wide it started.
    pub size_end: f32,
    /// Colour and opacity as each starts, linear; and as it dies.
    pub color: [f32; 4],
    pub color_end: [f32; 4],
    /// How much brighter than its colour each glows, for sparks and fire.
    pub intensity: f32,
    pub shape: EmitShape,
    /// The Sphere's or Cone's radius, in metres.
    pub radius: f32,
    /// How far out from straight up a Cone sends them, in degrees.
    pub angle: f32,
    /// The Box's size, in metres.
    pub box_size: [f32; 3],
    /// How much gravity pulls them down: 1 as hard as it pulls anything, 0
    /// not at all, less than 0 up, as smoke rises.
    pub gravity: f32,
    /// How quickly the air slows them, each second.
    pub drag: f32,
    /// How fast each turns, either way, in degrees a second.
    pub spin: f32,
    pub blend: ParticleBlend,
    /// Lit by the sun, the sky and lamps, as smoke and dust are; or showing
    /// their colour as it is, as sparks and fire do.
    pub lit: bool,
    /// How far, in metres, they fade out before what they meet, rather than
    /// cutting along it.
    pub softness: f32,
    /// Which particles: two systems alike but for this send out different
    /// ones.
    pub seed: u32,
    /// How wide each is over its life, times how wide it started: with keys,
    /// in place of growing or shrinking to its end size.
    #[serde(skip_serializing_if = "Curve::is_empty")]
    pub size_curve: Curve,
    /// How opaque each is over its life, times how opaque it started: with
    /// keys, in place of fading to its end opacity.
    #[serde(skip_serializing_if = "Curve::is_empty")]
    pub opacity_curve: Curve,
    /// How fast each flies over its life, times how fast it set out.
    #[serde(skip_serializing_if = "Curve::is_empty")]
    pub speed_curve: Curve,
    /// Each one's colour over its life, linear: with keys, in place of
    /// fading from its colour to its end colour.
    #[serde(skip_serializing_if = "Gradient::is_empty")]
    pub color_gradient: Gradient,
    /// What they move in: with their Obj, or left behind in the world.
    #[serde(skip_serializing_if = "ParticleSpace::is_local")]
    pub space: ParticleSpace,
    /// How much of the wind they pick up: 0 none of it, 1 carried along at
    /// its speed, as smoke is.
    #[serde(skip_serializing_if = "is_zero")]
    pub wind: f32,
    /// How fast swirls in the air stir them about, in metres a second.
    #[serde(skip_serializing_if = "is_zero")]
    pub turbulence: f32,
    /// How wide those swirls are, in metres.
    #[serde(skip_serializing_if = "is_one")]
    pub turbulence_size: f32,
    /// What they meet on their way, and bounce off or stop at.
    #[serde(skip_serializing_if = "ParticleCollision::is_off")]
    pub collision: ParticleCollision,
    /// How much of its speed into what it meets a particle keeps, away
    /// from it: 0 stops dead, 1 bounces as fast as it came.
    #[serde(skip_serializing_if = "is_bounce")]
    pub bounce: f32,
    /// Scripts hear of each strike its particles make: `OnParticleHit` on
    /// its Obj's behaviours, and `Particles.Hit`. For sparks that should
    /// hiss and shells that should clink where they land.
    #[serde(skip_serializing_if = "is_false")]
    pub hit_events: bool,
    /// Leaves a decal where each of its particles strikes something (see
    /// `decals`); none leaves none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hit_decal: Option<crate::decals::HitDecal>,
    /// Kept out from under roofs: a particle under anything that stops
    /// rain, as the weather's cover near the viewer says
    /// (`weather_maps`), is not drawn, so rain and snow end on a roof and
    /// never fall indoors. Only near the viewer, where the cover is known.
    #[serde(skip_serializing_if = "is_false")]
    pub sheltered: bool,
    /// Each particle's picture starts upright, turned only by its Spin,
    /// rather than at a turn of its own: for flames and anything else
    /// whose picture has an up.
    #[serde(skip_serializing_if = "is_false")]
    pub upright: bool,
    /// Its particles thicken the fog round them rather than being drawn as
    /// pictures, where the fog is drawn as a volume: lit as the fog is, so
    /// the sun's shafts and lamps' glow show in them. For mist, dust and
    /// smoke that lingers; Alpha flat particles only.
    #[serde(skip_serializing_if = "is_false")]
    pub fog_volume: bool,
    /// How much of its speed along what it meets it loses each time: 0
    /// slides on, 1 stops.
    #[serde(skip_serializing_if = "is_friction")]
    pub friction: f32,
    /// How much of the life it has left it loses each time it strikes
    /// something: 1 and it dies there.
    #[serde(skip_serializing_if = "is_zero")]
    pub life_lost: f32,
    /// How much Force Fields, blasts and what passes by move them: 0 not
    /// at all.
    #[serde(skip_serializing_if = "is_zero")]
    pub forces: f32,
    /// What each is drawn with: the soft round Dot, another built-in
    /// texture, or one of the project's pictures.
    #[serde(skip_serializing_if = "ParticleTexture::is_dot")]
    pub texture: ParticleTexture,
    /// How many pictures a project's picture holds, across and down, as a
    /// flipbook does; a built-in texture knows its own.
    #[serde(skip_serializing_if = "is_one_tile")]
    pub tiles: [u32; 2],
    /// Each plays through its texture's pictures over its life, rather
    /// than keeping one of them.
    #[serde(skip_serializing_if = "is_false")]
    pub animate: bool,
    /// Playing through its texture's pictures, each picture's pixels moved
    /// along their way as it fades into the next, so a few pictures play
    /// smoothly (see [`crate::flipbook_motion`]).
    #[serde(skip_serializing_if = "is_false")]
    pub motion_vectors: bool,
    /// The motion vectors of a project's picture, a map laid out as it is;
    /// none to have them worked out from its pictures. A built-in flipbook
    /// has its own.
    #[serde(skip_serializing_if = "ParticleTexture::is_dot")]
    pub motion_map: ParticleTexture,
    /// How far its pictures move along their motion vectors: 1 as far as
    /// they say.
    #[serde(skip_serializing_if = "is_one")]
    pub motion_strength: f32,
    /// How much longer each is drawn along the way it is going, in metres
    /// for each metre a second: sparks and rain as streaks.
    #[serde(skip_serializing_if = "is_zero")]
    pub stretch: f32,
    /// How long after it starts before it sends anything out, in seconds.
    #[serde(skip_serializing_if = "is_zero")]
    pub delay: f32,
    /// For a picture of the project's lit from six sides, the second of its
    /// two maps: how bright each pixel is lit from the left, from below and
    /// from in front, as the texture says for the right, the top and
    /// behind. The built-in Puff has its own.
    #[serde(skip_serializing_if = "ParticleTexture::is_dot")]
    pub light_map: ParticleTexture,
    /// Six-way lighting: a texture with maps of how it is lit from six
    /// sides, lit by them, so the sun, the sky and every lamp light the
    /// side of the smoke that faces them. Off, it is lit as a ball is.
    #[serde(skip_serializing_if = "is_true")]
    pub six_way: bool,
    /// How bright a six-way flipbook's fire glows: the temperature its
    /// light map keeps in alpha, through the Emission ramp. 0 none.
    #[serde(skip_serializing_if = "is_zero")]
    pub emission: f32,
    /// The colour and brightness each temperature glows, from cold to hot,
    /// linear: with keys, in place of the fire ramp's dark red embers,
    /// orange flame and yellow-white core ([`crate::six_way::fire_ramp`]).
    #[serde(skip_serializing_if = "Gradient::is_empty")]
    pub emission_ramp: Gradient,
    /// How bright a light it casts on what is round it, as a Point Light's
    /// intensity: 0 none. A stream's flickers; a burst's flashes and fades.
    #[serde(skip_serializing_if = "is_zero")]
    pub light: f32,
    /// How far that light reaches, in metres.
    #[serde(skip_serializing_if = "is_light_range")]
    pub light_range: f32,
    /// What its particles leave behind them: a tail each, or one ribbon
    /// through them all.
    #[serde(skip_serializing_if = "ParticleTrails::is_off")]
    pub trails: ParticleTrails,
    /// How long a particle's tail is, in seconds of the way it has come.
    #[serde(skip_serializing_if = "is_trail_time")]
    pub trail_time: f32,
    /// How wide a tail or the ribbon is, against the particles.
    #[serde(skip_serializing_if = "is_trail_width")]
    pub trail_width: f32,
    /// Its texture laid along its ribbon, where its Trails are a Ribbon.
    #[serde(skip_serializing_if = "RibbonPicture::is_off")]
    pub ribbon_picture: RibbonPicture,
    /// A mesh each particle is drawn as, tumbling as it spins, as wide as
    /// its size across, in place of a flat picture: debris, shell cases,
    /// stones. A built-in one, or one of the project's models.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mesh: Option<ParticleMesh>,
    /// Drawn as a mesh, whether its particles cast the sun's shadows.
    #[serde(skip_serializing_if = "is_true")]
    pub cast_shadows: bool,
    /// Alpha particles blended in any order, rather than the farthest
    /// first: right however many there are and however they cross one
    /// another or other systems drawn so, though a little softer where a
    /// near one stands over far ones.
    #[serde(skip_serializing_if = "is_false")]
    pub any_order: bool,
    /// Drawn flat, how dark a shadow its particles cast in the sun, as a
    /// share of how much they cover: 0 casts none, 1 as dark as they look.
    #[serde(skip_serializing_if = "is_zero")]
    pub shadow_density: f32,
    /// Drawn as a mesh, how soon a far particle takes a coarser LOD of it:
    /// 1 when it would stray a pixel, 2 at two pixels, 0 never.
    #[serde(skip_serializing_if = "is_one")]
    pub mesh_lod_bias: f32,
    /// An effect played in place of all of the above: a starter, or one of
    /// the project's `.particles` assets, each of its emitters a system of
    /// its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effect: Option<EffectRef>,
    /// A VoxShade particle graph of the project's that moves and draws its
    /// particles where its settings leave off: its Update each step, its
    /// Look where each is drawn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graph: Option<voxear_assets::AssetGuid>,
    /// What it sets its particle graph's first properties to, in place of
    /// the graph's own: one swirl harder than the next, from one graph.
    #[serde(skip_serializing_if = "GraphValues::is_empty")]
    pub graph_values: GraphValues,
    /// How its particles bend the picture when it is drawn as Distortion.
    #[serde(skip_serializing_if = "ParticleDistortion::is_default")]
    pub distortion: ParticleDistortion,
    /// Another emitter of its effect that sends out its particles where
    /// each of these is born, dies or strikes something: a firework's
    /// burst where its rocket dies, sparks where a shell lands.
    #[serde(skip_serializing_if = "SubEmitter::is_off")]
    pub sub_emitter: SubEmitter,
    /// Which of its settings the effect it is an emitter of shows on the
    /// Particle System that plays it, to set there.
    #[serde(skip_serializing_if = "ShownValues::is_empty")]
    pub shown: ShownValues,
    /// Playing an effect, what it sets of what that effect shows, in place
    /// of the effect's own.
    #[serde(skip_serializing_if = "EffectValues::is_empty")]
    pub values: EffectValues,
    /// What it does while no view sees it: a simulated system stops still
    /// (sleeps) and picks up where it left off, or keeps going.
    #[serde(skip_serializing_if = "OffScreen::is_auto")]
    pub off_screen: OffScreen,
    /// How far from the camera, in metres, it sends out fewer, thinning to
    /// a quarter at four times as far: none at 0. Only a simulated system
    /// thins; one worked out from its age is drawn whole.
    #[serde(skip_serializing_if = "is_zero")]
    pub lod_distance: f32,
    /// How far from the camera, in metres, it is drawn at all, and stepped
    /// unless it keeps going off screen: as far as it is seen at 0.
    #[serde(skip_serializing_if = "is_zero")]
    pub max_distance: f32,
    /// Sent out by another emitter's particles, through its sub-emitter,
    /// and by nothing of its own: how many particles it has room for then,
    /// worked out as its effect is played; 0 for one nothing feeds.
    #[serde(skip)]
    pub fed: u32,
}

/// What a Particle System does while no view sees it, and past its Max
/// Distance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OffScreen {
    /// A looping system sleeps; one that plays once keeps going.
    #[default]
    Auto,
    /// Its particles stop still, and it sends out none, until it is seen
    /// again, then it carries on from there.
    Sleep,
    /// It keeps going, seen or not.
    Keep,
}

impl OffScreen {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Sleep, Self::Keep];

    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Sleep => "Sleep",
            Self::Keep => "Keep Going",
        }
    }

    fn is_auto(&self) -> bool {
        *self == Self::Auto
    }
}

/// What happens to a particle that a sub-emitter sends out more where it
/// happens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParticleEvent {
    #[default]
    Off,
    /// As it is sent out.
    Birth,
    /// As its life ends, or it dies where it strikes something.
    Death,
    /// Each time it strikes what it meets, as its Collision says.
    Hit,
}

impl ParticleEvent {
    pub const ALL: [Self; 4] = [Self::Off, Self::Birth, Self::Death, Self::Hit];

    /// As the editor shows it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Birth => "Birth",
            Self::Death => "Death",
            Self::Hit => "Hit",
        }
    }
}

/// The most particles a sub-emitter sends out for each event.
pub const MAX_SUB_COUNT: u32 = 64;

/// An emitter of the same effect that sends out `count` of its particles
/// where each particle of this one has `on` happen to it, from that
/// particle's place, going as its own shape and speed say and taking on
/// `inherit` of that particle's speed. The emitter it names sends out
/// nothing of its own.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SubEmitter {
    pub on: ParticleEvent,
    /// Which of the effect's emitters, by its place in the effect.
    pub emitter: u32,
    pub count: u32,
    pub inherit: f32,
}

impl Default for SubEmitter {
    fn default() -> Self {
        Self { on: ParticleEvent::Off, emitter: 0, count: 8, inherit: 0.0 }
    }
}

impl SubEmitter {
    fn is_off(&self) -> bool {
        *self == Self::default()
    }

    /// Whether it sends anything out at all.
    pub fn sends(&self) -> bool {
        self.on != ParticleEvent::Off && self.count > 0
    }
}

/// A setting of an emitter its effect can show on the Particle System that
/// plays it, and what that system sets it to there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectValue {
    Rate,
    Burst,
    Lifetime,
    Speed,
    Size,
    Color,
    Intensity,
    Gravity,
    Light,
}

/// How an effect's value is given: one number, a range of two, or a colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectValueKind {
    Number,
    Whole,
    Range,
    Color,
}

impl EffectValue {
    pub const ALL: [Self; 9] = [
        Self::Rate,
        Self::Burst,
        Self::Lifetime,
        Self::Speed,
        Self::Size,
        Self::Color,
        Self::Intensity,
        Self::Gravity,
        Self::Light,
    ];

    /// As the editor shows it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Rate => "Rate",
            Self::Burst => "Burst",
            Self::Lifetime => "Lifetime",
            Self::Speed => "Speed",
            Self::Size => "Size",
            Self::Color => "Color",
            Self::Intensity => "Intensity",
            Self::Gravity => "Gravity",
            Self::Light => "Light",
        }
    }

    pub fn kind(self) -> EffectValueKind {
        match self {
            Self::Burst => EffectValueKind::Whole,
            Self::Lifetime | Self::Speed | Self::Size => EffectValueKind::Range,
            Self::Color => EffectValueKind::Color,
            _ => EffectValueKind::Number,
        }
    }

    fn bit(self) -> u32 {
        1 << Self::ALL.iter().position(|value| *value == self).unwrap_or(0)
    }

    /// What `system` has it as: a number in x, a range in x and y, a
    /// colour, linear, in all four.
    pub fn read(self, system: &ParticleSystem) -> [f32; 4] {
        let number = |x: f32| [x, 0.0, 0.0, 0.0];
        match self {
            Self::Rate => number(system.rate),
            Self::Burst => number(system.burst as f32),
            Self::Lifetime => [system.lifetime[0], system.lifetime[1], 0.0, 0.0],
            Self::Speed => [system.speed[0], system.speed[1], 0.0, 0.0],
            Self::Size => [system.size[0], system.size[1], 0.0, 0.0],
            Self::Color => system.color,
            Self::Intensity => number(system.intensity),
            Self::Gravity => number(system.gravity),
            Self::Light => number(system.light),
        }
    }

    /// Sets it in `system` to `value`, given as [`read`](Self::read) gives it.
    pub fn write(self, system: &mut ParticleSystem, [x, y, z, w]: [f32; 4]) {
        match self {
            Self::Rate => system.rate = x.max(0.0),
            Self::Burst => system.burst = x.max(0.0).round() as u32,
            Self::Lifetime => system.lifetime = [x.max(0.01), y.max(0.01)],
            Self::Speed => system.speed = [x, y],
            Self::Size => system.size = [x.max(0.0), y.max(0.0)],
            Self::Color => system.color = [x.max(0.0), y.max(0.0), z.max(0.0), w.clamp(0.0, 1.0)],
            Self::Intensity => system.intensity = x.max(0.0),
            Self::Gravity => system.gravity = x,
            Self::Light => system.light = x.max(0.0),
        }
    }
}

/// Which settings an emitter shows on the Particle System that plays its
/// effect, written as a list of their names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShownValues(u32);

impl ShownValues {
    pub fn is_empty(&self) -> bool {
        self.0 == 0
    }

    pub fn contains(&self, value: EffectValue) -> bool {
        self.0 & value.bit() != 0
    }

    pub fn set(&mut self, value: EffectValue, shown: bool) {
        match shown {
            true => self.0 |= value.bit(),
            false => self.0 &= !value.bit(),
        }
    }

    /// Those shown, in the order of [`EffectValue::ALL`].
    pub fn iter(self) -> impl Iterator<Item = EffectValue> {
        EffectValue::ALL.into_iter().filter(move |value| self.contains(*value))
    }
}

impl Serialize for ShownValues {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}

impl<'de> Deserialize<'de> for ShownValues {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let values = Vec::<EffectValue>::deserialize(deserializer)?;
        let mut shown = Self::default();
        values.into_iter().for_each(|value| shown.set(value, true));
        Ok(shown)
    }
}

/// The most values a Particle System sets of what its effect shows.
pub const MAX_EFFECT_VALUES: usize = 8;

/// One value a Particle System sets of what its effect shows: which emitter,
/// which of its settings, and what to, as [`EffectValue::read`] gives it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectSetting {
    pub emitter: u32,
    pub value: EffectValue,
    pub set: [f32; 4],
}

/// What a Particle System sets of what its effect shows, at most
/// [`MAX_EFFECT_VALUES`], kept in place so a system copies as a plain
/// value; written as a list.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EffectValues([Option<EffectSetting>; MAX_EFFECT_VALUES]);

impl EffectValues {
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }

    /// What it sets emitter `emitter`'s `value` to, if it sets it.
    pub fn get(&self, emitter: u32, value: EffectValue) -> Option<[f32; 4]> {
        self.iter().find(|setting| setting.emitter == emitter && setting.value == value).map(|setting| setting.set)
    }

    /// Sets emitter `emitter`'s `value` to `set`, or with none, back to
    /// the effect's own. False when it already sets as many as it can.
    pub fn set(&mut self, emitter: u32, value: EffectValue, set: Option<[f32; 4]>) -> bool {
        let at = self.0.iter().position(|kept| kept.is_some_and(|kept| kept.emitter == emitter && kept.value == value));
        let Some(set) = set else {
            if let Some(at) = at {
                self.0[at] = None;
            }
            return true;
        };
        let Some(at) = at.or_else(|| self.0.iter().position(Option::is_none)) else { return false };
        self.0[at] = Some(EffectSetting { emitter, value, set });
        true
    }

    pub fn iter(&self) -> impl Iterator<Item = &EffectSetting> {
        self.0.iter().flatten()
    }
}

impl Serialize for EffectValues {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}

impl<'de> Deserialize<'de> for EffectValues {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let settings = Vec::<EffectSetting>::deserialize(deserializer)?;
        let mut values = Self::default();
        for setting in settings.into_iter().take(MAX_EFFECT_VALUES) {
            values.set(setting.emitter, setting.value, Some(setting.set));
        }
        Ok(values)
    }
}

/// How a Particle System drawn as Distortion bends the picture behind each
/// particle, as much as the particle is opaque there: its colour's alpha
/// over its life and its picture's (see `distortion`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ParticleDistortion {
    pub shape: crate::distortion::DistortionShape,
    /// How far each moves the picture, as a share of its own size.
    pub strength: f32,
    /// How far colours split apart as it bends them.
    pub split: f32,
    /// How wide a Ring's band, or a Ripple's waves, are, as a share of its
    /// radius.
    pub width: f32,
}

impl Default for ParticleDistortion {
    fn default() -> Self {
        Self { shape: crate::distortion::DistortionShape::Disk, strength: 0.15, split: 0.5, width: 0.3 }
    }
}

impl ParticleDistortion {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// The project's particle graphs as the renderer calls them: each by its
/// asset, its number in the particle shaders' code, and whether it has an
/// Update, which only simulated particles run. A resource of the world,
/// kept by whoever compiles the project's shaders; a graph not listed is
/// not run.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParticleGraphs(pub std::collections::HashMap<voxear_assets::AssetGuid, ParticleGraphInfo>);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParticleGraphInfo {
    pub number: u32,
    pub update: bool,
    /// Whether it has a Spawn, which says where each particle starts and
    /// how fast; only simulated particles run it, as an Update.
    pub spawn: bool,
    /// The pictures its picture properties name, in their order, which a
    /// system using it hands it.
    pub pictures: [Option<voxear_assets::AssetGuid>; 3],
    /// Its first properties that are not pictures, at most
    /// [`PARTICLE_GRAPH_VALUES`], in its order, which each system using it
    /// may set for itself.
    pub values: Vec<ParticleGraphValue>,
}

/// How many of a particle graph's properties each system sets for itself.
pub const PARTICLE_GRAPH_VALUES: usize = 8;

/// One of a particle graph's properties that its systems set: its number
/// in the graph, its name and kind, its default, a colour in linear light,
/// and the range a slider shows, if it has one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParticleGraphValue {
    pub property: u32,
    pub name: String,
    pub kind: GraphValueKind,
    pub default: [f32; 4],
    pub range: Option<[f32; 2]>,
}

/// What a particle graph's property holds, as a system sets it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GraphValueKind {
    #[default]
    Number,
    Vector2,
    Vector3,
    Vector4,
    /// A colour, picked as it looks, without alpha or with it.
    Color,
    ColorAlpha,
}

impl GraphValueKind {
    /// How many numbers it has.
    pub fn width(self) -> usize {
        match self {
            Self::Number => 1,
            Self::Vector2 => 2,
            Self::Vector3 | Self::Color => 3,
            Self::Vector4 | Self::ColorAlpha => 4,
        }
    }

    pub fn is_color(self) -> bool {
        matches!(self, Self::Color | Self::ColorAlpha)
    }
}

/// What a Particle System sets one of its particle graph's properties to:
/// the property by its number in the graph, and the value, a colour in
/// linear light.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphValue {
    pub property: u32,
    pub set: [f32; 4],
}

/// What a Particle System sets of its particle graph's properties, at most
/// [`PARTICLE_GRAPH_VALUES`], kept in place so a system copies as a plain
/// value; written as a list.
#[derive(Clone, Copy, Debug, Default)]
pub struct GraphValues([Option<GraphValue>; PARTICLE_GRAPH_VALUES]);

/// The same values, in whatever places they are kept.
impl PartialEq for GraphValues {
    fn eq(&self, other: &Self) -> bool {
        let same = |value: &GraphValue| other.get(value.property) == Some(value.set);
        self.iter().count() == other.iter().count() && self.iter().all(same)
    }
}

impl GraphValues {
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }

    /// What it sets property `property` to, if it sets it.
    pub fn get(&self, property: u32) -> Option<[f32; 4]> {
        self.iter().find(|value| value.property == property).map(|value| value.set)
    }

    /// Sets property `property` to `set`, or with none, back to the
    /// graph's own. False when it already sets as many as it can.
    pub fn set(&mut self, property: u32, set: Option<[f32; 4]>) -> bool {
        let at = self.0.iter().position(|kept| kept.is_some_and(|kept| kept.property == property));
        let Some(set) = set else {
            if let Some(at) = at {
                self.0[at] = None;
            }
            return true;
        };
        let Some(at) = at.or_else(|| self.0.iter().position(Option::is_none)) else { return false };
        self.0[at] = Some(GraphValue { property, set });
        true
    }

    pub fn iter(&self) -> impl Iterator<Item = &GraphValue> {
        self.0.iter().flatten()
    }

    /// The values a graph is handed: each of `graph`'s as this sets it, or its own.
    pub fn handed(&self, graph: &ParticleGraphInfo) -> [[f32; 4]; PARTICLE_GRAPH_VALUES] {
        let mut handed = [[0.0; 4]; PARTICLE_GRAPH_VALUES];
        for (slot, value) in handed.iter_mut().zip(&graph.values) {
            *slot = self.get(value.property).unwrap_or(value.default);
        }
        handed
    }
}

impl Serialize for GraphValues {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}

impl<'de> Deserialize<'de> for GraphValues {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let values = Vec::<GraphValue>::deserialize(deserializer)?;
        let mut kept = Self::default();
        for value in values.into_iter().take(PARTICLE_GRAPH_VALUES) {
            kept.set(value.property, Some(value.set));
        }
        Ok(kept)
    }
}

/// The values `system`'s particle graph is handed, as it sets them or the
/// graph has them; nothing for one without a graph the world knows.
pub(crate) fn graph_values_of(world: &World, system: &ParticleSystem) -> [[f32; 4]; PARTICLE_GRAPH_VALUES] {
    let graphs = world.resource::<ParticleGraphs>();
    let found = system.graph.and_then(|guid| graphs.and_then(|graphs| graphs.0.get(&guid)));
    found.map_or([[0.0; 4]; PARTICLE_GRAPH_VALUES], |graph| system.graph_values.handed(graph))
}

/// The particle graph `graph` names in `graphs`, and the textures of the
/// pictures it reads, as the engine has loaded them (`ParticlePictures`):
/// its number, 0 for none, and each picture's texture, `NO_TEXTURE` for
/// one it has none for or not loaded yet.
pub(crate) fn graph_of(world: &World, graph: Option<voxear_assets::AssetGuid>) -> (u32, [u32; 3]) {
    let graphs = world.resource::<ParticleGraphs>();
    let Some(found) = graph.and_then(|guid| graphs.and_then(|graphs| graphs.0.get(&guid))) else {
        return (0, [crate::gpu::NO_TEXTURE; 3]);
    };
    let loaded = world.resource::<crate::effects::ParticlePictures>();
    let texture = |picture: Option<voxear_assets::AssetGuid>| {
        picture.and_then(|guid| loaded.and_then(|loaded| loaded.0.get(&guid))).map_or(crate::gpu::NO_TEXTURE, |id| id.0)
    };
    (found.number, found.pictures.map(texture))
}

/// How long a tail is and how wide a trail is, to begin with.
const TRAIL_TIME: f32 = 0.5;
const TRAIL_WIDTH: f32 = 0.5;

fn is_trail_time(value: &f32) -> bool {
    *value == TRAIL_TIME
}

fn is_trail_width(value: &f32) -> bool {
    *value == TRAIL_WIDTH
}

/// How far a system's light reaches, to begin with.
const LIGHT_RANGE: f32 = 8.0;

fn is_light_range(value: &f32) -> bool {
    *value == LIGHT_RANGE
}

fn is_one_tile(tiles: &[u32; 2]) -> bool {
    *tiles == [1, 1]
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_true(value: &bool) -> bool {
    *value
}

/// The bounce and friction a system starts with.
const BOUNCE: f32 = 0.4;
const FRICTION: f32 = 0.2;

fn is_bounce(value: &f32) -> bool {
    *value == BOUNCE
}

fn is_friction(value: &f32) -> bool {
    *value == FRICTION
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

fn is_one(value: &f32) -> bool {
    *value == 1.0
}

impl Component for ParticleSystem {}

impl Default for ParticleSystem {
    fn default() -> Self {
        Self {
            duration: 5.0,
            looping: true,
            rate: 10.0,
            burst: 0,
            emit_room: 0,
            lifetime: [2.0, 3.0],
            speed: [1.0, 2.0],
            size: [0.2, 0.3],
            size_end: 1.0,
            color: [1.0, 1.0, 1.0, 1.0],
            color_end: [1.0, 1.0, 1.0, 0.0],
            intensity: 1.0,
            shape: EmitShape::Cone,
            radius: 0.1,
            angle: 20.0,
            box_size: [1.0, 1.0, 1.0],
            gravity: 0.0,
            drag: 0.0,
            spin: 0.0,
            blend: ParticleBlend::Alpha,
            lit: true,
            softness: 0.3,
            seed: 0,
            size_curve: Curve::default(),
            opacity_curve: Curve::default(),
            speed_curve: Curve::default(),
            color_gradient: Gradient::default(),
            space: ParticleSpace::Local,
            wind: 0.0,
            turbulence: 0.0,
            turbulence_size: 1.0,
            collision: ParticleCollision::Off,
            bounce: BOUNCE,
            hit_events: false,
            hit_decal: None,
            sheltered: false,
            upright: false,
            fog_volume: false,
            friction: FRICTION,
            life_lost: 0.0,
            forces: 0.0,
            texture: ParticleTexture::default(),
            tiles: [1, 1],
            animate: false,
            motion_vectors: false,
            motion_map: ParticleTexture::default(),
            motion_strength: 1.0,
            stretch: 0.0,
            delay: 0.0,
            light_map: ParticleTexture::default(),
            six_way: true,
            emission: 0.0,
            emission_ramp: Gradient::default(),
            light: 0.0,
            light_range: LIGHT_RANGE,
            trails: ParticleTrails::Off,
            trail_time: TRAIL_TIME,
            trail_width: TRAIL_WIDTH,
            ribbon_picture: RibbonPicture::Off,
            mesh: None,
            cast_shadows: true,
            shadow_density: 0.0,
            any_order: false,
            mesh_lod_bias: 1.0,
            effect: None,
            graph: None,
            graph_values: GraphValues::default(),
            distortion: ParticleDistortion::default(),
            sub_emitter: SubEmitter::default(),
            shown: ShownValues::default(),
            values: EffectValues::default(),
            off_screen: OffScreen::Auto,
            lod_distance: 0.0,
            max_distance: 0.0,
            fed: 0,
        }
    }
}

impl ParticleSystem {
    /// How many particles it has alive at most: its burst, and enough slots
    /// for its steady stream to come round once the longest lived has died.
    pub fn slots(&self) -> u32 {
        let stream = (self.rate.max(0.0) * self.lifetime[0].max(self.lifetime[1]).max(0.0)).ceil() as u32;
        (self.burst + stream).min(MAX_PARTICLES)
    }

    /// What makes it a simulated system, its particles kept on the GPU and
    /// stepped each frame, rather than worked out from their age alone:
    /// each setting that needs it, by the name the editor shows; none for a
    /// system that is not.
    pub fn simulated_for(&self) -> Vec<&'static str> {
        let needs = [
            (self.space == ParticleSpace::World, "Space"),
            (self.wind > 0.0, "Wind"),
            (self.turbulence > 0.0, "Turbulence"),
            (self.collision != ParticleCollision::Off, "Collision"),
            (self.forces > 0.0, "Forces"),
            (self.trails != ParticleTrails::Off, "Trails"),
            (self.graph.is_some(), "Graph"),
            (self.sub_emitter.sends() || self.fed > 0, "Sub Emitter"),
            (self.emit_room > 0, "Emit Room"),
        ];
        needs
            .into_iter()
            .filter(|(needs, _)| *needs)
            .map(|(_, name)| name)
            .collect()
    }

    pub fn is_simulated(&self) -> bool {
        !self.simulated_for().is_empty()
    }

    /// What needs it simulated, as `graphs` has its particle graph: one
    /// without an Update draws its particles without keeping them. With
    /// nothing known of its graph, the graph counts.
    pub fn simulated_by(&self, graphs: Option<&ParticleGraphs>) -> Vec<&'static str> {
        let mut needs = self.simulated_for();
        let known = self.graph.and_then(|guid| graphs.map(|graphs| graphs.0.get(&guid)));
        if let Some(found) = known
            && !found.is_some_and(|graph| graph.update || graph.spawn)
        {
            needs.retain(|&need| need != "Graph");
        }
        needs
    }

    pub fn is_simulated_with(&self, graphs: Option<&ParticleGraphs>) -> bool {
        !self.simulated_by(graphs).is_empty()
    }

    /// How far from its Obj its particles may be, in metres, at most: as
    /// far as its shape reaches, plus as far as the fastest can go in the
    /// longest life, falling or rising as gravity has them and stirred as
    /// wind and turbulence may, plus the largest's size. What decides
    /// whether a view sees it; a World system's particles left behind its
    /// Obj are not counted, so only a Local one is told unseen by it.
    pub fn reach(&self) -> f32 {
        let longest = self.lifetime[0].max(self.lifetime[1]).max(0.0);
        let shape = match self.shape {
            EmitShape::Point => 0.0,
            EmitShape::Sphere | EmitShape::Cone => self.radius.abs(),
            EmitShape::Box => Vec3::from(self.box_size).abs().length() * 0.5,
        };
        let flown = self.speed[0].abs().max(self.speed[1].abs()) * longest;
        let fallen = 0.5 * self.gravity.abs() * 9.81 * longest * longest;
        let stirred = (self.wind + self.turbulence).max(0.0) * 2.0 * longest;
        let size = self.size[0].max(self.size[1]).max(self.size_end).max(0.0);
        (shape + flown + fallen + stirred + size).min(1.0e5)
    }

    /// How much of its stream it sends out at `distance` metres from the
    /// camera: all of it within its LOD Distance, thinning to a quarter at
    /// four times as far and no less, the square of how much nearer it
    /// would be.
    pub fn lod_share(&self, distance: f32) -> f32 {
        if self.lod_distance <= 0.0 || distance <= self.lod_distance {
            return 1.0;
        }
        (self.lod_distance / distance).sqrt().clamp(0.5, 1.0).powi(2)
    }

    /// Whether it stops still while unseen: as set, or with Auto, a looping
    /// system, so what plays once plays out where no one looks.
    pub fn sleeps_off_screen(&self) -> bool {
        match self.off_screen {
            OffScreen::Auto => self.looping,
            OffScreen::Sleep => true,
            OffScreen::Keep => false,
        }
    }

    /// How many particles a simulated system has room for: its stream as
    /// long as the longest lived lives, and each burst still out, one for
    /// every round that starts in that time.
    pub fn capacity(&self) -> u32 {
        if self.fed > 0 {
            return self.fed.saturating_add(self.emit_room).min(MAX_SIMULATED_PARTICLES);
        }
        let longest = self.lifetime[0].max(self.lifetime[1]).max(0.01);
        let stream = (self.rate.max(0.0) * longest).ceil() as u64;
        let rounds = if self.looping { (longest / self.duration.max(0.01)).ceil().max(1.0) as u64 } else { 1 };
        let own = u64::from(self.burst) * rounds + stream + u64::from(self.emit_room);
        own.min(u64::from(MAX_SIMULATED_PARTICLES)) as u32
    }

    /// How many particles' room in the pool a simulated system takes: its
    /// particles', and their tails' points after them.
    pub fn room(&self) -> u32 {
        let tails = if self.trails == ParticleTrails::Particles { TRAIL_ROOM } else { 0 };
        self.capacity().saturating_mul(1 + tails)
    }

    /// How wide its widest particle ever is, in metres.
    /// Whether its particles cast the sun's shadows: drawn as meshes with
    /// Cast Shadows, or drawn flat with a Shadow Density, as anything but
    /// Distortion or its particles' tails.
    pub fn casts_shadows(&self) -> bool {
        match self.mesh {
            Some(_) => self.cast_shadows,
            None => self.shadow_density > 0.0 && self.blend != ParticleBlend::Distortion,
        }
    }

    /// Whether its particles are blended in any order: Any Order on, for
    /// flat Alpha particles.
    pub fn blends_in_any_order(&self) -> bool {
        self.any_order && self.blend == ParticleBlend::Alpha && self.mesh.is_none()
    }

    pub fn largest(&self) -> f32 {
        let grown = match self.size_curve.keys() {
            [] => self.size_end.max(1.0),
            keys => keys.iter().map(|key| key[1]).fold(0.0, f32::max),
        };
        self.size[0].max(self.size[1]).max(0.0) * grown
    }

    /// How long between the points a tail keeps, in seconds.
    pub(crate) fn trail_interval(&self) -> f32 {
        self.trail_time.max(0.01) / (TRAIL_POINTS - 1) as f32
    }
}

/// Where a simulated system's particles are in the pool this frame (see
/// `particle_sim`): its first, how many it has room for, and the place of
/// its oldest, which is drawn first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Placed {
    pub first: u32,
    pub capacity: u32,
    pub oldest: u32,
}

/// This frame's simulated systems that have particles out, by their Objs
/// and which of their effect's emitters they are.
pub(crate) type PlacedSystems = std::collections::HashMap<(Entity, u32), Placed>;

/// The texture a system draws with as the shaders find it; `None` for the
/// Dot, or for a picture not loaded yet, which draws as the Dot.
pub(crate) type FindTexture<'a> = &'a dyn Fn(ParticleTexture) -> Option<u32>;

/// What finds what a system is drawn with: any texture, the two maps of a
/// built-in texture lit from six sides (the Puff and the flipbooks), and a
/// mesh, none for a model not loaded or a flipbook not baked yet.
#[derive(Clone, Copy)]
pub(crate) struct Looks<'a> {
    pub find: FindTexture<'a>,
    pub six_way: &'a dyn Fn(crate::effects::BuiltinTexture) -> Option<[u32; 2]>,
    pub mesh: &'a dyn Fn(ParticleMesh) -> Option<MeshDraw>,
    /// The motion vectors of a system playing its pictures with them.
    pub motion: &'a dyn Fn(&ParticleSystem) -> Option<u32>,
    /// How many pixels a metre spans a metre from the camera, for picking
    /// a mesh's LOD.
    pub pixels_per_metre: f32,
}

/// How one of a frame's systems is drawn: how many particles it has room
/// for, the trails they leave, and for one whose particles are meshes, the
/// mesh's first index and how many it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drawn {
    pub count: u32,
    pub trails: ParticleTrails,
    pub mesh: Option<(u32, u32)>,
    /// Drawn at half size and laid over the scene: soft particles that are
    /// large on screen, which cover many pixels many times over and show no
    /// less for it.
    pub half: bool,
    /// Drawn as Distortion: into the frame's distortion image, not the
    /// scene (see `record_distortion`).
    pub distorts: bool,
    /// Its particles drawn the farthest first, in the order a pass sorts
    /// them into before they are drawn (see [`sorts`]).
    pub sorted: bool,
    /// Put into the fog volume rather than drawn, where there is one (see
    /// [`ParticleSystem::fog_volume`]).
    pub fog: bool,
    /// Marked where it moves fast across the screen, for TAA (see
    /// [`record_motion`]).
    pub hinted: bool,
    /// Casting the sun's shadows.
    pub shadows: bool,
    /// Blended in any order, into targets of their own laid over the scene
    /// (see [`ParticleSystem::any_order`]); never sorted nor halved.
    pub any_order: bool,
}

/// The most particles a system has for them to be sorted, and the most
/// systems a view sorts: the order list holds as many of each.
pub const MOST_SORTED: u32 = 2048;
pub const SORTED_SYSTEMS: u32 = 32;

/// Whether a system's flat particles are drawn the farthest first: only where
/// blending needs it, as Alpha particles cover what is drawn before them and
/// added light does not. Meshes hide one another by depth, a ribbon is drawn
/// whole, and a system of more than [`MOST_SORTED`] stays in the order its
/// particles were sent out.
pub fn sorts(drawn: &Drawn, additive: bool) -> bool {
    let flat = drawn.mesh.is_none() && drawn.trails != ParticleTrails::Ribbon && !drawn.distorts;
    flat && !additive && !drawn.any_order && (2..=MOST_SORTED).contains(&drawn.count)
}

/// Whether soft particles large on screen are drawn at half size: a
/// resource of the world, for comparing the two; without one, they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParticleHalfSize(pub bool);

/// Whether the systems whose blending needs it have their particles sorted
/// (see [`sorts`]): a resource of the world, for comparing; without one,
/// they do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParticleSorting(pub bool);

/// Every Alpha system's flat particles blended in any order, or none, in
/// place of each system's own Any Order: a resource of the world, for
/// comparing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParticleAnyOrder(pub bool);

/// Whether TAA is told where flat particles move fast across the screen,
/// so it keeps less of its history there and they leave no smear behind
/// (see [`record_motion`]): a resource of the world, for comparing;
/// without one, it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParticleMotionHints(pub bool);

/// How large a soft particle looks before its system is drawn at half size:
/// its width against how far its system is from the camera.
const HALF_SIZE_FROM: f32 = 0.06;

/// When a Particle System started, and stopped, in the renderer's time: set
/// by the engine as it plays and stops it. Without one, it has been going
/// since time began.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticlePlayback {
    pub started: f32,
    pub stopped: Option<f32>,
}

impl Component for ParticlePlayback {}

/// The time particles run by, in seconds, when it is not the renderer's
/// own: a resource of the world, kept by whoever plays them, so particles
/// can be paused, slowed or stepped while everything else carries on. A
/// Particle System's playback is in this time. Without it, the time the
/// frame is rendered at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleTime(pub f32);

fn is_no_room(room: &u32) -> bool {
    *room == 0
}

/// The most particles sent out at a place in a frame, among every system
/// (`emit`); those past it are not.
pub const MAX_PLACED: usize = 4096;

/// Particles to send out at a place from a playing system, as scripts ask
/// (see [`ParticleEmits`]): which system and which of its effect's
/// emitters, how many, where in the world, and the speed they take on
/// besides their own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleEmit {
    pub entity: Entity,
    pub emitter: u32,
    pub count: u32,
    pub position: Vec3,
    pub velocity: Vec3,
}

/// This frame's particles sent out at a place, and which frame's they are:
/// the simulation sends them out once, as it next steps.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParticleEmits {
    pub frame: u64,
    pub list: Vec<ParticleEmit>,
}

/// The Objs of a particle effect open on its own to be worked on, an
/// emitter each, in the effect's order: their sub-emitters feed one another
/// by their places here as the effect's emitters do once it is played.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParticleEffectOpen(pub Vec<Entity>);

impl ParticleEffectOpen {
    /// Where `entity` is among the effect's emitters, if it is one.
    pub fn place(&self, entity: Entity) -> Option<u32> {
        self.0.iter().position(|&emitter| emitter == entity).map(|at| at as u32)
    }
}

/// The systems `own`, the Particle System on `entity`, plays, as
/// [`emitters`](crate::effects::emitters) gives them; and for an emitter of
/// an effect open on its own, itself, fed by its fellows' sub-emitters as
/// that effect's would be.
pub fn played_by(world: &World, entity: Entity, own: &ParticleSystem) -> Vec<ParticleSystem> {
    let effects = world.resource::<ParticleEffects>();
    let mut played: Vec<ParticleSystem> = crate::effects::emitters(effects, own).collect();
    let open = world.resource::<ParticleEffectOpen>();
    if let (None, Some(open)) = (own.effect, open)
        && let Some(at) = open.place(entity)
    {
        let fellows: Vec<ParticleSystem> =
            open.0.iter().map(|&fellow| world.get::<ParticleSystem>(fellow).map_or_else(ParticleSystem::default, |s| *s)).collect();
        played[0].fed = crate::effects::fed_rooms(&fellows)[at as usize];
    }
    played
}

/// Whether any of `world`'s Particle Systems, or their effects' emitters,
/// draw with one of the built-in six-way flipbooks.
pub(crate) fn uses_flipbooks(world: &World) -> bool {
    let effects = world.resource::<ParticleEffects>();
    let flipbook = |system: ParticleSystem| match system.texture {
        ParticleTexture::Builtin(builtin) => crate::effects::BuiltinTexture::FLIPBOOKS.contains(&builtin),
        ParticleTexture::Asset(_) => false,
    };
    let mut query = world.query_ref::<&ParticleSystem>();
    query.iter().any(|system| crate::effects::emitters(effects, system).any(flipbook))
}

/// The time particles run by this frame, rendered at `time`.
pub(crate) fn time_of(world: &World, time: f32) -> f32 {
    world.resource::<ParticleTime>().map_or(time, |particles| particles.0)
}

/// The spray over a Stream's rapids, as `gather` lists it: its system, the
/// Stream's body, how many points the Stream has and how many drops.
pub type RapidsSpray = (u32, u32, u32, u32);

/// The most Streams with rapids that throw up spray in a frame, the nearest
/// the camera.
const SPRAYING_STREAMS: usize = 4;

/// This frame's Particle Systems, the farthest from `camera` first, so the
/// nearer draw over them, and how many particles each draws, a simulated
/// one from where `placed` has its particles, or not at all with none out;
/// then, listed
/// after them, the sea's spray and how many drops it has, when the first
/// Ocean has any; then the spray over the rapids of the Streams of water
/// nearest the camera among `bodies`.
pub(crate) fn gather(
    world: &World,
    (camera, planes, sees): (Vec3, &[[f32; 4]; 6], &dyn Fn(Entity) -> bool),
    time: f32,
    bodies: &crate::water::WaterBodies,
    (placed, textures): (&PlacedSystems, Looks<'_>),
) -> (Vec<GpuParticleSystem>, Vec<Drawn>, Option<u32>, Vec<RapidsSpray>) {
    let query =
        world.query_ref::<(Entity, &ParticleSystem, &Transform, Option<&WorldTransform>, Option<&ParticlePlayback>)>();
    let graphs = world.resource::<ParticleGraphs>();
    let halving = world.resource::<ParticleHalfSize>().is_none_or(|halving| halving.0);
    let mut systems: Vec<(f32, GpuParticleSystem, Drawn)> = Vec::new();
    for (entity, own, transform, at, playback) in query.without::<Destroying>() {
        // Only the systems of the dimension the view sees.
        if !sees(entity) {
            continue;
        }
        let model = at.map_or_else(|| transform.matrix(), |w| w.0);
        let distance = model.w_axis.truncate().distance_squared(camera);
        // Its effect's emitters, each a system of its own in the order the effect lists them, or itself.
        for (emitter, system) in (0..).zip(played_by(world, entity, own)) {
            let system = &system;
            // Not drawn where the view cannot see it, nor past its Max Distance. A World system's particles may be
            // left anywhere its Obj has been, so only its distance counts.
            let (reach, at) = (system.reach(), model.w_axis.truncate());
            let seen = system.space == ParticleSpace::World
                || planes.iter().all(|p| Vec3::new(p[0], p[1], p[2]).dot(at) + p[3] >= -reach);
            if !seen || (system.max_distance > 0.0 && distance.sqrt() > system.max_distance + reach) {
                continue;
            }
            let drawn = textured(gpu(system, model, time, playback.copied()), system, textures);
            let mut drawn = GpuParticleSystem { seed: seed_of(own, system, emitter), ..drawn };
            // Its particle graph, by its number; and kept or worked out where drawn, as the graph's Update says.
            (drawn.graph, drawn.graph_pictures) = graph_of(world, system.graph);
            drawn.graph_values = graph_values_of(world, system);
            let simulated = system.is_simulated_with(graphs);
            drawn.flags = if simulated { drawn.flags | SIMULATED } else { drawn.flags & !SIMULATED };
            // Drawn as meshes: nothing until its model is loaded.
            let mesh = system.mesh.map(|mesh| (textures.mesh)(mesh));
            if let Some(mesh) = mesh {
                let Some(mesh) = mesh else { continue };
                (drawn.mesh, drawn.mesh_material, drawn.flags) = (mesh.mesh, mesh.material, drawn.flags | MESH);
            }
            // The coarsest LOD of it that strays no more than a pixel or so, as far off as it is.
            let wide = system.largest();
            let pixels = textures.pixels_per_metre;
            let mesh = mesh.flatten().map(|mesh| mesh.lod(wide, distance.sqrt(), pixels, system.mesh_lod_bias));
            // Soft, flat and large on screen: at half size. Distortion is drawn flat, into an image of its own.
            let distorts = system.blend == ParticleBlend::Distortion && mesh.is_none();
            let shadows = system.casts_shadows() && (system.mesh.is_none() || mesh.is_some());
            let flat = mesh.is_none() && system.trails == ParticleTrails::Off && system.softness > 0.0;
            let any_order = system.blends_in_any_order();
            let large = system.largest() > HALF_SIZE_FROM * distance.sqrt().max(1.0);
            let half = halving && flat && !distorts && !any_order && large;
            let fog = system.fog_volume && system.blend == ParticleBlend::Alpha && flat;
            if !simulated {
                if system.slots() > 0 {
                    let how = Drawn {
                        count: system.slots(),
                        trails: ParticleTrails::Off,
                        mesh,
                        half,
                        distorts,
                        sorted: false,
                        fog,
                        hinted: false,
                        shadows,
                        any_order,
                    };
                    systems.push((distance, drawn, how));
                }
                continue;
            }
            let Some(at) = placed.get(&(entity, emitter)) else { continue };
            let drawn = GpuParticleSystem { pool_first: at.first, capacity: at.capacity, head: at.oldest, ..drawn };
            let how = Drawn {
                count: at.capacity,
                trails: system.trails,
                mesh,
                half,
                distorts,
                sorted: false,
                fog,
                hinted: false,
                shadows,
                any_order,
            };
            systems.push((distance, drawn, how));
        }
    }
    // The splash where falling water of a world of blocks lands: mist hanging over its foot, and spray thrown up.
    for foot in crate::blocks::fall_feet(world, camera) {
        let distance = foot.at.distance_squared(camera);
        for system in [fall_mist(&foot), fall_spray(&foot)] {
            // Worked out from their age alone: they have no particles kept for them.
            debug_assert!(!system.is_simulated(), "a fall's splash is not simulated");
            let half = halving && system.largest() > HALF_SIZE_FROM * distance.sqrt().max(1.0);
            let how = Drawn {
                count: system.slots(),
                trails: ParticleTrails::Off,
                mesh: None,
                half,
                distorts: false,
                sorted: false,
                fog: false,
                hinted: false,
                shadows: false,
                any_order: false,
            };
            let drawn = gpu(&system, Mat4::from_translation(foot.at), time, None);
            systems.push((distance, GpuParticleSystem { flags: drawn.flags & !SIMULATED, ..drawn }, how));
        }
    }
    // The farthest first; one Obj's emitters stay in their effect's order.
    systems.sort_by(|a, b| b.0.total_cmp(&a.0));
    let over = systems.len().saturating_sub(MAX_PARTICLE_SYSTEMS - 1 - SPRAYING_STREAMS);
    systems.drain(..over);
    let (mut gpus, mut counts): (Vec<GpuParticleSystem>, Vec<Drawn>) =
        systems.into_iter().map(|(_, gpu, drawn)| (gpu, drawn)).unzip();
    // Every Alpha system in any order, or none, for comparing.
    if let Some(ParticleAnyOrder(all)) = world.resource::<ParticleAnyOrder>().copied() {
        for (gpu, drawn) in gpus.iter().zip(&mut counts) {
            let alpha = gpu.flags & ADDITIVE == 0 && drawn.mesh.is_none() && !drawn.distorts;
            drawn.any_order = all && alpha;
            drawn.half &= !drawn.any_order;
        }
    }
    // Those whose blending needs it sorted, the nearest first while the order list has room.
    let sorting = world.resource::<ParticleSorting>().is_none_or(|sorting| sorting.0);
    let mut room = 0..if sorting { SORTED_SYSTEMS } else { 0 };
    for (gpu, drawn) in gpus.iter_mut().zip(&mut counts).rev() {
        if !sorts(drawn, gpu.flags & ADDITIVE != 0) {
            continue;
        }
        let Some(at) = room.next() else { break };
        (drawn.sorted, gpu.sort_first, gpu.flags) = (true, at * MOST_SORTED, gpu.flags | SORTED);
    }
    // Those flat ones TAA is told the motion of, where they are drawn over the scene rather than into the fog.
    let hints = world.resource::<ParticleMotionHints>().is_none_or(|hints| hints.0);
    for drawn in counts.iter_mut() {
        drawn.hinted = hints && drawn.mesh.is_none() && !drawn.distorts && !drawn.fog;
    }
    let sea = crate::ocean::seas(world).into_iter().next().map(|sea| (sea.ocean.spray, sea.position.y));
    let spray = sea.filter(|(amount, _)| *amount > 0.0).map(|(amount, level)| {
        let drops = sea_spray(amount);
        gpus.push(gpu(&drops, Mat4::from_translation(Vec3::new(0.0, level, 0.0)), time, None));
        drops.slots()
    });
    // The Streams are listed after the Pools, the nearest first.
    let mut rapids = Vec::new();
    let streams = (bodies.pools..).zip(&bodies.bodies[bodies.pools as usize..]).take(bodies.streams.len());
    for (body, stream) in streams.filter(|(_, stream)| stream.liquid == crate::water_bodies::Liquid::Water as u32) {
        let (first, count) = (stream.shape as usize, stream.size[0] as usize);
        let points = &bodies.points[first..first + count];
        // How many square metres of white water it has, about.
        let white: f32 = points.windows(2).map(|pair| {
            let run = Vec3::from(pair[1].position).distance(Vec3::from(pair[0].position));
            pair[0].foam * pair[0].foam * pair[0].width * run
        }).sum();
        if white < 1.0 || rapids.len() == SPRAYING_STREAMS {
            continue;
        }
        let drops = rapids_spray(white);
        rapids.push((gpus.len() as u32, body, count as u32, drops.slots()));
        gpus.push(gpu(&drops, Mat4::IDENTITY, time, None));
    }
    (gpus, counts, spray, rapids)
}

/// How much a fall `high` metres tall throws up, against one six metres tall.
fn fall_force(high: f32) -> f32 {
    (high / 6.0).sqrt().clamp(0.5, 1.8)
}

/// The mist over the foot of a fall of blocks' water: soft puffs rising off
/// where it lands, spreading and thinning as they go, lit as the day is;
/// more of them the wider the foot and the taller the fall. Not carried by
/// the wind, which would need them kept and stepped each frame.
fn fall_mist(foot: &crate::blocks::FallFoot) -> ParticleSystem {
    let force = fall_force(foot.high);
    let wide = foot.size[0] * foot.size[1];
    ParticleSystem {
        rate: (40.0 * wide.sqrt() * force).min(400.0),
        lifetime: [1.4, 2.8],
        speed: [0.3, 1.1 * force],
        size: [0.45, 0.9],
        size_end: 2.6,
        color: [1.0, 1.0, 1.0, 0.13],
        color_end: [1.0, 1.0, 1.0, 0.0],
        shape: EmitShape::Box,
        box_size: [foot.size[0] + 0.6, 0.3, foot.size[1] + 0.6],
        gravity: -0.03,
        drag: 0.9,
        lit: true,
        softness: 0.6,
        seed: 0xFA11_0001,
        ..ParticleSystem::default()
    }
}

/// The spray thrown up from the foot of a fall of blocks' water: fine drops
/// flung up and outwards from where it lands and falling back, each too
/// small to show as a puff; more and further the taller the fall.
fn fall_spray(foot: &crate::blocks::FallFoot) -> ParticleSystem {
    let force = fall_force(foot.high);
    let wide = foot.size[0] * foot.size[1];
    ParticleSystem {
        rate: (220.0 * wide.sqrt() * force).min(3000.0),
        lifetime: [0.35, 0.9],
        speed: [1.4 * force, 4.2 * force],
        size: [0.05, 0.11],
        size_end: 1.6,
        color: [1.0, 1.0, 1.0, 0.75],
        color_end: [1.0, 1.0, 1.0, 0.0],
        shape: EmitShape::Cone,
        radius: 0.5 * foot.size[0].max(foot.size[1]),
        angle: 55.0,
        gravity: 1.0,
        drag: 0.6,
        lit: true,
        softness: 0.05,
        seed: 0xFA11_0002,
        ..ParticleSystem::default()
    }
}

/// The spray over `white` square metres of a Stream's white water: many
/// fine drops thrown up a metre or so and falling back, each too small to
/// show as a puff.
fn rapids_spray(white: f32) -> ParticleSystem {
    ParticleSystem {
        rate: (white * 60.0).min(9000.0),
        lifetime: [0.35, 0.8],
        speed: [1.2, 3.2],
        size: [0.02, 0.06],
        size_end: 1.5,
        color: [1.0, 1.0, 1.0, 0.6],
        color_end: [1.0, 1.0, 1.0, 0.0],
        gravity: 1.0,
        drag: 0.7,
        softness: 0.05,
        seed: 0x5712EA,
        ..ParticleSystem::default()
    }
}

/// The sea's spray as a system, as much as an Ocean's Spray says: puffs of
/// fine drops thrown up a few metres, spreading into mist as they fall back,
/// lit, fading.
fn sea_spray(amount: f32) -> ParticleSystem {
    ParticleSystem {
        rate: 600.0 * amount,
        lifetime: [0.8, 1.6],
        speed: [1.5, 4.0],
        size: [0.15, 0.4],
        size_end: 3.0,
        color: [1.0, 1.0, 1.0, 0.4],
        color_end: [1.0, 1.0, 1.0, 0.0],
        gravity: 1.0,
        drag: 0.8,
        softness: 0.1,
        seed: 0x5EA,
        ..ParticleSystem::default()
    }
}

/// The particles a frame draws, after the fog (see `post_passes`): how many
/// each Particle System draws, how many drops the sea's spray has, the
/// spray over Streams' rapids, and what they draw into and read.
#[derive(Clone)]
pub struct Draw {
    /// The simulated particles' step, recorded before they are drawn: only
    /// in the main view.
    pub step: Option<Step>,
    pub counts: Vec<Drawn>,
    pub spray: Option<u32>,
    pub rapids: Vec<RapidsSpray>,
    pub targets: Targets,
}

/// A frame's step of the simulated particles, as the main view records it
/// (see `particle_sim`): how many workgroups step them, the counters they
/// add to and where those are copied out, and where the pass finds its
/// systems, the chunks it steps, what it reads of the frame and its counters.
#[derive(Clone, Copy)]
pub struct Step {
    pub groups: u32,
    pub counters: vk::Buffer,
    pub counted: vk::Buffer,
    pub counted_id: BufferId,
    pub systems: u64,
    pub chunks: u64,
    pub frame: u64,
    pub counters_address: u64,
    /// Where strikes are written, and for a frame with any system that
    /// reports them, where they are copied out for the CPU: the step's
    /// own, the copy, and the copy as the frame's graph knows it.
    pub hits_address: u64,
    pub hits: Option<(vk::Buffer, vk::Buffer, BufferId)>,
    /// How many workgroups the rays' pass runs for the particles that meet
    /// the scene by rays, 0 for none; and the pipeline that traces them,
    /// by the GPU's rays or in software, as the view traces its scene,
    /// none where it traces none this frame.
    pub rays: u32,
    pub rays_pipeline: Option<vk::Pipeline>,
    /// How many workgroups the pass that sends out what sub-emitters ask
    /// for runs, 0 for none.
    pub spawns: u32,
}

/// What the particles' pass draws into and reads.
#[derive(Clone)]
pub struct Targets {
    pub hdr: ImageId,
    /// How far each pixel moved since last frame, which particles drawn as
    /// meshes add their own motion to, for anti-aliasing and motion blur.
    pub velocity: ImageId,
    /// The scene's depth, which the particles test themselves against and
    /// fade before.
    pub depth: ImageId,
    /// What lighting reads besides: the shadow atlas, the GI's probes and
    /// the atmosphere's tables.
    pub sampled: Vec<ImageId>,
    pub clusters: BufferId,
    /// The pool of simulated particles, when any are drawn.
    pub pool: Option<BufferId>,
    /// The order list the sorted systems' particles are sorted into, when
    /// any are (see [`sorts`]).
    pub order: Option<BufferId>,
    /// Every mesh's indices, for the systems whose particles are meshes.
    pub index_buffer: vk::Buffer,
    pub extent: vk::Extent2D,
}

/// Records the Particle Systems, each drawn as `counts` says of its
/// particles, in the order they are listed: first those whose particles are
/// meshes, in a pass of their own that draws them into the depth as well, so
/// they hide one another and what is drawn after fades before them; then the
/// rest, a quad a particle with its tail or their ribbon under it, those
/// that are large on screen at half size (see [`Drawn::half`]); then the
/// sea's spray, listed after them, with as many drops as `spray` says. Each
/// is fogged as far off as it is, through the volumetric fog's integrated
/// volume when there is one.
pub(crate) fn record(
    fg: &mut FrameGraph<'_>,
    (gpu, bindless): (&voxear_rhi::Gpu, &mut voxear_rhi::Bindless),
    (pipelines, push): (Pipelines, Push),
    draw: Draw,
    fog_volume: Option<ImageId>,
) -> anyhow::Result<()> {
    let Draw { step, counts, spray, rapids, targets } = draw;
    let Targets { hdr, velocity, depth, sampled, clusters, pool, order, index_buffer, extent } = targets;
    let depth_texture = fg.texture(depth);
    if let (Some(step), Some(pool)) = (step, pool) {
        let stepping = (pipelines.particle_sim, Push { textures: [depth_texture.0, 0, 0, 0], ..push });
        record_step(fg, stepping, pipelines.particle_spawn, step, (pool, depth));
    }
    // The sorted systems' particles, the farthest first, a workgroup a system.
    if let Some(order) = order {
        let sorted: Vec<(u32, u32)> =
            (0..).zip(&counts).filter(|(_, drawn)| drawn.sorted).map(|(at, drawn)| (at, drawn.count)).collect();
        let mut buffers = vec![(order, BufferAccess::ComputeWrite)];
        buffers.extend(pool.map(|pool| (pool, BufferAccess::ShaderRead)));
        fg.add_pass("Particle sorting", &[], &buffers, move |ctx| {
            bind(ctx, pipelines.particle_sort, vk::PipelineBindPoint::COMPUTE, &push);
            for &(system, count) in &sorted {
                ctx.bindless.push(ctx.gpu, ctx.cmd, &Push { source: system, level: count, ..push });
                unsafe { ctx.gpu.device.cmd_dispatch(ctx.cmd, 1, 1, 1) };
            }
        });
    }
    let volume = fog_volume.map_or(crate::gpu::NO_TEXTURE, |volume| fg.texture(volume).0);
    let read: Vec<_> = sampled.iter().chain(&fog_volume).map(|&image| (image, ImageAccess::Sampled)).collect();
    let buffers: Vec<_> =
        [Some(clusters), pool, order].into_iter().flatten().map(|b| (b, BufferAccess::ShaderRead)).collect();
    let meshes: Vec<(u32, Drawn)> = (0..).zip(counts.iter().copied()).filter(|(_, drawn)| drawn.mesh.is_some()).collect();
    // Those drawn as Distortion go into the frame's distortion image, after (`record_distortion`).
    if !meshes.is_empty() {
        let drawn = ImageAccess::ColorAttachment;
        let mut images = vec![(hdr, drawn), (velocity, drawn), (depth, ImageAccess::DepthAttachment)];
        images.extend(&read);
        let push = Push { textures: [crate::gpu::NO_TEXTURE, volume, 0, 0], ..push };
        fg.add_pass("Particle meshes", &images, &buffers, move |ctx| {
            let layout = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;
            let color = [attachment(ctx.view(hdr), layout, None), attachment(ctx.view(velocity), layout, None)];
            let target = attachment(ctx.view(depth), vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL, None);
            begin_rendering(ctx, extent, &color, Some(&target));
            bind(ctx, pipelines.particle_meshes, vk::PipelineBindPoint::GRAPHICS, &push);
            unsafe { ctx.gpu.device.cmd_bind_index_buffer(ctx.cmd, index_buffer, 0, vk::IndexType::UINT32) };
            for &(system, drawn) in &meshes {
                let Some((first_index, index_count)) = drawn.mesh else { continue };
                ctx.bindless.push(ctx.gpu, ctx.cmd, &Push { source: system, ..push });
                unsafe { ctx.gpu.device.cmd_draw_indexed(ctx.cmd, index_count, drawn.count, first_index, 0, 0) };
            }
            unsafe { ctx.gpu.device.cmd_end_rendering(ctx.cmd) };
        });
    }
    // The flat ones in three goes. Those big enough on screen are drawn at half size and laid over the scene;
    // the systems further off than any of them are drawn before that, so the big ones cover them, and the rest
    // after, over them.
    // Those put into the fog volume are not drawn, where there is one (`record_fog`).
    let fogged = |drawn: &Drawn| drawn.fog && fog_volume.is_some();
    let (any_order, listed): (Vec<(u32, Drawn)>, Vec<(u32, Drawn)>) = (0..)
        .zip(counts.iter().copied())
        .filter(|(_, drawn)| !drawn.distorts && !fogged(drawn))
        .partition(|(_, drawn)| drawn.any_order);
    let (behind, rest) = listed.split_at(listed.iter().position(|(_, drawn)| drawn.half).unwrap_or(0));
    let halved: Vec<(u32, Drawn)> = rest.iter().filter(|(_, drawn)| drawn.half).copied().collect();
    let front: Vec<(u32, Drawn)> = rest.iter().filter(|(_, drawn)| !drawn.half).copied().collect();
    let mut images = vec![(hdr, ImageAccess::ColorAttachment), (depth, ImageAccess::Sampled)];
    images.extend(&read);
    let push = Push { textures: [depth_texture.0, volume, 0, 0], ..push };
    if !behind.is_empty() {
        let behind = behind.to_vec();
        fg.add_pass("Particles (far)", &images, &buffers, move |ctx| {
            let color = [attachment(ctx.view(hdr), vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL, None)];
            begin_rendering(ctx, extent, &color, None);
            draw_flat(ctx, Flat::of(pipelines), &push, &behind);
            unsafe { ctx.gpu.device.cmd_end_rendering(ctx.cmd) };
        });
    }
    if !halved.is_empty() {
        let half = vk::Extent2D { width: extent.width.div_ceil(2), height: extent.height.div_ceil(2) };
        let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED;
        let desc = voxear_rhi::ImageDesc::new(half.width, half.height, crate::pipelines::HDR_FORMAT, usage);
        let target = fg.create_image(gpu, bindless, "particles at half size", desc)?;
        let mut images = vec![(target, ImageAccess::ColorAttachment), (depth, ImageAccess::Sampled)];
        images.extend(&read);
        // Each of its pixels tests itself against the scene's depth two pixels on for each of its own.
        let halving = Push { textures: [depth_texture.0, volume, 2, 0], ..push };
        fg.add_pass("Particles (half size)", &images, &buffers, move |ctx| {
            let nothing = vk::ClearValue { color: vk::ClearColorValue { float32: [0.0; 4] } };
            let color = [attachment(ctx.view(target), vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL, Some(nothing))];
            begin_rendering(ctx, half, &color, None);
            draw_flat(ctx, Flat::of(pipelines), &halving, &halved);
            unsafe { ctx.gpu.device.cmd_end_rendering(ctx.cmd) };
        });
        let laid = [(hdr, ImageAccess::ColorAttachment), (target, ImageAccess::Sampled), (depth, ImageAccess::Sampled)];
        let textures = [depth_texture.0, 0, 0, 0];
        let lay = Push { texture: fg.texture(target).0, textures, size: [half.width, half.height], ..push };
        fg.add_pass("Particles (half size) over the scene", &laid, &[], move |ctx| {
            crate::post_passes::draw(ctx, pipelines.particle_composite, &lay, hdr, true);
        });
    }
    if !any_order.is_empty() {
        record_any_order(fg, (gpu, bindless), (pipelines, push), (&any_order, &images, &buffers), (hdr, extent))?;
    }
    fg.add_pass("Particles", &images, &buffers, move |ctx| {
        let color = [attachment(ctx.view(hdr), vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL, None)];
        begin_rendering(ctx, extent, &color, None);
        draw_flat(ctx, Flat::of(pipelines), &push, &front);
        if let Some(drops) = spray {
            bind(ctx, pipelines.sea_spray, vk::PipelineBindPoint::GRAPHICS, &push);
            ctx.bindless.push(ctx.gpu, ctx.cmd, &Push { source: counts.len() as u32, ..push });
            unsafe { ctx.gpu.device.cmd_draw(ctx.cmd, drops * 6, 1, 0, 0) };
        }
        if !rapids.is_empty() {
            bind(ctx, pipelines.stream_spray, vk::PipelineBindPoint::GRAPHICS, &push);
        }
        for &(system, body, points, drops) in &rapids {
            ctx.bindless.push(ctx.gpu, ctx.cmd, &Push { source: system, list: body, level: points, ..push });
            unsafe { ctx.gpu.device.cmd_draw(ctx.cmd, drops * 6, 1, 0, 0) };
        }
        unsafe { ctx.gpu.device.cmd_end_rendering(ctx.cmd) };
    });
    Ok(())
}

impl Draw {
    /// Whether any of its systems is drawn as Distortion.
    pub(crate) fn distorts(&self) -> bool {
        self.counts.iter().any(|drawn| drawn.distorts)
    }
}

/// Records the systems drawn as Distortion into `image`, the frame's
/// distortion image, after the rest are drawn and stepped: each particle
/// adds how far it moves the picture and splits its colours, nothing where
/// the scene stands in front of it.
pub(crate) fn record_distortion(fg: &mut FrameGraph<'_>, (pipelines, push): (Pipelines, Push), draw: &Draw, image: ImageId) {
    let Targets { depth, sampled, clusters, pool, extent, .. } = draw.targets.clone();
    let systems: Vec<(u32, u32)> =
        (0..).zip(draw.counts.iter()).filter(|(_, drawn)| drawn.distorts).map(|(at, drawn)| (at, drawn.count)).collect();
    let mut images = vec![(image, ImageAccess::ColorAttachment), (depth, ImageAccess::Sampled)];
    images.extend(sampled.iter().map(|&image| (image, ImageAccess::Sampled)));
    let buffers: Vec<_> = [Some(clusters), pool].into_iter().flatten().map(|b| (b, BufferAccess::ShaderRead)).collect();
    // Tested against the scene's depth, as the rest are (`push.textures.x`), at full size.
    let push = Push { textures: [fg.texture(depth).0, crate::gpu::NO_TEXTURE, 1, 0], ..push };
    fg.add_pass("Particles (distortion)", &images, &buffers, move |ctx| {
        let color = [attachment(ctx.view(image), vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL, None)];
        begin_rendering(ctx, extent, &color, None);
        bind(ctx, pipelines.particle_distortion, vk::PipelineBindPoint::GRAPHICS, &push);
        for &(system, count) in &systems {
            ctx.bindless.push(ctx.gpu, ctx.cmd, &Push { source: system, ..push });
            unsafe { ctx.gpu.device.cmd_draw(ctx.cmd, count * 6, 1, 0, 0) };
        }
        unsafe { ctx.gpu.device.cmd_end_rendering(ctx.cmd) };
    });
}

/// The froxels' words the fog particles are added into: four a froxel of
/// the fog volume's 128×72×64 (`shaders/particles.slang`'s `fogMain`).
pub const FOG_WORDS: u64 = 128 * 72 * 64 * 4;

/// Records the systems whose particles go into the fog volume (see
/// [`ParticleSystem::fog_volume`]), before the fog volume is worked out:
/// `fog` emptied, then each particle added into the froxels round it, a
/// workgroup a particle. Reads the pool as last frame's step left it: this
/// frame's step comes after the fog. Whether there were any.
pub(crate) fn record_fog(
    fg: &mut FrameGraph<'_>,
    (pipelines, push): (Pipelines, Push),
    counts: &[Drawn],
    (fog, fog_handle, pool): (BufferId, vk::Buffer, Option<BufferId>),
) -> bool {
    let fogged: Vec<(u32, u32)> =
        (0..).zip(counts).filter(|(_, drawn)| drawn.fog).map(|(at, drawn)| (at, drawn.count)).collect();
    if fogged.is_empty() {
        return false;
    }
    let mut buffers = vec![(fog, BufferAccess::ComputeWrite)];
    buffers.extend(pool.map(|pool| (pool, BufferAccess::ShaderRead)));
    fg.add_pass("Particles into the fog", &[], &buffers, move |ctx| {
        use vk::{AccessFlags2 as A, PipelineStageFlags2 as S};
        unsafe { ctx.gpu.device.cmd_fill_buffer(ctx.cmd, fog_handle, 0, FOG_WORDS * 4, 0) };
        let barrier = [vk::MemoryBarrier2::default()
            .src_stage_mask(S::ALL_TRANSFER)
            .src_access_mask(A::TRANSFER_WRITE)
            .dst_stage_mask(S::COMPUTE_SHADER)
            .dst_access_mask(A::SHADER_STORAGE_READ | A::SHADER_STORAGE_WRITE)];
        unsafe { ctx.gpu.device.cmd_pipeline_barrier2(ctx.cmd, &vk::DependencyInfo::default().memory_barriers(&barrier)) };
        bind(ctx, pipelines.particle_fog, vk::PipelineBindPoint::COMPUTE, &push);
        for &(system, count) in &fogged {
            ctx.bindless.push(ctx.gpu, ctx.cmd, &Push { source: system, ..push });
            unsafe { ctx.gpu.device.cmd_dispatch(ctx.cmd, count, 1, 1) };
        }
    });
    true
}

/// A system that casts the sun's shadows: its place among the frame's, its
/// mesh's LOD as its first index and how many, if drawn as one, and how
/// many particles it has room for.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Caster {
    system: u32,
    mesh: Option<(u32, u32)>,
    count: u32,
}

/// The systems among `counts` that cast the sun's shadows, those drawn as
/// meshes first.
pub(crate) fn shadow_casters(counts: &[Drawn]) -> Vec<Caster> {
    let mut casters: Vec<Caster> = (0..)
        .zip(counts)
        .filter(|(_, drawn)| drawn.shadows)
        .map(|(system, drawn)| Caster { system, mesh: drawn.mesh, count: drawn.count })
        .collect();
    casters.sort_by_key(|caster| caster.mesh.is_none());
    casters
}

/// Draws `casters`' particles into the cascade or virtual shadow page
/// `push` names: those drawn as meshes with their shadow pipeline and the
/// meshes' indices, then those drawn flat, dithered by how much each covers.
pub(crate) fn draw_shadows(
    ctx: &crate::graph::PassContext,
    (pipelines, index_buffer): (Pipelines, vk::Buffer),
    casters: &[Caster],
    push: &Push,
) {
    let (meshes, flat): (Vec<&Caster>, Vec<&Caster>) = casters.iter().partition(|caster| caster.mesh.is_some());
    if !meshes.is_empty() {
        bind(ctx, pipelines.particle_mesh_shadow, vk::PipelineBindPoint::GRAPHICS, push);
        unsafe { ctx.gpu.device.cmd_bind_index_buffer(ctx.cmd, index_buffer, 0, vk::IndexType::UINT32) };
    }
    for caster in meshes {
        let (first_index, index_count) = caster.mesh.unwrap_or_default();
        ctx.bindless.push(ctx.gpu, ctx.cmd, &Push { source: caster.system, ..*push });
        unsafe { ctx.gpu.device.cmd_draw_indexed(ctx.cmd, index_count, caster.count, first_index, 0, 0) };
    }
    if !flat.is_empty() {
        bind(ctx, pipelines.particle_shadow, vk::PipelineBindPoint::GRAPHICS, push);
    }
    for caster in flat {
        ctx.bindless.push(ctx.gpu, ctx.cmd, &Push { source: caster.system, ..*push });
        unsafe { ctx.gpu.device.cmd_draw(ctx.cmd, caster.count * 6, 1, 0, 0) };
    }
}

/// **Shadows (particles)**: the particles that cast, meshes and flat, into
/// each of the sun's cascades.
pub(crate) fn record_shadows(
    fg: &mut FrameGraph<'_>,
    (pipelines, push): (Pipelines, Push),
    (counts, pool): (&[Drawn], Option<BufferId>),
    (atlas, cascade_size): (ImageId, u32),
    index_buffer: vk::Buffer,
) {
    let casters = shadow_casters(counts);
    if casters.is_empty() {
        return;
    }
    let reads: Vec<_> = pool.map(|pool| (pool, BufferAccess::ShaderRead)).into_iter().collect();
    fg.add_pass("Shadows (particles)", &[(atlas, ImageAccess::DepthAttachment)], &reads, move |ctx| {
        let size = cascade_size * 2;
        let depth = attachment(ctx.view(atlas), vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL, None);
        begin_rendering(ctx, vk::Extent2D { width: size, height: size }, &[], Some(&depth));
        for cascade in 0..crate::shadows::CASCADES as u32 {
            let offset =
                vk::Offset2D { x: (cascade % 2 * cascade_size) as i32, y: (cascade / 2 * cascade_size) as i32 };
            crate::passes::set_viewport(ctx, offset, vk::Extent2D { width: cascade_size, height: cascade_size });
            let cascade_push = Push { list: crate::gpu::LIST_SHADOW + cascade, level: 0, ..push };
            draw_shadows(ctx, (pipelines, index_buffer), &casters, &cascade_push);
        }
        unsafe { ctx.gpu.device.cmd_end_rendering(ctx.cmd) };
    });
}

/// Where the particles that cast the sun's shadows may be, as spheres
/// `[x, y, z, radius]` round their Objs out to as far as their particles
/// reach: the virtual shadow maps draw them over copies of the pages they
/// stand in, as they do whatever moves.
pub fn shadow_spheres(world: &World) -> Vec<[f32; 4]> {
    let query = world.query_ref::<(Entity, &ParticleSystem, &Transform, Option<&WorldTransform>)>();
    let mut spheres = Vec::new();
    for (entity, own, transform, at) in query.without::<Destroying>() {
        let model = at.map_or_else(|| transform.matrix(), |w| w.0);
        let centre = model.w_axis.truncate();
        for system in played_by(world, entity, own) {
            if system.casts_shadows() {
                spheres.push([centre.x, centre.y, centre.z, system.reach() + system.largest()]);
            }
        }
    }
    spheres
}

/// How many pixels each way a tile of the particles' motion covers for
/// TAA, and how many tiles its list holds: a 4K picture's.
pub const MOTION_TILE: u32 = 16;
pub const MOTION_TILES: u64 = (3840 / MOTION_TILE * (2160 / MOTION_TILE)) as u64;

/// Records where flat particles move fast across the screen this frame,
/// for TAA, once the step has moved them: `motion` emptied, then a thread
/// a particle marks the tiles of [`MOTION_TILE`] pixels it crossed since
/// last frame, as much as it moved, the most of any (`particles.slang`'s
/// `motionMain`). TAA keeps that much less of its history in them, so a
/// spark leaves no smear of where it was. Whether there were any.
pub(crate) fn record_motion(
    fg: &mut FrameGraph<'_>,
    (pipelines, push): (Pipelines, Push),
    draw: &Draw,
    (motion, handle): (BufferId, vk::Buffer),
) -> bool {
    let hinted: Vec<(u32, u32)> =
        (0..).zip(&draw.counts).filter(|(_, drawn)| drawn.hinted).map(|(at, drawn)| (at, drawn.count)).collect();
    if hinted.is_empty() {
        return false;
    }
    let mut buffers = vec![(motion, BufferAccess::ComputeWrite)];
    buffers.extend(draw.targets.pool.map(|pool| (pool, BufferAccess::ShaderRead)));
    fg.add_pass("Particle motion", &[], &buffers, move |ctx| {
        use vk::{AccessFlags2 as A, PipelineStageFlags2 as S};
        unsafe { ctx.gpu.device.cmd_fill_buffer(ctx.cmd, handle, 0, MOTION_TILES * 4, 0) };
        let barrier = [vk::MemoryBarrier2::default()
            .src_stage_mask(S::ALL_TRANSFER)
            .src_access_mask(A::TRANSFER_WRITE)
            .dst_stage_mask(S::COMPUTE_SHADER)
            .dst_access_mask(A::SHADER_STORAGE_READ | A::SHADER_STORAGE_WRITE)];
        let info = vk::DependencyInfo::default().memory_barriers(&barrier);
        unsafe { ctx.gpu.device.cmd_pipeline_barrier2(ctx.cmd, &info) };
        bind(ctx, pipelines.particle_motion, vk::PipelineBindPoint::COMPUTE, &push);
        for &(system, count) in &hinted {
            ctx.bindless.push(ctx.gpu, ctx.cmd, &Push { source: system, max_draws: count, ..push });
            unsafe { ctx.gpu.device.cmd_dispatch(ctx.cmd, count.div_ceil(64), 1, 1) };
        }
    });
    true
}

/// Draws the flat particles of `systems`, each its place among the frame's and how it is drawn: its tail or
/// their ribbon, then a quad a particle. Those drawn as meshes have a pass of their own.
/// The formats of the targets particles blended in any order are drawn
/// into: their weighted colours and alphas added up, wide enough not to
/// overflow; and how much light gets through them.
pub(crate) const ANY_ORDER_FORMATS: [vk::Format; 2] = [vk::Format::R32G32B32A32_SFLOAT, vk::Format::R16_SFLOAT];

/// **Particles (any order)**: `systems`, Alpha particles blended in any
/// order, into a sum of their weighted colours and what light gets through
/// them, then laid over the scene by how much they cover (see
/// `shaders/particles.slang`'s `particleAnyOrderFragment`).
fn record_any_order(
    fg: &mut FrameGraph<'_>,
    (gpu, bindless): (&voxear_rhi::Gpu, &mut voxear_rhi::Bindless),
    (pipelines, push): (Pipelines, Push),
    (systems, images, buffers): (&[(u32, Drawn)], &[(ImageId, ImageAccess)], &[(BufferId, BufferAccess)]),
    (hdr, extent): (ImageId, vk::Extent2D),
) -> anyhow::Result<()> {
    let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED;
    let [sum_format, through_format] = ANY_ORDER_FORMATS;
    let desc = |format| voxear_rhi::ImageDesc::new(extent.width, extent.height, format, usage);
    let sum = fg.create_image(gpu, bindless, "particles in any order", desc(sum_format))?;
    let through = fg.create_image(gpu, bindless, "light through particles in any order", desc(through_format))?;
    let mut drawn = vec![(sum, ImageAccess::ColorAttachment), (through, ImageAccess::ColorAttachment)];
    drawn.extend(images.iter().filter(|(image, _)| *image != hdr));
    let systems = systems.to_vec();
    fg.add_pass("Particles (any order)", &drawn, buffers, move |ctx| {
        let layout = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;
        let clear = |value: f32| vk::ClearValue { color: vk::ClearColorValue { float32: [value; 4] } };
        let sum_attachment = attachment(ctx.view(sum), layout, Some(clear(0.0)));
        let color = [sum_attachment, attachment(ctx.view(through), layout, Some(clear(1.0)))];
        begin_rendering(ctx, extent, &color, None);
        let flat = Flat {
            quads: pipelines.particles_any_order,
            trails: pipelines.particle_trails_any_order,
            ribbon: pipelines.particle_ribbon_any_order,
        };
        draw_flat(ctx, flat, &push, &systems);
        unsafe { ctx.gpu.device.cmd_end_rendering(ctx.cmd) };
    });
    let laid = [(hdr, ImageAccess::ColorAttachment), (sum, ImageAccess::Sampled), (through, ImageAccess::Sampled)];
    let lay = Push { texture: fg.texture(sum).0, textures: [0, fg.texture(through).0, 0, 0], ..push };
    fg.add_pass("Particles (any order) over the scene", &laid, &[], move |ctx| {
        crate::post_passes::draw(ctx, pipelines.particle_any_order_composite, &lay, hdr, true);
    });
    Ok(())
}

/// The pipelines flat particles are drawn with: a quad a particle, their
/// tails, and a system's ribbon.
#[derive(Clone, Copy)]
struct Flat {
    quads: vk::Pipeline,
    trails: vk::Pipeline,
    ribbon: vk::Pipeline,
}

impl Flat {
    fn of(pipelines: Pipelines) -> Self {
        Self { quads: pipelines.particles, trails: pipelines.particle_trails, ribbon: pipelines.particle_ribbon }
    }
}

fn draw_flat(ctx: &crate::graph::PassContext, pipelines: Flat, push: &Push, systems: &[(u32, Drawn)]) {
    // Each system with the pipeline for what it draws, bound again only when it changes.
    let mut bound = vk::Pipeline::null();
    let mut draw = |pipeline: vk::Pipeline, system: u32, vertices: u32| {
        if std::mem::replace(&mut bound, pipeline) != pipeline {
            bind(ctx, pipeline, vk::PipelineBindPoint::GRAPHICS, push);
        }
        ctx.bindless.push(ctx.gpu, ctx.cmd, &Push { source: system, ..*push });
        unsafe { ctx.gpu.device.cmd_draw(ctx.cmd, vertices, 1, 0, 0) };
    };
    for &(system, drawn) in systems {
        match drawn.trails {
            ParticleTrails::Off => {}
            ParticleTrails::Particles => draw(pipelines.trails, system, drawn.count * TRAIL_POINTS * 6),
            // The ribbon in place of the particles it joins.
            ParticleTrails::Ribbon => {
                draw(pipelines.ribbon, system, drawn.count * 6);
                continue;
            }
        }
        if drawn.mesh.is_none() {
            draw(pipelines.quads, system, drawn.count * 6);
        }
    }
}

/// Records the simulated particles' step: every chunk of the pool with
/// particles out, stepped by `shaders/particle_sim.slang` against the view's
/// `depth`, and how many are alive counted and copied out for the CPU.
fn record_step(
    fg: &mut FrameGraph<'_>,
    (pipeline, push): (vk::Pipeline, Push),
    spawn: vk::Pipeline,
    step: Step,
    (pool, depth): (BufferId, ImageId),
) {
    let mut written = vec![(pool, BufferAccess::ComputeWrite), (step.counted_id, BufferAccess::TransferWrite)];
    written.extend(step.hits.map(|(_, _, copied)| (copied, BufferAccess::TransferWrite)));
    fg.add_pass("Particle simulation", &[(depth, ImageAccess::Sampled)], &written, move |ctx| {
        use vk::{AccessFlags2 as A, PipelineStageFlags2 as S};
        // The counters start from nothing, are added to as the particles are stepped, and are copied out: each
        // after the one before.
        let after = |from: (S, A), to: (S, A)| {
            let barrier = [vk::MemoryBarrier2::default()
                .src_stage_mask(from.0)
                .src_access_mask(from.1)
                .dst_stage_mask(to.0)
                .dst_access_mask(to.1)];
            let dependency = vk::DependencyInfo::default().memory_barriers(&barrier);
            unsafe { ctx.gpu.device.cmd_pipeline_barrier2(ctx.cmd, &dependency) };
        };
        let stepping = (S::COMPUTE_SHADER, A::SHADER_STORAGE_READ | A::SHADER_STORAGE_WRITE);
        let size = crate::particle_sim::COUNTERS;
        unsafe { ctx.gpu.device.cmd_fill_buffer(ctx.cmd, step.counters, 0, size, 0) };
        after((S::ALL_TRANSFER, A::TRANSFER_WRITE), stepping);
        bind(ctx, pipeline, vk::PipelineBindPoint::COMPUTE, &push);
        unsafe { ctx.gpu.device.cmd_dispatch(ctx.cmd, step.groups, 1, 1) };
        // Those that meet the scene by rays, each from where the step found it to where it left it.
        if let (Some(rays), true) = (step.rays_pipeline, step.rays > 0) {
            after(stepping, stepping);
            bind(ctx, rays, vk::PipelineBindPoint::COMPUTE, &push);
            unsafe { ctx.gpu.device.cmd_dispatch(ctx.cmd, step.rays, 1, 1) };
        }
        // What the sub-emitters asked for, as the step and the rays found their particles born, dying or striking.
        if step.spawns > 0 {
            after(stepping, stepping);
            bind(ctx, spawn, vk::PipelineBindPoint::COMPUTE, &push);
            unsafe { ctx.gpu.device.cmd_dispatch(ctx.cmd, step.spawns, 1, 1) };
        }
        after(stepping, (S::ALL_TRANSFER, A::TRANSFER_READ));
        let region = vk::BufferCopy { src_offset: 0, dst_offset: 0, size };
        unsafe { ctx.gpu.device.cmd_copy_buffer(ctx.cmd, step.counters, step.counted, &[region]) };
        if let Some((hits, copy, _)) = step.hits {
            let size = u64::from(crate::particle_sim::MAX_HITS) * size_of::<crate::gpu::GpuParticleHit>() as u64;
            let region = vk::BufferCopy { src_offset: 0, dst_offset: 0, size };
            unsafe { ctx.gpu.device.cmd_copy_buffer(ctx.cmd, hits, copy, &[region]) };
        }
    });
    fg.sync_buffer(step.counted_id, BufferAccess::HostRead);
    if let Some((_, _, copied)) = step.hits {
        fg.sync_buffer(copied, BufferAccess::HostRead);
    }
}

/// The flags a system's GPU form carries, as `PARTICLES_*` in
/// `shaders/particles.slang`.
const LOOPING: u32 = 1;
const ADDITIVE: u32 = 2;
const LIT: u32 = 4;
const SIMULATED: u32 = 8;
const WORLD: u32 = 16;
const COLLIDE: u32 = 64;
/// Each particle plays through its texture's pictures over its life.
const ANIMATE: u32 = 128;
/// Lit from six sides by its texture and its light map.
const SIX_WAY: u32 = 256;
/// Each particle draws a tail along its way; or they are joined in one
/// ribbon, which reaches to its Obj while it is still sending them out.
const TRAILS: u32 = 512;
const RIBBON: u32 = 1024;
const RIBBON_FED: u32 = 2048;
/// Each particle is drawn as a mesh.
const MESH: u32 = 4096;
/// Its particles' strikes are written out for the CPU.
pub(crate) const HITS: u32 = 8192;
/// Its particles are not drawn under anything that stops rain.
const SHELTERED: u32 = 16384;
/// Its particles' pictures start upright.
const UPRIGHT: u32 = 32768;
/// Its particles bend the picture, drawn into the frame's distortion image.
const DISTORTS: u32 = 65536;
/// Its light map's alpha is a temperature, glowing through its Emission
/// ramp.
const HEAT: u32 = 131072;
/// Its particles are drawn in the order its place in the view's order list
/// says, the farthest first.
const SORTED: u32 = 262144;
/// Its particles meet the ground and the colliders round it (see
/// `particle_ground`), or the scene's triangles by rays.
pub(crate) const COLLIDE_GROUND: u32 = 1 << 19;
pub(crate) const COLLIDE_RAYS: u32 = 1 << 20;
/// Put into the fog volume, not drawn.
const FOG: u32 = 1 << 21;
/// Its texture laid along its ribbon: once along it, or once a piece.
const RIBBON_STRETCH: u32 = 1 << 22;
const RIBBON_TILE: u32 = 1 << 23;
/// Its room in the pool holds none of its own particles yet: only for the
/// pass that steps them.
pub(crate) const FRESH: u32 = 32;

pub(crate) fn gpu(
    system: &ParticleSystem,
    model: Mat4,
    time: f32,
    playback: Option<ParticlePlayback>,
) -> GpuParticleSystem {
    let playback = playback.unwrap_or(ParticlePlayback { started: 0.0, stopped: None });
    // Its own start is its Delay after its playback's.
    let started = playback.started + system.delay.max(0.0);
    let range = |r: [f32; 2]| [r[0].min(r[1]), r[0].max(r[1])];
    let flags = [
        (system.looping, LOOPING),
        (system.blend == ParticleBlend::Additive, ADDITIVE),
        (system.lit, LIT),
        (system.is_simulated(), SIMULATED),
        (system.space == ParticleSpace::World, WORLD),
        (system.collision == ParticleCollision::Depth, COLLIDE),
        (system.collision == ParticleCollision::Ground, COLLIDE_GROUND),
        (system.collision == ParticleCollision::Rays, COLLIDE_RAYS),
        (system.animate, ANIMATE),
        (system.mesh.is_some(), MESH),
        // Strikes are read back for scripts to hear of, or to leave decals.
        ((system.hit_events || system.hit_decal.is_some()) && system.collision != ParticleCollision::Off, HITS),
        (system.sheltered, SHELTERED),
        (system.upright, UPRIGHT),
        (system.fog_volume, FOG),
        (system.blend == ParticleBlend::Distortion, DISTORTS),
        (system.trails == ParticleTrails::Particles, TRAILS),
        (system.trails == ParticleTrails::Ribbon, RIBBON),
        (system.trails == ParticleTrails::Ribbon && system.ribbon_picture == RibbonPicture::Stretch, RIBBON_STRETCH),
        (system.trails == ParticleTrails::Ribbon && system.ribbon_picture == RibbonPicture::Tile, RIBBON_TILE),
        (system.trails == ParticleTrails::Ribbon && sending(system, time - started, playback.stopped.map(|s| s - started)), RIBBON_FED),
    ];
    let flags = flags
        .into_iter()
        .filter(|(on, _)| *on)
        .fold(0, |all, (_, flag)| all | flag);
    let lifetime = range(system.lifetime).map(|l| l.max(0.01));
    let interval = system.trail_interval();
    GpuParticleSystem {
        model: crate::gpu::cols(model),
        color: system.color,
        color_end: system.color_end,
        lifetime,
        speed: range(system.speed),
        size: range(system.size).map(|s| s.max(0.0)),
        size_end: system.size_end.max(0.0),
        gravity: system.gravity,
        drag: system.drag.max(0.0),
        rate: system.rate.max(0.0),
        duration: system.duration.max(0.01),
        time: time - started,
        shape: system.shape as u32,
        radius: system.radius.max(0.0),
        angle: system.angle.clamp(0.0, 180.0).to_radians(),
        spin: system.spin.to_radians(),
        box_size: system.box_size.map(|s| s.max(0.0)),
        softness: system.softness.max(0.0),
        burst: system.burst.min(MAX_PARTICLES),
        slots: system.slots(),
        seed: system.seed,
        flags,
        stopped: playback.stopped.map_or(f32::INFINITY, |stopped| stopped - started),
        intensity: system.intensity.max(0.0),
        wind: system.wind.max(0.0),
        turbulence: system.turbulence.max(0.0),
        size_curve: curve_keys(&system.size_curve),
        opacity_curve: curve_keys(&system.opacity_curve),
        speed_curve: curve_keys(&system.speed_curve),
        gradient: gradient_keys(&system.color_gradient),
        curve_counts: [
            system.size_curve.keys().len() as u32,
            system.opacity_curve.keys().len() as u32,
            system.speed_curve.keys().len() as u32,
            system.color_gradient.keys().len() as u32,
        ],
        to_local: crate::gpu::cols(model.inverse()),
        turbulence_size: system.turbulence_size.max(0.01),
        bounce: system.bounce.clamp(0.0, 1.0),
        friction: system.friction.clamp(0.0, 1.0),
        life_lost: system.life_lost.clamp(0.0, 1.0),
        forces: system.forces.max(0.0),
        texture: crate::gpu::NO_TEXTURE,
        light_map: crate::gpu::NO_TEXTURE,
        motion: crate::gpu::NO_TEXTURE,
        shadow_density: system.shadow_density.clamp(0.0, 1.0),
        tiles: [1, 1],
        stretch: system.stretch.max(0.0),
        trail_tick: (time.max(0.0) / interval) as u32,
        trail_part: (time.max(0.0) / interval).fract(),
        trail_width: system.trail_width.max(0.0),
        trail_interval: interval,
        distortion: [
            system.distortion.strength.clamp(-2.0, 2.0),
            system.distortion.split.clamp(0.0, 4.0),
            system.distortion.shape.index() as f32,
            system.distortion.width.clamp(0.01, 1.0),
        ],
        ..GpuParticleSystem::default()
    }
}

/// Whether `system` is still sending particles out `since` seconds after it
/// started, having `stopped` then if ever.
fn sending(system: &ParticleSystem, since: f32, stopped: Option<f32>) -> bool {
    let until = stopped.unwrap_or(f32::INFINITY).min(if system.looping { f32::INFINITY } else { system.duration });
    system.rate > 0.0 && since >= 0.0 && since < until
}

/// The seed emitter `emitter` of an effect draws its particles from, given
/// its own: each emitter's are different, though their seeds be the same.
pub(crate) fn emitter_seed(seed: u32, emitter: u32) -> u32 {
    seed.wrapping_add(emitter.wrapping_mul(0x9E37_79B9))
}

/// The seed emitter `emitter` of what `own` plays draws its particles from:
/// its own; or, playing an effect, the emitter's mixed with the seed of the
/// system that plays it, so two plays of one effect with different seeds
/// send out different particles, and two with the same seed the same.
pub(crate) fn seed_of(own: &ParticleSystem, system: &ParticleSystem, emitter: u32) -> u32 {
    let mixed = if own.effect.is_some() { system.seed ^ own.seed.wrapping_mul(0x85EB_CA6B) } else { system.seed };
    emitter_seed(mixed, emitter)
}

/// `drawn` with the texture `system` draws with, as `textures` finds it,
/// and its motion vectors.
pub(crate) fn textured(drawn: GpuParticleSystem, system: &ParticleSystem, textures: Looks<'_>) -> GpuParticleSystem {
    let drawn = pictured(drawn, system, textures);
    let motion = (drawn.texture != crate::gpu::NO_TEXTURE && system.animate && system.motion_vectors)
        .then(|| (textures.motion)(system))
        .flatten();
    match motion {
        Some(motion) => GpuParticleSystem { motion, motion_strength: system.motion_strength.clamp(0.0, 4.0), ..drawn },
        None => drawn,
    }
}

/// `drawn` with the texture `system` draws with, as `textures` finds it.
fn pictured(drawn: GpuParticleSystem, system: &ParticleSystem, textures: Looks<'_>) -> GpuParticleSystem {
    // A built-in texture knows how many pictures it holds; a project's picture is told.
    let tiles = match system.texture {
        ParticleTexture::Builtin(texture) => texture.tiles(),
        ParticleTexture::Asset(_) => system.tiles.map(|n| n.clamp(1, 64)),
    };
    // Lit from six sides: a built-in texture by its own maps, a project's picture by the light map it names.
    let maps = match (system.texture, system.light_map) {
        (ParticleTexture::Builtin(builtin), _) => (textures.six_way)(builtin),
        (texture, map @ ParticleTexture::Asset(_)) => (textures.find)(texture).zip((textures.find)(map)).map(<[u32; 2]>::from),
        _ => None,
    };
    let lit = system.lit && system.six_way;
    let hot = system.emission > 0.0;
    if let Some([texture, light_map]) = maps.filter(|_| lit || hot) {
        let flags = drawn.flags | if lit { SIX_WAY } else { 0 } | if hot { HEAT } else { 0 };
        let ramp = if system.emission_ramp.is_empty() { crate::six_way::fire_ramp() } else { system.emission_ramp };
        return GpuParticleSystem {
            texture,
            light_map,
            tiles,
            flags,
            heat: if hot { system.emission } else { 0.0 },
            heat_keys: ramp.keys().len() as u32,
            heat_ramp: gradient_keys(&ramp),
            ..drawn
        };
    }
    match (textures.find)(system.texture) {
        Some(texture) => GpuParticleSystem { texture, tiles, ..drawn },
        None => drawn,
    }
}

/// A curve's keys as the shaders read them, two to a row.
fn curve_keys(curve: &Curve) -> [[f32; 4]; 4] {
    let mut rows = [[0.0; 4]; 4];
    for (i, key) in curve.keys().iter().enumerate() {
        rows[i / 2][i % 2 * 2] = key[0];
        rows[i / 2][i % 2 * 2 + 1] = key[1];
    }
    rows
}

/// A gradient's keys as the shaders read them, a row each.
fn gradient_keys(gradient: &Gradient) -> [[f32; 4]; 8] {
    let mut rows = [[0.0; 4]; 8];
    for (row, key) in rows.iter_mut().zip(gradient.keys()) {
        *row = *key;
    }
    rows
}

/// The most lights Particle Systems cast in a frame, the nearest the camera.
pub const MAX_PARTICLE_LIGHTS: usize = 16;

/// How bright a system's light is `since` seconds after its emitter
/// started, from 0 to 1, having `stopped` then if ever: a stream's steady
/// while it sends particles out, with a flicker of its own (by `seed`), and
/// fading as its last die; a burst's full as it goes off and fading as fast
/// again, as a flash does.
fn light_now(system: &ParticleSystem, since: f32, stopped: f32, seed: u32) -> f32 {
    if since < 0.0 {
        return 0.0;
    }
    let duration = system.duration.max(0.01);
    let longest = system.lifetime[0].max(system.lifetime[1]).max(0.01);
    let until = stopped.min(if system.looping { f32::INFINITY } else { duration });
    let mut bright: f32 = 0.0;
    if system.rate > 0.0 {
        // Two slow wobbles and a quick one, never in step with another system's.
        let phase = seed as f32 * 0.37;
        let flicker = 0.8 + 0.1 * (since * 9.0 + phase).sin() + 0.07 * (since * 23.0 + phase * 1.7).sin() + 0.03 * (since * 51.0).sin();
        bright = flicker * (1.0 - ((since - until) / longest).clamp(0.0, 1.0));
    }
    if system.burst > 0 {
        let round = if system.looping { (since.min(until) / duration).floor() * duration } else { 0.0 };
        let gone = ((since - round) / longest).clamp(0.0, 1.0);
        bright = bright.max((1.0 - gone) * (1.0 - gone));
    }
    bright
}

/// The lights this frame's Particle Systems cast, the nearest `camera`
/// first and no more than [`MAX_PARTICLE_LIGHTS`]: a point light at each
/// emitter that has a Light, in its colour as it starts.
pub(crate) fn lights(
    world: &World,
    camera: Vec3,
    time: f32,
    sees: &dyn Fn(Entity) -> bool,
) -> Vec<crate::gpu::GpuLight> {
    use crate::gpu::{GpuLight, LIGHT_POINT, NO_SHADOW, NO_TEXTURE};
    let query =
        world.query_ref::<(Entity, &ParticleSystem, &Transform, Option<&WorldTransform>, Option<&ParticlePlayback>)>();
    let mut found: Vec<(f32, GpuLight)> = Vec::new();
    for (entity, own, transform, at, playback) in query.without::<Destroying>() {
        if !sees(entity) {
            continue;
        }
        let position = at.map_or(transform.position, |w| w.0.w_axis.truncate());
        let playback = playback.copied().unwrap_or(ParticlePlayback { started: 0.0, stopped: None });
        for (emitter, system) in (0u32..).zip(played_by(world, entity, own)) {
            let system = &system;
            if system.light <= 0.0 || system.light_range <= 0.0 {
                continue;
            }
            let started = playback.started + system.delay.max(0.0);
            let stopped = playback.stopped.map_or(f32::INFINITY, |stopped| stopped - started);
            let seed = seed_of(own, system, emitter) ^ entity.to_bits() as u32;
            let bright = light_now(system, time - started, stopped, seed);
            if bright <= 0.001 {
                continue;
            }
            let [r, g, b] = system.color_gradient.at(0.0).unwrap_or([system.color[0], system.color[1], system.color[2]]);
            let color = Vec3::new(r, g, b) * (system.light * bright);
            // Fire that glows by its temperature stands on where it is sent out from: its light is from its middle,
            // not a spot on the ground under it.
            let up = if system.emission > 0.0 { system.size[1].max(0.0) * 0.35 } else { 0.0 };
            let position = position + Vec3::Y * up;
            let light = GpuLight {
                position: position.to_array(),
                range: system.light_range,
                color: color.to_array(),
                kind: LIGHT_POINT,
                direction: [0.0, 0.0, 1.0],
                cos_outer: 0.0,
                right: [1.0, 0.0, 0.0],
                cos_inner: 0.0,
                size: [0.0; 2],
                cookie: NO_TEXTURE,
                profile: NO_TEXTURE,
                shadow: NO_SHADOW,
                shadow_near: 0.0,
                shadow_far: 0.0,
                shadow_radius: 0.0,
            };
            found.push((position.distance_squared(camera), light));
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().take(MAX_PARTICLE_LIGHTS).map(|(_, light)| light).collect()
}

/// Textures for tests that draw none.
#[cfg(test)]
const NO_TEXTURES: Looks<'static> =
    Looks { find: &|_| None, six_way: &|_| None, mesh: &|_| None, motion: &|_| None, pixels_per_metre: 600.0 };

#[cfg(test)]
mod tests {
    /// Planes that keep everything: what a view that sees all would have.
    const SEES_ALL: [[f32; 4]; 6] = [[0.0; 4]; 6];

    use super::*;

    #[test]
    fn only_flat_alpha_particles_few_enough_are_sorted() {
        let smoke = Drawn {
            count: 40,
            trails: ParticleTrails::Off,
            mesh: None,
            half: true,
            distorts: false,
            sorted: false,
            fog: false,
            hinted: false,
            shadows: false,
            any_order: false,
        };
        assert!(sorts(&smoke, false), "smoke, at half size or not");
        assert!(!sorts(&smoke, true), "added light comes out the same in any order");
        assert!(sorts(&Drawn { trails: ParticleTrails::Particles, ..smoke }, false), "with tails");
        assert!(!sorts(&Drawn { trails: ParticleTrails::Ribbon, ..smoke }, false), "a ribbon is one strip");
        assert!(!sorts(&Drawn { mesh: Some((0, 36)), ..smoke }, false), "meshes hide one another by depth");
        assert!(!sorts(&Drawn { distorts: true, ..smoke }, false));
        assert!(!sorts(&Drawn { count: 1, ..smoke }, false), "one has no order");
        assert!(!sorts(&Drawn { any_order: true, ..smoke }, false), "blended in any order, needing none");
        assert!(!sorts(&Drawn { count: MOST_SORTED + 1, ..smoke }, false), "more than a workgroup sorts");
    }

    #[test]
    fn a_fire_flickers_and_a_flash_fades_as_fast_as_its_particles_die() {
        let fire = ParticleSystem { rate: 30.0, lifetime: [1.0, 1.0], light: 5.0, ..ParticleSystem::default() };
        let seen: Vec<f32> = (0..40).map(|i| light_now(&fire, i as f32 * 0.05, f32::INFINITY, 3)).collect();
        assert!(seen.iter().all(|bright| (0.55..=1.05).contains(bright)), "always alight: {seen:?}");
        assert!(seen.iter().cloned().fold(0.0, f32::max) - seen.iter().cloned().fold(1.0, f32::min) > 0.1, "and flickering");
        assert!(light_now(&fire, 10.4, 10.0, 3) > 0.3 && light_now(&fire, 11.5, 10.0, 3) == 0.0, "out as its last die");
        let flash = ParticleSystem { rate: 0.0, burst: 3, looping: false, lifetime: [0.1, 0.2], light: 20.0, ..fire };
        assert_eq!((light_now(&flash, -0.1, f32::INFINITY, 0), light_now(&flash, 0.0, f32::INFINITY, 0)), (0.0, 1.0));
        assert!((light_now(&flash, 0.1, f32::INFINITY, 0) - 0.25).abs() < 1e-4, "half way, a quarter as bright");
        assert_eq!(light_now(&flash, 0.3, f32::INFINITY, 0), 0.0);
        // Only emitters with a Light cast one, at their Obj, in their colour, the nearest first.
        let mut world = World::new();
        world.spawn((fire, Transform::from_position(Vec3::new(0.0, 1.0, 9.0))));
        world.spawn((ParticleSystem { color: [1.0, 0.5, 0.0, 1.0], ..fire }, Transform::from_position(Vec3::new(0.0, 1.0, 2.0))));
        world.spawn((ParticleSystem::default(), Transform::default()));
        let cast = lights(&world, Vec3::ZERO, 5.0, &|_| true);
        assert_eq!(cast.len(), 2);
        assert_eq!((cast[0].position, cast[0].range), ([0.0, 1.0, 2.0], LIGHT_RANGE));
        assert!(cast[0].color[1] > 0.0 && cast[0].color[2] == 0.0 && cast[0].color[0] > cast[0].color[1], "{:?}", cast[0].color);
    }

    #[test]
    fn two_plays_of_an_effect_send_out_different_particles_unless_their_seeds_are_the_same() {
        let effect = Some(EffectRef::Builtin(crate::effects::Starter::Explosion));
        let play = |seed: u32| ParticleSystem { effect, seed, ..ParticleSystem::default() };
        let emitter = ParticleSystem { seed: 5, ..ParticleSystem::default() };
        assert_ne!(seed_of(&play(1), &emitter, 0), seed_of(&play(2), &emitter, 0));
        assert_eq!(seed_of(&play(3), &emitter, 2), seed_of(&play(3), &emitter, 2));
        assert_ne!(seed_of(&play(3), &emitter, 0), seed_of(&play(3), &emitter, 1), "each emitter its own");
        // A system with its own settings draws from its own seed, and an effect played with none from its emitters'.
        assert_eq!(seed_of(&emitter, &emitter, 0), emitter_seed(5, 0));
        assert_eq!(seed_of(&play(0), &emitter, 1), emitter_seed(5, 1));
    }

    #[test]
    fn a_system_reaches_as_far_as_its_particles_fly_thins_far_off_and_sleeps_unseen_if_it_loops() {
        let still = ParticleSystem {
            shape: EmitShape::Point,
            speed: [0.0, 0.0],
            gravity: 0.0,
            size: [0.1, 0.2],
            size_end: 0.0,
            ..ParticleSystem::default()
        };
        assert!((still.reach() - 0.2).abs() < 1e-6, "its largest particle only");
        let thrown = ParticleSystem { speed: [1.0, 3.0], lifetime: [1.0, 2.0], radius: 0.5, ..still };
        assert!((thrown.shape == EmitShape::Point) && (thrown.reach() - 6.2).abs() < 1e-4, "{}", thrown.reach());
        let falling = ParticleSystem { gravity: 1.0, lifetime: [2.0, 2.0], ..still };
        assert!((falling.reach() - (0.5 * 9.81 * 4.0 + 0.2)).abs() < 1e-3);
        // Thinned past its LOD Distance, to a quarter at four times as far, and no less.
        let far = ParticleSystem { lod_distance: 20.0, ..still };
        assert_eq!((far.lod_share(10.0), far.lod_share(20.0)), (1.0, 1.0));
        assert!((far.lod_share(40.0) - 0.5).abs() < 1e-6 && (far.lod_share(80.0) - 0.25).abs() < 1e-6);
        assert_eq!(far.lod_share(1000.0), 0.25);
        assert_eq!(still.lod_share(1000.0), 1.0, "none set");
        // Auto sleeps what loops and plays out what plays once.
        let once = ParticleSystem { looping: false, ..still };
        assert!(still.sleeps_off_screen() && !once.sleeps_off_screen());
        assert!(ParticleSystem { off_screen: OffScreen::Sleep, ..once }.sleeps_off_screen());
        assert!(!ParticleSystem { off_screen: OffScreen::Keep, ..still }.sleeps_off_screen());
        // Written only when set.
        let keeps = ParticleSystem { off_screen: OffScreen::Keep, max_distance: 50.0, ..still };
        let kept = toml::to_string(&keeps).unwrap();
        assert!(kept.contains("off_screen = \"Keep\"") && kept.contains("max_distance = 50.0"), "{kept}");
        assert!(!toml::to_string(&still).unwrap().contains("off_screen"));
    }

    #[test]
    fn a_system_keeps_slots_for_its_burst_and_its_stream_as_long_as_the_longest_lives() {
        let system = ParticleSystem { rate: 10.0, lifetime: [1.0, 2.5], burst: 5, ..ParticleSystem::default() };
        assert_eq!(system.slots(), 5 + 25);
        let flood = ParticleSystem { rate: 1e6, ..ParticleSystem::default() };
        assert_eq!(flood.slots(), MAX_PARTICLES, "never more than a system can draw");
    }

    #[test]
    fn the_farthest_systems_come_first_and_a_stopped_one_keeps_when_it_stopped() {
        let mut world = World::new();
        world.spawn((ParticleSystem::default(), Transform::from_position(Vec3::new(0.0, 0.0, 2.0))));
        let far = world.spawn((ParticleSystem::default(), Transform::from_position(Vec3::new(0.0, 0.0, 20.0))));
        world.insert(far, ParticlePlayback { started: 3.0, stopped: Some(5.0) });
        let placed = (&PlacedSystems::new(), NO_TEXTURES);
        let (systems, slots, spray, rapids) =
            gather(&world, (Vec3::ZERO, &SEES_ALL, &|_| true), 10.0, &Default::default(), placed);
        assert_eq!(spray, None, "no sea, no spray");
        assert!(rapids.is_empty(), "no Streams, none over rapids");
        assert_eq!(slots.len(), 2);
        assert_eq!(systems[0].model[3][2], 20.0, "the far one first");
        assert_eq!((systems[0].time, systems[0].stopped), (7.0, 2.0), "seven seconds in, stopped at two");
        assert_eq!(systems[1].stopped, f32::INFINITY);
    }

    #[test]
    fn falling_water_of_blocks_throws_up_mist_and_spray_from_where_it_lands_near_the_camera() {
        use voxear_terrain::blocks::{BlockFaces, BlockMap, BlockWorld, flow::Water};
        // A pool on a floor, and water falling into it two blocks wide from six blocks up; the world's corner at
        // (10, 0, 20).
        let mut map = BlockMap::default();
        for z in 0..12 {
            for x in 0..12 {
                map.set([x, 0, z], 1);
                map.set([x, 1, z], 2);
            }
        }
        for y in 2..8 {
            map.set_cell([5, y, 5], 2, Water::Falling.fill());
            map.set_cell([6, y, 5], 2, Water::Falling.fill());
        }
        let faces = [BlockFaces::default(), BlockFaces::new(0, 0, 0), BlockFaces::water(1)];
        let mut world = World::new();
        world.spawn((BlockWorld::new(map, &faces, 1.0), Transform::from_position(Vec3::new(10.0, 0.0, 20.0))));
        let near = Vec3::new(16.0, 4.0, 10.0);
        let foot = crate::blocks::fall_feet(&world, near);
        // One foot for the two blocks side by side, on the pool's top under their middle.
        assert_eq!(foot.len(), 1);
        assert_eq!((foot[0].at, foot[0].size, foot[0].high), (Vec3::new(16.0, 2.0, 25.5), [2.0, 1.0], 6.0));
        let none = &Default::default();
        let (systems, slots, _, _) =
            gather(&world, (near, &SEES_ALL, &|_| true), 10.0, none, (&PlacedSystems::new(), NO_TEXTURES));
        // Its mist and its spray, from its foot, neither kept and stepped: both worked out from their age.
        assert_eq!((systems.len(), slots.len()), (2, 2));
        for (system, drawn) in systems.iter().zip(&slots) {
            assert_eq!(system.model[3], [16.0, 2.0, 25.5, 1.0]);
            assert_eq!(system.flags & SIMULATED, 0);
            assert!(drawn.count > 20 && drawn.count == system.slots, "{} particles", drawn.count);
        }
        // Far from it, none.
        let far = Vec3::new(16.0, 4.0, -200.0);
        let placed = (&PlacedSystems::new(), NO_TEXTURES);
        assert!(gather(&world, (far, &SEES_ALL, &|_| true), 10.0, none, placed).0.is_empty());
    }

    #[test]
    fn a_stream_with_rapids_throws_up_spray_and_one_that_runs_level_none() {
        use crate::water_bodies::Stream;
        use voxear_scene::{Path, PathPoint};
        let point = |y: f32, z: f32| PathPoint { position: [0.0, y, z], width: 6.0 };
        let level = Path { points: vec![point(0.0, 0.0), point(0.0, 30.0)], closed: false };
        let steep = Path { points: vec![point(0.0, 0.0), point(0.0, 10.0), point(-4.0, 22.0), point(-4.0, 40.0)], closed: false };
        let bodies = |path: &Path| {
            let stream = Stream::default();
            let points = stream.points(path, Mat4::IDENTITY);
            let body = stream.gpu(0, points.len() as u32, None);
            let points = points.iter().map(|p| p.gpu()).collect::<Vec<_>>();
            crate::water::WaterBodies { bodies: vec![body], pools: 0, streams: vec![points.len() as u32], points, dry_meshes: Vec::new() }
        };
        let world = World::new();
        let placed = (&PlacedSystems::new(), NO_TEXTURES);
        let (systems, _, _, rapids) =
            gather(&world, (Vec3::ZERO, &SEES_ALL, &|_| true), 10.0, &bodies(&level), placed);
        assert!(systems.is_empty() && rapids.is_empty(), "a level stream throws up none");
        let steep = bodies(&steep);
        let (systems, _, _, rapids) =
            gather(&world, (Vec3::ZERO, &SEES_ALL, &|_| true), 10.0, &steep, (&PlacedSystems::new(), NO_TEXTURES));
        assert_eq!((systems.len(), rapids.len()), (1, 1));
        let (system, body, points, drops) = rapids[0];
        assert_eq!((system, body, points), (0, 0, steep.streams[0]), "its own system, for the Stream's body and points");
        assert!(drops > 50, "enough drops to see: {drops}");
    }
}
