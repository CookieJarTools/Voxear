//! Plants for tools, `vox editor call` and `vox mcp`: `foliage.stats` reads
//! what the renderer kept, sent and drew of every Foliage's plants last
//! frame and what it took, and `foliage.set` changes the Foliages' distances
//! and impostors, one Obj's or every one's at once, as the Inspector does,
//! and how plants move and how many cast shadows while the editor runs, as a
//! script does.

use serde_json::{Value as Json, json};
use voxear_ecs::Entity;
use voxear_render::{Foliage, FoliageMotion, Impostors, Renderer};
use voxear_scene::Destroying;

use super::{
    Editor,
    link_calls::{Called, done},
};
use crate::{
    history::ObjState,
    link::{self, bad, obj_ref, opt_bool, opt_text},
};

/// The distances `foliage.set` takes, each a number of metres, nothing or more.
const DISTANCES: [&str; 4] = ["draw_distance", "fade_distance", "shadow_distance", "impostor_distance"];
/// How plants move, as `foliage.set` takes it: each a number, as `FoliageMotion` has it.
const MOTION: [&str; 4] = ["wind", "bend", "push", "spring"];

impl Editor {
    pub(super) fn foliage_stats(&self, renderer: &Renderer) -> Called {
        let stats = renderer.stats();
        let plants = stats.plants;
        let world = &self.game.engine.world;
        let foliages = world.query_ref::<(&Foliage,)>().without::<Destroying>().into_iter().count();
        let passes: Vec<Json> = renderer.timings().iter().map(|(pass, ms)| json!({ "pass": pass, "ms": ms })).collect();
        done(json!({
            "foliages": foliages,
            "drawing": plants.foliages,
            "plants": plants.plants,
            "chunks": plants.chunks,
            "chunks_sent": plants.chunks_sent,
            "sent": plants.sent,
            "sent_impostors": plants.sent_impostors,
            "casting": plants.casting,
            "capacity": plants.capacity,
            "on_gpu": plants.on_gpu,
            "made_on_cpu": plants.made_on_cpu,
            "left_out": plants.left_out,
            "instances": stats.instances,
            "drawn": plants.drawn(),
            "lods": plants.lods,
            "impostors": plants.impostors,
            "shadow_draws": plants.shadow_draws,
            "voxel_impostors": stats.voxel_impostors,
            "voxel_impostor_casters": stats.voxel_impostor_casters,
            "gather_ms": plants.gather_ms,
            "gpu_frame_ms": renderer.gpu_frame_ms(),
            "passes": passes,
            "motion": serde_json::to_value(FoliageMotion::of(world)).unwrap_or_default(),
        }))
    }

    pub(super) fn foliage_set(&mut self, args: &Json) -> Called {
        let number = |name: &str| -> Result<Option<f32>, voxear_engine::local_link::LinkError> {
            match args.get(name) {
                None | Some(Json::Null) => Ok(None),
                Some(value) => match value.as_f64() {
                    Some(n) if n.is_finite() && n >= 0.0 => Ok(Some(n as f32)),
                    _ => Err(bad(format!("`{name}` is a number, nothing or more"))),
                },
            }
        };
        let distances = DISTANCES.map(number);
        let motion = MOTION.map(number);
        let impostors = match opt_text(args, "impostors") {
            Some(word) => Some(
                Impostors::ALL
                    .into_iter()
                    .find(|kind| kind_word(*kind) == word)
                    .ok_or_else(|| bad(format!("`impostors` is auto, off or from, not `{word}`")))?,
            ),
            None => None,
        };
        let interaction = opt_bool(args, "interaction");
        let voxel_impostors = opt_bool(args, "voxel_impostors");
        let shadow_budget = number("shadow_budget")?.map(|budget| budget.round() as u32);
        let mut given = [None; 4];
        for (at, read) in distances.into_iter().enumerate() {
            given[at] = read?;
        }
        let mut moved = [None; 4];
        for (at, read) in motion.into_iter().enumerate() {
            moved[at] = read?;
        }
        // One Obj's Foliage, or every Foliage in the open scenes.
        let world = &self.game.engine.world;
        let chosen: Vec<Entity> = match args.get("obj").filter(|obj| !obj.is_null()) {
            Some(obj) => {
                let entity = link::resolve_obj(&self.game, obj)?;
                if world.get::<Foliage>(entity).is_none() {
                    return Err(bad("the Obj has no Foliage"));
                }
                vec![entity]
            }
            None => {
                world.query_ref::<(Entity, &Foliage)>().without::<Destroying>().into_iter().map(|(e, _)| e).collect()
            }
        };
        let [draw, fade, shadow, impostor_distance] = given;
        let mut changed = Vec::new();
        if given.iter().any(Option::is_some) || impostors.is_some() || voxel_impostors.is_some() {
            for entity in chosen {
                let Some(before) = ObjState::of(&self.game.engine.world, entity) else { continue };
                let Some(foliage) = self.game.engine.world.get_mut::<Foliage>(entity) else { continue };
                foliage.draw_distance = draw.unwrap_or(foliage.draw_distance);
                foliage.fade_distance = fade.unwrap_or(foliage.fade_distance);
                foliage.shadow_distance = shadow.unwrap_or(foliage.shadow_distance);
                foliage.impostor_distance = impostor_distance.unwrap_or(foliage.impostor_distance);
                foliage.impostors = impostors.unwrap_or(foliage.impostors);
                foliage.voxel_impostors = voxel_impostors.unwrap_or(foliage.voxel_impostors);
                if self.record_change(entity, before) {
                    changed.push(obj_ref(&self.game, entity));
                }
            }
        }
        // How plants move, for as long as the editor runs, as a script sets it: Project Settings ▸ Foliage keeps the
        // project's.
        if moved.iter().any(Option::is_some) || interaction.is_some() || shadow_budget.is_some() {
            let world = &mut self.game.engine.world;
            let now = world.resource::<FoliageMotion>().copied().unwrap_or_default();
            let [wind, bend, push, spring] = moved;
            let motion = FoliageMotion {
                wind: wind.unwrap_or(now.wind),
                bend: bend.unwrap_or(now.bend),
                push: push.unwrap_or(now.push),
                spring: spring.unwrap_or(now.spring),
                interaction: interaction.unwrap_or(now.interaction),
                shadow_budget: shadow_budget.unwrap_or(now.shadow_budget),
            };
            world.insert_resource(motion.bounded());
        }
        let world = &self.game.engine.world;
        let foliages: Vec<Json> = world
            .query_ref::<(Entity, &Foliage)>()
            .without::<Destroying>()
            .into_iter()
            .map(|(entity, foliage)| foliage_json(&self.game, entity, foliage))
            .collect();
        done(json!({
            "changed": changed,
            "foliages": foliages,
            "motion": serde_json::to_value(FoliageMotion::of(world)).unwrap_or_default(),
        }))
    }
}

/// A Foliage as `foliage.set` gives it back.
fn foliage_json(game: &voxear_engine::Game, entity: Entity, foliage: &Foliage) -> Json {
    json!({
        "obj": obj_ref(game, entity),
        "draw_distance": foliage.draw_distance,
        "fade_distance": foliage.fade_distance,
        "shadow_distance": foliage.shadow_distance,
        "impostors": kind_word(foliage.impostors),
        "impostor_distance": foliage.impostor_distance,
        "voxel_impostors": foliage.voxel_impostors,
    })
}

/// How a scene's file writes when a Foliage's plants are impostors.
fn kind_word(impostors: Impostors) -> &'static str {
    match impostors {
        Impostors::Auto => "auto",
        Impostors::Off => "off",
        Impostors::From => "from",
    }
}
