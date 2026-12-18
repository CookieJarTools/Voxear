//! Copy Component and Paste Component Values or As New, from a
//! component's menu in the Inspector, as Unity's: a component's values are
//! copied whole, and pasted over the same component on another Obj, or
//! onto an Obj that has none as a new one. A script's are its field
//! values. A LOD Group names Objs inside its own, so it is not copied.

use voxear_ecs::{Entity, World};
use voxear_engine::{
    EditBehaviours,
    audio::{AudioListener, AudioSource},
    physics::{CharacterController, Collider, Joint, Rigidbody, Vehicle, Wheel},
    physics2d::{Collider2D, Rigidbody2D},
};
use voxear_render::{Camera, DryArea, FoliageInteraction, ForceField, Light, MeshRenderer, Ocean, ParticleSystem, Pool, PostVolume, Seasons, Stream, WindZone};
use voxear_scene::BehaviourSpec;

use super::Editor;
use crate::props::Part;

/// A component's values, copied.
#[derive(Clone, Debug)]
pub(super) enum Copied {
    Renderer(MeshRenderer),
    Light(Light),
    Camera(Camera),
    Audio(Box<AudioSource>),
    Listener,
    Collider(Collider),
    Rigidbody(Rigidbody),
    Character(CharacterController),
    Joint(Joint),
    Portal(voxear_render::Portal),
    Collider2D(Collider2D),
    Rigidbody2D(Rigidbody2D),
    Vehicle(Vehicle),
    Wheel(Wheel),
    PostVolume(Box<PostVolume>),
    ReflectionProbe(voxear_render::ReflectionProbe),
    ReverbProbe(voxear_engine::reverb_probes::ReverbProbe),
    Lightmap(voxear_render::Lightmap),
    LightProbeGroup(voxear_render::LightProbeGroup),
    WindZone(WindZone),
    VoxelRope(voxear_engine::voxel_ropes::VoxelRope),
    ParticleSystem(Box<ParticleSystem>),
    ForceField(ForceField),
    Smoke(voxear_render::Smoke),
    Mist(voxear_render::Mist),
    Distortion(voxear_render::Distortion),
    Decal(voxear_render::Decal),
    SpriteRenderer(Box<voxear_render::SpriteRenderer>),
    SpriteAnimator(Box<voxear_render::SpriteAnimator>),
    Grid(Box<voxear_engine::two_d::tilemaps::Grid>),
    Tilemap(Box<voxear_engine::two_d::tilemaps::Tilemap>),
    TilemapCollider2D(Box<voxear_engine::two_d::tilemaps::TilemapCollider2D>),
    Light2D(Box<voxear_render::Light2D>),
    ShadowCaster2D(Box<voxear_render::ShadowCaster2D>),
    PixelPerfectCamera(Box<voxear_engine::two_d::pixel_camera::PixelPerfectCamera>),
    VoxelVolume(Box<(voxear_render::VoxelVolume, voxear_engine::voxel_volumes::VoxelVolumeSource)>),
    UiPanel(voxear_render::UiPanel),
    ScreenUi(voxear_engine::screen_ui::ScreenUi),
    LocalizedText(voxear_engine::localized_text::LocalizedText),
    Map(voxear_engine::map::Map),
    MapMarker(voxear_engine::map::MapMarker),
    Climate(voxear_engine::heat::Climate),
    Storms(voxear_engine::storms::StormRules),
    HeatSource(voxear_engine::heat::HeatSource),
    HeatZone(voxear_engine::heat::HeatZone),
    HeatBody(voxear_engine::heat::HeatBody),
    NetObject(voxear_engine::net::NetObject),
    Animator(voxear_engine::animation::Animator),
    MobMotion(voxear_engine::animation::MobMotion),
    BlockMob(voxear_engine::block_mob::BlockMob),
    NavAgent(voxear_engine::nav_agent::NavAgent),
    NavArea(voxear_engine::navigation::NavArea),
    NavLink(voxear_engine::navigation::NavLink),
    GroundFit(voxear_engine::ground_fit::GroundFit),
    StreamsWithGround(voxear_engine::ground_streaming::StreamsWithGround),
    Road(voxear_engine::roads::Road),
    AreaFill(voxear_engine::roads::AreaFill),
    WorldArea(voxear_engine::world_areas::WorldArea),
    AreaDefaults(voxear_engine::world_areas::AreaDefaults),
    Route(voxear_engine::world_routes::Route),
    RouteStop(voxear_engine::world_routes::RouteStop),
    Placement(voxear_engine::prefab_placing::Placement),
    PrefabBrush(voxear_engine::prefab_placing::PrefabBrush),
    Walkable(voxear_engine::walkable_models::Walkable),
    NavObstacle(voxear_engine::nav_obstacle::NavObstacle),
    CameraRig(Box<voxear_engine::camera_rigs::CameraRig>),
    CrowdMember(voxear_engine::crowds::CrowdMember),
    MotionMatcher(Box<voxear_engine::animation::MotionMatcher>),
    BoneAttachment(Box<voxear_engine::animation::BoneAttachment>),
    FirstPersonView(Box<voxear_engine::first_person::FirstPersonView>),
    Gun(Box<voxear_engine::guns::Gun>),
    GunHolder(Box<voxear_engine::guns::GunHolder>),
    GunPart(Box<voxear_engine::guns::mechanism::GunPart>),
    Ocean(Ocean),
    Pool(Pool),
    DryArea(DryArea),
    Path(voxear_scene::Path),
    Stream(Stream),
    Buoyancy(voxear_engine::water::Buoyancy),
    Seasons(Box<Seasons>),
    FoliageInteraction(FoliageInteraction),
    TrackMaker(voxear_render::TrackMaker),
    WaterWake(voxear_render::WaterWake),
    CaveShape(voxear_terrain::generate::CaveShape),
    CaveExit(voxear_terrain::generate::CaveExit),
    Behaviour(BehaviourSpec),
}

