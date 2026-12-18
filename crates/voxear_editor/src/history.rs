//! Undo and redo for edits made in the editor: an Obj's name, Transform,
//! persistence or components changed, Objs made or deleted, and Objs moved to another
//! parent. Typing
//! into one field records one step, not one per key, as changes to the
//! same Obj close together merge. Objs that undo or redo bring back are new
//! entities, so every step naming them is pointed at the new ones.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use voxear_ecs::{Component, Entity, World};
use voxear_engine::{
    EditBehaviours, Game,
    audio::{AudioListener, AudioSource},
    physics::{CharacterController, Collider, Joint, Rigidbody, Vehicle, Wheel},
    physics2d::{Collider2D, Rigidbody2D},
    prefab::{FromPrefab, Locks, PrefabInstance},
    scene_file::{FoliageSource, ModelSource},
};
use voxear_render::{
    Camera, Foliage, FoliageInteraction, ForceField, Light, LodGroup, MeshRenderer, ModelRenderer, Ocean, ParticleSystem, Renderer, Seasons, WindZone, DryArea, Pool, Stream,
};
use voxear_scene::{Inactive, Layer, Name, OffComponents, ScenePersistence, Transform};

use crate::objs::{self, Placing, Taken};

/// Edits to the same Obj closer together than this are one step.
const MERGE_WITHIN: Duration = Duration::from_millis(800);

/// What a change edits about an Obj: its name, its Transform, whether it
/// stays through level changes, and the components the Inspector edits,
/// each there or not. Its scripts are kept as data in edit mode; while
/// playing nothing is undone.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjState {
    pub name: String,
    pub transform: Transform,
    pub persistent: bool,
    /// Its own switch, and the components it switches off.
    pub active: bool,
    pub off: OffComponents,
    pub layer: Option<Layer>,
    pub renderer: Option<MeshRenderer>,
    /// Lights and Audio Sources are boxed: few Objs have one, and every
    /// undo step holds two states.
    pub light: Option<Box<Light>>,
    pub camera: Option<Camera>,
    pub audio: Option<Box<AudioSource>>,
    pub listener: bool,
    pub lod_group: Option<Box<LodGroup>>,
    /// Physics is boxed too, being on few Objs.
    pub collider: Option<Box<Collider>>,
    pub rigidbody: Option<Box<Rigidbody>>,
    pub character: Option<Box<CharacterController>>,
    pub wind_zone: Option<Box<WindZone>>,
    pub voxel_rope: Option<Box<voxear_engine::voxel_ropes::VoxelRope>>,
    pub particles: Option<Box<ParticleSystem>>,
    pub force_field: Option<ForceField>,
    pub smoke: Option<Box<voxear_render::Smoke>>,
    pub mist: Option<Box<voxear_render::Mist>>,
    pub voxel_volume: Option<Box<(voxear_render::VoxelVolume, voxear_engine::voxel_volumes::VoxelVolumeSource)>>,
    pub ui_panel: Option<Box<voxear_render::UiPanel>>,
    pub screen_ui: Option<voxear_engine::screen_ui::ScreenUi>,
    pub localized_text: Option<Box<voxear_engine::localized_text::LocalizedText>>,
    pub map: Option<Box<voxear_engine::map::Map>>,
    pub map_marker: Option<Box<voxear_engine::map::MapMarker>>,
    pub climate: Option<voxear_engine::heat::Climate>,
    pub storms: Option<voxear_engine::storms::StormRules>,
    pub heat_source: Option<voxear_engine::heat::HeatSource>,
    pub heat_zone: Option<voxear_engine::heat::HeatZone>,
    pub heat_body: Option<Box<voxear_engine::heat::HeatBody>>,
    pub net: Option<voxear_engine::net::NetObject>,
    pub animator: Option<Box<voxear_engine::animation::Animator>>,
    pub mob_motion: Option<Box<voxear_engine::animation::MobMotion>>,
    pub block_mob: Option<Box<voxear_engine::block_mob::BlockMob>>,
    pub nav_agent: Option<Box<voxear_engine::nav_agent::NavAgent>>,
    pub nav_area: Option<voxear_engine::navigation::NavArea>,
    pub nav_link: Option<voxear_engine::navigation::NavLink>,
    pub ground_fit: Option<voxear_engine::ground_fit::GroundFit>,
    pub streams_with_ground: Option<voxear_engine::ground_streaming::StreamsWithGround>,
    pub road: Option<voxear_engine::roads::Road>,
    pub area_fill: Option<voxear_engine::roads::AreaFill>,
    pub world_area: Option<voxear_engine::world_areas::WorldArea>,
    pub area_defaults: Option<voxear_engine::world_areas::AreaDefaults>,
    pub route: Option<voxear_engine::world_routes::Route>,
    pub route_stop: Option<voxear_engine::world_routes::RouteStop>,
    pub placement: Option<voxear_engine::prefab_placing::Placement>,
    pub prefab_brush: Option<voxear_engine::prefab_placing::PrefabBrush>,
    pub walkable: Option<voxear_engine::walkable_models::Walkable>,
    pub nav_obstacle: Option<voxear_engine::nav_obstacle::NavObstacle>,
    pub crowd_member: Option<voxear_engine::crowds::CrowdMember>,
    pub motion_matcher: Option<Box<voxear_engine::animation::MotionMatcher>>,
    pub bone_attachment: Option<Box<voxear_engine::animation::BoneAttachment>>,
    pub first_person: Option<Box<voxear_engine::first_person::FirstPersonView>>,
    pub gun: Option<Box<voxear_engine::guns::Gun>>,
    pub gun_holder: Option<Box<voxear_engine::guns::GunHolder>>,
    pub gun_part: Option<Box<voxear_engine::guns::mechanism::GunPart>>,
    pub ocean: Option<Box<Ocean>>,
    pub pool: Option<Box<Pool>>,
    pub dry_area: Option<Box<DryArea>>,
    pub path: Option<Box<voxear_scene::Path>>,
    pub stream: Option<Box<Stream>>,
    pub buoyancy: Option<Box<voxear_engine::water::Buoyancy>>,
    pub seasons: Option<Box<Seasons>>,
    pub foliage_interaction: Option<FoliageInteraction>,
    pub track_maker: Option<voxear_render::TrackMaker>,
    pub water_wake: Option<voxear_render::WaterWake>,
    pub cave_shape: Option<voxear_terrain::generate::CaveShape>,
    pub cave_exit: Option<voxear_terrain::generate::CaveExit>,
    /// A Foliage, its plants and how it was written; the plants are shared,
    /// not copied.
    pub foliage: Option<Box<(Foliage, voxear_scene::Plants, FoliageSource)>>,
    /// A Model Renderer and how it was written; its parts are shared.
    pub model: Option<Box<(ModelRenderer, ModelSource)>>,
    /// A Terrain, its look, its asset and how it was written; its tiles are
    /// shared, so a step costs only the tiles it changed.
    pub terrain: Option<Box<TerrainState>>,
    /// A Block World, its look, its asset and how it was written; its chunks
    /// are shared.
    pub block_world: Option<Box<BlockWorldState>>,
    pub joint: Option<Box<Joint>>,
    pub portal: Option<Box<voxear_render::Portal>>,
    /// The Portal it leads to in a dimension's file.
    pub portal_into: Option<Box<voxear_engine::portals::PortalInto>>,
    pub post_volume: Option<Box<voxear_render::PostVolume>>,
    pub camera_follows: Option<voxear_render::CameraFollows>,
    pub camera_rig: Option<Box<voxear_engine::camera_rigs::CameraRig>>,
    pub distortion: Option<Box<voxear_render::Distortion>>,
    pub decal: Option<Box<voxear_render::Decal>>,
    pub sprite_renderer: Option<Box<voxear_render::SpriteRenderer>>,
    pub sprite_animator: Option<Box<voxear_render::SpriteAnimator>>,
    pub grid: Option<Box<voxear_engine::two_d::tilemaps::Grid>>,
    pub tilemap: Option<Box<voxear_engine::two_d::tilemaps::Tilemap>>,
    pub tilemap_collider2d: Option<Box<voxear_engine::two_d::tilemaps::TilemapCollider2D>>,
    pub light2d: Option<Box<voxear_render::Light2D>>,
    pub shadow_caster2d: Option<Box<voxear_render::ShadowCaster2D>>,
    pub pixel_perfect_camera: Option<Box<voxear_engine::two_d::pixel_camera::PixelPerfectCamera>>,
    pub collider2d: Option<Box<Collider2D>>,
    pub rigidbody2d: Option<Box<Rigidbody2D>>,
    pub vehicle: Option<Box<Vehicle>>,
    pub wheel: Option<Box<Wheel>>,
    pub behaviours: Option<EditBehaviours>,
    /// Components locked for designers, when this is a prefab's Obj, boxed
    /// as few Objs have them.
    pub locks: Option<Box<Locks>>,
}

