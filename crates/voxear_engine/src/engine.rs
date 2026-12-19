use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, bail};
use voxear_core::{math::IVec3, profile_scope, profiling, time::Time};
use voxear_ecs::{Entity, Schedule, World};
use voxear_scene::{
    AttachedBehaviour, BehaviourHandle, Callbacks, BehaviourHost, BehaviourSpec, Behaviours, Destroying, InstanceMarker,
    Lifecycle, Name, Parent, Phase, Placement, SceneComponents, Transform, WorldOrigin, propagate_transforms,
    register_obj_components,
};
use voxear_render::Seasons;
use voxear_scripting::{PhysicsEventData, Reloaded, ScriptRuntime};

use crate::{
    physics::{PhysicsEvent, PhysicsScene},
    physics2d::{PhysicsEvent2D, PhysicsScene2D},
    prefab::{FromPrefab, PrefabInstance, Template},
};

/// Engine stages in run order. Behaviour callbacks run alongside them: see
/// [`Engine::tick`].
pub const STAGES: &[&str] = &["First", "FixedUpdate", "Update", "PostUpdate", "Last"];
/// Whether the world is being edited rather than played, for the engine's
/// own systems that only run in play, such as a First-Person View's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditMode(pub bool);

/// Whether a world is being edited rather than played.
pub fn editing(world: &World) -> bool {
    world.resource::<EditMode>().is_some_and(|mode| mode.0)
}

/// The stage after animation where systems change the pose: inverse
/// kinematics, a first-person view, guns held. The engine's own run first,
/// then behaviours' `PoseUpdate` and C#'s `Stage.Pose` systems, so they see
/// where the camera and the bones are. It comes between C#'s other stages,
/// so it is not one of [`STAGES`].
pub const POSE: &str = "Pose";

/// C#'s `Stage.Pose`, numbered after the stages in [`STAGES`].
const SCRIPT_POSE: usize = 5;

/// Fixed steps allowed per frame, so a slow frame cannot snowball into
/// ever more catch-up work, unless the project says otherwise.
const MAX_FIXED_STEPS: u32 = 5;

/// The simulation: world, systems, behaviours and time. Rendering and
/// windowing sit outside so the same engine runs headless, in the player and
/// in the editor.
/// How fast the game's time goes, as a world resource the engine takes up
/// each frame (see [`Engine::set_time_scale`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeScale(pub f32);

impl TimeScale {
    /// The most time may be sped up by.
    pub const MOST: f32 = 100.0;

    pub fn new(scale: f32) -> Self {
        Self(if scale.is_finite() { scale.clamp(0.0, Self::MOST) } else { 1.0 })
    }
}

pub struct Engine {
    pub world: World,
    pub schedule: Schedule,
    lifecycle: Lifecycle,
    scripts: Option<ScriptRuntime>,
    time: Time,
    fixed_accumulator: f32,
    /// The longest a frame counts as, in seconds, and the most fixed steps
    /// a frame runs (see `crate::project::TimeSettings`).
    longest_frame: f32,
    most_fixed_steps: u32,
    /// The editor's edit mode: behaviours are kept as data, and no script runs.
    edit_mode: bool,
    /// The contacts and trigger crossings this frame's physics steps found.
    physics_events: Vec<PhysicsEvent>,
    physics_events_2d: Vec<PhysicsEvent2D>,
}

