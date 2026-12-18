//! A Particle System's rows that only mean something with an effect. On an
//! emitter of an effect open on its own: its sub-emitter, which sends out
//! another of the effect's emitters where its particles are born, die or
//! strike something, and which of its settings the effect shows on the
//! Particle System that plays it. On that Particle System: those values,
//! under the name of the emitter each is of.

use voxear_ecs::{Entity, World};
use voxear_engine::{linear, srgb};
use voxear_render::{
    EffectValue, EffectValueKind, GraphValueKind, MAX_SUB_COUNT, ParticleEffectOpen, ParticleEffects, ParticleEvent,
    ParticleSystem,
};
use voxear_scene::Name;

use crate::props::{Prop, Value};

/// A row of a Particle System's that only means something with an effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EffectField {
    SubEmitter,
    SubSends,
    SubCount,
    SubInherit,
    Shows(EffectValue),
    /// Playing an effect: the name of the emitter the values after it are of.
    Emitter(u32),
    Value(u32, EffectValue),
}

use EffectField as F;

/// The rows after a Particle System's own: on an emitter of an effect open
/// on its own, its sub-emitter and what the effect shows; on one that plays
/// an effect, what that effect shows.
pub fn props(world: &World, entity: Entity, system: &ParticleSystem) -> Vec<Prop> {
    let mut fields = Vec::new();
    if system.effect.is_some() {
        let mut last = None;
        for (emitter, _, value, _) in voxear_render::shown_values(world.resource::<ParticleEffects>(), system) {
            if last.replace(emitter) != Some(emitter) {
                fields.push(F::Emitter(emitter));
            }
            fields.push(F::Value(emitter, value));
        }
    } else if world.resource::<ParticleEffectOpen>().is_some_and(|open| open.place(entity).is_some()) {
        fields.push(F::SubEmitter);
        if system.sub_emitter.on != ParticleEvent::Off {
            fields.extend([F::SubSends, F::SubCount, F::SubInherit]);
        }
        fields.extend(EffectValue::ALL.map(F::Shows));
    }
    fields.into_iter().map(Prop::ParticleEffectField).collect()
}

pub fn label(field: EffectField) -> String {
    match field {
        F::SubEmitter => "Sub Emitter".into(),
        F::SubSends => "Sends Out".into(),
        F::SubCount => "Count".into(),
        F::SubInherit => "Inherit Speed".into(),
        F::Shows(value) => format!("Show {}", value.name()),
        F::Emitter(_) => "Emitter".into(),
        F::Value(_, value) => value.name().into(),
    }
}

/// The row's name for `field.set` and a prefab's locks.
pub fn key(field: EffectField) -> String {
    let word = |value: EffectValue| value.name().to_lowercase();
    match field {
        F::SubEmitter => "sub_emitter".into(),
        F::SubSends => "sub_emitter_sends".into(),
        F::SubCount => "sub_emitter_count".into(),
        F::SubInherit => "sub_emitter_inherit".into(),
        F::Shows(value) => format!("shows_{}", word(value)),
        F::Emitter(at) => format!("emitter_{}", at + 1),
        F::Value(at, value) => format!("emitter_{}_{}", at + 1, word(value)),
    }
}

/// The other emitters of the effect open on its own that `entity` is one
/// of, each by its place and its Obj's name.
fn fellows(world: &World, entity: Entity) -> Vec<(u32, String)> {
    let Some(open) = world.resource::<ParticleEffectOpen>() else { return Vec::new() };
    let named = |fellow: Entity| world.get::<Name>(fellow).map_or_else(String::new, |name| name.0.clone());
    (0u32..).zip(&open.0).filter(|(_, fellow)| **fellow != entity).map(|(at, fellow)| (at, named(*fellow))).collect()
}

/// What the effect `system` plays has `value` of emitter `at` as.
fn effect_own(world: &World, system: &ParticleSystem, at: u32, value: EffectValue) -> Option<[f32; 4]> {
    let shown = voxear_render::shown_values(world.resource::<ParticleEffects>(), system);
    shown.into_iter().find(|(emitter, _, shown, _)| *emitter == at && *shown == value).map(|(.., own)| own)
}

