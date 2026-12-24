//! Box models made from rigged, animated models in the editor.
//!
//! A model's context menu in the Project panel opens the Box Maker
//! window on it (see `box_model_window`), set to make a box model of cubes
//! of it beside it, 32 cubes across its longest side, with its own clips and
//! those of the model files beside it named as it is, as a pack keeps
//! `Fox_Run.fbx` beside `Fox.fbx`. The models it names are read, and the box
//! model is made, on threads of their own; `box_model.make_from_model` makes
//! one with every setting too.

use serde_json::{Value as Json, json};
use voxear_assets::AssetKind;
use voxear_engine::{
    box_models_from::{self, BoxModelJob, BoxModelSource},
    local_link::{ErrorKind, LinkError},
};
use voxear_render::{
    BoneChange, BoneRole, BoxModel, BoxModelMade, CubeMeasure, MeshOnBone, ModelContents, ModelEye, ModelSkin,
    Renderer, ShapeWorn, VoxelPrintPicture, WornItem, WornOn,
};

use super::{
    Editor,
    link_calls::{Called, done},
};
use crate::{
    box_model_window::{BoxModelWindow, MakeEvent, MakeField, Picked},
    fields::Pick,
    link::{self, bad, need, opt_bool, opt_text, opt_vector, refuse},
    object_picker::{Chosen, PickFor},
    project_view::ProjectEvent,
};

/// A box model being made on a thread of its own: where it goes, when it
/// was started, and what the thread gives back.
pub(super) struct MakingBoxModel {
    pub(super) path: String,
    started: std::time::Instant,
    done: std::sync::mpsc::Receiver<anyhow::Result<BoxModelMade>>,
}

/// A model being read for the Box Maker window, on a thread of its own.
pub(super) struct ReadingModel {
    path: String,
    done: std::sync::mpsc::Receiver<anyhow::Result<ModelContents>>,
}

impl Editor {
    /// Opens the Box Maker window on the model at `model`: as the box
    /// model beside it was made of it, or else with the clips of the files
    /// beside it of its name. On a box model, as that was made.
    pub fn open_box_make(&mut self, model: &str) {
        if voxear_render::is_box_model(model) {
            return self.open_box_make_again(model);
        }
        let Some(picked) = self.picked(model) else { return };
        let beside = box_models_from::path_for(model);
        if !self.box_make.knows(&picked)
            && let Some(made) = box_models_from::made_from(&self.game.content, &beside)
            && made.source.model == picked.reference
        {
            return self.open_box_make_again(&beside);
        }
        let beside = box_models_from::clip_files_beside(&self.game.content, model);
        let beside = beside.iter().filter_map(|path| self.picked(path)).collect();
        self.box_make.open(picked, beside);
        self.show_panel("make-box-model");
    }

    /// Opens the Box Maker window as the box model at `path` was made,
    /// or for an item, as the model it is of was.
    fn open_box_make_again(&mut self, path: &str) {
        let Some(made) = box_models_from::made_from(&self.game.content, path) else {
            return self.notify(&format!("{path} was built by hand, not made from a model"));
        };
        let find = |reference: &str| {
            let guid = self.game.content.parse(reference).ok()?.guid()?;
            let path = self.game.content.db().get(guid)?.path.clone();
            Some(Picked { reference: reference.to_string(), path })
        };
        let Some(model) = find(&made.source.model) else {
            return self.notify(&format!("The model {path} was made from is not in the project"));
        };
        let body = made.item.as_ref().and_then(|item| box_models_from::body_path(path, item));
        let path = body.unwrap_or_else(|| path.to_string());
        self.box_make.open_made(model, path, &made, &find);
        self.show_panel("make-box-model");
    }

    /// The Box Maker window.
    pub fn box_make(&self) -> &BoxModelWindow {
        &self.box_make
    }