/// An Obj's behaviours and C# components in edit mode, as data: what the
/// Inspector shows and a save writes, with no C# instance behind them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EditBehaviours(pub Vec<BehaviourSpec>);
impl voxear_ecs::Component for EditBehaviours {}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        crate::lights::register();
        crate::particles::register();
        crate::smoke::register();
        crate::voxel_volumes::register();
        crate::mist::register();
        crate::cameras::register();
        crate::portals::register();
        crate::dimension_scripts::register();
        crate::reflection_probes::register();
        crate::water_trails::register();
        crate::dry_areas::register();
        crate::reverb_probes::register();
        crate::lightmaps::register();
        crate::ui_panels::register();
        crate::screen_ui::register();
        crate::localized_text::register();
        crate::map::register();
        crate::heat::scripts::register();
        crate::storms::scripts::register();
        crate::post_scripts::register();
        crate::script_components::register();
        crate::foliage_scripts::register();
        crate::first_person::register();
        crate::animation::bones::register();
        crate::animation::pose_ops::register();
        crate::mesh_boxes::register();
        crate::model_renderers::register();
        crate::shader_globals::register();
        crate::obj_hierarchy::register();
        crate::guns::register();
        crate::net::register();
        crate::lobby::register();
        crate::animation::register();
        crate::animation::register_graph_scripts();
        crate::animation::register_bone_attachments();
        crate::animation::register_mob_motion();
        crate::block_mob::register();
        crate::nav_agent::register();
        crate::nav_obstacle::register();
        crate::camera_rigs::register();
        crate::crowds::register();
        voxear_scripting::set_kind_texts(voxear_scripting::ComponentKind::Vehicle, voxear_scripting::vehicle_curve_texts);
        let mut world = World::new();
        register_obj_components(&mut world);
        world.register_named_component::<PrefabInstance>("Voxear.PrefabInstance");
        world.register_named_component::<FromPrefab>("Voxear.FromPrefab");
        let mut schedule = Schedule::new(&[STAGES, &[POSE]].concat());
        // Each system is a profiling sample by its name, begun and ended alike.
        schedule.set_system_timer(Some((
            |name| {
                if profiling::active() {
                    profiling::Marker::new(name).begin();
                }
            },
            || {
                if profiling::active() {
                    profiling::end();
                }
            },
        )));
        schedule.add_system("Update", "first-person look", crate::first_person::look);
        schedule.add_system(POSE, "first-person view", crate::first_person::place);
        schedule.add_system(POSE, "guns held", crate::guns::holder::hold);
        schedule.add_system("PostUpdate", "propagate transforms", propagate_transforms);
        Self {
            world,
            schedule,
            lifecycle: Lifecycle::new(),
            scripts: None,
            time: Time::default(),
            fixed_accumulator: 0.0,
            longest_frame: voxear_core::time::MAX_DELTA,
            most_fixed_steps: MAX_FIXED_STEPS,
            edit_mode: false,
            physics_events: Vec::new(),
            physics_events_2d: Vec::new(),
        }
    }

    /// Edit mode, as in Unity's editor when not playing: Objs load with their
    /// behaviours as [`EditBehaviours`], and no script runs, so a project
    /// opens without its scripts built. Play starts and ends with physics
    /// made afresh.
    pub fn set_edit_mode(&mut self, edit_mode: bool) {
        if edit_mode != self.edit_mode {
            self.world.remove_resource::<PhysicsScene>();
            self.world.remove_resource::<PhysicsScene2D>();
            self.world.remove_resource::<crate::tick_smoothing::TickSmoothing>();
        }
        self.edit_mode = edit_mode;
        self.world.insert_resource(EditMode(edit_mode));
    }

    pub fn is_edit_mode(&self) -> bool {
        self.edit_mode
    }

    pub fn set_scripts(&mut self, scripts: ScriptRuntime) {
        self.scripts = Some(scripts);
    }

    pub fn scripts(&self) -> Option<&ScriptRuntime> {
        self.scripts.as_ref()
    }

    pub fn scripts_mut(&mut self) -> Option<&mut ScriptRuntime> {
        self.scripts.as_mut()
    }

    /// Runs a scripts' `[Command]` method against this engine's world, as
    /// the editor's palette does while playing.
    pub fn run_command(&mut self, type_name: &str, method: &str) -> anyhow::Result<()> {
        let scripts = self.scripts.as_mut().ok_or_else(|| anyhow::anyhow!("the scripts are not running"))?;
        let ran = scripts.run_command(&mut self.world, type_name, method);
        let doomed = scripts.take_obj_destroys();
        self.destroy_objs(&doomed);
        ran
    }

    /// Makes a tool's call of a scripts' `[Call]` method against this
    /// engine's world, as while playing: what it returned, as JSON (see
    /// [`ScriptRuntime::game_call`]).
    pub fn game_call(&mut self, type_name: &str, method: &str, args: &str) -> anyhow::Result<String> {
        let scripts = self.scripts.as_mut().ok_or_else(|| anyhow::anyhow!("the scripts are not running"))?;
        let ran = scripts.game_call(&mut self.world, type_name, method, args);
        let doomed = scripts.take_obj_destroys();
        self.destroy_objs(&doomed);
        ran
    }

    /// Runs a check a guide's step names against this engine's world, as
    /// while playing (see [`ScriptRuntime::run_check`]).
    pub fn run_check(&mut self, type_name: &str, method: &str) -> anyhow::Result<Result<(), String>> {
        let scripts = self.scripts.as_mut().ok_or_else(|| anyhow::anyhow!("the scripts are not running"))?;
        scripts.run_check(&mut self.world, type_name, method)
    }

    /// The running behaviours' fields as they are now, for the Inspector
    /// while the game plays (see [`ScriptRuntime::live_fields`]).
    pub fn live_fields(&mut self, handles: &[BehaviourHandle]) -> anyhow::Result<Vec<Option<toml::Table>>> {
        let scripts = self.scripts.as_mut().ok_or_else(|| anyhow::anyhow!("the scripts are not running"))?;
        scripts.live_fields(&mut self.world, handles)
    }

    /// Every field of a behaviour on `entity`, private and unsaved ones too,
    /// for the Inspector's Debug mode: the running instance's while the game
    /// plays (see [`ScriptRuntime::debug_fields`]).
    pub fn debug_fields(
        &mut self,
        entity: Entity,
        spec: &voxear_scene::BehaviourSpec,
        handle: Option<BehaviourHandle>,
    ) -> anyhow::Result<(bool, Vec<voxear_scripting::DebugField>)> {
        let scripts = self.scripts.as_mut().ok_or_else(|| anyhow::anyhow!("the scripts are not running"))?;
        scripts.debug_fields(&mut self.world, entity, spec, handle)
    }

    /// Sets a running behaviour's field, as the Inspector edits it while the
    /// game plays.
    pub fn set_live_field(&mut self, handle: BehaviourHandle, field: &str, value: &toml::Value) -> anyhow::Result<()> {
        let scripts = self.scripts.as_mut().ok_or_else(|| anyhow::anyhow!("the scripts are not running"))?;
        scripts.set_live_field(&mut self.world, handle, field, value)
    }

    /// Changes the scripts' loaded instance of the data asset `guid`, as
    /// the Inspector changed its file while the game plays (see
    /// [`ScriptRuntime::refill_data_asset`]). False without scripts, or when
    /// they have not loaded it.
    pub fn refill_data_asset(&mut self, guid: &str, changed: &toml::Table, reset: &[String]) -> anyhow::Result<bool> {
        let Some(scripts) = self.scripts.as_mut() else { return Ok(false) };
        scripts.refill_data_asset(&mut self.world, guid, changed, reset)
    }

    /// Draws the running behaviours' gizmos, as the editor's Scene views
    /// show them while the game plays, but for the types `hidden` names,
    /// with what its pointer does to their handles. `objs` are the Obj
    /// selected and the one under the pointer.
    pub fn draw_live_gizmos(
        &mut self,
        objs: (Option<Entity>, Option<Entity>),
        hidden: &[String],
        input: &voxear_scripting::HandleInput,
    ) -> anyhow::Result<voxear_scripting::GizmoAnswer> {
        let Some(scripts) = self.scripts.as_mut() else { return Ok(Default::default()) };
        scripts.draw_live_gizmos(&mut self.world, objs, hidden, input)
    }

    /// Calls a method that takes nothing on a running behaviour, as a
    /// `[Button]` or `[OnValueChanged]` does while the game plays.
    pub fn call_live(&mut self, handle: BehaviourHandle, method: &str) -> anyhow::Result<()> {
        let scripts = self.scripts.as_mut().ok_or_else(|| anyhow::anyhow!("the scripts are not running"))?;
        scripts.call_live(&mut self.world, handle, method)
    }

    /// The running scripts with the world they run on, for calls that need
    /// both, as the editor's windows written in C# do.
    pub fn scripts_and_world(&mut self) -> Option<(&mut ScriptRuntime, &mut World)> {
        Some((self.scripts.as_mut()?, &mut self.world))
    }

    /// Has the scripts make and fill the game UI's list rows (see
    /// [`crate::game_ui`]), lending `services` for their elements. Nothing
    /// without running scripts.
    pub fn fill_ui_rows(
        &mut self,
        services: &mut dyn voxear_scripting::ScriptServices,
        rows: &[voxear_scripting::RowWork],
    ) -> anyhow::Result<()> {
        let Some(scripts) = self.scripts.as_mut().filter(|_| !self.edit_mode) else { return Ok(()) };
        scripts.fill_rows(&mut self.world, services, rows)
    }

    /// Asks a behaviour's code what the Inspector wants, as for an Obj
    /// with no instance of it (see [`ScriptRuntime::inspector`]).
    pub fn ask_inspector(
        &mut self,
        entity: Entity,
        spec: &voxear_scene::BehaviourSpec,
        ask: voxear_scripting::InspectorAsk,
    ) -> anyhow::Result<voxear_scripting::InspectorAnswer> {
        let scripts = self.scripts.as_mut().ok_or_else(|| anyhow::anyhow!("the scripts are not running"))?;
        scripts.inspector(&mut self.world, entity, spec, ask)
    }

    /// Runs a line typed in a development build's console against the
    /// scripts (see [`ScriptRuntime::run_console`]). False when nothing has
    /// its first word as a name, or there are no scripts.
    pub fn run_console(&mut self, line: &str) -> anyhow::Result<bool> {
        let Some(scripts) = self.scripts.as_mut() else { return Ok(false) };
        let ran = scripts.run_console(&mut self.world, line);
        let doomed = scripts.take_obj_destroys();
        self.destroy_objs(&doomed);
        self.with_host(|lifecycle, host| lifecycle.apply_requests(host));
        ran
    }

    /// Asks the scripts to change level through `Level.LoadAsync`, so its
    /// events fire. False without scripts.
    pub fn switch_level_through_scripts(&mut self, level: &str) -> bool {
        let Some(scripts) = self.scripts.as_mut() else { return false };
        scripts.switch_level(&mut self.world, level);
        true
    }

    /// Loads the scripts' new build in place of the running one, keeping the
    /// game going, as Unity does when scripts change in play mode: enabled
    /// behaviours get OnDisable, are made again from their classes in the
    /// new build with their fields carried over, and get OnEnable; Awake and
    /// Start do not run again (see `ScriptRuntime::reload_game_assembly`).
    /// Each behaviour keeps its place in the lifecycle under its new class's
    /// callbacks and order, and one whose class is gone is dropped from its
    /// Obj. Does nothing without scripts, and fails, with nothing changed,
    /// when the new build cannot be loaded.
    pub fn reload_scripts(&mut self) -> Result<()> {
        let Some(scripts) = self.scripts.as_mut() else { return Ok(()) };
        let live = self.lifecycle.live();
        let reloaded = scripts.reload_game_assembly(&mut self.world, &live)?;
        let mut instances = HashSet::new();
        let mut changed = HashSet::new();
        for (&(handle, _), result) in live.iter().zip(reloaded) {
            let Some(entity) = self.lifecycle.entity(handle) else { continue };
            changed.insert(entity);
            match result {
                Reloaded::Kept { callbacks, order, is_instance } => {
                    self.lifecycle.retype(handle, callbacks, order);
                    if is_instance {
                        instances.insert(entity);
                    }
                }
                Reloaded::Gone => {
                    self.lifecycle.forget(handle);
                    if let Some(behaviours) = self.world.get_mut::<Behaviours>(entity) {
                        behaviours.0.retain(|b| b.handle != handle);
                    }
                }
            }
        }
        // A class may have become an IInstance, or stopped being one.
        for entity in changed {
            if !self.world.is_alive(entity) {
                continue;
            }
            if instances.contains(&entity) {
                self.world.insert(entity, InstanceMarker);
            } else {
                self.world.remove::<InstanceMarker>(entity);
            }
        }
        // What OnDisable and OnEnable asked for.
        self.with_host(|lifecycle, host| lifecycle.apply_requests(host));
        Ok(())
    }

    /// Ends the simulation as leaving play mode does: every Obj is
    /// destroyed, so its behaviours get OnDisable and OnDestroy and the
    /// scripts let go of them, and of the data assets they loaded. Returns
    /// the scripts, for the next run, since .NET starts only once per
    /// process.
    pub fn shutdown(&mut self) -> Option<ScriptRuntime> {
        let all: Vec<Entity> = self.world.query_ref::<Entity>().into_iter().collect();
        self.destroy_objs(&all);
        self.with_host(|lifecycle, host| lifecycle.end_of_frame(host));
        for entity in self.world.query_ref::<Entity>().with::<Destroying>().into_iter().collect::<Vec<_>>() {
            self.world.despawn(entity);
        }
        let mut scripts = self.scripts.take()?;
        if let Err(error) = scripts.forget_data_assets(&mut self.world) {
            tracing::warn!("{error:#}");
        }
        // Requests made on the way out belong to no run.
        scripts.take_obj_destroys();
        scripts.take_level_requests();
        scripts.take_lighting_requests();
        scripts.take_look_pack_requests();
        scripts.take_texture_pack_requests();
        Some(scripts)
    }

    pub fn time(&self) -> &Time {
        &self.time
    }

    /// Sets how long a fixed step is, in seconds, as a networked game's tick
    /// rate does.
    pub fn set_fixed_delta(&mut self, seconds: f32) {
        self.time.fixed_delta = seconds.clamp(1.0 / 480.0, 0.5);
    }

    /// Sets how fast the game's time goes, 1 as fast as real time and 0
    /// stopped, from the next frame, as `Time.TimeScale` does: frames' and
    /// fixed steps' time, not the unscaled time.
    pub fn set_time_scale(&mut self, scale: f32) {
        self.world.insert_resource(TimeScale::new(scale));
    }

    /// Sets the longest a frame counts as, in seconds, so a hitch does not
    /// throw everything forward, and the most fixed steps a frame runs.
    pub fn set_frame_limits(&mut self, longest: f32, fixed_steps: u32) {
        self.longest_frame = if longest.is_finite() { longest.clamp(0.01, 1.0) } else { voxear_core::time::MAX_DELTA };
        self.most_fixed_steps = fixed_steps.clamp(1, 60);
    }

    /// Creates an Obj and attaches behaviours by C# type name. Behaviours get
    /// their first callbacks at the next flush, as one batch.
    pub fn spawn_obj(&mut self, name: &str, transform: Transform, behaviours: &[String]) -> Result<Entity> {
        let entity = self.world.spawn((Name(name.to_string()), transform));
        let specs: Vec<BehaviourSpec> = behaviours.iter().map(|t| BehaviourSpec::new(t)).collect();
        self.attach_behaviours(entity, &specs)?;
        Ok(entity)
    }

    /// Spawns a template's Objs and attaches their behaviours, which start
    /// with the next batch, as a scene load does. Roots go under `parent`,
    /// and take `placement`, relative to it, when it is given.
    pub fn spawn_template(
        &mut self,
        template: &Template,
        parent: Option<Entity>,
        placement: Option<Placement>,
    ) -> Result<Vec<Entity>> {
        let entities = template.spawn_objs(&mut self.world, parent, placement);
        for (index, (obj, &entity)) in template.objs.iter().zip(&entities).enumerate() {
            let behaviours = template.behaviours(index, &entities);
            self.attach_behaviours(entity, &behaviours).with_context(|| format!("Obj {}", obj.name))?;
        }
        Ok(entities)
    }

    /// Spawns a prefab like Unity's `Instantiate`: every new behaviour gets
    /// Awake, then OnEnable, before this returns, and Start at the next
    /// flush. Returns the root.
    pub fn instantiate(
        &mut self,
        template: &Template,
        parent: Option<Entity>,
        placement: Option<Placement>,
    ) -> Result<Entity> {
        let root = template.root().context("the prefab has no Objs")?;
        let entities = self.spawn_template(template, parent, placement)?;
        let handles: Vec<BehaviourHandle> =
            entities.iter().filter_map(|e| self.world.get::<Behaviours>(*e)).flat_map(Behaviours::handles).collect();
        self.with_host(|lifecycle, host| lifecycle.activate(&handles, host));
        Ok(entities[root])
    }

    /// Attaches a behaviour by C# type name and runs its Awake and OnEnable
    /// before returning, like Unity's `AddComponent`.
    pub fn add_behaviour(&mut self, entity: Entity, type_name: &str) -> Result<BehaviourHandle> {
        let handles = self.attach_behaviours(entity, &[BehaviourSpec::new(type_name)])?;
        self.with_host(|lifecycle, host| lifecycle.activate(&handles, host));
        Ok(handles[0])
    }

    /// Enables or disables a running behaviour as its script setting
    /// `Enabled` does, for the Inspector's tick: it gets OnDisable, or
    /// OnEnable (and Start the first time), before the next frame's updates,
    /// and no updates while it is disabled. Does nothing without scripts.
    pub fn set_behaviour_enabled(&mut self, handle: BehaviourHandle, enabled: bool) {
        let Some(scripts) = self.scripts.as_mut() else { return };
        scripts.set_behaviour_enabled(&mut self.world, handle, enabled);
        self.with_host(|lifecycle, host| lifecycle.apply_requests(host));
    }

    /// Whether a running behaviour is enabled, as its `Enabled` says.
    pub fn is_behaviour_enabled(&self, handle: BehaviourHandle) -> bool {
        self.lifecycle.wants_enabled(handle)
    }

    /// Creates behaviours on an Obj and queues them for the next batch.
    fn attach_behaviours(&mut self, entity: Entity, specs: &[BehaviourSpec]) -> Result<Vec<BehaviourHandle>> {
        if specs.is_empty() {
            return Ok(Vec::new());
        }
        if self.edit_mode {
            match self.world.get_mut::<EditBehaviours>(entity) {
                Some(kept) => kept.0.extend(specs.iter().cloned()),
                None => {
                    self.world.insert(entity, EditBehaviours(specs.to_vec()));
                }
            }
            return Ok(Vec::new());
        }
        let Some(scripts) = self.scripts.as_mut() else {
            let name = self.world.get::<Name>(entity).map_or("An Obj", |n| n.0.as_str());
            bail!("{name} has behaviours but the project has no scripts");
        };

        // Components first, so every behaviour's Awake can read them.
        let (components, specs): (Vec<&BehaviourSpec>, Vec<&BehaviourSpec>) = specs.iter().partition(|s| s.component);
        for spec in &components {
            scripts.add_component(&mut self.world, spec, entity)?;
        }
        SceneComponents::record(&mut self.world, entity, components.into_iter().cloned());

        let mut attached = Vec::with_capacity(specs.len());
        let mut is_instance = false;
        for spec in specs {
            let created = scripts.create_behaviour(&mut self.world, spec, entity)?;
            is_instance |= created.is_instance;
            attached.push(AttachedBehaviour { handle: created.registration.handle, spec: spec.clone() });
            self.lifecycle.register(created.registration);
        }
        let handles = attached.iter().map(|b| b.handle).collect();
        match self.world.get_mut::<Behaviours>(entity) {
            Some(behaviours) => behaviours.0.extend(attached),
            None => {
                self.world.insert(entity, Behaviours(attached));
            }
        }
        if is_instance {
            self.world.insert(entity, InstanceMarker);
        }
        Ok(handles)
    }

    /// Destroys Objs and all their children at the end of the frame, after
    /// their behaviours' OnDisable and OnDestroy, like Unity's `Destroy`.
    /// They stop rendering immediately.
    pub fn destroy_objs(&mut self, roots: &[Entity]) {
        let mut children: HashMap<Entity, Vec<Entity>> = HashMap::new();
        for (child, parent) in self.world.query_ref::<(Entity, &Parent)>() {
            children.entry(parent.0).or_default().push(child);
        }
        let mut doomed = HashSet::new();
        let mut stack = roots.to_vec();
        while let Some(entity) = stack.pop() {
            if doomed.insert(entity) {
                stack.extend(children.get(&entity).into_iter().flatten());
            }
        }
        for entity in doomed {
            if !self.world.is_alive(entity) {
                continue;
            }
            if let Some(behaviours) = self.world.get::<Behaviours>(entity) {
                for handle in behaviours.handles().collect::<Vec<_>>() {
                    self.lifecycle.destroy(handle);
                }
            }
            self.world.insert(entity, Destroying);
        }
    }

    /// Advances one frame:
    ///
    /// 0. Scripts resume awaits that finished and run posted continuations.
    /// 1. `First` systems, then pending behaviours get Awake/OnEnable/Start
    ///    and OnUiBuilt, then OnUiBuilt where a UI Panel's document is new.
    /// 2. Fixed steps: FixedUpdate behaviours, then `FixedUpdate` systems.
    /// 3. Update behaviours, then `Update` systems.
    /// 4. LateUpdate behaviours, then `PostUpdate` systems.
    /// 5. Deferred destroys, then `Last` systems.
    ///
    /// A stage's systems are the scripts' C# systems, then the engine's.
    /// Anything created or enabled along the way is initialised before the
    /// next phase. Each step is a profiling sample (see
    /// `voxear_core::profiling`), with each behaviour's callback in it.
    pub fn tick(&mut self, unscaled_delta: f32) {
        if let Some(scale) = self.world.resource::<TimeScale>() {
            self.time.time_scale = scale.0;
        }
        self.time.advance_within(unscaled_delta, self.longest_frame);
        crate::portals::begin_frame(&mut self.world);
        self.physics_events.clear();
        self.physics_events_2d.clear();
        // Last frame's debug draw has been seen; its shapes count down.
        voxear_core::debug_draw::advance(self.time.delta);
        self.sync_script_time(self.time.delta);
        // The sea's long waves, where scripts and floating Objs ask about them.
        if crate::modules::has(&self.world, crate::modules::Module::Water) {
            profile_scope!("Sea");
            crate::water::update(&mut self.world, self.time.elapsed);
        }
        {
            profile_scope!("Weather");
            // Storms drift, and bring their weather to wherever the viewer is under them.
            crate::storms::update(&mut self.world, self.time.delta, !self.edit_mode);
            // The weather turns, and its rain and snow fall round the viewer.
            crate::weather::update(&mut self.world, self.time.delta);
        }
        {
            profile_scope!("Weather Maps");
            // What the weather leaves lying by place, what keeps it off, and how deep the sea is round the viewer.
            crate::weather_maps::update(&mut self.world, self.time.delta, !self.edit_mode);
        }
        // Endless Voxel Volumes' trees and crops keep to the World Areas as they are now.
        crate::voxel_volumes::sync_areas(&mut self.world);
        // Their trees felled come loose once worked out, and their cut grass, cover and crops fade away and grow back.
        crate::voxel_felling::finish_cuts(&mut self.world);
        crate::voxel_felling::tend_cuts(&mut self.world, self.time.delta);
        // Characters push through the plants they walk among.
        crate::walkers::update(&mut self.world);
        // What cuts the water's surface leaves trails on it.
        if crate::modules::has(&self.world, crate::modules::Module::Water) {
            crate::water_trails::update(&mut self.world);
        }
        // The look pack worn is laid over the level's lighting as it is now.
        crate::look_packs::update(&mut self.world);
        // The shader pack worn is put on once compiled, compiled again as its files change, and given the clock.
        crate::shader_packs::update(&mut self.world);
        // The level's clock turns while playing, and turns the sun where it says.
        crate::heat::turn_clock(&mut self.world, self.time.delta, !self.edit_mode);
        {
            profile_scope!("Effects");
            crate::particles::start(&mut self.world, self.time.elapsed);
            crate::particles::list_colliders(&mut self.world);
            crate::smoke::fill_smokes(&mut self.world, self.time.elapsed);
            crate::mist::trail_mists(&mut self.world, self.time.elapsed);
            crate::distortion::start(&mut self.world, self.time.elapsed);
        }
        let year = self.first_seasons().and_then(|entity| self.world.get::<Seasons>(entity)).map(|s| s.time_of_year);
        let features = self.world.query_ref::<&voxear_render::Ocean>().into_iter().next().map(|ocean| ocean.features());
        let weather = self.world.resource::<crate::weather::Weather>().copied().unwrap_or_default();
        if let Some(scripts) = self.scripts.as_mut() {
            scripts.publish_time_of_year(year);
            scripts.publish_water_features(features);
            scripts.publish_weather(voxear_scripting::WeatherState {
                kind: weather.kind().index() as i32,
                state: {
                    let mut state = [0.0; 11];
                    state[..8].copy_from_slice(&weather.now().to_array());
                    state[8..].copy_from_slice(&[weather.ground().wet, weather.ground().snow, weather.flash()]);
                    state
                },
                turning: !weather.settled(),
            });
        }
        if let Some(scripts) = self.scripts.as_mut() {
            profile_scope!("Script Continuations");
            scripts.update(&mut self.world);
            self.with_host(|lifecycle, host| lifecycle.apply_requests(host));
        }

        {
            profile_scope!("First");
            self.run_stage("First");
            self.flush();
            // A UI Panel given a new document, or scripts reloaded, which let go of their handlers.
            self.run_phase(Phase::OnUiBuilt);
        }

        // Each character's tier in the crowd, by how near it is to whoever looks, for this frame's steps and poses.
        if !self.edit_mode {
            crate::crowds::update(&mut self.world);
        }
        // A networked client runs its ticks a little faster or slower to keep pace with its server.
        self.fixed_accumulator += self.time.delta * crate::net::time_scale(&self.world);
        let mut steps = 0;
        // Shown between ticks while playing, Objs go back where the ticks left them for the ticks to move.
        let smoothing = !self.edit_mode;
        if smoothing {
            crate::tick_smoothing::begin_ticks(&mut self.world);
        }
        while self.fixed_accumulator >= self.time.fixed_delta && steps < self.most_fixed_steps {
            profile_scope!("FixedUpdate");
            if smoothing {
                crate::tick_smoothing::before_tick(&mut self.world);
                crate::portals::look(&mut self.world);
            }
            crate::net::fixed_tick(&mut self.world);
            self.sync_script_time(self.time.fixed_delta);
            self.run_fixed_update();
            self.run_stage("FixedUpdate");
            self.flush();
            // What finds its own way takes its step on the tick, before physics, as the network keeps time.
            if !self.edit_mode {
                crate::nav_obstacle::update(&mut self.world, self.time.fixed_delta);
                crate::block_mob::set_destinations(&mut self.world, self.time.fixed_delta);
                crate::nav_agent::step_agents(&mut self.world, self.time.fixed_delta);
            }
            self.step_physics();
            // What the tick moved through a Portal's opening comes out of the other.
            if !self.edit_mode {
                crate::portals::carry_objs(&mut self.world);
            }
            // Heat Bodies follow where they are on the fixed step, the same on every machine.
            if !self.edit_mode {
                crate::heat::update(&mut self.world, self.time.fixed_delta, self.time.elapsed);
            }
            crate::net::after_tick(&mut self.world);
            self.fixed_accumulator -= self.time.fixed_delta;
            steps += 1;
        }
        // Ticks a slow frame could not run are dropped, but never while networked: each is a tick of the session.
        if steps == self.most_fixed_steps && self.world.resource::<crate::net::NetSession>().is_none() {
            self.fixed_accumulator = 0.0;
        }
        if smoothing {
            let share = self.fixed_accumulator / self.time.fixed_delta;
            crate::tick_smoothing::end_ticks(&mut self.world, steps > 0, share);
        }
        self.sync_script_time(self.time.delta);
        // Where each Obj is shown, for what the frame's scripts move from there.
        if !self.edit_mode {
            crate::portals::look(&mut self.world);
            // Vehicles asked to show how their wheels touch, slip and ride, as the last step left them.
            voxear_physics::scene::draw_vehicle_debug(&self.world);
        }

        {
            profile_scope!("Update");
            self.run_phase(Phase::Update);
            self.run_stage("Update");
            self.flush();
            // And what Update moved through one, before anything follows it in LateUpdate.
            if !self.edit_mode {
                crate::portals::carry_objs(&mut self.world);
            }
        }
        {
            // Posed after Update, so LateUpdate sees this frame's bones.
            profile_scope!("Animation");
            // What was hidden last frame shows, unless hidden again as the pose stage and the attachments pose it.
            // Places to walk kept up with this frame's blocks, for the next tick's agents.
            {
                profile_scope!("Navigation");
                crate::navigation::update(&mut self.world);
                // And ways over endless Voxel Volumes' ground, round what walks there.
                crate::voxel_nav::update(&mut self.world);
            }
            crate::animation::show_all(&mut self.world);
            {
                profile_scope!("Animators");
                crate::animation::animate(&mut self.world, self.time.delta);
            }
            {
                profile_scope!("Motion Matching");
                crate::animation::match_motion(&mut self.world, self.time.delta);
            }
            {
                profile_scope!("Mobs");
                crate::animation::animate_mobs(&mut self.world, self.time.delta);
            }
            // The pose stage's systems read the frame's time from the world.
            self.world.insert_resource(self.time);
            self.schedule.run_stage(POSE, &mut self.world);
            self.run_phase(Phase::PoseUpdate);
            self.run_script_systems(SCRIPT_POSE);
            self.flush();
            // Worn parts, posed by the skeletons they follow as those now stand, before what is attached to them.
            crate::animation::follow_skeletons(&mut self.world);
            crate::animation::attach_to_bones(&mut self.world);
            // What animation walked through a Portal goes through too.
            if !self.edit_mode {
                crate::portals::carry_objs(&mut self.world);
            }
        }
        self.tell_motion_marks();
        self.tell_particle_hits();

        {
            profile_scope!("LateUpdate");
            self.run_phase(Phase::LateUpdate);
            // Camera Rigs frame their targets where LateUpdate left them, shaking on top.
            if !self.edit_mode {
                crate::camera_rigs::update(&mut self.world, self.time.delta);
            }
            self.run_stage("PostUpdate");
            self.flush();
            // Cameras are where their scripts put them: those with a Portal between them and what they film
            // look through it.
            crate::portals::carry_views(&mut self.world);
            if !self.edit_mode {
                crate::portals::mark_straddlers(&mut self.world);
            }
        }

        profile_scope!("End of Frame");
        // Objs destroyed by OnDestroy callbacks below get theirs next frame,
        // so only these are removed now.
        let destroyed: Vec<Entity> = self.world.query_ref::<Entity>().with::<Destroying>().into_iter().collect();
        self.with_host(|lifecycle, host| lifecycle.end_of_frame(host));
        for entity in destroyed {
            self.world.despawn(entity);
        }
        self.run_stage("Last");
        // The weather scripts turned turns, from what it is now.
        if let Some(asked) = self.scripts.as_mut().and_then(ScriptRuntime::take_weather) {
            use crate::weather::{Weather, WeatherAmounts, WeatherKind};
            let mut weather = self.world.resource::<Weather>().copied().unwrap_or_default();
            let kind = WeatherKind::ALL.get(asked.kind.max(0) as usize).copied().unwrap_or_default();
            match asked.amounts {
                Some(amounts) => weather.set_amounts(WeatherAmounts::from_array(amounts), asked.seconds),
                None => weather.set(kind, asked.seconds),
            }
            self.world.insert_resource(weather);
        }
        // The year scripts turned turns the level's first Seasons.
        if let Some(time) = self.scripts.as_mut().and_then(ScriptRuntime::take_time_of_year)
            && let Some(seasons) = self.first_seasons().and_then(|entity| self.world.get_mut::<Seasons>(entity))
        {
            seasons.time_of_year = time;
        }
        // The sea's looks scripts turned on and off turn the level's first Ocean's.
        if let Some(features) = self.scripts.as_mut().and_then(ScriptRuntime::take_water_features)
            && let Some(ocean) = self.world.query::<&mut voxear_render::Ocean>().into_iter().next()
        {
            ocean.set_features(features);
        }
    }

    /// A stage's systems: the scripts' C# systems first, then the engine's,
    /// so what C# writes in `PostUpdate` is in this frame's transforms.
    fn run_stage(&mut self, stage: &'static str) {
        self.run_script_systems(STAGES.iter().position(|&s| s == stage).expect("one of the engine's stages"));
        self.schedule.run_stage(stage, &mut self.world);
    }

    /// The scripts' C# systems of a stage, by C#'s number for it.
    fn run_script_systems(&mut self, stage: usize) {
        let Some(scripts) = self.scripts.as_mut() else { return };
        scripts.run_systems(&mut self.world, stage);
        let doomed = scripts.take_obj_destroys();
        if !doomed.is_empty() {
            self.destroy_objs(&doomed);
        }
    }

    /// Moves physics on by a fixed step, after FixedUpdate as in Unity,
    /// while the game plays and something has physics, 3D or 2D. Each
    /// scene is kept in the world, where scripts reach it, and taken out
    /// for the step.
    fn step_physics(&mut self) {
        if self.edit_mode {
            return;
        }
        let dt = self.time.fixed_delta;
        let mut told = Vec::new();
        let gravity = self.world.resource::<crate::project::StartingGravity>().copied();
        // A scene made now starts with the project's gravity; scripts may change it after.
        let made = || {
            let mut scene = PhysicsScene::new();
            if let Some(gravity) = gravity {
                scene.set_gravity(gravity.three);
            }
            scene
        };
        crate::voxel_volumes::sync_colliders(&mut self.world);
        // Floating rocks near what collides get bodies where their drift has them, at the time they are drawn at.
        let drawn_at = self.world.resource::<voxear_render::ParticleTime>().map_or(self.time.elapsed, |time| f64::from(time.0));
        crate::voxel_rocks::step(&mut self.world, drawn_at);
        let mut stepped: Vec<PhysicsEvent> = Vec::new();
        let scene = self.world.remove_resource::<PhysicsScene>();
        if let Some(mut physics) = scene.or_else(|| PhysicsScene::wanted(&self.world).then(made)) {
            {
                profile_scope!("Physics");
                crate::climbing::hold(&self.world, &mut physics);
                let wet = crate::modules::has(&self.world, crate::modules::Module::Water);
                let floating = if wet {
                    profile_scope!("Floating");
                    crate::water::float(&self.world, &mut physics)
                } else {
                    Default::default()
                };
                physics.step(&mut self.world, dt);
                profile_scope!("Splashes");
                crate::water::splash(&mut self.world, floating, self.time.elapsed);
            }
            let events = physics.take_events();
            self.world.insert_resource(physics);
            // Trees felled in endless Voxel Volumes fall and come to rest.
            crate::voxel_felling::fall(&mut self.world, dt);
            told.extend(events.iter().flat_map(PhysicsEventData::both));
            stepped.extend(events.iter().cloned());
            self.physics_events.extend(events);
        }
        // What was built comes loose and gives way, whether or not anything has a body yet.
        crate::voxel_collapse::step(&mut self.world, dt, &stepped);
        // Debris thrown where it broke flies, settles and shrinks away.
        crate::voxel_debris::step(&mut self.world, dt);
        let scene = self.world.remove_resource::<PhysicsScene2D>();
        let flat = crate::modules::has(&self.world, crate::modules::Module::Physics2D);
        let made_2d = || {
            let mut scene = PhysicsScene2D::new();
            if let Some(gravity) = gravity {
                scene.set_gravity(gravity.two);
            }
            scene
        };
        let wanted = || (flat && PhysicsScene2D::wanted(&self.world)).then(made_2d);
        if let Some(mut physics) = scene.filter(|_| flat).or_else(wanted) {
            {
                profile_scope!("Physics 2D");
                physics.step(&mut self.world, dt);
            }
            let events = physics.take_events();
            self.world.insert_resource(physics);
            told.extend(events.iter().flat_map(PhysicsEventData::both_2d));
            self.physics_events_2d.extend(events);
        }
        // As in Unity, OnCollisionEnter and the rest come straight after the step.
        if let Some(scripts) = self.scripts.as_mut().filter(|_| !told.is_empty()) {
            profile_scope!("Physics Messages");
            scripts.physics_events(&mut self.world, &told);
            self.with_host(|lifecycle, host| lifecycle.apply_requests(host));
            self.flush();
        }
    }

    /// Moves the world's middle: every Obj and everything the engine keeps of
    /// where things are moves by `by` whole metres (see `crate::origin`).
    /// Gives where the world's middle now is from the level's. Scripts hear
    /// of it from [`Self::tell_origin_moved`], once sound and drawing have
    /// moved too.
    pub fn move_origin(&mut self, by: IVec3) -> WorldOrigin {
        crate::origin::shift(&mut self.world, by)
    }

    /// Tells scripts the world's middle moved by `by`: their
    /// `[WorldPosition]` fields move, then `Origin.Moved` is raised.
    pub fn tell_origin_moved(&mut self, by: IVec3) {
        if let Some(scripts) = self.scripts.as_mut() {
            profile_scope!("Origin Moved");
            scripts.origin_moved(&mut self.world, by.to_array());
            self.with_host(|lifecycle, host| lifecycle.apply_requests(host));
            self.flush();
        }
    }

    /// Tells scripts of the marks their characters' actions passed this
    /// frame, before LateUpdate, as `OnMotionMark`.
    fn tell_motion_marks(&mut self) {
        let marks = crate::animation::take_marks(&mut self.world);
        if let Some(scripts) = self.scripts.as_mut().filter(|_| !marks.is_empty()) {
            profile_scope!("Motion Marks");
            scripts.motion_marks(&mut self.world, &marks);
            self.with_host(|lifecycle, host| lifecycle.apply_requests(host));
            self.flush();
        }
    }

    /// Tells scripts of the strikes particles made that the renderer has
    /// read back since the last frame, before LateUpdate, as
    /// `OnParticleHit` and `Particles.Hit`.
    fn tell_particle_hits(&mut self) {
        let hits = crate::particles::take_hits(&mut self.world);
        if let Some(scripts) = self.scripts.as_mut().filter(|_| !hits.is_empty()) {
            profile_scope!("Particle Hits");
            scripts.particle_hits(&mut self.world, &hits);
            self.with_host(|lifecycle, host| lifecycle.apply_requests(host));
            self.flush();
        }
    }

    /// Tells behaviours their Obj's ground goes, `true`, or came back (see
    /// `ground_streaming`).
    pub fn tell_ground_events(&mut self, events: &[(Entity, bool)]) {
        if let Some(scripts) = self.scripts.as_mut().filter(|_| !events.is_empty()) {
            profile_scope!("Ground Events");
            scripts.ground_events(&mut self.world, events);
            self.with_host(|lifecycle, host| lifecycle.apply_requests(host));
            self.flush();
        }
    }

    /// Tells scripts of the columns of worlds of blocks without end made and
    /// let go, as `Blocks.ColumnMade` and `Blocks.ColumnLetGo`.
    pub fn tell_column_events(&mut self, events: &[voxear_scripting::ColumnEventData]) {
        if let Some(scripts) = self.scripts.as_mut().filter(|_| !events.is_empty()) {
            profile_scope!("Column Events");
            scripts.column_events(&mut self.world, events);
            self.with_host(|lifecycle, host| lifecycle.apply_requests(host));
            self.flush();
        }
    }

    /// Tells scripts of Heat Bodies' changes, and what each became, and of
    /// characters that came to feel otherwise, as `HeatBody.Changed` and
    /// `HeatBody.FeelsChanged`; `names` has each change's name, a line each.
    pub fn tell_heat_events(&mut self, events: &[voxear_scripting::HeatEventData], names: &str) {
        if let Some(scripts) = self.scripts.as_mut().filter(|_| !events.is_empty()) {
            profile_scope!("Heat Events");
            scripts.heat_events(&mut self.world, events, names);
            self.with_host(|lifecycle, host| lifecycle.apply_requests(host));
            self.flush();
        }
    }

    /// The 2D contacts and trigger crossings this frame's physics steps found.
    pub fn physics_events_2d(&self) -> &[PhysicsEvent2D] {
        &self.physics_events_2d
    }

    /// 2D physics, once something with a Collider 2D has played a step.
    pub fn physics_2d(&self) -> Option<&PhysicsScene2D> {
        self.world.resource::<PhysicsScene2D>()
    }

    /// The contacts and trigger crossings this frame's physics steps found.
    pub fn physics_events(&self) -> &[PhysicsEvent] {
        &self.physics_events
    }

    /// Physics, once something with physics has played a step, or a
    /// script has asked it something.
    pub fn physics(&self) -> Option<&PhysicsScene> {
        self.world.resource::<PhysicsScene>()
    }

    /// Awake, OnEnable, Start, OnDisable and OnDestroy for what changed.
    fn flush(&mut self) {
        profile_scope!("Lifecycle");
        // Behaviours on Objs switched off since the last flush get OnDisable, and those back on OnEnable.
        self.lifecycle.follow_active(voxear_scene::inactive_objs(&self.world));
        self.with_host(|lifecycle, host| lifecycle.flush(host));
    }

    fn run_phase(&mut self, phase: Phase) {
        self.with_host(|lifecycle, host| lifecycle.run(phase, host));
    }

    /// FixedUpdate behaviours. On a networked client, `[Predicted]` ones
    /// run only on its own predicted Objs: others' move as the server says.
    fn run_fixed_update(&mut self) {
        let client = self.world.resource::<crate::net::NetSession>().is_some_and(|s| s.role() == crate::net::NetRole::Client);
        if !client {
            return self.run_phase(Phase::FixedUpdate);
        }
        let predicted: std::collections::HashSet<Entity> =
            self.world.query_ref::<Entity>().with::<crate::net::Predicting>().into_iter().collect();
        let keep = move |entity: Entity, callbacks: Callbacks| !callbacks.has(Callbacks::PREDICTED) || predicted.contains(&entity);
        self.with_host(|lifecycle, host| lifecycle.run_where(Phase::FixedUpdate, host, &keep));
    }

    /// On a networked client, marks its player's predicted Objs, and puts
    /// right those the server disagrees with: back as the server had them on
    /// a tick, with their replicated properties, and their `[Predicted]`
    /// behaviours' ticks since run again.
    pub fn reconcile(&mut self) {
        let lifecycle = &self.lifecycle;
        crate::net::mark_predicting(&mut self.world, &|entity| lifecycle.has_marked(entity, Callbacks::PREDICTED));
        for correction in crate::net::corrections(&mut self.world) {
            crate::net::begin_replay(&mut self.world, &correction);
            if let Some(scripts) = self.scripts.as_mut() {
                scripts.take_net_fields(&mut self.world);
            }
            self.sync_script_time(self.time.fixed_delta);
            while crate::net::replay_tick(&mut self.world) {
                let entity = correction.entity;
                self.with_host(|lifecycle, host| lifecycle.run_marked(Phase::FixedUpdate, entity, Callbacks::PREDICTED, host));
                crate::net::after_tick(&mut self.world);
            }
            crate::net::end_replay(&mut self.world, &correction);
            self.sync_script_time(self.time.delta);
        }
    }

    /// Scripts see `Time.Delta` as the fixed step inside FixedUpdate, as in Unity.
    fn sync_script_time(&mut self, delta: f32) {
        if let Some(scripts) = self.scripts.as_mut() {
            *scripts.time_mut() = Time { delta, ..self.time };
        }
    }

    /// Runs lifecycle work with scripts attached, then destroys the Objs
    /// scripts asked to destroy meanwhile.
    /// The level's Seasons, which turn its plants: the first one switched on.
    fn first_seasons(&self) -> Option<Entity> {
        let switched = voxear_scene::Switched::of(&self.world);
        let found = self.world.query_ref::<(Entity, &Seasons)>().into_iter().map(|(entity, _)| entity);
        found.into_iter().find(|&entity| switched.is_on(&self.world, entity, voxear_scene::Switch::Seasons))
    }

    fn with_host(&mut self, f: impl FnOnce(&mut Lifecycle, &mut dyn BehaviourHost)) {
        match &self.scripts {
            Some(scripts) => f(&mut self.lifecycle, &mut scripts.host(&mut self.world)),
            None => f(&mut self.lifecycle, &mut NoScripts),
        }
        let doomed = self.scripts.as_mut().map(ScriptRuntime::take_obj_destroys).unwrap_or_default();
        if !doomed.is_empty() {
            self.destroy_objs(&doomed);
        }
    }
}

/// Stands in when a project has no scripts, so the lifecycle code has one path.
struct NoScripts;

impl BehaviourHost for NoScripts {
    fn invoke(&mut self, _: Phase, _: &[BehaviourHandle]) {}

    fn release(&mut self, _: &[BehaviourHandle]) {}
}