/// A Terrain's parts, as an undo step keeps them.
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainState {
    pub terrain: voxear_terrain::Terrain,
    pub look: Option<voxear_render::TerrainLook>,
    pub asset: Option<voxear_engine::terrain::TerrainAsset>,
    pub source: Option<voxear_engine::scene_file::TerrainSource>,
}

impl TerrainState {
    fn of(world: &World, entity: Entity) -> Option<Self> {
        Some(Self {
            terrain: world.get::<voxear_terrain::Terrain>(entity)?.clone(),
            look: world.get::<voxear_render::TerrainLook>(entity).cloned(),
            asset: world.get::<voxear_engine::terrain::TerrainAsset>(entity).cloned(),
            source: world.get::<voxear_engine::scene_file::TerrainSource>(entity).cloned(),
        })
    }
}

/// A Block World's parts, as an undo step keeps them.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockWorldState {
    pub blocks: voxear_terrain::blocks::BlockWorld,
    pub look: Option<voxear_render::BlockLook>,
    pub asset: Option<voxear_engine::blocks::BlockWorldAsset>,
    pub source: Option<voxear_engine::scene_file::BlockWorldSource>,
}

impl BlockWorldState {
    fn of(world: &World, entity: Entity) -> Option<Self> {
        Some(Self {
            blocks: world.get::<voxear_terrain::blocks::BlockWorld>(entity)?.clone(),
            look: world.get::<voxear_render::BlockLook>(entity).cloned(),
            asset: world.get::<voxear_engine::blocks::BlockWorldAsset>(entity).cloned(),
            source: world.get::<voxear_engine::scene_file::BlockWorldSource>(entity).cloned(),
        })
    }
}

