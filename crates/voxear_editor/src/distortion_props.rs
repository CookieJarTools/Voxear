//! The Distortion component's rows: its shape and facing, how far it
//! reaches, bends and splits colours, then its band, twist, speed and
//! steps, and how it plays.

use voxear_ecs::{Entity, World};
use voxear_engine::Game;
use voxear_render::{Distortion, DistortionFacing, DistortionPlayback, DistortionShape};

use crate::props::{Part, Prop, Value};

/// A value the Distortion component shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DistortionField {
    Shape,
    Facing,
    Radius,
    Strength,
    Split,
    Width,
    Twist,
    Speed,
    Blocks,
    Duration,
    Looping,
    Grow,
    DestroyWhenDone,
}

use DistortionField as F;

const FIELDS: [DistortionField; 13] = [
    F::Shape,
    F::Facing,
    F::Radius,
    F::Strength,
    F::Split,
    F::Width,
    F::Twist,
    F::Speed,
    F::Blocks,
    F::Duration,
    F::Looping,
    F::Grow,
    F::DestroyWhenDone,
];

/// Its rows, without those that change nothing: the band's width but for a
/// Ring or a Ripple, the speed but for a Ripple or Haze, and how it plays
/// without a duration.
pub fn props(world: &World, entity: Entity) -> Vec<Prop> {
    let Some(distortion) = world.get::<Distortion>(entity) else { return Vec::new() };
    let banded = matches!(distortion.shape, DistortionShape::Ring | DistortionShape::Ripple);
    let moving = matches!(distortion.shape, DistortionShape::Ripple | DistortionShape::Haze);
    let plays = distortion.duration > 0.0;
    FIELDS
        .into_iter()
        .filter(|field| match field {
            F::Width => banded,
            F::Speed => moving,
            F::Looping | F::Grow | F::DestroyWhenDone => plays,
            _ => true,
        })
        .map(Prop::Distortion)
        .collect()
}

pub fn label(field: DistortionField) -> String {
    match field {
        F::Shape => "Shape",
        F::Facing => "Facing",
        F::Radius => "Radius",
        F::Strength => "Strength",
        F::Split => "Colour Split",
        F::Width => "Width",
        F::Twist => "Twist",
        F::Speed => "Speed",
        F::Blocks => "Blocks",
        F::Duration => "Duration",
        F::Looping => "Looping",
        F::Grow => "Grow",
        F::DestroyWhenDone => "Destroy When Done",
    }
    .to_string()
}

pub fn tooltip(field: DistortionField) -> &'static str {
    match field {
        F::Shape => {
            "Ring for a shockwave, Disk for a blast, Ripple, Twist for a portal, Zoom for a lens, Haze for heat."
        }
        F::Facing => "Square to the camera, or lying flat on the Obj's X–Z plane, as a ring across the ground.",
        F::Radius => "How far out it reaches from its Obj.",
        F::Strength => "How far it moves the picture, as a share of its size on screen. Below 0 bends the other way.",
        F::Split => "How far colours split apart as it bends them. 0 bends them together.",
        F::Width => "How wide the ring's band, or the ripple's waves, are, as a share of its radius.",
        F::Twist => "Turns what it moves about its middle as well, most at its middle.",
        F::Speed => "How fast the ripple's waves or the haze's shimmer move.",
        F::Blocks => "Steps across its radius, for a blocky look. 0 is smooth.",
        F::Duration => "Seconds it plays for, growing from its middle and fading. 0 shows it always.",
        F::Looping => "Plays again each time it ends.",
        F::Grow => "Grows from its middle and fades as it plays. Off, it fades in and out at its size.",
        F::DestroyWhenDone => "Destroys its Obj once it has played, as a burst's.",
    }
}

pub fn key(field: DistortionField) -> &'static str {
    match field {
        F::Shape => "shape",
        F::Facing => "facing",
        F::Radius => "radius",
        F::Strength => "strength",
        F::Split => "split",
        F::Width => "width",
        F::Twist => "twist",
        F::Speed => "speed",
        F::Blocks => "blocks",
        F::Duration => "duration",
        F::Looping => "looping",
        F::Grow => "grow",
        F::DestroyWhenDone => "destroy_when_done",
    }
}

pub fn unit(field: DistortionField) -> Option<&'static str> {
    match field {
        F::Radius => Some("m"),
        F::Twist => Some("°"),
        F::Duration => Some("s"),
        _ => None,
    }
}

