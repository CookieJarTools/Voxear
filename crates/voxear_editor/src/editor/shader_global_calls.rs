//! The project's global shader values through the editor's link, as `vox
//! editor call` and `vox mcp` reach them: each value its `[Globals]` structs
//! declare, with what it is set to, and one set, as a script sets it. Set
//! while playing, a value lasts until play stops.

use serde_json::{Value as Json, json};
use voxear_engine::{
    shader_globals::{self, ShaderGlobals},
    shaders::{GlobalValue, PropertyKind},
};

use super::{
    Editor,
    link_calls::{Called, done},
};
use crate::link::{bad, need, need_text};

impl Editor {
    /// `shader.globals`: every global value, by name, with what it is set to.
    pub(super) fn shader_globals_get(&self) -> Called {
        let Some(globals) = self.game.engine.world.resource::<ShaderGlobals>() else {
            return done(json!({ "globals": [] }));
        };
        let listed: Vec<Json> =
            globals.declared.iter().zip(&globals.written).map(|(value, written)| entry(value, *written)).collect();
        done(json!({ "globals": listed }))
    }

    /// `shader.global.set`: sets one global value, held within its range.
    pub(super) fn shader_global_set(&mut self, args: &Json) -> Called {
        let name = need_text(args, "name")?;
        let value = match need(args, "value")? {
            Json::Number(number) => vec![number.as_f64().unwrap_or_default() as f32],
            Json::Array(numbers) => numbers
                .iter()
                .map(|n| n.as_f64().map(|n| n as f32))
                .collect::<Option<_>>()
                .ok_or_else(|| bad("value is a number, or a list of numbers"))?,
            _ => return Err(bad("value is a number, or a list of two to four numbers")),
        };
        let mut four = [0.0; 4];
        for (slot, number) in four.iter_mut().zip(value) {
            *slot = number;
        }
        let world = &mut self.game.engine.world;
        let Some(kept) = shader_globals::set(world, name, four) else {
            let names: Vec<String> = world
                .resource::<ShaderGlobals>()
                .map(|globals| globals.declared.iter().map(GlobalValue::key).collect())
                .unwrap_or_default();
            return Err(bad(format!("{name} is not a global value; the project has {}", listed(&names))));
        };
        let globals = world.resource::<ShaderGlobals>().expect("just set");
        let declared = &globals.declared[globals.find(name).expect("just set")];
        done(entry(declared, kept))
    }
}

fn listed(names: &[String]) -> String {
    match names.is_empty() {
        true => "none: declare them in a .shader file, as a struct marked [Globals]".to_string(),
        false => names.join(", "),
    }
}

/// One value as the calls give it: a number alone, or as many as it holds.
fn entry(value: &GlobalValue, written: [f32; 4]) -> Json {
    let property = &value.property;
    let numbers = |values: [f32; 4]| match property.kind.values() {
        1 => json!(values[0]),
        count => json!(values[..count]),
    };
    let kind = match property.kind {
        PropertyKind::Float => "float",
        PropertyKind::Float2 => "float2",
        PropertyKind::Float3 => "float3",
        PropertyKind::Float4 => "float4",
        PropertyKind::Color { alpha: false } => "color",
        PropertyKind::Color { alpha: true } => "color_alpha",
        PropertyKind::Toggle => "bool",
        PropertyKind::Picture => "picture",
    };
    let mut entry = json!({
        "name": value.key(),
        "kind": kind,
        "value": numbers(written),
        "default": numbers(property.default),
    });
    if let Some((low, high)) = property.range {
        entry["range"] = json!([low, high]);
    }
    entry
}