impl ObjState {
    pub fn of(world: &World, entity: Entity) -> Option<Self> {
        Some(Self {
            name: world.get::<Name>(entity)?.0.clone(),
            transform: *world.get::<Transform>(entity)?,
            persistent: world.has::<ScenePersistence>(entity),
            active: !world.has::<Inactive>(entity),
            off: world.get::<OffComponents>(entity).copied().unwrap_or_default(),
            layer: world.get::<Layer>(entity).copied(),
            renderer: world.get::<MeshRenderer>(entity).copied(),
            light: world.get::<Light>(entity).copied().map(Box::new),
            camera: world.get::<Camera>(entity).copied(),
            audio: world.get::<AudioSource>(entity).copied().map(Box::new),
            listener: world.has::<AudioListener>(entity),
            lod_group: world.get::<LodGroup>(entity).cloned().map(Box::new),
            collider: world.get::<Collider>(entity).copied().map(Box::new),
            rigidbody: world.get::<Rigidbody>(entity).copied().map(Box::new),
            character: world.get::<CharacterController>(entity).copied().map(Box::new),
            wind_zone: world.get::<WindZone>(entity).copied().map(Box::new),
            voxel_rope: world.get::<voxear_engine::voxel_ropes::VoxelRope>(entity).copied().map(Box::new),
            particles: world.get::<ParticleSystem>(entity).copied().map(Box::new),
            force_field: world.get::<ForceField>(entity).copied(),
            smoke: world.get::<voxear_render::Smoke>(entity).copied().map(Box::new),
            mist: world.get::<voxear_render::Mist>(entity).copied().map(Box::new),
            voxel_volume: world
                .get::<voxear_render::VoxelVolume>(entity)
                .cloned()
                .zip(world.get::<voxear_engine::voxel_volumes::VoxelVolumeSource>(entity).cloned())
                .map(Box::new),
            ui_panel: world.get::<voxear_render::UiPanel>(entity).copied().map(Box::new),
            screen_ui: world.get::<voxear_engine::screen_ui::ScreenUi>(entity).copied(),
            localized_text: world.get::<voxear_engine::localized_text::LocalizedText>(entity).cloned().map(Box::new),
            map: world.get::<voxear_engine::map::Map>(entity).cloned().map(Box::new),
            map_marker: world.get::<voxear_engine::map::MapMarker>(entity).cloned().map(Box::new),
            climate: world.get::<voxear_engine::heat::Climate>(entity).copied(),
            storms: world.get::<voxear_engine::storms::StormRules>(entity).copied(),
            heat_source: world.get::<voxear_engine::heat::HeatSource>(entity).copied(),
            heat_zone: world.get::<voxear_engine::heat::HeatZone>(entity).copied(),
            heat_body: world.get::<voxear_engine::heat::HeatBody>(entity).cloned().map(Box::new),
            net: world.get::<voxear_engine::net::NetObject>(entity).copied(),
            animator: world.get::<voxear_engine::animation::Animator>(entity).cloned().map(Box::new),
            mob_motion: world.get::<voxear_engine::animation::MobMotion>(entity).cloned().map(Box::new),
            block_mob: world.get::<voxear_engine::block_mob::BlockMob>(entity).cloned().map(Box::new),
            nav_agent: world.get::<voxear_engine::nav_agent::NavAgent>(entity).cloned().map(Box::new),
            nav_area: world.get::<voxear_engine::navigation::NavArea>(entity).copied(),
            nav_link: world.get::<voxear_engine::navigation::NavLink>(entity).copied(),
            ground_fit: world.get::<voxear_engine::ground_fit::GroundFit>(entity).cloned(),
            streams_with_ground: world.get::<voxear_engine::ground_streaming::StreamsWithGround>(entity).copied(),
            road: world.get::<voxear_engine::roads::Road>(entity).cloned(),
            area_fill: world.get::<voxear_engine::roads::AreaFill>(entity).cloned(),
            world_area: world.get::<voxear_engine::world_areas::WorldArea>(entity).cloned(),
            area_defaults: world.get::<voxear_engine::world_areas::AreaDefaults>(entity).cloned(),
            route: world.get::<voxear_engine::world_routes::Route>(entity).cloned(),
            route_stop: world.get::<voxear_engine::world_routes::RouteStop>(entity).cloned(),
            placement: world.get::<voxear_engine::prefab_placing::Placement>(entity).copied(),
            prefab_brush: world.get::<voxear_engine::prefab_placing::PrefabBrush>(entity).cloned(),
            walkable: world.get::<voxear_engine::walkable_models::Walkable>(entity).copied(),
            nav_obstacle: world.get::<voxear_engine::nav_obstacle::NavObstacle>(entity).copied(),
            crowd_member: world.get::<voxear_engine::crowds::CrowdMember>(entity).copied(),
            motion_matcher: world.get::<voxear_engine::animation::MotionMatcher>(entity).cloned().map(Box::new),
            bone_attachment: world.get::<voxear_engine::animation::BoneAttachment>(entity).cloned().map(Box::new),
            first_person: world.get::<voxear_engine::first_person::FirstPersonView>(entity).cloned().map(Box::new),
            gun: world.get::<voxear_engine::guns::Gun>(entity).cloned().map(Box::new),
            gun_holder: world.get::<voxear_engine::guns::GunHolder>(entity).cloned().map(Box::new),
            gun_part: world.get::<voxear_engine::guns::mechanism::GunPart>(entity).cloned().map(Box::new),
            ocean: world.get::<Ocean>(entity).copied().map(Box::new),
            pool: world.get::<Pool>(entity).copied().map(Box::new),
            dry_area: world.get::<DryArea>(entity).copied().map(Box::new),
            path: world.get::<voxear_scene::Path>(entity).cloned().map(Box::new),
            stream: world.get::<Stream>(entity).copied().map(Box::new),
            buoyancy: world.get::<voxear_engine::water::Buoyancy>(entity).copied().map(Box::new),
            seasons: world.get::<Seasons>(entity).copied().map(Box::new),
            foliage_interaction: world.get::<FoliageInteraction>(entity).copied(),
            track_maker: world.get::<voxear_render::TrackMaker>(entity).copied(),
            water_wake: world.get::<voxear_render::WaterWake>(entity).copied(),
            cave_shape: world.get::<voxear_terrain::generate::CaveShape>(entity).copied(),
            cave_exit: world.get::<voxear_terrain::generate::CaveExit>(entity).copied(),
            foliage: match (
                world.get::<Foliage>(entity),
                world.get::<voxear_scene::Plants>(entity),
                world.get::<FoliageSource>(entity),
            ) {
                (Some(foliage), Some(plants), Some(source)) => {
                    Some(Box::new((foliage.clone(), plants.clone(), source.clone())))
                }
                _ => None,
            },
            model: world
                .get::<ModelRenderer>(entity)
                .cloned()
                .zip(world.get::<ModelSource>(entity).cloned())
                .map(Box::new),
            terrain: TerrainState::of(world, entity).map(Box::new),
            block_world: BlockWorldState::of(world, entity).map(Box::new),
            joint: world.get::<Joint>(entity).copied().map(Box::new),
            portal: world.get::<voxear_render::Portal>(entity).copied().map(Box::new),
            portal_into: world.get::<voxear_engine::portals::PortalInto>(entity).cloned().map(Box::new),
            post_volume: world.get::<voxear_render::PostVolume>(entity).cloned().map(Box::new),
            camera_follows: world.get::<voxear_render::CameraFollows>(entity).copied(),
            camera_rig: world.get::<voxear_engine::camera_rigs::CameraRig>(entity).cloned().map(Box::new),
            distortion: world.get::<voxear_render::Distortion>(entity).copied().map(Box::new),
            decal: world.get::<voxear_render::Decal>(entity).copied().map(Box::new),
            sprite_renderer: world.get::<voxear_render::SpriteRenderer>(entity).copied().map(Box::new),
            sprite_animator: world.get::<voxear_render::SpriteAnimator>(entity).copied().map(Box::new),
            grid: world.get::<voxear_engine::two_d::tilemaps::Grid>(entity).copied().map(Box::new),
            tilemap: world.get::<voxear_engine::two_d::tilemaps::Tilemap>(entity).cloned().map(Box::new),
            tilemap_collider2d: world.get::<voxear_engine::two_d::tilemaps::TilemapCollider2D>(entity).copied().map(Box::new),
            light2d: world.get::<voxear_render::Light2D>(entity).cloned().map(Box::new),
            shadow_caster2d: world.get::<voxear_render::ShadowCaster2D>(entity).cloned().map(Box::new),
            pixel_perfect_camera: world.get::<voxear_engine::two_d::pixel_camera::PixelPerfectCamera>(entity).copied().map(Box::new),
            collider2d: world.get::<Collider2D>(entity).copied().map(Box::new),
            rigidbody2d: world.get::<Rigidbody2D>(entity).copied().map(Box::new),
            vehicle: world.get::<Vehicle>(entity).copied().map(Box::new),
            wheel: world.get::<Wheel>(entity).copied().map(Box::new),
            behaviours: world.get::<EditBehaviours>(entity).cloned(),
            locks: world.get::<Locks>(entity).cloned().map(Box::new),
        })
    }

