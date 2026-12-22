//! Box models made from rigged, animated models in the editor.
//!
//! A model's context menu in the Project panel makes a box model of cubes
//! of it beside it (**Make Box Model**), 32 cubes across its longest side,
//! with its own clips and those of the model files beside it named as it
//! is, as a pack keeps `Fox_Run.fbx` beside `Fox.fbx`. It is made on a
//! thread of its own, as a Voxel Print is; `box_model.make_from_model`
//! makes one with every setting.

use serde_json::{Value as Json, json};
use voxear_assets::AssetKind;
use voxear_engine::{
    box_models_from::{self, BoxModelJob, BoxModelSource},
    local_link::ErrorKind,
};
use voxear_render::{BoxModel, BoxModelMade, CubeMeasure, Renderer, VoxelPrintPicture, WornItem};

use super::{
    Editor,
    link_calls::{Called, done},
};
use crate::{
    link::{self, bad, need, opt_bool, opt_text, refuse},
    project_view::ProjectEvent,
};

/// A box model being made on a thread of its own: where it goes, when it
/// was started, and what the thread gives back.
pub(super) struct MakingBoxModel {
    pub(super) path: String,
    started: std::time::Instant,
    done: std::sync::mpsc::Receiver<anyhow::Result<BoxModelMade>>,
}

impl Editor {
    /// Makes a box model of the model at `model` beside it, with the clips
    /// of the files beside it of its name.
    pub(super) fn make_box_model_of(&mut self, model: &str) {
        let Some(guid) = self.game.content.db().guid_of(model) else { return };
        let content = &self.game.content;
        let clips = box_models_from::clip_files_beside(content, model);
        let clips = clips.iter().filter_map(|path| content.db().guid_of(path)).map(|guid| guid.to_string());
        let source = BoxModelSource { model: guid.to_string(), clips: clips.collect(), ..BoxModelSource::default() };
        let path = box_models_from::path_for(model);
        if let Err(error) = self.start_box_model(&path, &source) {
            self.notify(&format!("Could not make {path}: {error}"));
        }
    }

    /// Starts making the box model at `path` as `source` says, on a thread
    /// of its own; once made it is written and selected.
    pub(super) fn start_box_model(&mut self, path: &str, source: &BoxModelSource) -> Result<(), String> {
        if self.box_model_jobs.iter().any(|job| job.path == path) {
            return Err(format!("{path} is being made already"));
        }
        let job = BoxModelJob::new(&self.game.content, source).map_err(|error| format!("{error:#}"))?;
        self.notify(&format!("Making {path} from {}", job.model()));
        let making = MakingBoxModel { path: path.to_string(), started: std::time::Instant::now(), done: job.spawn() };
        self.box_model_jobs.push(making);
        Ok(())
    }

    /// Whether a box model is being made.
    pub fn is_making_box_models(&self) -> bool {
        !self.box_model_jobs.is_empty()
    }

    /// Writes and selects the box models whose threads are done.
    pub(super) fn finish_box_models(&mut self, renderer: &mut Renderer) {
        let mut done = Vec::new();
        self.box_model_jobs.retain(|job| match job.done.try_recv() {
            Ok(made) => {
                done.push((job.path.clone(), job.started, made));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                done.push((job.path.clone(), job.started, Err(anyhow::anyhow!("its thread stopped"))));
                false
            }
        });
        for (path, started, made) in done {
            let written = made.and_then(|made| {
                let items = box_models_from::write_made(&mut self.game.content, &path, &made)?;
                Ok((made.model, items))
            });
            let (model, items) = match written {
                Ok(written) => written,
                Err(error) => {
                    self.notify(&format!("Could not make {path}: {error:#}"));
                    continue;
                }
            };
            let took = started.elapsed().as_secs_f32();
            let (bones, clips) = (model.bones.len(), model.clips.len());
            self.notify(&format!("Made {path}: {bones} bones, {clips} clips in {took:.1} s"));
            self.files_seen();
            for path in std::iter::once(&path).chain(&items) {
                let aside = self.play.edit_world();
                if let Err(error) = self.game.reimport_model(renderer, path, aside) {
                    tracing::warn!("could not draw {path} as made: {error:#}");
                }
            }
            self.asset_previews.clear(renderer);
            self.project_event(ProjectEvent::Changed { select: Some(path.clone()), rename: false }, renderer);
            if let Some(item) = self.project.item(&path) {
                self.inspector.show_asset(&mut self.ui, &self.game, &item);
            }
        }
    }

