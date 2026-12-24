//! Box models made from the project's rigged, animated models (see
//! `voxear_render::box_model_from_model`): a `.gltf`, `.glb` or `.fbx`
//! character made of cubes, keeping its skeleton and playing its clips and
//! those of other files of the same skeleton, written as a `.boxmodel`.

use std::collections::HashMap;

use anyhow::{Context, Result, bail};
use voxear_assets::{Access, AssetKind, AssetReader};
pub use voxear_render::BoxModelSource;
use voxear_render::{
    BoxModel, BoxModelFromModel, BoxModelMade, BoxModelMadeFrom, BoxModelPictures, ModelContents, ModelSkin,
    VoxelPicture, VoxelPrintPicture,
};

use crate::content::Content;

/// What making a box model needs, worked out from the project: its files'
/// paths and a reader of its own, so it can be made on another thread
/// while the editor goes on.
pub struct BoxModelJob {
    model: String,
    clips: Vec<String>,
    pictures: Vec<PartPicture>,
    /// Those of its other skins, by the skin.
    skin_pictures: Vec<Vec<PartPicture>>,
    /// Those of items that come from files of their own, by the item.
    item_pictures: Vec<(usize, PartPicture)>,
    /// Those of the skins of items that have their own, by the item and skin.
    item_skin_pictures: HashMap<usize, Vec<Vec<PartPicture>>>,
    settings: BoxModelFromModel,
    /// As it was asked for, which the box model keeps.
    source: BoxModelSource,
    reader: Box<dyn AssetReader>,
}

