//! An Obj's blend shapes through the editor's link, as `vox editor call` and
//! `vox mcp` reach them: the shapes its model has, with the weight it wears
//! each at, and a weight set, as one step to undo.

use serde_json::{Value as Json, json};
use voxear_engine::model_renderers::{set_shape, shape_names, shape_weight};

use super::{
    Editor,
    link_calls::{Called, done},
};
use crate::{
    history::ObjState,
    link::{bad, need, need_text},
};

impl Editor {
    /// `blend_shapes.get`: each of the model's blend shapes, by name, and the
    /// weight the Obj wears it at.
    pub(super) fn blend_shapes_get(&self, args: &Json) -> Called {
        let entity = self.obj_arg(args)?;
        let world = &self.game.engine.world;
        let shapes: Vec<Json> = shape_names(world, entity)
            .into_iter()
            .map(|name| json!({ "weight": shape_weight(world, entity, &name), "name": name }))
            .collect();
        done(json!({ "shapes": shapes }))
    }

    /// `blend_shapes.set`: has the Obj wear one of its model's blend shapes
    /// at a weight, kept for its scene.
    pub(super) fn blend_shapes_set(&mut self, args: &Json) -> Called {
        let entity = self.obj_arg(args)?;
        let name = need_text(args, "shape")?;
        let weight = need(args, "weight")?.as_f64().ok_or_else(|| bad("`weight` is a number"))? as f32;
        let world = &mut self.game.engine.world;
        if !shape_names(world, entity).iter().any(|shape| shape == name) {
            return Err(bad(format!("the Obj's model has no blend shape `{name}`")));
        }
        let before = ObjState::of(world, entity).ok_or_else(|| bad("the Obj is gone"))?;
        let weight = set_shape(world, entity, name, weight);
        let changed = self.record_change(entity, before);
        done(json!({ "weight": weight, "changed": changed }))
    }
}