impl Copied {
    /// The component of an Obj, when it has it and it can be copied.
    fn of(world: &World, entity: Entity, part: &Part) -> Option<Self> {
        Some(match part {
            Part::Renderer => Self::Renderer(*world.get::<MeshRenderer>(entity)?),
            Part::Light => Self::Light(*world.get::<Light>(entity)?),
            Part::Camera => Self::Camera(*world.get::<Camera>(entity)?),
            Part::Audio => Self::Audio(Box::new(*world.get::<AudioSource>(entity)?)),
            Part::Listener => world.has::<AudioListener>(entity).then_some(Self::Listener)?,
            // A LOD Group's levels and a Foliage's plants belong where they are.
            // A terrain's ground is its asset's, and belongs where it is too.
            Part::LodGroup | Part::Foliage | Part::Terrain | Part::BlockWorld | Part::VoxelTerrain | Part::Model => {
                return None;
            }
            Part::Collider => Self::Collider(*world.get::<Collider>(entity)?),
            Part::Rigidbody => Self::Rigidbody(*world.get::<Rigidbody>(entity)?),
            Part::Character => Self::Character(*world.get::<CharacterController>(entity)?),
            Part::Joint => Self::Joint(*world.get::<Joint>(entity)?),
            Part::Portal => Self::Portal(*world.get::<voxear_render::Portal>(entity)?),
            Part::Collider2D => Self::Collider2D(*world.get::<Collider2D>(entity)?),
            Part::Rigidbody2D => Self::Rigidbody2D(*world.get::<Rigidbody2D>(entity)?),
            Part::Vehicle => Self::Vehicle(*world.get::<Vehicle>(entity)?),
            Part::Wheel => Self::Wheel(*world.get::<Wheel>(entity)?),
            Part::PostVolume => Self::PostVolume(Box::new(world.get::<PostVolume>(entity)?.clone())),
            Part::ReflectionProbe => Self::ReflectionProbe(world.get::<voxear_render::ReflectionProbe>(entity)?.clone()),
            Part::ReverbProbe => Self::ReverbProbe(*world.get::<voxear_engine::reverb_probes::ReverbProbe>(entity)?),
            Part::Lightmap => Self::Lightmap(*world.get::<voxear_render::Lightmap>(entity)?),
            Part::LightProbeGroup => Self::LightProbeGroup(world.get::<voxear_render::LightProbeGroup>(entity)?.clone()),
            Part::WindZone => Self::WindZone(*world.get::<WindZone>(entity)?),
            Part::VoxelRope => Self::VoxelRope(*world.get::<voxear_engine::voxel_ropes::VoxelRope>(entity)?),
            Part::ParticleSystem => Self::ParticleSystem(Box::new(*world.get::<ParticleSystem>(entity)?)),
            Part::ForceField => Self::ForceField(*world.get::<ForceField>(entity)?),
            Part::Smoke => Self::Smoke(*world.get::<voxear_render::Smoke>(entity)?),
            Part::Mist => Self::Mist(*world.get::<voxear_render::Mist>(entity)?),
            Part::Distortion => Self::Distortion(*world.get::<voxear_render::Distortion>(entity)?),
            Part::Decal => Self::Decal(*world.get::<voxear_render::Decal>(entity)?),
            Part::SpriteRenderer => Self::SpriteRenderer(Box::new(world.get::<voxear_render::SpriteRenderer>(entity)?.clone())),
            Part::SpriteAnimator => Self::SpriteAnimator(Box::new(*world.get::<voxear_render::SpriteAnimator>(entity)?)),
            Part::Grid => Self::Grid(Box::new(world.get::<voxear_engine::two_d::tilemaps::Grid>(entity)?.clone())),
            Part::Tilemap => Self::Tilemap(Box::new(world.get::<voxear_engine::two_d::tilemaps::Tilemap>(entity)?.clone())),
            Part::TilemapCollider2D => Self::TilemapCollider2D(Box::new(world.get::<voxear_engine::two_d::tilemaps::TilemapCollider2D>(entity)?.clone())),
            Part::Light2D => Self::Light2D(Box::new(world.get::<voxear_render::Light2D>(entity)?.clone())),
            Part::ShadowCaster2D => Self::ShadowCaster2D(Box::new(world.get::<voxear_render::ShadowCaster2D>(entity)?.clone())),
            Part::PixelPerfectCamera => Self::PixelPerfectCamera(Box::new(world.get::<voxear_engine::two_d::pixel_camera::PixelPerfectCamera>(entity)?.clone())),
            Part::VoxelVolume => Self::VoxelVolume(Box::new((
                world.get::<voxear_render::VoxelVolume>(entity)?.clone(),
                world.get::<voxear_engine::voxel_volumes::VoxelVolumeSource>(entity)?.clone(),
            ))),
            Part::UiPanel => Self::UiPanel(*world.get::<voxear_render::UiPanel>(entity)?),
            Part::ScreenUi => Self::ScreenUi(*world.get::<voxear_engine::screen_ui::ScreenUi>(entity)?),
            Part::LocalizedText => {
                Self::LocalizedText(world.get::<voxear_engine::localized_text::LocalizedText>(entity)?.clone())
            }
            Part::Map => Self::Map(world.get::<voxear_engine::map::Map>(entity)?.clone()),
            Part::MapMarker => Self::MapMarker(world.get::<voxear_engine::map::MapMarker>(entity)?.clone()),
            Part::Climate => Self::Climate(*world.get::<voxear_engine::heat::Climate>(entity)?),
            Part::Storms => Self::Storms(*world.get::<voxear_engine::storms::StormRules>(entity)?),
            Part::HeatSource => Self::HeatSource(*world.get::<voxear_engine::heat::HeatSource>(entity)?),
            Part::HeatZone => Self::HeatZone(*world.get::<voxear_engine::heat::HeatZone>(entity)?),
            Part::HeatBody => Self::HeatBody(world.get::<voxear_engine::heat::HeatBody>(entity)?.clone()),
            Part::NetObject => Self::NetObject(*world.get::<voxear_engine::net::NetObject>(entity)?),
            Part::Animator => Self::Animator(world.get::<voxear_engine::animation::Animator>(entity)?.clone()),
            Part::MobMotion => Self::MobMotion(world.get::<voxear_engine::animation::MobMotion>(entity)?.clone()),
            Part::BlockMob => Self::BlockMob(world.get::<voxear_engine::block_mob::BlockMob>(entity)?.clone()),
            Part::NavAgent => Self::NavAgent(world.get::<voxear_engine::nav_agent::NavAgent>(entity)?.clone()),
            Part::NavArea => Self::NavArea(*world.get::<voxear_engine::navigation::NavArea>(entity)?),
            Part::NavLink => Self::NavLink(*world.get::<voxear_engine::navigation::NavLink>(entity)?),
            Part::GroundFit => Self::GroundFit(world.get::<voxear_engine::ground_fit::GroundFit>(entity)?.clone()),
            Part::Road => Self::Road(world.get::<voxear_engine::roads::Road>(entity)?.clone()),
            Part::AreaFill => Self::AreaFill(world.get::<voxear_engine::roads::AreaFill>(entity)?.clone()),
            Part::WorldArea => Self::WorldArea(world.get::<voxear_engine::world_areas::WorldArea>(entity)?.clone()),
            Part::AreaDefaults => {
                Self::AreaDefaults(world.get::<voxear_engine::world_areas::AreaDefaults>(entity)?.clone())
            }
            Part::Route => Self::Route(world.get::<voxear_engine::world_routes::Route>(entity)?.clone()),
            Part::RouteStop => Self::RouteStop(world.get::<voxear_engine::world_routes::RouteStop>(entity)?.clone()),
            Part::Placement => Self::Placement(*world.get::<voxear_engine::prefab_placing::Placement>(entity)?),
            Part::Walkable => Self::Walkable(*world.get::<voxear_engine::walkable_models::Walkable>(entity)?),
            Part::PrefabBrush => {
                Self::PrefabBrush(world.get::<voxear_engine::prefab_placing::PrefabBrush>(entity)?.clone())
            }
            Part::StreamsWithGround => {
                Self::StreamsWithGround(*world.get::<voxear_engine::ground_streaming::StreamsWithGround>(entity)?)
            }
            Part::NavObstacle => Self::NavObstacle(*world.get::<voxear_engine::nav_obstacle::NavObstacle>(entity)?),
            Part::CameraRig => {
                Self::CameraRig(Box::new(world.get::<voxear_engine::camera_rigs::CameraRig>(entity)?.clone()))
            }
            Part::CrowdMember => Self::CrowdMember(*world.get::<voxear_engine::crowds::CrowdMember>(entity)?),
            Part::Gun => Self::Gun(Box::new(world.get::<voxear_engine::guns::Gun>(entity)?.clone())),
            Part::GunHolder => Self::GunHolder(Box::new(world.get::<voxear_engine::guns::GunHolder>(entity)?.clone())),
            Part::GunPart => {
                Self::GunPart(Box::new(world.get::<voxear_engine::guns::mechanism::GunPart>(entity)?.clone()))
            }
            Part::FirstPersonView => {
                Self::FirstPersonView(Box::new(world.get::<voxear_engine::first_person::FirstPersonView>(entity)?.clone()))
            }
            Part::BoneAttachment => {
                Self::BoneAttachment(Box::new(world.get::<voxear_engine::animation::BoneAttachment>(entity)?.clone()))
            }
            Part::MotionMatcher => {
                Self::MotionMatcher(Box::new(world.get::<voxear_engine::animation::MotionMatcher>(entity)?.clone()))
            }
            Part::Ocean => Self::Ocean(*world.get::<Ocean>(entity)?),
            Part::Pool => Self::Pool(*world.get::<Pool>(entity)?),
            Part::DryArea => Self::DryArea(*world.get::<DryArea>(entity)?),
            Part::Path => Self::Path(world.get::<voxear_scene::Path>(entity)?.clone()),
            Part::Stream => Self::Stream(*world.get::<Stream>(entity)?),
            Part::Buoyancy => Self::Buoyancy(*world.get::<voxear_engine::water::Buoyancy>(entity)?),
            Part::Seasons => Self::Seasons(Box::new(*world.get::<Seasons>(entity)?)),
            Part::FoliageInteraction => Self::FoliageInteraction(*world.get::<FoliageInteraction>(entity)?),
            Part::TrackMaker => Self::TrackMaker(*world.get::<voxear_render::TrackMaker>(entity)?),
            Part::WaterWake => Self::WaterWake(*world.get::<voxear_render::WaterWake>(entity)?),
            Part::CaveShape => Self::CaveShape(*world.get::<voxear_terrain::generate::CaveShape>(entity)?),
            Part::CaveExit => Self::CaveExit(*world.get::<voxear_terrain::generate::CaveExit>(entity)?),
            Part::Behaviour(name) => {
                let specs = &world.get::<EditBehaviours>(entity)?.0;
                Self::Behaviour(specs.iter().find(|spec| spec.type_name == *name)?.clone())
            }
        })
    }

