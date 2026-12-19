//! Global shader values for scripts (`Shader.SetGlobal` in Voxear.Core) and
//! calls: the values the project's `[Globals]` structs declare (see
//! `shaders::global_values`), each set by its struct's name and its own, as
//! `Madness.sanity`, and read by every custom shader as `Madness.now()`.
//! The world keeps them as written; the renderer draws with them, colours in
//! linear light, from `voxear_render::ShaderGlobalValues`.

use voxear_ecs::{Entity, World};
use voxear_render::ShaderGlobalValues;
use voxear_scripting::ComponentKind;

use crate::shaders::{GlobalValue, PropertyKind};

// What `texts` answers, as `Shader` in Voxear.Core numbers it: a value's place by its name, as `Madness.sanity`.
const FIND: i32 = 0;

/// The project's global values and what each is set to, as written: a
/// colour in sRGB, as it looks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShaderGlobals {
    pub declared: Vec<GlobalValue>,
    pub written: Vec<[f32; 4]>,
}

impl ShaderGlobals {
    /// A value's place by its name, as `Madness.sanity`.
    pub fn find(&self, key: &str) -> Option<usize> {
        self.declared.iter().position(|value| value.key() == key)
    }
}

pub(crate) fn register() {
    voxear_scripting::set_kind_values(ComponentKind::ShaderGlobals, values);
    voxear_scripting::set_kind_texts(ComponentKind::ShaderGlobals, texts);
}

/// Puts the project's global values on the world as its shaders declare
/// them now: those still declared keep what they were set to, those new
/// start at their defaults.
pub fn refresh(world: &mut World, declared: Vec<GlobalValue>) {
    let kept = world.remove_resource::<ShaderGlobals>().unwrap_or_default();
    let written = declared
        .iter()
        .map(|value| match kept.find(&value.key()) {
            Some(at) if kept.declared[at].property.kind == value.property.kind => kept.written[at],
            _ => value.property.default,
        })
        .collect();
    put(world, ShaderGlobals { declared, written });
}

/// What the value named `key` is set to, as written.
pub fn get(world: &World, key: &str) -> Option<[f32; 4]> {
    let globals = world.resource::<ShaderGlobals>()?;
    Some(globals.written[globals.find(key)?])
}

/// Sets the value named `key`, held within its range, and returns it as
/// kept; `None` for a value the project does not declare.
pub fn set(world: &mut World, key: &str, value: [f32; 4]) -> Option<[f32; 4]> {
    let at = world.resource::<ShaderGlobals>()?.find(key)?;
    set_at(world, at, value)
}

fn set_at(world: &mut World, at: usize, value: [f32; 4]) -> Option<[f32; 4]> {
    let mut globals = world.remove_resource::<ShaderGlobals>()?;
    let kept = globals.declared.get(at).map(|declared| held(declared, value));
    if let Some(kept) = kept {
        globals.written[at] = kept;
    }
    put(world, globals);
    kept
}

/// `value` as a global of `declared`'s kind keeps it: within its range,
/// a colour within 0 and 1, and what is not a number as its default.
fn held(declared: &GlobalValue, value: [f32; 4]) -> [f32; 4] {
    let property = &declared.property;
    let mut kept = [0.0; 4];
    for (at, slot) in kept.iter_mut().enumerate().take(property.kind.values()) {
        let number = if value[at].is_finite() { value[at] } else { property.default[at] };
        *slot = match (property.kind, property.range) {
            (PropertyKind::Color { .. }, _) => number.clamp(0.0, 1.0),
            (PropertyKind::Toggle, _) => f32::from(u8::from(number > 0.5)),
            (_, Some((low, high))) => number.clamp(low, high),
            _ => number,
        };
    }
    kept
}

/// Keeps `globals` on the world, and what the renderer draws with.
fn put(world: &mut World, globals: ShaderGlobals) {
    let gpu = globals
        .declared
        .iter()
        .zip(&globals.written)
        .map(|(declared, written)| {
            crate::content::default_on_gpu(&crate::shaders::ShaderProperty {
                default: *written,
                ..declared.property.clone()
            })
        })
        .collect();
    world.insert_resource(ShaderGlobalValues(gpu));
    world.insert_resource(globals);
}

fn values(world: &mut World, _: Entity, what: i32, written: Option<[f32; 4]>) -> Option<[f32; 4]> {
    let at = usize::try_from(what).ok()?;
    match written {
        None => world.resource::<ShaderGlobals>()?.written.get(at).copied(),
        Some(value) => set_at(world, at, value),
    }
}

fn texts(world: &mut World, _: Entity, what: i32, text: &str) -> Option<String> {
    match what {
        FIND => world.resource::<ShaderGlobals>()?.find(text).map(|at| at.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shaders::ShaderProperty;

    fn declared(name: &str, kind: PropertyKind, default: [f32; 4], range: Option<(f32, f32)>) -> GlobalValue {
        let property = ShaderProperty { name: name.into(), kind, default, range, tooltip: None };
        GlobalValue { owner: "Madness".into(), property, slot: 0 }
    }

    #[test]
    fn values_are_set_by_name_held_in_range_and_drawn_in_linear_light() {
        let mut world = World::new();
        let sanity = declared("sanity", PropertyKind::Float, [1.0, 0.0, 0.0, 0.0], Some((0.0, 1.0)));
        let tint = declared("tint", PropertyKind::Color { alpha: false }, [1.0, 1.0, 1.0, 0.0], None);
        refresh(&mut world, vec![sanity.clone(), tint.clone()]);
        assert_eq!(get(&world, "Madness.sanity"), Some([1.0, 0.0, 0.0, 0.0]), "its default");
        assert_eq!(set(&mut world, "Madness.sanity", [3.0, 9.0, 9.0, 9.0]), Some([1.0, 0.0, 0.0, 0.0]), "held");
        assert_eq!(set(&mut world, "Madness.sanity", [0.25, 0.0, 0.0, 0.0]), Some([0.25, 0.0, 0.0, 0.0]));
        assert_eq!(set(&mut world, "Madness.tint", [0.5, 2.0, f32::NAN, 1.0]), Some([0.5, 1.0, 1.0, 0.0]));
        assert_eq!(set(&mut world, "Madness.fear", [1.0; 4]), None, "not declared");
        let drawn = &world.resource::<ShaderGlobalValues>().unwrap().0;
        assert_eq!(drawn[0], [0.25, 0.0, 0.0, 0.0]);
        assert!((drawn[1][0] - 0.214).abs() < 0.001, "sRGB 0.5 drawn as linear, {:?}", drawn[1]);

        // Shaders read again keep what was set, and a new value starts at its default.
        let fear = declared("fear", PropertyKind::Float4, [0.0, 1.0, 2.0, 3.0], None);
        refresh(&mut world, vec![fear, sanity, tint]);
        assert_eq!(get(&world, "Madness.sanity"), Some([0.25, 0.0, 0.0, 0.0]));
        assert_eq!(get(&world, "Madness.fear"), Some([0.0, 1.0, 2.0, 3.0]));
        assert_eq!(values(&mut world, Entity::NULL, 1, None), Some([0.25, 0.0, 0.0, 0.0]), "by place");
        assert_eq!(texts(&mut world, Entity::NULL, FIND, "Madness.tint").as_deref(), Some("2"));
    }
}