pub fn get(world: &World, entity: Entity, field: EffectField) -> Option<Value> {
    let system = *world.get::<ParticleSystem>(entity)?;
    let names = |names: Vec<&str>| names.into_iter().map(String::from).collect::<Vec<_>>();
    Some(match field {
        F::SubEmitter => {
            let at = ParticleEvent::ALL.iter().position(|on| *on == system.sub_emitter.on).unwrap_or(0);
            Value::Choice(at, names(ParticleEvent::ALL.iter().map(|on| on.name()).collect()))
        }
        F::SubSends => {
            let fellows = fellows(world, entity);
            let at = fellows.iter().position(|(at, _)| *at == system.sub_emitter.emitter).unwrap_or(0);
            Value::Choice(at, fellows.into_iter().map(|(_, name)| name).collect())
        }
        F::SubCount => Value::Whole(i64::from(system.sub_emitter.count)),
        F::SubInherit => Value::Number(system.sub_emitter.inherit),
        F::Shows(value) => Value::Toggle(system.shown.contains(value)),
        F::Emitter(at) => {
            let effect = voxear_render::effect_of(world.resource::<ParticleEffects>(), &system)?;
            Value::Fixed(effect.emitters.get(at as usize)?.name.clone())
        }
        F::Value(at, value) => {
            let set = system.values.get(at, value).or_else(|| effect_own(world, &system, at, value))?;
            match value.kind() {
                EffectValueKind::Number => Value::Number(set[0]),
                EffectValueKind::Whole => Value::Whole(set[0].round() as i64),
                EffectValueKind::Range => Value::Vector(vec![set[0], set[1]]),
                EffectValueKind::Color => {
                    Value::Color(srgb([set[0], set[1], set[2]]).map(|c| (c * 1000.0).round() / 1000.0))
                }
            }
        }
    })
}

/// Sets a row from the Inspector; false where it cannot be set so.
pub fn set(world: &mut World, entity: Entity, field: EffectField, value: Value) -> bool {
    let Some(mut system) = world.get::<ParticleSystem>(entity).copied() else { return false };
    match (field, value) {
        (F::SubEmitter, Value::Choice(at, _)) => {
            system.sub_emitter.on = ParticleEvent::ALL.get(at).copied().unwrap_or_default()
        }
        (F::SubSends, Value::Choice(at, _)) => {
            let Some(&(emitter, _)) = fellows(world, entity).get(at) else { return false };
            system.sub_emitter.emitter = emitter;
        }
        (F::SubCount, Value::Whole(count)) => {
            system.sub_emitter.count = count.clamp(0, i64::from(MAX_SUB_COUNT)) as u32
        }
        (F::SubInherit, Value::Number(inherit)) => system.sub_emitter.inherit = inherit.clamp(0.0, 1.0),
        (F::Shows(shown), Value::Toggle(on)) => system.shown.set(shown, on),
        (F::Value(at, shown), value) => {
            let Some(own) = effect_own(world, &system, at, shown) else { return false };
            let set = match (shown.kind(), value) {
                (EffectValueKind::Number, Value::Number(n)) => [n, 0.0, 0.0, 0.0],
                (EffectValueKind::Whole, Value::Whole(n)) => [n.max(0) as f32, 0.0, 0.0, 0.0],
                (EffectValueKind::Range, Value::Vector(v)) if v.len() == 2 => [v[0], v[1], 0.0, 0.0],
                (EffectValueKind::Color, Value::Color(c)) => {
                    let [r, g, b] = linear(c.map(|c| c.clamp(0.0, 1.0)));
                    let alpha = system.values.get(at, shown).unwrap_or(own)[3];
                    [r, g, b, alpha]
                }
                _ => return false,
            };
            // Its own again once set back to what the effect has it as, and so following the effect's changes.
            let mut written = ParticleSystem::default();
            shown.write(&mut written, set);
            let set = shown.read(&written);
            if !system.values.set(at, shown, (set != own).then_some(set)) {
                return false;
            }
        }
        _ => return false,
    }
    match world.get_mut::<ParticleSystem>(entity) {
        Some(kept) => *kept = system,
        None => return false,
    }
    true
}

/// The particle graph `system` runs, as the world knows it.
fn graph_of<'a>(world: &'a World, system: &ParticleSystem) -> Option<&'a voxear_render::ParticleGraphInfo> {
    world.resource::<voxear_render::ParticleGraphs>()?.0.get(&system.graph?)
}

/// A row for each of its particle graph's properties that a system sets
/// for itself, under its Graph, named as the graph names it.
pub fn graph_props(world: &World, system: &ParticleSystem) -> Vec<Prop> {
    let Some(graph) = graph_of(world, system) else { return Vec::new() };
    let row = |value: &voxear_render::ParticleGraphValue| Prop::ParticleGraphValue {
        property: value.property,
        name: value.name.clone(),
    };
    graph.values.iter().map(row).collect()
}