fn choice<T: PartialEq + Copy>(all: &[T], value: T, name: fn(T) -> &'static str) -> Value {
    let at = all.iter().position(|one| *one == value).unwrap_or(0);
    Value::Choice(at, all.iter().map(|one| name(*one).to_string()).collect())
}

pub fn get(game: &Game, entity: Entity, field: DistortionField) -> Option<Value> {
    let d = game.engine.world.get::<Distortion>(entity)?;
    Some(match field {
        F::Shape => choice(&DistortionShape::ALL, d.shape, DistortionShape::name),
        F::Facing => choice(&DistortionFacing::ALL, d.facing, DistortionFacing::name),
        F::Radius => Value::Number(d.radius),
        F::Strength => Value::Number(d.strength),
        F::Split => Value::Number(d.split),
        F::Width => Value::Number(d.width),
        F::Twist => Value::Number(d.twist),
        F::Speed => Value::Number(d.speed),
        F::Blocks => Value::Whole(i64::from(d.blocks)),
        F::Duration => Value::Number(d.duration),
        F::Looping => Value::Toggle(d.looping),
        F::Grow => Value::Toggle(d.grow),
        F::DestroyWhenDone => Value::Toggle(d.destroy_when_done),
    })
}

pub fn set(game: &mut Game, entity: Entity, field: DistortionField, value: Value) -> bool {
    let world = &mut game.engine.world;
    let Some(d) = world.get_mut::<Distortion>(entity) else { return false };
    let pick = |at: usize, count: usize| at.min(count - 1);
    match (field, value) {
        (F::Shape, Value::Choice(at, _)) => d.shape = DistortionShape::ALL[pick(at, DistortionShape::ALL.len())],
        (F::Facing, Value::Choice(at, _)) => d.facing = DistortionFacing::ALL[pick(at, DistortionFacing::ALL.len())],
        (F::Radius, Value::Number(n)) => d.radius = n.clamp(0.01, 10_000.0),
        (F::Strength, Value::Number(n)) => d.strength = n.clamp(-2.0, 2.0),
        (F::Split, Value::Number(n)) => d.split = n.clamp(0.0, 4.0),
        (F::Width, Value::Number(n)) => d.width = n.clamp(0.01, 1.0),
        (F::Twist, Value::Number(n)) => d.twist = n.clamp(-1080.0, 1080.0),
        (F::Speed, Value::Number(n)) => d.speed = n.clamp(0.0, 20.0),
        (F::Blocks, Value::Whole(n)) => d.blocks = n.clamp(0, 64) as u32,
        (F::Blocks, Value::Number(n)) => d.blocks = n.round().clamp(0.0, 64.0) as u32,
        (F::Duration, Value::Number(n)) => d.duration = n.clamp(0.0, 600.0),
        (F::Looping, Value::Toggle(on)) => d.looping = on,
        (F::Grow, Value::Toggle(on)) => d.grow = on,
        (F::DestroyWhenDone, Value::Toggle(on)) => d.destroy_when_done = on,
        _ => return false,
    }
    // Played again from its start, so a change to how it plays is seen at once.
    if matches!(field, F::Duration | F::Looping | F::Grow) {
        world.remove::<DistortionPlayback>(entity);
    }
    true
}

pub fn add(world: &mut World, entity: Entity) {
    world.insert(entity, Distortion::default());
}

pub fn remove(world: &mut World, entity: Entity) {
    world.remove::<Distortion>(entity);
    world.remove::<DistortionPlayback>(entity);
}

/// Adds the Distortion part where `entity` has the component.
pub fn parts(world: &World, entity: Entity, parts: &mut Vec<Part>) {
    if world.has::<Distortion>(entity) {
        parts.push(Part::Distortion);
    }
}

#[cfg(test)]
mod tests {
    use voxear_scene::Transform;

    use super::*;

    #[test]
    fn rows_that_change_nothing_are_hidden() {
        let mut world = World::new();
        let obj = world.spawn((Transform::default(), Distortion::default()));
        let shown = props(&world, obj);
        assert!(shown.contains(&Prop::Distortion(F::Width)) && !shown.contains(&Prop::Distortion(F::Speed)));
        assert!(!shown.contains(&Prop::Distortion(F::Looping)), "no duration, nothing to loop");
        world.get_mut::<Distortion>(obj).unwrap().shape = DistortionShape::Haze;
        world.get_mut::<Distortion>(obj).unwrap().duration = 1.0;
        let shown = props(&world, obj);
        assert!(!shown.contains(&Prop::Distortion(F::Width)) && shown.contains(&Prop::Distortion(F::Speed)));
        assert!(shown.contains(&Prop::Distortion(F::Looping)));
    }
}
