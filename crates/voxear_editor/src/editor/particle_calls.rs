//! Particles sent out and effects played from `vox editor call` and
//! `vox mcp`: `particles.emit` sends particles out at a place from a
//! Particle System, and `particles.play` plays an effect at a place with
//! what it shows set. What they send out is not part of any scene.

use serde_json::{Value as Json, json};
use voxear_core::math::{Quat, Vec3};
use voxear_render::{EffectRef, EffectSetting, EffectValue};

use super::{
    Editor,
    link_calls::{Called, done},
};
use crate::link::{self, bad, need};

/// The values a play sets, as `particles.play` takes them: a list of
/// `{ emitter, value, set }`, `set` a number, a range as two or a colour as
/// three or four, on screen.
fn settings(values: Option<&Json>) -> Result<Vec<EffectSetting>, voxear_engine::local_link::LinkError> {
    let Some(values) = values.filter(|values| !values.is_null()) else { return Ok(Vec::new()) };
    let list = values.as_array().ok_or_else(|| bad("`values` is a list of { emitter, value, set }"))?;
    list.iter()
        .map(|item| {
            let emitter = item.get("emitter").and_then(Json::as_u64).unwrap_or(0) as u32;
            let word = item.get("value").and_then(Json::as_str).ok_or_else(|| bad("each value names its `value`"))?;
            let value = EffectValue::ALL.into_iter().find(|value| value.name().eq_ignore_ascii_case(word));
            let names: Vec<&str> = EffectValue::ALL.iter().map(|value| value.name()).collect();
            let value = value.ok_or_else(|| bad(format!("`{word}` is not one of {}", names.join(", "))))?;
            let numbers: Vec<f32> = match item.get("set") {
                Some(Json::Number(number)) => vec![number.as_f64().unwrap_or_default() as f32],
                Some(Json::Array(numbers)) => numbers.iter().filter_map(Json::as_f64).map(|n| n as f32).collect(),
                _ => return Err(bad(format!("`{word}` has no `set`"))),
            };
            let mut set = [0.0, 0.0, 0.0, 1.0];
            for (to, from) in set.iter_mut().zip(&numbers) {
                *to = *from;
            }
            if value == EffectValue::Color {
                let [r, g, b] = voxear_engine::linear([set[0], set[1], set[2]]);
                set = [r, g, b, set[3]];
            }
            Ok(EffectSetting { emitter, value, set })
        })
        .collect()
}

impl Editor {
    /// The particle debugger's list: each simulated system, its room in
    /// the pool, its particles alive, how it stands and how far off; and the
    /// pool's use as a whole.
    pub(super) fn particles_report(&self, renderer: &voxear_render::Renderer) -> Called {
        let world = &self.game.engine.world;
        let systems: Vec<Json> = renderer
            .particle_report()
            .iter()
            .map(|system| {
                let (state, share) = match system.state {
                    voxear_render::ParticleSystemState::Thinned(share) => ("thinned", share),
                    state => (state.name(), 1.0),
                };
                json!({
                    "obj": link::obj_ref(&self.game, system.entity),
                    "name": crate::profiler::particle_row(world, system).0,
                    "emitter": system.emitter,
                    "room": system.room,
                    "alive": system.alive,
                    "state": state.to_lowercase().replace(' ', "_"),
                    "sent_share": share,
                    "distance": system.distance,
                })
            })
            .collect();
        let counts = renderer.stats().particles;
        done(json!({
            "alive": counts.alive,
            "budget": counts.budget,
            "reserved": counts.reserved,
            "awake": counts.awake,
            "kept": counts.systems,
            "left_out": counts.left_out,
            "systems": systems,
        }))
    }

    pub(super) fn particles_emit(&mut self, args: &Json) -> Called {
        let entity = self.obj_arg(args)?;
        let count = need(args, "count")?.as_u64().ok_or_else(|| bad("`count` is a whole number"))? as u32;
        let emitter = args.get("emitter").and_then(Json::as_u64).unwrap_or(0) as u32;
        let at = link::opt_vector(args, "at")?.map(Vec3::from_array);
        let velocity = link::opt_vector(args, "velocity")?.map_or(Vec3::ZERO, Vec3::from_array);
        let world = &mut self.game.engine.world;
        if !voxear_engine::particles::emit(world, entity, emitter, count, at, velocity) {
            return Err(bad("the Obj has no Particle System"));
        }
        let room = world.get::<voxear_render::ParticleSystem>(entity).map_or(0, |system| system.emit_room);
        done(json!({ "sent": count.min(voxear_render::MAX_PARTICLES_PLACED as u32), "emit_room": room }))
    }

    pub(super) fn particles_play(&mut self, args: &Json) -> Called {
        let reference = link::resolve_asset(&self.game, need(args, "effect")?)?;
        let effect = match reference.parse::<EffectRef>() {
            Ok(effect) => effect,
            Err(_) => {
                let guid = self.game.content.db().guid_of(&reference);
                EffectRef::Asset(guid.ok_or_else(|| bad(format!("{reference} is not a particle effect")))?)
            }
        };
        let at = link::opt_vector(args, "at")?.map_or(Vec3::ZERO, Vec3::from_array);
        let up = link::opt_vector(args, "up")?.map_or(Vec3::Y, Vec3::from_array);
        let turn = Quat::from_rotation_arc(Vec3::Y, up.normalize_or(Vec3::Y));
        let values = settings(args.get("values"))?;
        let world = &mut self.game.engine.world;
        let entity = voxear_engine::particles::play_with(world, effect, (at, turn), None, &values);
        done(json!({ "obj": link::obj_ref(&self.game, entity), "values": values.len() }))
    }
}
