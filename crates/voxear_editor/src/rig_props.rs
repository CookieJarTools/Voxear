//! The Camera Rig component's rows: its targets, one Obj picker each and
//! one to add another, then its framing, zoom, damping and shake settings.

use voxear_ecs::{Entity, World};
use voxear_engine::{Game, camera_rigs::CameraRig};
use voxear_scene::Name;

use crate::props::{Part, Prop, Value};

/// A value the Camera Rig component shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RigField {
    /// A target, by its place in the list.
    Target(usize),
    /// An empty picker that adds the Obj picked as a target.
    AddTarget,
    SideView,
    Margin,
    MinSize,
    MaxSize,
    DeadZone,
    FollowDamping,
    ZoomDamping,
    ShakeFrequency,
    ShakeTurn,
    ShakeOnImpacts,
    ImpactSpeed,
}

use RigField as F;

const SETTINGS: [RigField; 11] = [
    F::SideView,
    F::Margin,
    F::MinSize,
    F::MaxSize,
    F::DeadZone,
    F::FollowDamping,
    F::ZoomDamping,
    F::ShakeFrequency,
    F::ShakeTurn,
    F::ShakeOnImpacts,
    F::ImpactSpeed,
];

pub fn props(world: &World, entity: Entity) -> Vec<Prop> {
    let targets = world.get::<CameraRig>(entity).map_or(0, |rig| rig.targets.len());
    let mut props: Vec<Prop> = (0..targets).map(|at| Prop::Rig(F::Target(at))).collect();
    props.push(Prop::Rig(F::AddTarget));
    props.extend(
        SETTINGS
            .into_iter()
            .filter(|field| *field != F::ImpactSpeed || shakes_on_impacts(world, entity))
            .map(Prop::Rig),
    );
    props
}

fn shakes_on_impacts(world: &World, entity: Entity) -> bool {
    world.get::<CameraRig>(entity).is_some_and(|rig| rig.shake_on_impacts)
}

pub fn label(field: RigField) -> String {
    match field {
        F::Target(0) => "Targets",
        F::Target(_) => "",
        F::AddTarget => "Add Target",
        F::SideView => "Side View",
        F::Margin => "Margin",
        F::MinSize => "Min Size",
        F::MaxSize => "Max Size",
        F::DeadZone => "Dead Zone",
        F::FollowDamping => "Follow Damping",
        F::ZoomDamping => "Zoom Damping",
        F::ShakeFrequency => "Shake Frequency",
        F::ShakeTurn => "Shake Turn",
        F::ShakeOnImpacts => "Shake On Impacts",
        F::ImpactSpeed => "Impact Speed",
    }
    .to_string()
}

pub fn tooltip(field: RigField) -> &'static str {
    match field {
        F::Target(_) | F::AddTarget => "The Objs kept in view, as a co-op game's players. Drop an Obj here to add it.",
        F::SideView => {
            "Looks along +Z, square to the X–Y plane, for a game played side on. Off, it keeps the camera's own turn."
        }
        F::Margin => "Room kept round the targets, sideways and up and down.",
        F::MinSize => "The nearest it zooms in, as half the height kept in view.",
        F::MaxSize => "The farthest it zooms out, as half the height kept in view.",
        F::DeadZone => "How far the targets' middle moves, sideways and up and down, before the camera follows.",
        F::FollowDamping => "About how long the camera takes to catch up with the targets. 0 keeps up at once.",
        F::ZoomDamping => "About how long zooming in or out takes. 0 zooms at once.",
        F::ShakeFrequency => "How fast shakes jolt.",
        F::ShakeTurn => "How far shakes turn the camera, for each metre they move it.",
        F::ShakeOnImpacts => "Shakes the camera when a target stops suddenly, as from a hard landing.",
        F::ImpactSpeed => "How fast a target must have been going for stopping to shake the camera.",
    }
}