    /// Follows Objs brought back as new entities, as its LOD Group's levels
    /// and its joint point at them.
    fn remap(&mut self, renamed: &HashMap<Entity, Entity>) {
        let levels = self.lod_group.iter_mut().flat_map(|group| group.levels.iter_mut());
        for obj in levels.flat_map(|level| level.objs.iter_mut()) {
            *obj = renamed.get(obj).copied().unwrap_or(*obj);
        }
        if let Some(obj) = self.joint.as_mut().and_then(|joint| joint.connected.as_mut()) {
            *obj = renamed.get(obj).copied().unwrap_or(*obj);
        }
        if let Some(obj) = self.portal.as_mut().and_then(|portal| portal.to.as_mut()) {
            *obj = renamed.get(obj).copied().unwrap_or(*obj);
        }
        for target in self.camera_rig.iter_mut().flat_map(|rig| rig.targets.iter_mut()) {
            *target = renamed.get(target).copied().unwrap_or(*target);
        }
        if let Some(follows) = self.camera_follows.as_mut() {
            follows.0 = renamed.get(&follows.0).copied().unwrap_or(follows.0);
        }
    }

    pub fn apply(&self, world: &mut World, entity: Entity) {
        if let Some(name) = world.get_mut::<Name>(entity) {
            name.0.clone_from(&self.name);
        }
        if let Some(transform) = world.get_mut::<Transform>(entity) {
            *transform = self.transform;
        }
        put(world, entity, self.persistent.then_some(ScenePersistence));
        put(world, entity, (!self.active).then_some(Inactive));
        put(world, entity, Some(self.off).filter(|off| !off.is_empty()));
        put(world, entity, self.layer);
        put(world, entity, self.renderer);
        put(world, entity, self.light.as_deref().copied());
        put(world, entity, self.camera);
        put(world, entity, self.audio.as_deref().copied());
        put(world, entity, self.listener.then_some(AudioListener));
        put(world, entity, self.lod_group.as_deref().cloned());
        put(world, entity, self.collider.as_deref().copied());
        put(world, entity, self.rigidbody.as_deref().copied());
        put(world, entity, self.character.as_deref().copied());
        put(world, entity, self.wind_zone.as_deref().copied());
        put(world, entity, self.voxel_rope.as_deref().copied());
        put(world, entity, self.particles.as_deref().copied());
        put(world, entity, self.force_field);
        put(world, entity, self.smoke.as_deref().copied());
        put(world, entity, self.mist.as_deref().copied());
        put(world, entity, self.voxel_volume.as_deref().map(|parts| parts.0.clone()));
        put(world, entity, self.voxel_volume.as_deref().map(|parts| parts.1.clone()));
        put(world, entity, self.ui_panel.as_deref().copied());
        put(world, entity, self.screen_ui);
        put(world, entity, self.localized_text.as_deref().cloned());
        put(world, entity, self.map.as_deref().cloned());
        put(world, entity, self.map_marker.as_deref().cloned());
        put(world, entity, self.climate);
        put(world, entity, self.storms);
        put(world, entity, self.heat_source);
        put(world, entity, self.heat_zone);
        put(world, entity, self.heat_body.as_deref().cloned());
        put(world, entity, self.net);
        put(world, entity, self.animator.as_deref().cloned());
        put(world, entity, self.mob_motion.as_deref().cloned());
        put(world, entity, self.block_mob.as_deref().cloned());
        put(world, entity, self.nav_agent.as_deref().cloned());
        put(world, entity, self.nav_area);
        put(world, entity, self.nav_link);
        put(world, entity, self.ground_fit.clone());
        put(world, entity, self.streams_with_ground);
        put(world, entity, self.road.clone());
        put(world, entity, self.area_fill.clone());
        put(world, entity, self.world_area.clone());
        put(world, entity, self.area_defaults.clone());
        put(world, entity, self.route.clone());
        put(world, entity, self.route_stop.clone());
        put(world, entity, self.placement);
        put(world, entity, self.prefab_brush.clone());
        put(world, entity, self.walkable);
        put(world, entity, self.nav_obstacle);
        put(world, entity, self.crowd_member);
        put(world, entity, self.motion_matcher.as_deref().cloned());
        put(world, entity, self.bone_attachment.as_deref().cloned());
        put(world, entity, self.first_person.as_deref().cloned());
        put(world, entity, self.gun.as_deref().cloned());
        put(world, entity, self.gun_holder.as_deref().cloned());
        put(world, entity, self.gun_part.as_deref().cloned());
        put(world, entity, self.ocean.as_deref().copied());
        put(world, entity, self.pool.as_deref().copied());
        put(world, entity, self.dry_area.as_deref().copied());
        put(world, entity, self.path.as_deref().cloned());
        put(world, entity, self.stream.as_deref().copied());
        put(world, entity, self.buoyancy.as_deref().copied());
        put(world, entity, self.seasons.as_deref().copied());
        put(world, entity, self.foliage_interaction);
        put(world, entity, self.track_maker);
        put(world, entity, self.water_wake);
        put(world, entity, self.cave_shape);
        put(world, entity, self.cave_exit);
        put(world, entity, self.foliage.as_deref().map(|(foliage, ..)| foliage.clone()));
        put(world, entity, self.foliage.as_deref().map(|(_, plants, _)| plants.clone()));
        put(world, entity, self.foliage.as_deref().map(|(.., source)| source.clone()));
        put(world, entity, self.model.as_deref().map(|(drawn, _)| drawn.clone()));
        put(world, entity, self.model.as_deref().map(|(_, source)| source.clone()));
        // The blend shapes it wears are those its scene keeps.
        let shapes = self.model.as_deref().map(|(_, source)| source.0.shapes.clone()).filter(|shapes| !shapes.is_empty());
        put(world, entity, shapes.map(|weights| voxear_render::BlendShapes { weights }));
        let terrain = self.terrain.as_deref();
        put(world, entity, terrain.map(|state| state.terrain.clone()));
        put(world, entity, terrain.and_then(|state| state.look.clone()));
        put(world, entity, terrain.and_then(|state| state.asset.clone()));
        put(world, entity, terrain.and_then(|state| state.source.clone()));
        let blocks = self.block_world.as_deref();
        put(world, entity, blocks.map(|state| state.blocks.clone()));
        put(world, entity, blocks.and_then(|state| state.look.clone()));
        put(world, entity, blocks.and_then(|state| state.asset.clone()));
        put(world, entity, blocks.and_then(|state| state.source.clone()));
        put(world, entity, self.joint.as_deref().copied());
        put(world, entity, self.portal.as_deref().copied());
        put(world, entity, self.portal_into.as_deref().cloned());
        put(world, entity, self.post_volume.as_deref().cloned());
        put(world, entity, self.camera_follows);
        put(world, entity, self.camera_rig.as_deref().cloned());
        put(world, entity, self.distortion.as_deref().copied());
        put(world, entity, self.decal.as_deref().copied());
        put(world, entity, self.sprite_renderer.as_deref().copied());
        put(world, entity, self.sprite_animator.as_deref().copied());
        put(world, entity, self.grid.as_deref().copied());
        put(world, entity, self.tilemap.as_deref().cloned());
        put(world, entity, self.tilemap_collider2d.as_deref().copied());
        put(world, entity, self.light2d.as_deref().cloned());
        put(world, entity, self.shadow_caster2d.as_deref().cloned());
        put(world, entity, self.pixel_perfect_camera.as_deref().copied());
        put(world, entity, self.collider2d.as_deref().copied());
        put(world, entity, self.rigidbody2d.as_deref().copied());
        put(world, entity, self.vehicle.as_deref().copied());
        put(world, entity, self.wheel.as_deref().copied());
        put(world, entity, self.behaviours.clone());
        put(world, entity, self.locks.as_deref().cloned());
    }
}