    /// `box_model.make_from_model`: a box model of cubes made from a rigged
    /// model, now or on a thread of its own.
    pub(super) fn box_model_make_from_model(&mut self, args: &Json, renderer: &mut Renderer) -> Called {
        let (guid, model, kind) = link::resolve_project_asset(&self.game, need(args, "model")?)?;
        if kind != AssetKind::Model || voxear_render::is_box_model(&model) {
            return Err(refuse(ErrorKind::WrongValue, "`model` is not a .gltf, .glb or .fbx model"));
        }
        let mut source = BoxModelSource { model: guid.to_string(), ..BoxModelSource::default() };
        let settings = &mut source.settings;
        if let Some(cubes) = args.get("cubes").and_then(Json::as_u64) {
            settings.cubes = (cubes as u32).clamp(1, voxear_render::MOST_BOX_MODEL_CUBES);
        }
        if let Some(measure) = opt_text(args, "measure") {
            settings.measure = match measure {
                "across" => CubeMeasure::Across,
                "per_metre" => CubeMeasure::PerMetre,
                other => return Err(bad(format!("`{other}` is not across or per_metre"))),
            };
        }
        if let Some(colours) = args.get("colours").and_then(Json::as_u64) {
            settings.colours = (colours as u32).clamp(1, voxear_render::MOST_BOX_MODEL_COLOURS);
        }
        if let Some(overlap) = args.get("overlap").and_then(Json::as_u64) {
            settings.overlap = (overlap as u32).min(8);
        }
        if let Some(roles) = opt_bool(args, "roles") {
            settings.roles = roles;
        }
        if let Some(in_between) = opt_bool(args, "in_between") {
            settings.in_between = in_between;
        }
        if let Some(stretch) = opt_bool(args, "stretch") {
            settings.stretch = stretch;
        }
        if let Some(names) = args.get("leave_out").filter(|names| !names.is_null()) {
            let names = names.as_array().map(|names| names.iter().map(|name| name.as_str().map(str::to_string)));
            settings.leave_out = names
                .and_then(|names| names.collect::<Option<_>>())
                .ok_or_else(|| bad("`leave_out` is a list of meshes' names"))?;
        }
        if let Some(items) = args.get("items").filter(|items| !items.is_null()) {
            let items = items.as_array().and_then(|items| items.iter().map(read_item).collect::<Option<_>>());
            settings.items = items.ok_or_else(|| bad("`items` is [{ \"name\": …, \"meshes\": [<name>, …] }]"))?;
        }
        source.clips = match args.get("clips").filter(|clips| !clips.is_null()) {
            Some(clips) => {
                let clips = clips.as_array().ok_or_else(|| bad("`clips` is a list of models"))?;
                let mut found = Vec::new();
                for clip in clips {
                    let (guid, path, kind) = link::resolve_project_asset(&self.game, clip)?;
                    if kind != AssetKind::Model {
                        return Err(refuse(ErrorKind::WrongValue, format!("{path} is not a model")));
                    }
                    found.push(guid.to_string());
                }
                found
            }
            None => {
                let content = &self.game.content;
                let beside = box_models_from::clip_files_beside(content, &model);
                beside.iter().filter_map(|path| content.db().guid_of(path)).map(|guid| guid.to_string()).collect()
            }
        };
        if let Some(pictures) = args.get("pictures").and_then(Json::as_array) {
            for given in pictures {
                let part = need(given, "part")?.as_str().ok_or_else(|| bad("a picture's `part` is text"))?;
                let (guid, _, kind) = link::resolve_project_asset(&self.game, need(given, "picture")?)?;
                if kind != AssetKind::Texture {
                    return Err(refuse(ErrorKind::WrongValue, format!("the picture for {part} is not a picture")));
                }
                source.pictures.push(VoxelPrintPicture { part: part.to_string(), picture: guid.to_string() });
            }
        }
        let path = opt_text(args, "path").map_or_else(|| box_models_from::path_for(&model), str::to_string);
        if !voxear_render::is_box_model(&path) {
            return Err(bad(format!("{path} does not end .boxmodel")));
        }
        if opt_bool(args, "background") == Some(true) {
            self.start_box_model(&path, &source).map_err(|error| refuse(ErrorKind::WrongValue, error))?;
            return done(json!({ "making": { "path": path } }));
        }
        let started = std::time::Instant::now();
        let (made, items) = box_models_from::make(&self.game.content, &source)
            .and_then(|made| {
                let items = box_models_from::write_made(&mut self.game.content, &path, &made)?;
                Ok((made.model, items))
            })
            .map_err(|error| refuse(ErrorKind::WrongValue, format!("{error:#}")))?;
        tracing::info!("made the box model {path} in {:.1} s", started.elapsed().as_secs_f32());
        self.files_seen();
        for path in std::iter::once(&path).chain(&items) {
            let aside = self.play.edit_world();
            if let Err(error) = self.game.reimport_model(renderer, path, aside) {
                tracing::warn!("could not draw {path} as made: {error:#}");
            }
            self.model_file_changed(path);
        }
        done(made_answer(&self.game, &path, &made, &items))
    }
}

/// An item a call names: `{ "name", "meshes" }`, or a mesh's name alone.
fn read_item(item: &Json) -> Option<WornItem> {
    if let Some(name) = item.as_str() {
        return Some(WornItem { name: name.to_string(), meshes: vec![name.to_string()] });
    }
    let meshes = item.get("meshes")?.as_array()?.iter().map(|mesh| mesh.as_str().map(str::to_string));
    Some(WornItem { name: item.get("name")?.as_str()?.to_string(), meshes: meshes.collect::<Option<_>>()? })
}

/// What `box_model.make_from_model` answers with for a box model made.
fn made_answer(game: &voxear_engine::Game, path: &str, made: &BoxModel, items: &[String]) -> Json {
    let items: Vec<Json> = items.iter().map(|path| link::asset_ref(game, path)).collect();
    let clips: Vec<Json> = made
        .clips
        .iter()
        .map(|clip| json!({ "name": clip.name, "length": clip.length, "looping": clip.looping }))
        .collect();
    let roles: Vec<Json> = made
        .bones
        .iter()
        .filter(|bone| bone.role != voxear_render::BoneRole::None)
        .map(|bone| json!({ "bone": bone.name, "role": bone.role.label() }))
        .collect();
    json!({
        "asset": link::asset_ref(game, path),
        "bones": made.bones.len(),
        "boxes": made.boxes().count(),
        "cubes_per_metre": made.pixels_per_block,
        "colours": made.palette.len(),
        "clips": clips,
        "roles": roles,
        "items": items,
    })
}