pub fn key(field: RigField) -> &'static str {
    match field {
        F::Target(_) | F::AddTarget => "targets",
        F::SideView => "side_view",
        F::Margin => "margin",
        F::MinSize => "min_size",
        F::MaxSize => "max_size",
        F::DeadZone => "dead_zone",
        F::FollowDamping => "follow_damping",
        F::ZoomDamping => "zoom_damping",
        F::ShakeFrequency => "shake_frequency",
        F::ShakeTurn => "shake_turn",
        F::ShakeOnImpacts => "shake_on_impacts",
        F::ImpactSpeed => "impact_speed",
    }
}

pub fn unit(field: RigField) -> Option<&'static str> {
    match field {
        F::Margin | F::MinSize | F::MaxSize | F::DeadZone => Some("m"),
        F::FollowDamping | F::ZoomDamping => Some("s"),
        F::ShakeFrequency => Some("Hz"),
        F::ShakeTurn => Some("°/m"),
        F::ImpactSpeed => Some("m/s"),
        _ => None,
    }
}

/// Whether a row picks an Obj.
pub fn picks_obj(field: RigField) -> bool {
    matches!(field, F::Target(_) | F::AddTarget)
}

pub fn get(game: &Game, entity: Entity, field: RigField) -> Option<Value> {
    let world = &game.engine.world;
    let rig = world.get::<CameraRig>(entity)?;
    Some(match field {
        F::Target(at) => {
            let target = *rig.targets.get(at)?;
            Value::Obj(world.get::<Name>(target).map_or_else(|| "None".into(), |name| name.0.clone()))
        }
        F::AddTarget => Value::Obj("None".into()),
        F::SideView => Value::Toggle(rig.side_view),
        F::Margin => Value::Vector(rig.margin.to_vec()),
        F::MinSize => Value::Number(rig.min_size),
        F::MaxSize => Value::Number(rig.max_size),
        F::DeadZone => Value::Vector(rig.dead_zone.to_vec()),
        F::FollowDamping => Value::Number(rig.follow_damping),
        F::ZoomDamping => Value::Number(rig.zoom_damping),
        F::ShakeFrequency => Value::Number(rig.shake_frequency),
        F::ShakeTurn => Value::Number(rig.shake_turn),
        F::ShakeOnImpacts => Value::Toggle(rig.shake_on_impacts),
        F::ImpactSpeed => Value::Number(rig.impact_speed),
    })
}

pub fn set(game: &mut Game, entity: Entity, field: RigField, value: Value) -> bool {
    let Some(rig) = game.engine.world.get_mut::<CameraRig>(entity) else { return false };
    let pair = |numbers: &[f32], high: f32| [0, 1].map(|axis| numbers[axis].clamp(0.0, high));
    match (field, value) {
        (F::SideView, Value::Toggle(on)) => rig.side_view = on,
        (F::Margin, Value::Vector(numbers)) if numbers.len() == 2 => rig.margin = pair(&numbers, 1000.0),
        (F::DeadZone, Value::Vector(numbers)) if numbers.len() == 2 => rig.dead_zone = pair(&numbers, 1000.0),
        // The farthest zoom is never nearer than the nearest.
        (F::MinSize, Value::Number(size)) => {
            rig.min_size = size.clamp(0.01, 100_000.0);
            rig.max_size = rig.max_size.max(rig.min_size);
        }
        (F::MaxSize, Value::Number(size)) => {
            rig.max_size = size.clamp(0.01, 100_000.0);
            rig.min_size = rig.min_size.min(rig.max_size);
        }
        (F::FollowDamping, Value::Number(seconds)) => rig.follow_damping = seconds.clamp(0.0, 60.0),
        (F::ZoomDamping, Value::Number(seconds)) => rig.zoom_damping = seconds.clamp(0.0, 60.0),
        (F::ShakeFrequency, Value::Number(hz)) => rig.shake_frequency = hz.clamp(0.0, 200.0),
        (F::ShakeTurn, Value::Number(degrees)) => rig.shake_turn = degrees.clamp(0.0, 90.0),
        (F::ShakeOnImpacts, Value::Toggle(on)) => rig.shake_on_impacts = on,
        (F::ImpactSpeed, Value::Number(speed)) => rig.impact_speed = speed.clamp(0.0, 1000.0),
        _ => return false,
    }
    true
}