    /// Puts the values on an Obj, over its own component or as a new one.
    fn put(&self, world: &mut World, entity: Entity) {
        match self {
            Self::Renderer(renderer) => drop(world.insert(entity, *renderer)),
            Self::Light(light) => drop(world.insert(entity, *light)),
            Self::Camera(camera) => drop(world.insert(entity, *camera)),
            Self::PostVolume(volume) => drop(world.insert(entity, (**volume).clone())),
            Self::ReflectionProbe(probe) => drop(world.insert(entity, probe.clone())),
            Self::ReverbProbe(probe) => drop(world.insert(entity, *probe)),
            Self::Lightmap(lightmap) => drop(world.insert(entity, *lightmap)),
            Self::LightProbeGroup(group) => drop(world.insert(entity, group.clone())),
            Self::WindZone(wind) => drop(world.insert(entity, *wind)),
            Self::VoxelRope(rope) => drop(world.insert(entity, *rope)),
            Self::ParticleSystem(system) => drop(world.insert(entity, **system)),
            Self::ForceField(field) => drop(world.insert(entity, *field)),
            Self::Smoke(smoke) => drop(world.insert(entity, *smoke)),
            Self::Mist(mist) => drop(world.insert(entity, *mist)),
            Self::Distortion(distortion) => drop(world.insert(entity, *distortion)),
            Self::Decal(decal) => drop(world.insert(entity, *decal)),
            Self::SpriteRenderer(part) => drop(world.insert(entity, (**part).clone())),
            Self::SpriteAnimator(part) => drop(world.insert(entity, **part)),
            Self::Grid(part) => drop(world.insert(entity, (**part).clone())),
            Self::Tilemap(part) => drop(world.insert(entity, (**part).clone())),
            Self::TilemapCollider2D(part) => drop(world.insert(entity, (**part).clone())),
            Self::Light2D(part) => drop(world.insert(entity, (**part).clone())),
            Self::ShadowCaster2D(part) => drop(world.insert(entity, (**part).clone())),
            Self::PixelPerfectCamera(part) => drop(world.insert(entity, (**part).clone())),
            Self::VoxelVolume(parts) => {
                world.insert(entity, parts.0.clone());
                world.insert(entity, parts.1.clone());
            }
            Self::UiPanel(panel) => drop(world.insert(entity, *panel)),
            Self::ScreenUi(screen) => drop(world.insert(entity, *screen)),
            Self::LocalizedText(text) => drop(world.insert(entity, text.clone())),
            Self::Map(map) => drop(world.insert(entity, map.clone())),
            Self::MapMarker(marker) => drop(world.insert(entity, marker.clone())),
            Self::Climate(climate) => drop(world.insert(entity, *climate)),
            Self::Storms(storms) => drop(world.insert(entity, *storms)),
            Self::HeatSource(source) => drop(world.insert(entity, *source)),
            Self::HeatZone(zone) => drop(world.insert(entity, *zone)),
            Self::HeatBody(body) => drop(world.insert(entity, body.clone())),
            Self::NetObject(net) => drop(world.insert(entity, *net)),
            Self::Animator(animator) => drop(world.insert(entity, animator.clone())),
            Self::MobMotion(motion) => drop(world.insert(entity, motion.clone())),
            Self::BlockMob(mob) => drop(world.insert(entity, mob.clone())),
            Self::NavAgent(agent) => drop(world.insert(entity, agent.clone())),
            Self::NavArea(area) => drop(world.insert(entity, *area)),
            Self::NavLink(link) => drop(world.insert(entity, *link)),
            Self::GroundFit(fit) => drop(world.insert(entity, fit.clone())),
            Self::StreamsWithGround(streams) => drop(world.insert(entity, *streams)),
            Self::Road(road) => drop(world.insert(entity, road.clone())),
            Self::AreaFill(area) => drop(world.insert(entity, area.clone())),
            Self::WorldArea(value) => drop(world.insert(entity, value.clone())),
            Self::AreaDefaults(value) => drop(world.insert(entity, value.clone())),
            Self::Route(value) => drop(world.insert(entity, value.clone())),
            Self::RouteStop(value) => drop(world.insert(entity, value.clone())),
            Self::Placement(placement) => drop(world.insert(entity, *placement)),
            Self::PrefabBrush(brush) => drop(world.insert(entity, brush.clone())),
            Self::Walkable(walkable) => drop(world.insert(entity, *walkable)),
            Self::NavObstacle(obstacle) => drop(world.insert(entity, *obstacle)),
            Self::CameraRig(rig) => drop(world.insert(entity, (**rig).clone())),
            Self::CrowdMember(member) => drop(world.insert(entity, *member)),
            Self::MotionMatcher(matcher) => drop(world.insert(entity, (**matcher).clone())),
            Self::BoneAttachment(attachment) => drop(world.insert(entity, (**attachment).clone())),
            Self::FirstPersonView(view) => drop(world.insert(entity, (**view).clone())),
            Self::Gun(gun) => drop(world.insert(entity, (**gun).clone())),
            Self::GunHolder(holder) => drop(world.insert(entity, (**holder).clone())),
            Self::GunPart(part) => drop(world.insert(entity, (**part).clone())),
            Self::Ocean(ocean) => drop(world.insert(entity, *ocean)),
            Self::Pool(pool) => drop(world.insert(entity, *pool)),
            Self::DryArea(dry) => drop(world.insert(entity, *dry)),
            Self::Path(path) => drop(world.insert(entity, path.clone())),
            Self::Stream(stream) => drop(world.insert(entity, *stream)),
            Self::Buoyancy(buoyancy) => drop(world.insert(entity, *buoyancy)),
            Self::Seasons(seasons) => drop(world.insert(entity, **seasons)),
            Self::FoliageInteraction(push) => drop(world.insert(entity, *push)),
            Self::TrackMaker(maker) => drop(world.insert(entity, *maker)),
            Self::WaterWake(wake) => drop(world.insert(entity, *wake)),
            Self::CaveShape(shape) => drop(world.insert(entity, *shape)),
            Self::CaveExit(exit) => drop(world.insert(entity, *exit)),
            Self::Audio(audio) => drop(world.insert(entity, **audio)),
            Self::Listener => drop(world.insert(entity, AudioListener)),
            Self::Collider(collider) => drop(world.insert(entity, *collider)),
            Self::Rigidbody(body) => drop(world.insert(entity, *body)),
            Self::Character(character) => drop(world.insert(entity, *character)),
            // Held to the Obj it was, unless that is the Obj it goes on.
            Self::Joint(joint) => {
                let connected = joint.connected.filter(|&other| other != entity);
                world.insert(entity, Joint { connected, ..*joint });
            }
            // Leading where it led, unless that is the Obj it goes on.
            Self::Portal(portal) => {
                let to = portal.to.filter(|&other| other != entity);
                world.insert(entity, voxear_render::Portal { to, ..*portal });
            }
            Self::Collider2D(collider) => drop(world.insert(entity, *collider)),
            Self::Rigidbody2D(body) => drop(world.insert(entity, *body)),
            Self::Vehicle(vehicle) => drop(world.insert(entity, *vehicle)),
            Self::Wheel(wheel) => drop(world.insert(entity, *wheel)),
            Self::Behaviour(copied) => match world.get_mut::<EditBehaviours>(entity) {
                Some(kept) => match kept.0.iter_mut().find(|spec| spec.type_name == copied.type_name) {
                    Some(spec) => spec.fields = copied.fields.clone(),
                    None => kept.0.push(copied.clone()),
                },
                None => drop(world.insert(entity, EditBehaviours(vec![copied.clone()]))),
            },
        }
    }
}

impl Editor {
    /// Copies a component of an Obj, for pasting on another.
    pub(super) fn copy_component(&mut self, entity: Entity, part: &Part) {
        let Some(copied) = Copied::of(&self.game.engine.world, entity, part) else {
            return self.notify(&format!("{} cannot be copied", part.title()));
        };
        self.copied = Some(copied);
        for inspector in self.inspectors_mut() {
            inspector.set_copied(Some(part.clone()));
        }
        self.notify(&format!("Copied {}", part.title()));
    }

    /// Pastes the component copied onto an Obj, over its own or as a new
    /// one. The caller records the step.
    pub(super) fn paste_component(&mut self, entity: Entity) {
        if let Some(copied) = &self.copied {
            copied.put(&mut self.game.engine.world, entity);
        }
    }
}