/// Gives the Obj the component, or takes it away, unless that is how it is.
fn put<T: Component + PartialEq>(world: &mut World, entity: Entity, component: Option<T>) {
    if world.get::<T>(entity) == component.as_ref() {
        return;
    }
    match component {
        Some(component) => {
            world.insert(entity, component);
        }
        None => {
            world.remove::<T>(entity);
        }
    }
}

/// One step.
#[derive(Debug)]
pub enum Edit {
    /// An Obj's name or Transform changed.
    Changed { entity: Entity, before: ObjState, after: ObjState },
    /// Objs made or deleted. Undo and redo each take them away or bring
    /// them back; `taken` holds them while they are away.
    Exists { root: Entity, taken: Option<Taken> },
    /// An Obj moved to another parent.
    Moved { entity: Entity, before: Placing, after: Placing },
    /// Edits that are one step, such as values kept from play.
    Group(Vec<Edit>),
    /// Objs linked to prefab instances otherwise, as unpacking one does.
    Linked(Vec<Link>),
    /// A world of blocks' painted maps changed by a stroke: the world, and
    /// its maps before and after.
    Painted {
        world: voxear_assets::AssetGuid,
        before: std::sync::Arc<voxear_terrain::generate::painted::PaintedMaps>,
        after: std::sync::Arc<voxear_terrain::generate::painted::PaintedMaps>,
    },
    /// A settings file of the project changed in place, as the Lighting page
    /// changes lighting settings and look packs: its text before and after.
    File { path: std::path::PathBuf, before: String, after: String },
    /// The active scene's own lighting changed, as the Lighting page changes
    /// it while the scene names no lighting settings: before and after.
    OwnLighting { before: voxear_engine::lighting::LightingFile, after: voxear_engine::lighting::LightingFile },
    /// A Voxel Volume changed by a stroke of its brush: the volume before
    /// and after, which share their edits and changes with it, how many
    /// edits its scene kept before, and those the stroke added. A whole
    /// snapshot of the Obj copies every edit its scene keeps, tens of
    /// thousands in a large level.
    VoxelStroke(Box<VoxelStroke>),
}