/// Puts the Obj picked in a target's row, or takes the target out for
/// none; an Obj picked in the last row is added. An Obj already a target
/// moves to where it was picked.
pub fn pick_obj(world: &mut World, entity: Entity, field: RigField, obj: Option<Entity>) -> bool {
    let obj = obj.filter(|&obj| obj != entity);
    let Some(rig) = world.get_mut::<CameraRig>(entity) else { return false };
    let before = rig.targets.clone();
    match (field, obj) {
        (F::Target(at), None) if at < rig.targets.len() => drop(rig.targets.remove(at)),
        (F::Target(at), Some(obj)) if at < rig.targets.len() => {
            let had = rig.targets[at];
            rig.targets.retain(|&target| target != obj);
            let at = rig.targets.iter().position(|&target| target == had).unwrap_or(rig.targets.len());
            match rig.targets.get_mut(at) {
                Some(slot) => *slot = obj,
                None => rig.targets.push(obj),
            }
        }
        (F::AddTarget, Some(obj)) if !rig.targets.contains(&obj) => rig.targets.push(obj),
        _ => {}
    }
    rig.targets != before
}

/// The Objs a target's row may pick: every other named Obj, but not one
/// already a target elsewhere in the list.
pub fn obj_choices(world: &World, entity: Entity, field: RigField) -> Vec<Entity> {
    let rig = world.get::<CameraRig>(entity);
    let own = match field {
        F::Target(at) => rig.and_then(|rig| rig.targets.get(at).copied()),
        _ => None,
    };
    let named = world.query_ref::<(Entity, &Name)>().without::<voxear_scene::Destroying>();
    named
        .into_iter()
        .map(|(other, _)| other)
        .filter(|&other| other != entity && !world.has::<voxear_scene::EditorOnly>(other))
        .filter(|other| Some(*other) == own || !rig.is_some_and(|rig| rig.targets.contains(other)))
        .collect()
}

/// The Obj a row points at.
pub fn picked(world: &World, entity: Entity, field: RigField) -> Option<Entity> {
    match field {
        F::Target(at) => world.get::<CameraRig>(entity)?.targets.get(at).copied(),
        _ => None,
    }
}

pub fn add(world: &mut World, entity: Entity) {
    world.insert(entity, CameraRig::default());
}

pub fn remove(world: &mut World, entity: Entity) {
    world.remove::<CameraRig>(entity);
    world.remove::<voxear_engine::camera_rigs::RigMotion>(entity);
}

/// Adds the Camera Rig part where `entity` has the component.
pub fn parts(world: &World, entity: Entity, parts: &mut Vec<Part>) {
    if world.has::<CameraRig>(entity) {
        parts.push(Part::CameraRig);
    }
}

#[cfg(test)]
mod tests {
    use voxear_scene::Transform;

    use super::*;

    #[test]
    fn targets_are_added_moved_and_taken_out_by_picks() {
        let mut world = World::new();
        let rig = world.spawn((Transform::default(), CameraRig::default()));
        let [a, b, c] = ["A", "B", "C"].map(|name| world.spawn((Transform::default(), Name(name.into()))));
        assert!(pick_obj(&mut world, rig, F::AddTarget, Some(a)));
        assert!(pick_obj(&mut world, rig, F::AddTarget, Some(b)));
        assert!(!pick_obj(&mut world, rig, F::AddTarget, Some(a)), "already one");
        assert!(!pick_obj(&mut world, rig, F::AddTarget, Some(rig)), "not itself");
        assert_eq!(props(&world, rig).iter().filter(|p| matches!(p, Prop::Rig(F::Target(_)))).count(), 2);
        assert_eq!(obj_choices(&world, rig, F::AddTarget), [c]);
        assert!(pick_obj(&mut world, rig, F::Target(0), Some(c)));
        assert_eq!(world.get::<CameraRig>(rig).unwrap().targets, [c, b]);
        assert!(pick_obj(&mut world, rig, F::Target(1), Some(c)));
        assert_eq!(world.get::<CameraRig>(rig).unwrap().targets, [c]);
        assert!(pick_obj(&mut world, rig, F::Target(0), None));
        assert!(world.get::<CameraRig>(rig).unwrap().targets.is_empty());
    }
}
