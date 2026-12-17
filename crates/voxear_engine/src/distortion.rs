//! Playing chromatic distortion: each Distortion starts as it appears, its
//! time counted from then (`voxear_render::DistortionPlayback`), and one
//! that has played to its end with `destroy_when_done` takes its Obj with
//! it. A preset is played at a place on an Obj of its own ([`play`],
//! `Distortion.Play` in C#), and screen pulses are laid over the view's
//! `[post.distortion]` for a moment ([`pulse`], `Distortion.Pulse`).
//!
//! Scripts read and write an Obj's Distortion whole, as its scene file
//! writes it (`script_components`); playing a preset and a pulse go through
//! the `Post` call (`post_scripts`).

use anyhow::{Context, Result};
use serde::Deserialize;
use voxear_core::math::Vec3;
use voxear_ecs::{Entity, World};
use voxear_render::{Distortion, DistortionPlayback, DistortionPreset, ScreenPulse, ScreenPulses};
use voxear_scene::{Name, Parent, Transform};

/// The renderer's time, as the engine last brought Distortions up to date.
#[derive(Clone, Copy, Debug, Default)]
struct DistortionClock(f32);

fn now(world: &World) -> f32 {
    world.resource::<DistortionClock>().map_or(0.0, |clock| clock.0)
}

/// Starts every Distortion that has not started yet, at `now`, the
/// renderer's time; takes away the Objs of those that have played and
/// destroy themselves; and lets go of the screen pulses that have ended.
pub fn start(world: &mut World, now: f64) {
    let now = now as f32;
    world.insert_resource(DistortionClock(now));
    let waiting: Vec<Entity> = world
        .query_ref::<(Entity, &Distortion)>()
        .without::<DistortionPlayback>()
        .into_iter()
        .map(|(entity, _)| entity)
        .collect();
    for entity in waiting {
        world.insert(entity, DistortionPlayback { started: now });
    }
    let done: Vec<Entity> = world
        .query_ref::<(Entity, &Distortion, &DistortionPlayback)>()
        .into_iter()
        .filter(|(_, distortion, playback)| distortion.destroy_when_done && distortion.done(now - playback.started))
        .map(|(entity, ..)| entity)
        .collect();
    for entity in done {
        world.despawn(entity);
    }
    if let Some(pulses) = world.resource_mut::<ScreenPulses>() {
        pulses.prune(now);
    }
}

/// Plays `preset` at `at`, `size` times as large as it is made, on an Obj
/// of its own, which a preset that plays once takes away when it is done.
/// Under `parent`, the place is in the parent's space and it goes where the
/// parent goes.
pub fn play(world: &mut World, preset: DistortionPreset, at: Vec3, size: f32, parent: Option<Entity>) -> Entity {
    let distortion = preset.distortion(size);
    let playback = DistortionPlayback { started: now(world) };
    let entity = world.spawn((Name(preset.name().to_string()), distortion, playback, Transform::from_position(at)));
    if let Some(parent) = parent.filter(|parent| world.is_alive(*parent)) {
        world.insert(entity, Parent(parent));
    }
    entity
}

/// Lays `pulse` over the screen, `strength` times as strong as it is made,
/// from now until it ends.
pub fn pulse(world: &mut World, pulse: ScreenPulse, strength: f32) {
    let started = now(world);
    let mut pulses = world.resource::<ScreenPulses>().cloned().unwrap_or_default();
    pulses.playing.push((pulse, started, strength.clamp(0.0, 4.0)));
    world.insert_resource(pulses);
}

/// What scripts and the editor's link ask to play, as JSON: a preset at a
/// place, under an Obj if any, or a pulse over the screen.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlayAsked {
    preset: DistortionPreset,
    #[serde(default)]
    at: [f32; 3],
    #[serde(default = "one")]
    size: f32,
    #[serde(default)]
    parent: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PulseAsked {
    pulse: ScreenPulse,
    #[serde(default = "one")]
    strength: f32,
}

fn one() -> f32 {
    1.0
}

/// Plays a preset as `text`, JSON, asks: `{"preset": "shockwave", "at":
/// [x, y, z], "size": 1, "parent": 12}`, all but the preset left out as
/// they please. Answers the new Obj's number.
pub fn play_json(world: &mut World, text: &str) -> Result<String> {
    let asked: PlayAsked = serde_json::from_str(text).context("reading what to play")?;
    let parent = asked.parent.map(Entity::from_bits);
    let entity = play(world, asked.preset, Vec3::from(asked.at), asked.size.max(0.01), parent);
    Ok(entity.to_bits().to_string())
}

/// Lays a pulse over the screen as `text`, JSON, asks: `{"pulse": "hit",
/// "strength": 1}`.
pub fn pulse_json(world: &mut World, text: &str) -> Result<String> {
    let asked: PulseAsked = serde_json::from_str(text).context("reading the pulse")?;
    pulse(world, asked.pulse, asked.strength);
    Ok(String::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_played_burst_starts_now_and_takes_its_obj_when_done() {
        let mut world = World::new();
        start(&mut world, 10.0);
        let burst = play(&mut world, DistortionPreset::Shockwave, Vec3::ONE, 1.0, None);
        let haze = play(&mut world, DistortionPreset::HeatHaze, Vec3::ZERO, 1.0, None);
        assert_eq!(world.get::<DistortionPlayback>(burst).unwrap().started, 10.0);
        start(&mut world, 10.3);
        assert!(world.is_alive(burst), "still playing");
        start(&mut world, 12.0);
        assert!(!world.is_alive(burst) && world.is_alive(haze), "the burst is done; the haze plays on");
    }

    #[test]
    fn one_set_on_an_obj_starts_as_it_appears() {
        let mut world = World::new();
        let obj = world.spawn((Distortion::default(), Transform::default()));
        start(&mut world, 3.0);
        assert_eq!(world.get::<DistortionPlayback>(obj).unwrap().started, 3.0);
    }

    #[test]
    fn pulses_are_laid_over_the_screen_until_they_end() {
        let mut world = World::new();
        start(&mut world, 1.0);
        pulse_json(&mut world, r#"{"pulse": "hit"}"#).unwrap();
        assert_eq!(world.resource::<ScreenPulses>().unwrap().playing.len(), 1);
        start(&mut world, 5.0);
        assert!(world.resource::<ScreenPulses>().unwrap().playing.is_empty());
        assert!(pulse_json(&mut world, r#"{"pulse": "nothing"}"#).is_err());
        let made: u64 = play_json(&mut world, r#"{"preset": "portal", "at": [1, 2, 3]}"#).unwrap().parse().unwrap();
        let made = Entity::from_bits(made);
        assert_eq!(world.get::<Transform>(made).unwrap().position, Vec3::new(1.0, 2.0, 3.0));
    }
}