/// The row's name for `field.set` and a prefab's locks: `graph_` and the
/// property's name, in lower case with underscores.
pub fn graph_key(name: &str) -> String {
    let words: Vec<String> =
        name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
    format!("graph_{}", words.join("_"))
}

pub fn graph_get(world: &World, entity: Entity, property: u32) -> Option<Value> {
    let system = world.get::<ParticleSystem>(entity)?;
    let found = graph_of(world, system)?.values.iter().find(|value| value.property == property)?;
    let set = system.graph_values.get(property).unwrap_or(found.default);
    Some(match found.kind {
        GraphValueKind::Number => Value::Number(set[0]),
        GraphValueKind::Color | GraphValueKind::ColorAlpha => {
            Value::Color(srgb([set[0], set[1], set[2]]).map(|c| (c * 1000.0).round() / 1000.0))
        }
        kind => Value::Vector(set[..kind.width()].to_vec()),
    })
}

/// Sets one of its graph's values from the Inspector: its own again once
/// set back to the graph's, and so following the graph's changes.
pub fn graph_set(world: &mut World, entity: Entity, property: u32, value: Value) -> bool {
    let Some(system) = world.get::<ParticleSystem>(entity) else { return false };
    let Some(found) = graph_of(world, system).and_then(|graph| graph.values.iter().find(|v| v.property == property))
    else {
        return false;
    };
    let mut set = system.graph_values.get(property).unwrap_or(found.default);
    match (found.kind, value) {
        (GraphValueKind::Number, Value::Number(n)) => set[0] = found.range.map_or(n, |[low, high]| n.clamp(low, high)),
        (GraphValueKind::Color | GraphValueKind::ColorAlpha, Value::Color(c)) => {
            let [r, g, b] = linear(c.map(|c| c.max(0.0)));
            set[..3].copy_from_slice(&[r, g, b]);
        }
        (kind, Value::Vector(v)) if v.len() == kind.width() && !kind.is_color() => set[..v.len()].copy_from_slice(&v),
        _ => return false,
    }
    let own = (set != found.default).then_some(set);
    world.get_mut::<ParticleSystem>(entity).is_some_and(|system| system.graph_values.set(property, own))
}

#[cfg(test)]
mod tests {
    use super::*;
    use voxear_render::{EffectRef, Emitter, ParticleEffect, SubEmitter};