    /// Follows the Box Maker window: reads the models it names, opens
    /// the picker for its fields, and makes what it asks for.
    pub(super) fn update_box_make(&mut self) {
        let shown = self.shown(self.nodes.make_box_model_panel);
        for path in self.box_make.unread() {
            if shown && !self.box_make_reads.iter().any(|read| read.path == path) {
                let done = box_models_from::read_contents(&self.game.content, &path);
                self.box_make_reads.push(ReadingModel { path, done });
            }
        }
        let window = &mut self.box_make;
        self.box_make_reads.retain(|read| {
            let contents = match read.done.try_recv() {
                Ok(contents) => contents.map_err(|error| format!("{error:#}")),
                Err(std::sync::mpsc::TryRecvError::Empty) => return true,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Err(format!("{} could not be read", read.path)),
            };
            window.read(&read.path, contents);
            false
        });
        let making = self.box_model_jobs.first().map(|job| job.path.as_str());
        let db = self.game.content.db();
        let event = self.box_make.update(&mut self.ui, shown, making, &|path| db.guid_of(path).is_some());
        match event {
            None => {}
            Some(MakeEvent::Ping(path)) => {
                self.show_panel("project");
                self.project.reveal(&mut self.ui, &path);
            }
            Some(MakeEvent::Browse(field, anchor)) => {
                let (kind, title) = match field.takes_picture() {
                    true => (AssetKind::Texture, "Select Texture"),
                    false => (AssetKind::Model, "Select Model"),
                };
                let mut choices = self.asset_choices(kind);
                // A box model is what it makes, not what it makes one of.
                choices.retain(|choice| match &choice.pick {
                    Chosen::Value(Pick::Asset(Some(path))) => !voxear_render::is_box_model(path),
                    _ => true,
                });
                self.picker.open(&mut self.ui, (PickFor::MakeBoxModel(field), anchor), title, choices, "");
            }
            Some(MakeEvent::Drop(field, source)) => {
                for path in self.dragged_assets(&source) {
                    self.put_box_make(&field, &path);
                }
            }
            Some(MakeEvent::Make(path, source)) => {
                // What was changed by hand is replaced only once that has been said.
                let changed = box_models_from::changed_by_hand(&self.game.content, &path, &source);
                if !changed.is_empty() && self.box_make.ask_to_replace(changed) {
                    return;
                }
                self.box_make.ask_to_replace(Vec::new());
                if let Err(error) = self.start_box_model(&path, &source) {
                    self.notify(&format!("Could not make {path}: {error}"));
                }
            }
        }
    }

    /// Puts the asset picked, or none, in a field of the Box Maker
    /// window.
    pub(super) fn pick_box_make(&mut self, field: &MakeField, pick: &Pick) {
        match pick {
            Pick::Asset(Some(path)) => self.put_box_make(field, path),
            Pick::Asset(None) => self.box_make.set(field, None),
            _ => {}
        }
    }

    /// Puts the asset at `path` in a field of the Box Maker window,
    /// where it is of the kind the field takes.
    pub fn put_box_make(&mut self, field: &MakeField, path: &str) {
        let wanted = if field.takes_picture() { AssetKind::Texture } else { AssetKind::Model };
        let Some(picked) = self.picked(path) else { return };
        let db = self.game.content.db();
        let kind = db.guid_of(path).and_then(|guid| db.get(guid)).map(|entry| entry.kind);
        if kind != Some(wanted) || voxear_render::is_box_model(path) {
            let takes = if field.takes_picture() { "a picture" } else { "a .gltf, .glb or .fbx model" };
            return self.notify(&format!("Only {takes} goes there"));
        }
        match field {
            MakeField::Model => self.open_box_make(path),
            _ => self.box_make.set(field, Some(picked)),
        }
    }

