//! A box model's bones and what moves its cubes, for calls: what the Model
//! window's Rig mode does with a brush, done at a place given.

use serde_json::{Value as Json, json};
use voxear_core::math::Vec3;
use voxear_engine::local_link::LinkError;
use voxear_render::{BoxModel, Renderer, RigStroke};

use super::{
    Editor,
    link_calls::{Called, done},
};
use crate::link::{self, bad, need, opt_bool, opt_text, opt_vector};

impl Editor {
    /// The box model a call names, by its path, as its file has it.
    fn called_box_model(&self, args: &Json) -> Result<(String, BoxModel), LinkError> {
        let (_, path, _) = link::resolve_project_asset(&self.game, need(args, "asset")?)?;
        if !voxear_render::is_box_model(&path) {
            return Err(bad(format!("{path} is not a box model")));
        }
        let text = std::fs::read_to_string(self.game.content.db().file(&path));
        let model = text.map_err(anyhow::Error::from).and_then(|text| BoxModel::parse(&text));
        model.map(|model| (path.clone(), model)).map_err(|error| bad(format!("reading {path}: {error:#}")))
    }

    /// `box_model.bones`: the bones, where each turns, and those that move
    /// nothing.
    pub(super) fn box_model_bones(&self, args: &Json) -> Called {
        let (path, model) = self.called_box_model(args)?;
        let idle = model.idle_bones();
        let places = model.rest_matrices();
        let bones: Vec<Json> = model
            .bones
            .iter()
            .enumerate()
            .map(|(at, bone)| {
                json!({
                    "name": bone.name,
                    "parent": bone.parent.map(|parent| &model.bones[parent].name),
                    "role": bone.role.label(),
                    "at": places[at].w_axis.truncate().to_array(),
                    "idle": idle.contains(&at),
                })
            })
            .collect();
        let size = model.bounds().map(|(low, high)| json!({ "least": low.to_array(), "most": high.to_array() }));
        done(json!({
            "asset": link::asset_ref(&self.game, &path),
            "bones": bones,
            "bounds": size,
            "cube": model.pixel_size(),
        }))
    }

    /// `box_model.rig`: a stroke on the cubes round a place, saved.
    pub(super) fn box_model_rig(&mut self, args: &Json, renderer: &mut Renderer) -> Called {
        let (path, mut model) = self.called_box_model(args)?;
        let bone_at = |key: &str| match opt_text(args, key) {
            Some(name) => {
                model.find_bone(name).map(Some).ok_or_else(|| bad(format!("{path} has no bone called {name}")))
            }
            None => Ok(None),
        };
        let (bone, only) = (bone_at("bone")?, bone_at("only")?);
        let much = args.get("strength").and_then(Json::as_f64).map_or(1.0, |much| much.clamp(0.0, 1.0) as f32);
        let stroke = match opt_text(args, "tool").unwrap_or("give") {
            "give" => {
                RigStroke::Give { bone: bone.ok_or_else(|| bad("`bone` is missing: who to give them to"))?, much }
            }
            "smooth" => RigStroke::Smooth,
            "part" => RigStroke::Part,
            "join" => RigStroke::Join,
            other => return Err(bad(format!("`{other}` is not give, smooth, part or join"))),
        };
        let at = opt_vector(args, "at")?.ok_or_else(|| bad("`at` is missing"))?;
        let reach = need(args, "reach")?.as_f64().ok_or_else(|| bad("`reach` is a number"))? as f32;
        let (at, reach) = (Vec3::from(at) * model.pixels_per_block, reach * model.pixels_per_block);
        let mut changed = model.rig_stroke(at, reach, only, stroke);
        if opt_bool(args, "symmetry") == Some(true) {
            let stroke = match stroke {
                RigStroke::Give { bone, much } => RigStroke::Give { bone: model.bone_across(bone), much },
                other => other,
            };
            let only = only.map(|only| model.bone_across(only));
            changed |= model.rig_stroke(at * Vec3::new(-1.0, 1.0, 1.0), reach, only, stroke);
        }
        if changed {
            model.changed_by_hand();
            self.save_box_model(&path, &model, renderer);
            self.model_file_changed(&path);
        }
        done(json!({ "asset": link::asset_ref(&self.game, &path), "changed": changed }))
    }
}