/// A Voxel Volume's stroke, as [`Edit::VoxelStroke`] keeps it.
#[derive(Debug)]
pub struct VoxelStroke {
    pub entity: Entity,
    pub before: voxear_render::VoxelVolume,
    pub after: voxear_render::VoxelVolume,
    pub kept: usize,
    pub added: Vec<voxear_engine::voxel_volumes::VoxelEditData>,
}

impl VoxelStroke {
    /// Notes the volume of `entity` before a stroke: none where it has none.
    pub fn start(world: &World, entity: Entity) -> Option<(Entity, voxear_render::VoxelVolume, usize)> {
        let volume = world.get::<voxear_render::VoxelVolume>(entity)?.clone();
        let kept = world
            .get::<voxear_engine::voxel_volumes::VoxelVolumeSource>(entity)
            .map_or(0, |source| source.0.edits.len());
        Some((entity, volume, kept))
    }

    /// The stroke from `start` to the volume as it is now: none where it
    /// changed nothing.
    pub fn of(world: &World, (entity, before, kept): (Entity, voxear_render::VoxelVolume, usize)) -> Option<Self> {
        let after = world.get::<voxear_render::VoxelVolume>(entity)?.clone();
        let source = world.get::<voxear_engine::voxel_volumes::VoxelVolumeSource>(entity);
        let added = source.map(|source| source.0.edits.get(kept..).unwrap_or_default().to_vec()).unwrap_or_default();
        let same = before.edits.same(&after.edits)
            && std::sync::Arc::ptr_eq(&before.changes, &after.changes)
            && added.is_empty();
        (!same).then_some(Self { entity, before, after, kept, added })
    }

    /// Puts the volume back as it was before the stroke, or after it.
    fn apply(&self, world: &mut World, undo: bool) {
        if let Some(volume) = world.get_mut::<voxear_render::VoxelVolume>(self.entity) {
            *volume = if undo { self.before.clone() } else { self.after.clone() };
        }
        if let Some(source) = world.get_mut::<voxear_engine::voxel_volumes::VoxelVolumeSource>(self.entity) {
            source.0.edits.truncate(self.kept);
            if !undo {
                source.0.edits.extend(self.added.iter().cloned());
            }
        }
    }
}

/// An Obj's link to a prefab instance, before and after: the instance it
/// is in, and the prefab it is the root of an instance of.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub entity: Entity,
    pub before: (Option<FromPrefab>, Option<PrefabInstance>),
    pub after: (Option<FromPrefab>, Option<PrefabInstance>),
}

impl Link {
    /// Puts the link on, as it is before the change or after.
    pub fn apply(&self, world: &mut World, after: bool) {
        let (from, instance) = if after { &self.after } else { &self.before };
        match from {
            Some(from) => world.insert(self.entity, from.clone()),
            None => world.remove::<FromPrefab>(self.entity).is_some(),
        };
        match instance {
            Some(instance) => world.insert(self.entity, *instance),
            None => world.remove::<PrefabInstance>(self.entity).is_some(),
        };
    }

    fn remap(&mut self, renamed: &HashMap<Entity, Entity>) {
        let follow = |entity: &mut Entity| *entity = renamed.get(entity).copied().unwrap_or(*entity);
        follow(&mut self.entity);
        for from in [&mut self.before.0, &mut self.after.0].into_iter().flatten() {
            follow(&mut from.instance);
        }
    }
}

impl Edit {
    /// Takes the edit back, or makes it again. Returns the Obj to select,
    /// if any, and the new entity of each Obj brought back.
    fn apply(
        &mut self,
        game: &mut Game,
        renderer: Option<&mut Renderer>,
        undo: bool,
    ) -> (Option<Entity>, HashMap<Entity, Entity>) {
        match self {
            Edit::Changed { entity, before, after } => {
                (if undo { before } else { after }).apply(&mut game.engine.world, *entity);
                (Some(*entity), HashMap::new())
            }
            Edit::Exists { root, taken } => match taken.take() {
                Some(away) => match objs::bring_back(game, renderer, &away) {
                    Ok(renamed) => (renamed.get(root).copied(), renamed),
                    Err(error) => {
                        tracing::error!("could not bring the Objs back: {error:#}");
                        *taken = Some(away);
                        (None, HashMap::new())
                    }
                },
                None => {
                    *taken = Some(objs::take(game, *root));
                    (None, HashMap::new())
                }
            },
            Edit::Moved { entity, before, after } => {
                (if undo { before } else { after }).apply(game, *entity);
                (Some(*entity), HashMap::new())
            }
            Edit::Linked(links) => {
                links.iter().for_each(|link| link.apply(&mut game.engine.world, !undo));
                (links.first().map(|link| link.entity), HashMap::new())
            }
            Edit::File { path, before, after } => {
                if let Err(error) = std::fs::write(&*path, if undo { &*before } else { &*after }) {
                    tracing::error!("could not write {}: {error}", path.display());
                }
                settings_file_changed(game, path);
                (None, HashMap::new())
            }
            Edit::Painted { world, before, after } => {
                if let Some(painted) = game.content.painted(*world, true) {
                    painted.set(if undo { before.clone() } else { after.clone() });
                }
                (None, HashMap::new())
            }
            Edit::VoxelStroke(stroke) => {
                stroke.apply(&mut game.engine.world, undo);
                (Some(stroke.entity), HashMap::new())
            }
            Edit::OwnLighting { before, after } => {
                let own = if undo { &*before } else { &*after };
                if let Err(error) = game.levels.set_own_lighting(&mut game.engine, own) {
                    tracing::error!("could not change the scene's lighting: {error:#}");
                }
                (None, HashMap::new())
            }
            Edit::Group(edits) => {
                let mut renderer = renderer;
                let (mut selected, mut renamed) = (None, HashMap::new());
                let order: Vec<usize> =
                    if undo { (0..edits.len()).rev().collect() } else { (0..edits.len()).collect() };
                for index in order {
                    let (select, more) = edits[index].apply(game, renderer.as_deref_mut(), undo);
                    edits.iter_mut().for_each(|edit| edit.remap(&more));
                    renamed.extend(more);
                    selected = select.or(selected);
                }
                (selected, renamed)
            }
        }
    }

