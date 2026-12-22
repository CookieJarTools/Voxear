//! Box models made from the project's rigged, animated models (see
//! `voxear_render::box_model_from_model`): a `.gltf`, `.glb` or `.fbx`
//! character made of cubes, keeping its skeleton and playing its clips and
//! those of other files of the same skeleton, written as a `.boxmodel`.

use std::collections::HashMap;

use anyhow::{Context, Result, bail};
use voxear_assets::{Access, AssetKind, AssetReader};
use voxear_render::{BoxModel, BoxModelFromModel, BoxModelMade, VoxelPicture, VoxelPrintPicture};

use crate::content::Content;

/// What a box model is made from: its model, the models whose clips it
/// plays too, the pictures its parts are coloured from in place of their
/// own, each by reference, and how it is made.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BoxModelSource {
    pub model: String,
    pub clips: Vec<String>,
    pub pictures: Vec<VoxelPrintPicture>,
    pub settings: BoxModelFromModel,
}

/// What making a box model needs, worked out from the project: its files'
/// paths and a reader of its own, so it can be made on another thread
/// while the editor goes on.
pub struct BoxModelJob {
    model: String,
    clips: Vec<String>,
    pictures: Vec<(String, String)>,
    settings: BoxModelFromModel,
    reader: Box<dyn AssetReader>,
}

impl BoxModelJob {
    /// The job `source` says, its files looked up in `content`.
    pub fn new(content: &Content, source: &BoxModelSource) -> Result<Self> {
        let path_of = |reference: &str, kind: AssetKind| {
            content
                .parse(reference)
                .ok()
                .and_then(|reference| reference.guid())
                .and_then(|guid| content.db().get(guid).filter(|entry| entry.kind == kind))
                .map(|entry| entry.path.clone())
        };
        let model = path_of(&source.model, AssetKind::Model)
            .with_context(|| format!("{} is not a model in the project", source.model))?;
        if voxear_render::is_box_model(&model) {
            bail!("{model} is a box model already");
        }
        let mut clips = Vec::new();
        for clip in &source.clips {
            clips.push(
                path_of(clip, AssetKind::Model).with_context(|| format!("{clip} is not a model in the project"))?,
            );
        }
        let mut pictures = Vec::new();
        for given in &source.pictures {
            let path = path_of(&given.picture, AssetKind::Texture)
                .with_context(|| format!("{} is not a picture in the project", given.picture))?;
            pictures.push((given.part.clone(), path));
        }
        Ok(Self { model, clips, pictures, settings: source.settings.clone(), reader: content.worker_reader() })
    }

    /// The model it is made from.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// Reads the files and makes the box model: a second or more for a
    /// large model with many clips, so best on a thread of its own.
    pub fn run(mut self) -> Result<BoxModelMade> {
        let mut pictures = HashMap::new();
        for (part, path) in &self.pictures {
            let bytes = self.reader.read(path)?;
            let picture = image::load_from_memory(&bytes).with_context(|| format!("reading {path}"))?.to_rgba8();
            pictures.insert(part.clone(), VoxelPicture::new(picture.width(), picture.height(), picture.as_raw()));
        }
        let reader = &mut self.reader;
        let mut read = |path: &str| reader.read(path);
        // Clips of other files play as they would on the model itself: turning its bones, keeping their lengths.
        let fit = crate::animation::retarget::retarget;
        voxear_render::box_model_from_model_file(
            &self.model,
            &mut read,
            &self.clips,
            pictures,
            Some(&fit),
            &self.settings,
        )
        .with_context(|| format!("making a box model of {}", self.model))
    }

    /// Runs it on a thread of its own: the box model, or why it could not
    /// be made, comes back through the receiver.
    pub fn spawn(self) -> std::sync::mpsc::Receiver<Result<BoxModelMade>> {
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("box model from a model".into())
            .spawn(move || {
                let _ = send.send(self.run());
            })
            .expect("a thread for a box model");
        receive
    }
}

/// Makes the box model `source` says, read from `content`.
pub fn make(content: &Content, source: &BoxModelSource) -> Result<BoxModelMade> {
    BoxModelJob::new(content, source)?.run()
}

/// Writes `model` to `path`, a `.boxmodel` in the project, which content
/// reads again when next asked for.
pub fn write(content: &mut Content, path: &str, model: &BoxModel) -> Result<()> {
    if !voxear_render::is_box_model(path) {
        bail!("{path} is not a .boxmodel");
    }
    let Some(mounts) = content.mounts() else { bail!("models in built content cannot change") };
    let (mount, _) = mounts.locate(path);
    if mounts.access(&mount) == Access::ReadOnly {
        bail!("{path} is in a package from the package cache, which is not changed");
    }
    let file = mounts.file(path);
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(&file, model.to_text()).with_context(|| format!("writing {}", file.display()))?;
    if content.db().guid_of(path).is_none() {
        content.rescan()?;
    }
    content.forget(path);
    Ok(())
}

/// Writes what was made from a model: itself to `path`, and each of its
/// items beside it. Returns the items' paths.
pub fn write_made(content: &mut Content, path: &str, made: &BoxModelMade) -> Result<Vec<String>> {
    write(content, path, &made.model)?;
    let mut items = Vec::new();
    for (name, item) in &made.items {
        let path = item_path(path, name);
        write(content, &path, item)?;
        items.push(path);
    }
    Ok(items)
}

/// An item's path beside the box model at `path`: `Horse Saddle.boxmodel`
/// for the Saddle of `Horse.boxmodel`.
pub fn item_path(path: &str, name: &str) -> String {
    let stem = path.rsplit_once('.').map_or(path, |(stem, _)| stem);
    let name: String = name.chars().map(|c| if r#"/\:*?"<>|"#.contains(c) { ' ' } else { c }).collect();
    format!("{stem} {}.boxmodel", name.trim())
}

/// A box model's path for a model's: beside it, its name the model's.
pub fn path_for(model: &str) -> String {
    let stem = model.rsplit_once('.').map_or(model, |(stem, _)| stem);
    format!("{stem}.boxmodel")
}

/// The models in the folder of `model`, and in a folder beside it, whose
/// names are its own and then a `_`, `-` or space: a pack's files of the
/// same animal's clips, as `Fox_Run.fbx` is of `Fox.fbx`, and not
/// `FoxCorgi.fbx`. By path. A file with no clips of its bones brings none.
pub fn clip_files_beside(content: &Content, model: &str) -> Vec<String> {
    let path = std::path::Path::new(model);
    let stem = path.file_stem().map(|stem| stem.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let folder = model.rsplit_once('/').map_or("", |(folder, _)| folder);
    let above = folder.rsplit_once('/').map_or("", |(above, _)| above);
    let named = |file: &str| {
        let file = file.to_ascii_lowercase();
        file.strip_prefix(&stem).is_some_and(|rest| rest.starts_with(['_', '-', ' ']))
    };
    let mut found: Vec<String> = content
        .db()
        .entries()
        .filter(|entry| entry.kind == AssetKind::Model && entry.path != model)
        .filter(|entry| !voxear_render::is_box_model(&entry.path))
        .filter(|entry| {
            let (within, file) = entry.path.rsplit_once('/').unwrap_or(("", &entry.path));
            let near = within == folder || within.rsplit_once('/').map_or("", |(up, _)| up) == above;
            near && named(file)
        })
        .map(|entry| entry.path.clone())
        .collect();
    found.sort();
    found
}