/// A picture given for a part of a model.
#[derive(Clone)]
struct PartPicture {
    part: String,
    path: String,
    /// Whether no cube is made where it is see-through.
    gaps: bool,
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
        let picture_of = |given: &VoxelPrintPicture| -> Result<PartPicture> {
            let path = path_of(&given.picture, AssetKind::Texture)
                .with_context(|| format!("{} is not a picture in the project", given.picture))?;
            // A part with gaps has them in every skin.
            let gapped = |other: &VoxelPrintPicture| other.part == given.part && other.gaps;
            let gaps = given.gaps || source.pictures.iter().any(gapped);
            Ok(PartPicture { part: given.part.clone(), path, gaps })
        };
        let pictures = source.pictures.iter().map(picture_of).collect::<Result<_>>()?;
        let of_skin = |skin: &ModelSkin| -> Result<Vec<PartPicture>> { skin.pictures.iter().map(picture_of).collect() };
        let skin_pictures = source.settings.skins.iter().map(of_skin).collect::<Result<_>>()?;
        let mut settings = source.settings.clone();
        let mut item_pictures = Vec::new();
        let mut item_skin_pictures = HashMap::new();
        for (index, item) in settings.items.iter_mut().enumerate() {
            item_skin_pictures.insert(index, item.skins.iter().map(of_skin).collect::<Result<_>>()?);
            let Some(file) = &mut item.file else { continue };
            *file = path_of(file, AssetKind::Model)
                .filter(|path| !voxear_render::is_box_model(path))
                .with_context(|| format!("{file}, which {} comes from, is not a model in the project", item.name))?;
            for given in &item.pictures {
                // Its file's parts are its own, whatever the model's of that name have.
                item_pictures.push((index, PartPicture { gaps: given.gaps, ..picture_of(given)? }));
            }
        }
        Ok(Self {
            model,
            clips,
            pictures,
            skin_pictures,
            item_pictures,
            item_skin_pictures,
            settings,
            source: source.clone(),
            reader: content.worker_reader(),
        })
    }

    /// The model it is made from.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// Reads the files and makes the box model: a second or more for a
    /// large model with many clips, so best on a thread of its own.
    pub fn run(mut self) -> Result<BoxModelMade> {
        let reader = &mut self.reader;
        let mut picture = |given: &PartPicture| -> Result<VoxelPicture> {
            let bytes = reader.read(&given.path)?;
            let picture = image::load_from_memory(&bytes).with_context(|| format!("reading {}", given.path))?;
            let picture = picture.to_rgba8();
            let of = if given.gaps { VoxelPicture::with_gaps } else { VoxelPicture::new };
            Ok(of(picture.width(), picture.height(), picture.as_raw()))
        };
        let mut by_part = |given: &Vec<PartPicture>| -> Result<HashMap<String, VoxelPicture>> {
            given.iter().map(|given| Ok((given.part.clone(), picture(given)?))).collect()
        };
        let mut given = BoxModelPictures { model: by_part(&self.pictures)?, ..BoxModelPictures::default() };
        given.skins = self.skin_pictures.iter().map(&mut by_part).collect::<Result<_>>()?;
        for (item, skins) in &self.item_skin_pictures {
            given.item_skins.insert(*item, skins.iter().map(&mut by_part).collect::<Result<_>>()?);
        }
        for (item, theirs) in &self.item_pictures {
            given.items.entry(*item).or_default().insert(theirs.part.clone(), picture(theirs)?);
        }
        let mut read = |path: &str| reader.read(path);
        // Clips of other files play as they would on the model itself: turning its bones, keeping their lengths but for
        // those that slide.
        let fit = crate::animation::retarget::retarget_sliding;
        let mut made = voxear_render::box_model_from_model_file(
            &self.model,
            &mut read,
            &self.clips,
            given,
            Some(&fit),
            &self.settings,
        )
        .with_context(|| format!("making a box model of {}", self.model))?;
        let from = |item: Option<String>| {
            Some(Box::new(BoxModelMadeFrom { item, source: self.source.clone(), ..BoxModelMadeFrom::default() }))
        };
        made.model.made_from = from(None);
        if let Some(from) = made.model.made_from.as_mut().filter(|from| from.source.settings.eyes.is_empty()) {
            from.found_eyes = made.eyes.clone();
        }
        for (name, item) in &mut made.items {
            item.made_from = from(Some(name.clone()));
        }
        Ok(made)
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

/// What the model at `path` has to make a box model of: its meshes, those
/// its file hides too, its materials and its bones.
pub fn contents_of(content: &Content, path: &str) -> Result<ModelContents> {
    let mut reader = content.worker_reader();
    voxear_render::model_contents(path, &mut |path: &str| reader.read(path))
}

/// [`contents_of`] on a thread of its own, as a large model takes a second
/// to read.
pub fn read_contents(content: &Content, path: &str) -> std::sync::mpsc::Receiver<Result<ModelContents>> {
    let (send, receive) = std::sync::mpsc::channel();
    let (mut reader, path) = (content.worker_reader(), path.to_string());
    std::thread::Builder::new()
        .name("a model's contents".into())
        .spawn(move || {
            let _ = send.send(voxear_render::model_contents(&path, &mut |path: &str| reader.read(path)));
        })
        .expect("a thread for a model's contents");
    receive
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
/// items and its other skins beside it. Returns the items' paths.
pub fn write_made(content: &mut Content, path: &str, made: &BoxModelMade) -> Result<Vec<String>> {
    // A pack's own pictures are often named as a skin would be: only one made here before is written over.
    let before = made_from(content, path).map(|made| skin_paths(path, &made.source.settings)).unwrap_or_default();
    let mut skins = Vec::new();
    for skin in &made.skins {
        let of = skin.item.as_ref().map_or_else(|| path.to_string(), |item| item_path(path, item));
        let to = skin_path(&of, &skin.name);
        let Some(mounts) = content.mounts() else { bail!("models in built content cannot change") };
        let file = mounts.file(&to);
        if file.exists() && !before.contains(&to) {
            bail!("{to} is there already, which the skin {} would write over: call it something else", skin.name);
        }
        skins.push((to, file, &skin.sheet));
    }
    write(content, path, &made.model)?;
    let mut items = Vec::new();
    for (name, item) in &made.items {
        let path = item_path(path, name);
        write(content, &path, item)?;
        items.push(path);
    }
    for (path, file, sheet) in &skins {
        std::fs::write(file, sheet.to_png()?).with_context(|| format!("writing {}", file.display()))?;
        if content.db().guid_of(path).is_none() {
            content.rescan()?;
        }
        // A build ships each pixel as it is: a cube's colour is one of them.
        let import = voxear_assets::TextureImport { compress: false, ..voxear_assets::TextureImport::read(file) };
        import.write(file)?;
        content.forget(path);
    }
    Ok(items)
}

/// Every picture making the box model at `path` as `settings` say may write:
/// its skins, and its items' in their own or its.
fn skin_paths(path: &str, settings: &BoxModelFromModel) -> Vec<String> {
    let of = |path: String, skins: &[ModelSkin]| -> Vec<String> {
        skins.iter().map(|skin| skin_path(&path, &skin.name)).collect()
    };
    let mut paths = of(path.to_string(), &settings.skins);
    for item in &settings.items {
        let skins = if item.skins.is_empty() { &settings.skins } else { &item.skins };
        paths.extend(of(item_path(path, &item.name), skins));
    }
    paths
}

/// What the box model at `path` was made from, where it was made from a
/// model and not built by hand.
pub fn made_from(content: &Content, path: &str) -> Option<BoxModelMadeFrom> {
    let text = std::fs::read_to_string(content.db().file(path)).ok()?;
    BoxModel::parse(&text).ok()?.made_from.map(|made| *made)
}

/// Of the files making the box model at `path` as `source` says writes,
/// those there already that were changed by hand since they were made.
pub fn changed_by_hand(content: &Content, path: &str, source: &BoxModelSource) -> Vec<String> {
    let items = source.settings.items.iter().map(|item| item_path(path, &item.name));
    std::iter::once(path.to_string())
        .chain(items)
        .filter(|path| made_from(content, path).is_some_and(|made| made.changed))
        .collect()
}

/// Where another skin of the box model at `path` is kept, beside it:
/// `Horse Black.png` for the Black of `Horse.boxmodel`.
pub fn skin_path(path: &str, name: &str) -> String {
    let model = item_path(path, name);
    model.strip_suffix(".boxmodel").map(|stem| format!("{stem}.png")).unwrap_or(model)
}

/// The body's path, for the item `name` of it at `path`:
/// [`item_path`] the other way.
pub fn body_path(path: &str, name: &str) -> Option<String> {
    path.strip_suffix(&item_path("", name)).map(|stem| format!("{stem}.boxmodel"))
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