    /// Follows Objs brought back as new entities.
    fn remap(&mut self, renamed: &HashMap<Entity, Entity>) {
        if renamed.is_empty() {
            return;
        }
        let follow = |entity: &mut Entity| *entity = renamed.get(entity).copied().unwrap_or(*entity);
        match self {
            Edit::Changed { entity, before, after } => {
                follow(entity);
                before.remap(renamed);
                after.remap(renamed);
            }
            Edit::Exists { root, taken } => {
                follow(root);
                if let Some(taken) = taken {
                    taken.remap(renamed);
                }
            }
            Edit::Moved { entity, before, after } => {
                follow(entity);
                before.remap(renamed);
                after.remap(renamed);
            }
            Edit::Group(edits) => edits.iter_mut().for_each(|edit| edit.remap(renamed)),
            Edit::Linked(links) => links.iter_mut().for_each(|link| link.remap(renamed)),
            Edit::VoxelStroke(stroke) => follow(&mut stroke.entity),
            Edit::File { .. } | Edit::OwnLighting { .. } | Edit::Painted { .. } => {}
        }
    }
}

/// A settings file written back by undo or redo: the lighting read again,
/// and a look pack worn again, as they now are.
fn settings_file_changed(game: &mut Game, path: &std::path::Path) {
    let done = match path.extension().and_then(|e| e.to_str()) {
        Some("lookpack") => {
            game.content.forget_kind(voxear_assets::AssetKind::LookPack);
            let worn = voxear_engine::look_packs::worn(&game.engine.world).map(str::to_string);
            match worn {
                Some(reference) => {
                    voxear_engine::look_packs::wear(&mut game.engine.world, &mut game.content, &reference)
                }
                None => Ok(()),
            }
        }
        _ => {
            game.content.forget_kind(voxear_assets::AssetKind::Lighting);
            game.levels.refresh_lighting(&mut game.engine, &mut game.content)
        }
    };
    if let Err(error) = done {
        tracing::error!("{error:#}");
    }
}

#[derive(Default)]
pub struct History {
    done: Vec<(Edit, Instant)>,
    undone: Vec<Edit>,
}

impl History {
    /// Notes an edit already made. A change to the same Obj soon after the
    /// last becomes part of it; a new edit means nothing is left to redo.
    pub fn record(&mut self, edit: Edit) {
        self.undone.clear();
        let now = Instant::now();
        if let (Some((Edit::Changed { entity: last, after, .. }, at)), Edit::Changed { entity, after: next, .. }) =
            (self.done.last_mut(), &edit)
            && last == entity
            && now.duration_since(*at) < MERGE_WITHIN
        {
            after.clone_from(next);
            *at = now;
            return;
        }
        self.done.push((edit, now));
    }

    /// Notes an edit that is a step of its own, such as a drag of a handle,
    /// never merged with the one before.
    pub fn record_step(&mut self, edit: Edit) {
        self.undone.clear();
        self.done.push((edit, Instant::now() - MERGE_WITHIN));
    }

    /// Whether the last step to undo is a settings file's.
    pub fn next_undo_is_file(&self) -> bool {
        matches!(self.done.last(), Some((Edit::File { .. }, _)))
    }

    /// Whether the last step to redo is a settings file's.
    pub fn next_redo_is_file(&self) -> bool {
        matches!(self.undone.last(), Some(Edit::File { .. }))
    }

    /// Takes back the last edit. `None` when there is none; otherwise the
    /// Obj to select, if any.
    pub fn undo(&mut self, game: &mut Game, renderer: Option<&mut Renderer>) -> Option<Option<Entity>> {
        let (mut edit, _) = self.done.pop()?;
        let (selected, renamed) = edit.apply(game, renderer, true);
        self.undone.push(edit);
        self.remap(&renamed);
        Some(selected)
    }

    /// Makes the last undone edit again. `None` when there is none;
    /// otherwise the Obj to select, if any.
    pub fn redo(&mut self, game: &mut Game, renderer: Option<&mut Renderer>) -> Option<Option<Entity>> {
        let mut edit = self.undone.pop()?;
        let (selected, renamed) = edit.apply(game, renderer, false);
        // Not merged with what came before, so it undoes on its own again.
        self.done.push((edit, Instant::now() - MERGE_WITHIN));
        self.remap(&renamed);
        Some(selected)
    }

    /// How many steps there are to undo.
    pub fn depth(&self) -> usize {
        self.done.len()
    }

    /// How many steps there are to redo.
    pub fn redo_depth(&self) -> usize {
        self.undone.len()
    }

    /// Makes the steps recorded since there were `depth` of them one step,
    /// as a tool's batch of calls is undone at once.
    pub fn group_since(&mut self, depth: usize) {
        if self.done.len() <= depth + 1 {
            return;
        }
        let steps: Vec<Edit> = self.done.drain(depth..).map(|(edit, _)| edit).collect();
        self.done.push((Edit::Group(steps), Instant::now() - MERGE_WITHIN));
    }