    #[test]
    fn a_systems_graph_values_are_rows_named_by_the_graph_set_by_the_propertys_number() {
        use voxear_render::{ParticleGraphInfo, ParticleGraphValue, ParticleGraphs};
        let mut world = World::new();
        let guid = voxear_assets::AssetGuid::new_random();
        let value = |property: u32, name: &str, kind, default| ParticleGraphValue {
            property,
            name: name.into(),
            kind,
            default,
            range: Some([0.0, 10.0]),
        };
        let values = vec![
            value(3, "Swirl Strength", GraphValueKind::Number, [2.0; 4]),
            value(7, "tint", GraphValueKind::Color, [1.0, 1.0, 1.0, 1.0]),
            value(8, "push", GraphValueKind::Vector3, [0.0; 4]),
        ];
        world.insert_resource(ParticleGraphs([(guid, ParticleGraphInfo { values, ..Default::default() })].into()));
        let obj = world.spawn((ParticleSystem { graph: Some(guid), ..ParticleSystem::default() },));
        let system = *world.get::<ParticleSystem>(obj).unwrap();
        let rows = graph_props(&world, &system);
        let keys: Vec<String> = rows
            .iter()
            .map(|row| match row {
                Prop::ParticleGraphValue { name, .. } => graph_key(name),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(keys, ["graph_swirl_strength", "graph_tint", "graph_push"]);
        assert_eq!(graph_get(&world, obj, 3), Some(Value::Number(2.0)), "the graph's own");
        assert!(graph_set(&mut world, obj, 3, Value::Number(40.0)));
        assert_eq!(graph_get(&world, obj, 3), Some(Value::Number(10.0)), "kept within its range");
        assert!(graph_set(&mut world, obj, 7, Value::Color([0.5, 0.5, 0.5])));
        assert_eq!(graph_get(&world, obj, 7), Some(Value::Color([0.5, 0.5, 0.5])), "as it looks");
        assert!(graph_set(&mut world, obj, 8, Value::Vector(vec![0.0, 1.0, 0.0])));
        assert!(!graph_set(&mut world, obj, 8, Value::Vector(vec![1.0])), "three numbers");
        assert!(!graph_set(&mut world, obj, 99, Value::Number(1.0)), "not the graph's");
        let kept = world.get::<ParticleSystem>(obj).unwrap().graph_values;
        assert_eq!(kept.get(8), Some([0.0, 1.0, 0.0, 0.0]));
        assert!((kept.get(7).unwrap()[0] - 0.214).abs() < 0.01, "kept in linear light");
        // Set back to the graph's, it is the graph's again.
        assert!(graph_set(&mut world, obj, 3, Value::Number(2.0)));
        assert_eq!(world.get::<ParticleSystem>(obj).unwrap().graph_values.get(3), None);
        // Written in the scene by the property's number, and read back so.
        let toml = toml::to_string(world.get::<ParticleSystem>(obj).unwrap()).unwrap();
        assert!(toml.contains("property = 8"), "{toml}");
        let read: ParticleSystem = toml::from_str(&toml).unwrap();
        assert_eq!(read.graph_values, kept_without(kept, 3));
    }

    fn kept_without(mut values: voxear_render::GraphValues, property: u32) -> voxear_render::GraphValues {
        values.set(property, None);
        values
    }

    #[test]
    fn an_open_effects_emitters_pick_their_sub_emitter_and_what_they_show_and_its_player_sets_those() {
        let mut world = World::new();
        let rocket = world.spawn((ParticleSystem::default(), Name("Rocket".into())));
        let sparks = world.spawn((ParticleSystem::default(), Name("Sparks".into())));
        let fields = |world: &World, entity: Entity| -> Vec<String> {
            let system = *world.get::<ParticleSystem>(entity).unwrap();
            props(world, entity, &system)
                .iter()
                .map(|prop| match prop {
                    Prop::ParticleEffectField(field) => key(*field),
                    _ => unreachable!(),
                })
                .collect()
        };
        assert!(fields(&world, rocket).is_empty(), "not an emitter of an open effect");
        world.insert_resource(ParticleEffectOpen(vec![rocket, sparks]));
        assert_eq!(fields(&world, rocket)[..2], ["sub_emitter", "shows_rate"], "what it sends out only once it sends");
        assert!(set(&mut world, rocket, F::SubEmitter, Value::Choice(2, Vec::new())));
        assert_eq!(
            fields(&world, rocket)[..4],
            ["sub_emitter", "sub_emitter_sends", "sub_emitter_count", "sub_emitter_inherit"]
        );
        // It sends out the others, by their names; not itself.
        let Some(Value::Choice(0, names)) = get(&world, rocket, F::SubSends) else { panic!() };
        assert_eq!(names, ["Sparks"]);
        assert!(set(&mut world, rocket, F::SubSends, Value::Choice(0, Vec::new())));
        assert!(set(&mut world, rocket, F::SubCount, Value::Whole(500)));
        assert!(set(&mut world, rocket, F::Shows(EffectValue::Color), Value::Toggle(true)));
        let system = *world.get::<ParticleSystem>(rocket).unwrap();
        let sub = SubEmitter { on: ParticleEvent::Death, emitter: 1, count: MAX_SUB_COUNT, inherit: 0.0 };
        assert_eq!((system.sub_emitter, system.shown.contains(EffectValue::Color)), (sub, true));

        // The system that plays it sets the colour it shows, under the rocket's name, and back to the effect's own.
        let emitters = vec![
            Emitter { name: "Rocket".into(), system: ParticleSystem { sub_emitter: sub, ..system } },
            Emitter { name: "Sparks".into(), system: ParticleSystem::default() },
        ];
        let guid = voxear_assets::AssetGuid::new_random();
        let library = std::collections::HashMap::from([(guid, std::sync::Arc::new(ParticleEffect { emitters }))]);
        world.insert_resource(ParticleEffects(library));
        let player =
            world.spawn((ParticleSystem { effect: Some(EffectRef::Asset(guid)), ..ParticleSystem::default() },));
        assert_eq!(fields(&world, player), ["emitter_1", "emitter_1_color"]);
        assert_eq!(get(&world, player, F::Emitter(0)), Some(Value::Fixed("Rocket".into())));
        let own = get(&world, player, F::Value(0, EffectValue::Color)).unwrap();
        assert!(set(&mut world, player, F::Value(0, EffectValue::Color), Value::Color([1.0, 0.0, 0.0])));
        assert_eq!(get(&world, player, F::Value(0, EffectValue::Color)), Some(Value::Color([1.0, 0.0, 0.0])));
        assert!(!set(&mut world, player, F::Value(0, EffectValue::Rate), Value::Number(3.0)), "not shown");
        assert!(set(&mut world, player, F::Value(0, EffectValue::Color), own));
        assert!(world.get::<ParticleSystem>(player).unwrap().values.is_empty(), "the effect's own again");
    }
}