    /// The asset at `path`, as the Box Maker window holds it.
    fn picked(&self, path: &str) -> Option<Picked> {
        let guid = self.game.content.db().guid_of(path)?;
        Some(Picked { reference: guid.to_string(), path: path.to_string() })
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
                self.box_make.found(&path, &made.eyes);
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
        let path = opt_text(args, "path").map_or_else(|| box_models_from::path_for(&model), str::to_string);
        if !voxear_render::is_box_model(&path) {
            return Err(bad(format!("{path} does not end .boxmodel")));
        }
        let kept = match opt_bool(args, "again") {
            Some(true) => {
                let made = box_models_from::made_from(&self.game.content, &path);
                let made = made.filter(|made| made.item.is_none() && made.source.model == guid.to_string());
                let made = made.ok_or_else(|| {
                    refuse(ErrorKind::WrongValue, format!("{path} does not say it was made from {model}"))
                })?;
                Some(made.source)
            }
            _ => None,
        };
        let again = kept.is_some();
        let mut source =
            kept.unwrap_or_else(|| BoxModelSource { model: guid.to_string(), ..BoxModelSource::default() });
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
        if let Some(walls) = args.get("walls").and_then(Json::as_u64) {
            settings.walls = (walls as u32).min(voxear_render::MOST_BOX_MODEL_CUBES);
        }
        if let Some(find) = opt_bool(args, "find_eyes") {
            settings.find_eyes = find;
        }
        if let Some(eyes) = args.get("eyes").filter(|eyes| !eyes.is_null()) {
            let eyes = eyes.as_array().ok_or_else(|| bad("`eyes` is a list of { at, size }"))?;
            settings.eyes = eyes.iter().map(read_eye).collect::<Result<_, _>>()?;
        }
        if let Some(names) = args.get("leave_out").filter(|names| !names.is_null()) {
            settings.leave_out = names_in(names).ok_or_else(|| bad("`leave_out` is a list of meshes' names"))?;
        }
        if let Some(items) = args.get("items").filter(|items| !items.is_null()) {
            let items = items.as_array().ok_or_else(|| bad("`items` is a list"))?;
            settings.items = items.iter().map(|item| self.read_item(item)).collect::<Result<_, _>>()?;
        }
        if let Some(names) = args.get("bring_in").filter(|names| !names.is_null()) {
            settings.bring_in = names_in(names).ok_or_else(|| bad("`bring_in` is a list of meshes' names"))?;
        }
        if let Some(changes) = args.get("bones").filter(|changes| !changes.is_null()) {
            let changes = changes.as_array().ok_or_else(|| bad("`bones` is a list"))?;
            settings.bones = changes.iter().map(read_bone_change).collect::<Result<_, _>>()?;
        }
        if let Some(on) = args.get("on_bones").filter(|on| !on.is_null()) {
            let on = on.as_array().ok_or_else(|| bad("`on_bones` is a list of { mesh, bone }"))?;
            settings.on_bones = on
                .iter()
                .map(|on| Ok(MeshOnBone { mesh: name_in(on, "mesh")?, bone: name_in(on, "bone")? }))
                .collect::<Result<_, LinkError>>()?;
        }
        if let Some(shapes) = args.get("shapes").filter(|shapes| !shapes.is_null()) {
            let shapes = shapes.as_array().ok_or_else(|| bad("`shapes` is a list of { name, weight }"))?;
            settings.shapes = shapes.iter().map(read_shape).collect::<Result<_, _>>()?;
        }
        if let Some(names) = args.get("live_shapes").filter(|names| !names.is_null()) {
            settings.live_shapes = names_in(names).ok_or_else(|| bad("`live_shapes` is a list of shapes' names"))?;
        }
        if let Some(skins) = args.get("skins").filter(|skins| !skins.is_null()) {
            settings.skins = self.read_skins(skins)?;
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
            None if again => source.clips,
            None => {
                let content = &self.game.content;
                let beside = box_models_from::clip_files_beside(content, &model);
                beside.iter().filter_map(|path| content.db().guid_of(path)).map(|guid| guid.to_string()).collect()
            }
        };
        if !again || args.get("pictures").is_some_and(|pictures| !pictures.is_null()) {
            source.pictures = self.read_pictures(args)?;
        }
        let changed = box_models_from::changed_by_hand(&self.game.content, &path, &source);
        if !changed.is_empty() && opt_bool(args, "replace") != Some(true) {
            let changed = changed.join(", ");
            let said =
                format!("{changed} changed by hand since it was made; `replace` true makes it anew all the same");
            return Err(refuse(ErrorKind::WrongValue, said));
        }
        if opt_bool(args, "background") == Some(true) {
            self.start_box_model(&path, &source).map_err(|error| refuse(ErrorKind::WrongValue, error))?;
            return done(json!({ "making": { "path": path } }));
        }
        let started = std::time::Instant::now();
        let (made, items, eyes) = box_models_from::make(&self.game.content, &source)
            .and_then(|made| {
                let items = box_models_from::write_made(&mut self.game.content, &path, &made)?;
                Ok((made.model, items, made.eyes))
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
        done(made_answer(&self.game, &path, &made, &items, &eyes))
    }

    /// `box_model.model_contents`: the meshes a model's file has, those it
    /// hides too, its materials and its bones.
    pub(super) fn box_model_model_contents(&mut self, args: &Json) -> Called {
        let (_, model, kind) = link::resolve_project_asset(&self.game, need(args, "model")?)?;
        if kind != AssetKind::Model || voxear_render::is_box_model(&model) {
            return Err(refuse(ErrorKind::WrongValue, "`model` is not a .gltf, .glb or .fbx model"));
        }
        let has = box_models_from::contents_of(&self.game.content, &model)
            .map_err(|error| refuse(ErrorKind::WrongValue, format!("{error:#}")))?;
        let meshes: Vec<Json> = has
            .meshes
            .iter()
            .map(|mesh| {
                json!({
                    "name": mesh.name,
                    "materials": mesh.materials,
                    "triangles": mesh.triangles,
                    "hidden": mesh.hidden,
                })
            })
            .collect();
        let materials: Vec<Json> =
            has.materials.iter().map(|(part, name)| json!({ "part": part, "name": name })).collect();
        let bones: Vec<Json> = has
            .bones
            .iter()
            .map(|bone| {
                let parent = bone.parent.and_then(|parent| has.bones.get(parent)).map(|parent| &parent.name);
                json!({ "name": bone.name, "parent": parent, "role": bone.role.label() })
            })
            .collect();
        done(
            json!({ "meshes": meshes, "materials": materials, "bones": bones, "shapes": has.shapes, "clips": has.clips }),
        )
    }

    /// The skins a call names: `[{ "name", "pictures" }]`.
    fn read_skins(&self, skins: &Json) -> Result<Vec<ModelSkin>, LinkError> {
        let skins = skins.as_array().ok_or_else(|| bad("`skins` is a list of { name, pictures }"))?;
        let read = |skin| Ok(ModelSkin { name: name_in(skin, "name")?, pictures: self.read_pictures(skin)? });
        skins.iter().map(read).collect()
    }

    /// An item a call names: `{ "name", "meshes", "file", "pictures", "skins" }`, or
    /// a mesh's name alone.
    fn read_item(&self, item: &Json) -> Result<WornItem, LinkError> {
        if let Some(name) = item.as_str() {
            return Ok(WornItem { name: name.to_string(), meshes: vec![name.to_string()], ..WornItem::default() });
        }
        let name = need(item, "name")?.as_str().ok_or_else(|| bad("an item's `name` is text"))?.to_string();
        let file = match item.get("file").filter(|file| !file.is_null()) {
            Some(file) => {
                let (guid, path, kind) = link::resolve_project_asset(&self.game, file)?;
                if kind != AssetKind::Model {
                    return Err(refuse(ErrorKind::WrongValue, format!("{path} is not a model")));
                }
                Some(guid.to_string())
            }
            None => None,
        };
        let meshes = match item.get("meshes").filter(|meshes| !meshes.is_null()) {
            Some(meshes) => names_in(meshes).ok_or_else(|| bad("an item's `meshes` is a list of meshes' names"))?,
            None if file.is_some() => Vec::new(),
            None => vec![name.clone()],
        };
        let on = item.get("on").filter(|on| !on.is_null()).map(read_place).transpose()?;
        let skins = item.get("skins").filter(|skins| !skins.is_null());
        let skins = skins.map(|skins| self.read_skins(skins)).transpose()?.unwrap_or_default();
        Ok(WornItem { name, meshes, file, on, pictures: self.read_pictures(item)?, skins })
    }

    /// The pictures a call gives for a model's parts.
    fn read_pictures(&self, args: &Json) -> Result<Vec<VoxelPrintPicture>, LinkError> {
        let mut pictures = Vec::new();
        for given in args.get("pictures").and_then(Json::as_array).into_iter().flatten() {
            let part = need(given, "part")?.as_str().ok_or_else(|| bad("a picture's `part` is text"))?;
            let (guid, _, kind) = link::resolve_project_asset(&self.game, need(given, "picture")?)?;
            if kind != AssetKind::Texture {
                return Err(refuse(ErrorKind::WrongValue, format!("the picture for {part} is not a picture")));
            }
            let gaps = opt_bool(given, "gaps") == Some(true);
            pictures.push(VoxelPrintPicture { part: part.to_string(), picture: guid.to_string(), gaps });
        }
        Ok(pictures)
    }
}

/// Where on a model an item goes, as a call says: `{ "bone", "position",
/// "rotation", "scale" }`.
fn read_place(on: &Json) -> Result<WornOn, LinkError> {
    let bone = need(on, "bone")?.as_str().ok_or_else(|| bad("an item's `on` has a `bone`, a name"))?;
    Ok(WornOn {
        bone: bone.to_string(),
        position: opt_vector(on, "position")?.unwrap_or_default(),
        rotation: opt_vector(on, "rotation")?.unwrap_or_default(),
        scale: on.get("scale").and_then(Json::as_f64).map_or(1.0, |scale| scale as f32),
    })
}

/// Where an eye of a model is, as a call says: `{ "at", "size" }`, in metres.
fn read_eye(eye: &Json) -> Result<ModelEye, LinkError> {
    let at = opt_vector(eye, "at")?.ok_or_else(|| bad("an eye's `at` is [x, y, z] in metres"))?;
    let size = need(eye, "size")?.as_f64().ok_or_else(|| bad("an eye's `size` is a number of metres"))?;
    Ok(ModelEye { at, size: size as f32 })
}

/// A shape a call has a model made in: `{ "name", "weight" }`, or its name
/// alone for all of it.
fn read_shape(shape: &Json) -> Result<ShapeWorn, LinkError> {
    if let Some(name) = shape.as_str() {
        return Ok(ShapeWorn { name: name.to_string(), weight: 1.0 });
    }
    let weight = shape.get("weight").map_or(Some(1.0), Json::as_f64);
    let weight = weight.ok_or_else(|| bad("a shape's `weight` is a number"))? as f32;
    Ok(ShapeWorn { name: name_in(shape, "name")?, weight })
}

/// A bone made otherwise, as a call says: `{ "bone", "into", "name",
/// "under", "role", "moved" }`.
fn read_bone_change(change: &Json) -> Result<BoneChange, LinkError> {
    let text = |key: &str| opt_text(change, key).map(str::to_string);
    let role = opt_text(change, "role").map(|name| {
        let mut roles = BoneRole::ALL.into_iter();
        roles.find(|role| role.label().eq_ignore_ascii_case(name)).ok_or_else(|| bad(format!("`{name}` is no role")))
    });
    Ok(BoneChange {
        bone: name_in(change, "bone")?,
        into: text("into"),
        name: text("name"),
        under: text("under"),
        role: role.transpose()?,
        moved: opt_vector(change, "moved")?.unwrap_or_default(),
    })
}

/// A name a call gives at `key`.
fn name_in(given: &Json, key: &str) -> Result<String, LinkError> {
    let name = need(given, key)?.as_str().ok_or_else(|| bad(format!("`{key}` is a name")))?;
    Ok(name.to_string())
}

/// A list of names in a call.
fn names_in(names: &Json) -> Option<Vec<String>> {
    names.as_array()?.iter().map(|name| name.as_str().map(str::to_string)).collect()
}

/// What `box_model.make_from_model` answers with for a box model made.
fn made_answer(game: &voxear_engine::Game, path: &str, made: &BoxModel, items: &[String], eyes: &[ModelEye]) -> Json {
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
        "eyes": eyes,
    })
}