    /// Forgets everything, as when another level opens and the Objs go.
    pub fn clear(&mut self) {
        self.done.clear();
        self.undone.clear();
    }

    fn remap(&mut self, renamed: &HashMap<Entity, Entity>) {
        self.done.iter_mut().for_each(|(edit, _)| edit.remap(renamed));
        self.undone.iter_mut().for_each(|edit| edit.remap(renamed));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::objs::tests::{game, named};

    fn moved(game: &mut Game, entity: Entity, x: f32, history: &mut History) {
        let world = &mut game.engine.world;
        let before = ObjState::of(world, entity).unwrap();
        world.get_mut::<Transform>(entity).unwrap().position.x = x;
        let after = ObjState::of(world, entity).unwrap();
        history.record(Edit::Changed { entity, before, after });
    }

    #[test]
    fn changes_undo_redo_and_merge_while_typing() {
        let (_dir, mut game) = game();
        let entity = named(&game, "Crate").unwrap();
        let x = |game: &Game| game.engine.world.get::<Transform>(entity).unwrap().position.x;
        let mut history = History::default();
        moved(&mut game, entity, 1.0, &mut history);
        moved(&mut game, entity, 12.0, &mut history);
        assert_eq!(history.undo(&mut game, None), Some(Some(entity)));
        assert_eq!(x(&game), 0.0, "typing 1 then 12 is one step");
        assert_eq!(history.redo(&mut game, None), Some(Some(entity)));
        assert_eq!(x(&game), 12.0);
        assert!(history.undo(&mut game, None).is_some());
        assert!(history.undo(&mut game, None).is_none(), "nothing more to undo");
        moved(&mut game, entity, 3.0, &mut history);
        assert!(history.redo(&mut game, None).is_none(), "a new edit leaves nothing to redo");
    }

    #[test]
    fn a_voxel_stroke_undoes_and_redoes_its_edits_and_keeps_only_those_it_added() {
        use voxear_engine::voxel_volumes::{VoxelEditData, VoxelVolumeSource};
        let (_dir, mut game) = game();
        let entity = named(&game, "Crate").unwrap();
        let world = &mut game.engine.world;
        let kept = vec![VoxelEditData::ball([1.0, 2.0, 3.0], 1.0, None); 3];
        let size = voxear_core::math::Vec3::new(16.0, 100.0, 16.0);
        let volume = voxear_render::VoxelVolume { endless: true, size, ..voxear_render::VoxelVolume::default() };
        let at = world.get::<Transform>(entity).unwrap().position + voxear_core::math::Vec3::Y;
        let data = voxear_engine::voxel_volumes::VoxelVolumeData { edits: kept, ..Default::default() };
        world.insert(entity, (volume, VoxelVolumeSource(data)));
        let edits = |game: &Game| {
            let world = &game.engine.world;
            (
                world.get::<voxear_render::VoxelVolume>(entity).unwrap().edits.len(),
                world.get::<VoxelVolumeSource>(entity).unwrap().0.edits.len(),
            )
        };
        let start = VoxelStroke::start(&game.engine.world, entity).unwrap();
        for k in 0..2 {
            let data = VoxelEditData::ball((at + voxear_core::math::Vec3::X * k as f32).to_array(), 0.5, None);
            voxear_engine::voxel_volumes::shape_edit(&mut game.engine.world, &data, Some(entity));
        }
        let stroke = VoxelStroke::of(&game.engine.world, start).expect("the stroke changed it");
        assert_eq!(stroke.added.len(), 2, "only what the stroke added is kept");
        let mut history = History::default();
        history.record_step(Edit::VoxelStroke(Box::new(stroke)));
        assert_eq!(edits(&game), (2, 5));
        assert_eq!(history.undo(&mut game, None), Some(Some(entity)));
        assert_eq!(edits(&game), (0, 3), "as before the stroke");
        assert_eq!(history.redo(&mut game, None), Some(Some(entity)));
        assert_eq!(edits(&game), (2, 5), "as after it");
        let unchanged = VoxelStroke::start(&game.engine.world, entity).unwrap();
        assert!(VoxelStroke::of(&game.engine.world, unchanged).is_none(), "a stroke that changed nothing is no step");
    }

    #[test]
    fn steps_follow_objs_that_undo_brings_back() {
        let (_dir, mut game) = game();
        let mut history = History::default();
        let (lid, box_) = (named(&game, "Lid").unwrap(), named(&game, "Box").unwrap());
        moved(&mut game, lid, 5.0, &mut history);
        // The Lid is deleted, then the Box it was in.
        for entity in [lid, box_] {
            let taken = objs::take(&mut game, entity);
            history.record(Edit::Exists { root: entity, taken: Some(taken) });
        }
        assert!(named(&game, "Box").is_none());

        assert_eq!(history.undo(&mut game, None), Some(named(&game, "Box")), "the Box is back, and selected");
        assert!(history.undo(&mut game, None).is_some());
        let (new_lid, new_box) = (named(&game, "Lid").unwrap(), named(&game, "Box").unwrap());
        let parent = game.engine.world.get::<voxear_scene::Parent>(new_lid).map(|p| p.0);
        assert_eq!(parent, Some(new_box), "the Lid went back into the new Box");
        assert_eq!(game.engine.world.get::<Transform>(new_lid).unwrap().position.x, 5.0);
        assert_eq!(history.undo(&mut game, None), Some(Some(new_lid)), "the move before follows the new Lid");
        assert_eq!(game.engine.world.get::<Transform>(new_lid).unwrap().position.x, 0.0);

        assert!(history.redo(&mut game, None).is_some());
        assert!(history.redo(&mut game, None).is_some());
        assert!(named(&game, "Lid").is_none(), "redo deletes it again");
    }
}
