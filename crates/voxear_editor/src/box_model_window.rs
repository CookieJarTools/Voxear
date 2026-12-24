//! The Box Maker window: a box model of cubes made from a rigged,
//! animated model (see `voxear_engine::box_models_from`), as **Make Box
//! Model** on a model in the Project panel opens it.
//!
//! It starts filled in, so **Make** alone makes a good one: 32 cubes across,
//! the model's own clips and those of the files beside it of its name, and
//! every mesh its file shows. Below are its sections, each of what can be
//! changed: how fine, how many colours and how thick its walls are; where its
//! eyes are; what each mesh is, part of the
//! body, an item to wear or left out, those the file hides among them; items
//! that come from other files, as horns, and the bone they go on; the bones
//! made otherwise, merged, hung elsewhere, renamed or moved; the model's
//! other shapes, each made in or kept live for an Obj to wear; the clips;
//! a picture for each material whose file names none, with gaps where it is
//! see-through; and the other skins
//! the model comes in, each with pictures of its own.
//!
//! A box model keeps what it was made from, so the window opens on one again
//! as it was made, whenever that was.
//!
//! The window only holds what was asked. The editor reads the models and
//! makes the box model, on threads of their own (see
//! `editor::box_models_from`).

mod eyes;

use std::collections::{BTreeMap, HashMap};

use voxear_engine::box_models_from::{BoxModelSource, path_for};
use voxear_render::{
    BoneChange, BoneRole, BoxModelFromModel, BoxModelMadeFrom, CubeMeasure, MOST_BOX_MODEL_COLOURS,
    MOST_BOX_MODEL_CUBES, MOST_BOX_MODEL_SKINS, MeshOnBone, ModelContents, ModelEye, ModelSkin, ShapeWorn, SourceBone,
    VoxelPrintPicture, WornItem, WornOn,
};
use voxear_ui::{DragSource, NodeId, Style, Ui};

use crate::{
    asset_inspector::{Slot, part, show_slot, slot},
    biome_inspector::{changed_number, number_row},
    collection,
    inspector::{number, prop, vector_row},
};

/// A field of the window that names an asset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MakeField {
    Model,
    /// A file of clips, or `None` for one to add.
    Clip(Option<usize>),
    /// The picture of one of the model's materials.
    Picture(String),
    /// The file an item comes from, or `None` for one to add.
    ItemFile(Option<usize>),
    /// The picture of a material of an item's file.
    ItemPicture(usize, String),
    /// Another skin of the model, or `None` for one to add.
    Skin(Option<usize>),
    /// The picture of a material in a skin.
    SkinPicture(usize, String),
}

impl MakeField {
    /// Whether it takes a picture, rather than a model.
    pub fn takes_picture(&self) -> bool {
        matches!(self, Self::Picture(_) | Self::ItemPicture(..) | Self::SkinPicture(..))
    }
}

/// What was asked of the window this frame.
pub enum MakeEvent {
    /// The arrow of a field, or an add button, to open the picker under.
    Browse(MakeField, NodeId),
    /// Something dragged onto a field.
    Drop(MakeField, DragSource),
    /// A click on a field: show its asset in the Project panel.
    Ping(String),
    /// Make: the box model at the path, made as this says.
    Make(String, Box<BoxModelSource>),
}

/// An asset picked in the window: its reference, and the path it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picked {
    pub reference: String,
    pub path: String,
}

/// A picture picked for a part, and whether no cube is made where it is
/// see-through.
#[derive(Clone)]
struct PartPicture {
    picked: Picked,
    gaps: bool,
}

/// The pictures of a model's parts, by part.
type Pictures = BTreeMap<String, PartPicture>;

/// The most of a shape a model is made in, either way.
const MOST_WORN: f32 = voxear_render::MOST_BOX_MODEL_WORN;

/// What a mesh of the model is made as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MeshUse {
    Body,
    Item,
    LeftOut,
}

const USES: [(&str, MeshUse); 3] = [("Body", MeshUse::Body), ("Item", MeshUse::Item), ("Left Out", MeshUse::LeftOut)];

/// What a skin's For says for the model itself.
const FOR_THE_MODEL: &str = "The Model";

/// A mesh of the model, what it is made as, and the item it is of.
struct Mesh {
    name: String,
    triangles: usize,
    hidden: bool,
    made: MeshUse,
    item: String,
    /// The bone it goes whole with, or none for those its file has it on.
    on: Option<String>,
}

/// An item that comes from a file of its own.
struct FileItem {
    file: Picked,
    name: String,
    /// The bone it goes on, or none for where its file has it.
    bone: Option<String>,
    position: [f32; 3],
    rotation: [f32; 3],
    scale: f32,
    /// Of its file's meshes, the one it is, or all it shows.
    mesh: Option<String>,
    pictures: Pictures,
}

/// Another skin of the model or of an item: its name, and the pictures it
/// has otherwise.
#[derive(Default)]
struct Skin {
    name: String,
    /// The item it is for, by name, or none for the model.
    item: Option<String>,
    pictures: Pictures,
}

/// What a control in the window changes.
#[derive(Clone)]
enum Control {
    Cubes,
    Measure,
    Colours,
    Walls,
    Stretch,
    Overlap,
    InBetween,
    Roles,
    Path,
    MeshUse(usize),
    MeshItem(usize),
    ItemName(usize),
    ItemMesh(usize),
    ItemBone(usize),
    ItemPosition(usize, [NodeId; 3]),
    ItemRotation(usize, [NodeId; 3]),
    ItemScale(usize),
    MeshOn(usize),
    OnMesh(usize),
    Bone(usize),
    BoneInto(usize),
    BoneName(usize),
    BoneUnder(usize),
    BoneRole(usize),
    BoneMoved(usize, [NodeId; 3]),
    FindEyes,
    EyePosition(usize, [NodeId; 3]),
    EyeSize(usize),
    /// Whether the picture of a part has gaps: the model's, or this item's.
    Gaps(Option<usize>, String),
    /// A shape's slider and its number.
    Shape(String, NodeId),
    /// Whether a shape stays live, or all of them.
    ShapeLive(String),
    AllLive,
    SkinName(usize),
    /// What a skin is for: the model or one of these items.
    SkinFor(usize, Vec<String>),
}

/// A field naming an asset, as it is shown.
struct Field {
    which: MakeField,
    slot: Slot,
    path: Option<String>,
    clear: Option<NodeId>,
}

/// The rows of each section, by what fills them.
#[derive(Clone, Copy)]
struct Sections {
    model: NodeId,
    cubes: NodeId,
    eyes: NodeId,
    meshes: NodeId,
    items: NodeId,
    bones: NodeId,
    shapes: NodeId,
    clips: NodeId,
    pictures: NodeId,
    skins: NodeId,
}

pub struct BoxModelWindow {
    sections: Sections,
    make: NodeId,
    status: NodeId,
    model: Option<Picked>,
    path: String,
    settings: BoxModelFromModel,
    meshes: Vec<Mesh>,
    items: Vec<FileItem>,
    clips: Vec<Picked>,
    pictures: Pictures,
    skins: Vec<Skin>,
    /// The eyes found for it when it was last made.
    found_eyes: Vec<ModelEye>,
    /// What each model named in the window has, or why it could not be read.
    contents: HashMap<String, Result<ModelContents, String>>,
    controls: Vec<(NodeId, Control)>,
    fields: Vec<Field>,
    /// The add and remove buttons of its lists.
    adds: Vec<(NodeId, MakeField)>,
    removes: Vec<(NodeId, MakeField)>,
    /// The same of its bones made otherwise.
    add_bone: Option<NodeId>,
    remove_bones: Vec<NodeId>,
    eye_buttons: eyes::EyeButtons,
    /// The same of its meshes on one bone, each button with its mesh.
    add_on: Option<NodeId>,
    remove_on: Vec<(NodeId, usize)>,
    /// Files changed by hand that Make would replace, once it has said so.
    replaces: Vec<String>,
    /// Whether its rows no longer show what it holds.
    stale: bool,
    /// What it is made from, by model, while the editor is open: opened
    /// again, the window is as it was left.
    left: HashMap<String, Left>,
}

/// A model's settings, as they were when another was picked.
struct Left {
    path: String,
    settings: BoxModelFromModel,
    meshes: Vec<Mesh>,
    items: Vec<FileItem>,
    clips: Vec<Picked>,
    pictures: Pictures,
    skins: Vec<Skin>,
    found_eyes: Vec<ModelEye>,
}

impl BoxModelWindow {
    pub fn new(ui: &mut Ui, root: NodeId) -> Self {
        let rows = |ui: &mut Ui, title: &str, icon: &str| part(ui, root, title, icon);
        let sections = Sections {
            model: rows(ui, "Model", "box"),
            cubes: rows(ui, "Cubes", "block"),
            eyes: rows(ui, "Eyes", "eye"),
            meshes: rows(ui, "Meshes", "layers"),
            items: rows(ui, "Items from Other Files", "folder"),
            bones: rows(ui, "Bones", "branch"),
            shapes: rows(ui, "Shapes", "settings"),
            clips: rows(ui, "Clips", "play"),
            pictures: rows(ui, "Pictures", "texture"),
            skins: rows(ui, "Skins", "material"),
        };
        let make = ui.button(root, "Make");
        ui.add_class(make, "add-component");
        ui.set_name(make, "box-make");
        let status = ui.add_label(root, "");
        ui.add_class(status, "box-make-status");
        ui.set_name(status, "box-make-status");
        Self {
            sections,
            make,
            status,
            model: None,
            path: String::new(),
            settings: BoxModelFromModel::default(),
            meshes: Vec::new(),
            items: Vec::new(),
            clips: Vec::new(),
            pictures: BTreeMap::new(),
            skins: Vec::new(),
            found_eyes: Vec::new(),
            contents: HashMap::new(),
            controls: Vec::new(),
            fields: Vec::new(),
            adds: Vec::new(),
            removes: Vec::new(),
            add_bone: None,
            remove_bones: Vec::new(),
            eye_buttons: eyes::EyeButtons::default(),
            add_on: None,
            remove_on: Vec::new(),
            replaces: Vec::new(),
            stale: true,
            left: HashMap::new(),
        }
    }

    /// Whether it was open on this model before and has its settings.
    pub fn knows(&self, model: &Picked) -> bool {
        self.left.contains_key(&model.reference)
            || self.model.as_ref().is_some_and(|open| open.reference == model.reference)
    }

    /// Opens it on `model`, as it was left when it was last open on it, or
    /// else with the clips of the files `beside` it.
    pub fn open(&mut self, model: Picked, beside: Vec<Picked>) {
        self.leave();
        let left = self.left.remove(&model.reference).unwrap_or_else(|| Left {
            path: path_for(&model.path),
            settings: BoxModelFromModel::default(),
            meshes: Vec::new(),
            items: Vec::new(),
            clips: beside,
            pictures: BTreeMap::new(),
            skins: Vec::new(),
            found_eyes: Vec::new(),
        });
        self.take_up(model, left);
    }

    /// Opens it on `model` as the box model at `path` was made of it, its
    /// assets found by `find`; one that is gone is left out.
    pub fn open_made(
        &mut self,
        model: Picked,
        path: String,
        made: &BoxModelMadeFrom,
        find: &dyn Fn(&str) -> Option<Picked>,
    ) {
        self.leave();
        let source = &made.source;
        let picture = |given: &VoxelPrintPicture| {
            Some((given.part.clone(), PartPicture { picked: find(&given.picture)?, gaps: given.gaps }))
        };
        let pictures = |given: &[VoxelPrintPicture]| given.iter().filter_map(picture).collect();
        let from_file = |item: &WornItem| {
            let on = item.on.clone();
            Some(FileItem {
                file: find(item.file.as_ref()?)?,
                name: item.name.clone(),
                bone: on.as_ref().map(|on| on.bone.clone()),
                position: on.as_ref().map_or([0.0; 3], |on| on.position),
                rotation: on.as_ref().map_or([0.0; 3], |on| on.rotation),
                scale: on.as_ref().map_or(1.0, |on| on.scale),
                mesh: item.meshes.first().cloned(),
                pictures: pictures(&item.pictures),
            })
        };
        let skins_of = |item: Option<&String>, skins: &[ModelSkin]| -> Vec<Skin> {
            let shown = |skin: &ModelSkin| Skin {
                name: skin.name.clone(),
                item: item.cloned(),
                pictures: pictures(&skin.pictures),
            };
            skins.iter().map(shown).collect()
        };
        let mut skins = skins_of(None, &source.settings.skins);
        skins.extend(source.settings.items.iter().flat_map(|item| skins_of(Some(&item.name), &item.skins)));
        let left = Left {
            path,
            // What its meshes are made as is read from these once they are known.
            settings: source.settings.clone(),
            meshes: Vec::new(),
            items: source.settings.items.iter().filter_map(from_file).collect(),
            clips: source.clips.iter().filter_map(|clip| find(clip)).collect(),
            pictures: pictures(&source.pictures),
            skins,
            found_eyes: made.found_eyes.clone(),
        };
        self.take_up(model, left);
    }

    /// Keeps its settings by the model it is open on, for when it is opened
    /// on it again.
    fn leave(&mut self) {
        if let Some(old) = self.model.take() {
            let left = Left {
                path: std::mem::take(&mut self.path),
                settings: std::mem::take(&mut self.settings),
                meshes: std::mem::take(&mut self.meshes),
                items: std::mem::take(&mut self.items),
                clips: std::mem::take(&mut self.clips),
                pictures: std::mem::take(&mut self.pictures),
                skins: std::mem::take(&mut self.skins),
                found_eyes: std::mem::take(&mut self.found_eyes),
            };
            self.left.insert(old.reference, left);
        }
    }

    fn take_up(&mut self, model: Picked, left: Left) {
        self.replaces.clear();
        self.path = left.path;
        self.settings = left.settings;
        self.meshes = left.meshes;
        self.items = left.items;
        self.clips = left.clips;
        self.pictures = left.pictures;
        self.skins = left.skins;
        self.found_eyes = left.found_eyes;
        // Read again: its file may have changed since.
        self.contents.remove(&model.path);
        self.model = Some(model);
        self.stale = true;
    }

    /// The models whose contents it shows and has not been given.
    pub fn unread(&self) -> Vec<String> {
        let named = self.model.iter().chain(self.items.iter().map(|item| &item.file));
        let mut unread: Vec<String> =
            named.map(|named| named.path.clone()).filter(|path| !self.contents.contains_key(path)).collect();
        unread.sort();
        unread.dedup();
        unread
    }

    /// Takes what the model at `path` has, or why it could not be read.
    pub fn read(&mut self, path: &str, contents: Result<ModelContents, String>) {
        if let (Some(model), Ok(has)) = (&self.model, &contents)
            && model.path == path
        {
            let mut before = std::mem::take(&mut self.meshes);
            self.meshes = has
                .meshes
                .iter()
                .map(|mesh| {
                    let known = before.iter().position(|old| old.name == mesh.name && old.hidden == mesh.hidden);
                    let known = known.map(|at| before.swap_remove(at));
                    let mut made = known.unwrap_or_else(|| mesh_as_set(&self.settings, &mesh.name, mesh.hidden));
                    made.triangles = mesh.triangles;
                    made
                })
                .collect();
        }
        self.contents.insert(path.to_string(), contents);
        self.stale = true;
    }

    /// Puts an asset in a field, or takes out what it had.
    pub fn set(&mut self, which: &MakeField, picked: Option<Picked>) {
        match (which, picked) {
            // The editor opens the window on another model, with the clips beside it.
            (MakeField::Model, _) => {}
            (MakeField::Clip(None), Some(clip)) => {
                if !self.clips.contains(&clip) {
                    self.clips.push(clip);
                }
            }
            (MakeField::Clip(Some(at)), Some(clip)) => {
                if let Some(slot) = self.clips.get_mut(*at) {
                    *slot = clip;
                }
            }
            (MakeField::Clip(Some(at)), None) if *at < self.clips.len() => {
                self.clips.remove(*at);
            }
            (MakeField::Picture(part), picked) => set_picture(&mut self.pictures, part, picked),
            (MakeField::ItemFile(None), Some(file)) => {
                let name = file_name(&file.path).to_string();
                self.items.push(FileItem {
                    file,
                    name,
                    bone: None,
                    position: [0.0; 3],
                    rotation: [0.0; 3],
                    scale: 1.0,
                    mesh: None,
                    pictures: BTreeMap::new(),
                });
            }
            (MakeField::ItemFile(Some(at)), Some(file)) => {
                if let Some(item) = self.items.get_mut(*at) {
                    item.file = file;
                    item.mesh = None;
                    item.pictures.clear();
                }
            }
            (MakeField::ItemFile(Some(at)), None) if *at < self.items.len() => {
                self.items.remove(*at);
            }
            (MakeField::ItemPicture(at, part), picked) => {
                if let Some(item) = self.items.get_mut(*at) {
                    set_picture(&mut item.pictures, part, picked);
                }
            }
            (MakeField::Skin(Some(at)), None) if *at < self.skins.len() => {
                self.skins.remove(*at);
            }
            (MakeField::SkinPicture(at, part), picked) => {
                if let Some(skin) = self.skins.get_mut(*at) {
                    // One with no name takes its picture's, as Horse Black.png calls it Horse Black.
                    if let (true, Some(picked)) = (skin.name.is_empty(), &picked) {
                        skin.name = file_name(&picked.path).to_string();
                    }
                    set_picture(&mut skin.pictures, part, picked);
                }
            }
            _ => {}
        }
        self.stale = true;
    }

    /// What it is set to make.
    pub fn source(&self) -> Option<BoxModelSource> {
        let model = self.model.as_ref()?;
        let mut settings = self.settings.clone();
        let named = |made: MeshUse, hidden: bool| {
            let wanted = self.meshes.iter().filter(move |mesh| mesh.made == made && mesh.hidden == hidden);
            wanted.map(|mesh| mesh.name.clone()).collect::<Vec<_>>()
        };
        settings.leave_out = named(MeshUse::LeftOut, false);
        settings.bring_in = named(MeshUse::Body, true);
        settings.items = Vec::new();
        let skins_of = |item: Option<&str>| -> Vec<ModelSkin> {
            let theirs = self.skins.iter().filter(|skin| skin.item.as_deref().map(str::trim) == item);
            let named =
                |skin: &Skin| ModelSkin { name: skin.name.trim().to_string(), pictures: pictures_of(&skin.pictures) };
            theirs.map(named).collect()
        };
        settings.skins = skins_of(None);
        // Whole cubes take no shape once made.
        if !settings.stretch {
            settings.live_shapes.clear();
        }
        let on_bones = self.meshes.iter().filter(|mesh| mesh.made != MeshUse::LeftOut);
        settings.on_bones =
            on_bones.filter_map(|mesh| Some(MeshOnBone { mesh: mesh.name.clone(), bone: mesh.on.clone()? })).collect();
        // Meshes given one name are one item, as a bridle and its reins.
        for mesh in self.meshes.iter().filter(|mesh| mesh.made == MeshUse::Item) {
            let name = mesh.item.trim();
            match settings.items.iter_mut().find(|item| item.name == name) {
                Some(item) => item.meshes.push(mesh.name.clone()),
                None => settings.items.push(WornItem {
                    name: name.to_string(),
                    meshes: vec![mesh.name.clone()],
                    ..WornItem::default()
                }),
            }
        }
        settings.items.extend(self.items.iter().map(|item| WornItem {
            name: item.name.trim().to_string(),
            meshes: item.mesh.iter().cloned().collect(),
            file: Some(item.file.reference.clone()),
            on: item.bone.clone().map(|bone| WornOn {
                bone,
                position: item.position,
                rotation: item.rotation,
                scale: item.scale,
            }),
            pictures: pictures_of(&item.pictures),
            skins: Vec::new(),
        }));
        for item in &mut settings.items {
            item.skins = skins_of(Some(&item.name));
        }
        Some(BoxModelSource {
            model: model.reference.clone(),
            clips: self.clips.iter().map(|clip| clip.reference.clone()).collect(),
            pictures: pictures_of(&self.pictures),
            settings,
        })
    }

    /// Why Make would not make anything as it is set, or `None`.
    fn problem(&self) -> Option<String> {
        let Some(model) = &self.model else { return Some("Pick a model".into()) };
        match self.contents.get(&model.path) {
            None => return Some(format!("Reading {}", model.path)),
            Some(Err(error)) => return Some(error.clone()),
            Some(Ok(_)) => {}
        }
        if !voxear_render::is_box_model(&self.path) {
            return Some("Saved To ends .boxmodel".into());
        }
        let named = |at: usize| self.skins[at].name.trim();
        if (0..self.skins.len()).any(|at| named(at).is_empty()) {
            return Some("A skin has no name".into());
        }
        let same = |at: usize, other: usize| named(other) == named(at) && self.skins[other].item == self.skins[at].item;
        if let Some(at) = (0..self.skins.len()).find(|&at| (0..at).any(|other| same(at, other))) {
            return Some(format!("Two skins are called {}", named(at)));
        }
        let items = self.item_names();
        for skin in &self.skins {
            let of = |item: &Option<String>| self.skins.iter().filter(|skin| skin.item == *item).count();
            match &skin.item {
                Some(item) if !items.contains(item) => {
                    return Some(format!("{} is for {item}, which is not an item", skin.name));
                }
                item if of(item) > MOST_BOX_MODEL_SKINS => {
                    return Some(format!("{MOST_BOX_MODEL_SKINS} skins at most each"));
                }
                _ => {}
            }
        }
        if !self.meshes.iter().any(|mesh| mesh.made == MeshUse::Body) {
            return Some("No mesh is Body".into());
        }
        let source = self.source()?;
        let items = &source.settings.items;
        if items.iter().any(|item| item.name.is_empty()) {
            return Some("An item has no name".into());
        }
        let twice =
            items.iter().enumerate().find(|(at, item)| items[..*at].iter().any(|other| other.name == item.name));
        if let Some((_, item)) = twice {
            return Some(format!("Two items are called {}", item.name));
        }
        let changes = &source.settings.bones;
        let twice = changes
            .iter()
            .enumerate()
            .find(|(at, change)| changes[..*at].iter().any(|other| other.bone == change.bone));
        twice.map(|(_, change)| format!("{} is changed twice", change.bone))
    }

    /// Follows what was done in it. `making` is the box model being made,
    /// `there` whether a file is at a path.
    pub fn update(
        &mut self,
        ui: &mut Ui,
        shown: bool,
        making: Option<&str>,
        there: &dyn Fn(&str) -> bool,
    ) -> Option<MakeEvent> {
        if !shown {
            return None;
        }
        // Rows shown for what it held before name bones, items and eyes it may no longer have.
        if self.stale {
            self.show(ui);
        }
        self.follow_controls(ui);
        let event = self.pressed(ui);
        if self.stale {
            self.show(ui);
        }
        let problem = self.problem();
        let busy = making.map(|path| format!("Making {path}"));
        ui.set_enabled(self.make, problem.is_none() && busy.is_none());
        let again = self.model.is_some() && there(&self.path);
        let label = match (self.replaces.is_empty(), again) {
            (false, _) => "Replace",
            (true, true) => "Make Again",
            (true, false) => "Make",
        };
        if ui.text(self.make) != label {
            ui.set_text(self.make, label);
        }
        let replaces = (!self.replaces.is_empty())
            .then(|| format!("{} changed by hand: made again, that is lost", self.replaces.join(", ")));
        ui.set_text(self.status, &busy.or(problem).or(replaces).unwrap_or_default());
        event
    }

    /// Has Make ask again before it replaces files changed by hand: these.
    /// False where it has asked already.
    pub fn ask_to_replace(&mut self, changed: Vec<String>) -> bool {
        let asks = changed != self.replaces;
        self.replaces = changed;
        asks
    }

    /// The model it is open on, once read: its bones.
    fn bones(&self) -> Vec<SourceBone> {
        let has = self.model.as_ref().and_then(|model| self.contents.get(&model.path)?.as_ref().ok());
        has.map(|has| has.bones.clone()).unwrap_or_default()
    }

    /// The names of its items: its meshes made one, then those of files.
    fn item_names(&self) -> Vec<String> {
        let meshes = self.meshes.iter().filter(|mesh| mesh.made == MeshUse::Item).map(|mesh| &mesh.item);
        let mut names: Vec<String> = Vec::new();
        for name in meshes.chain(self.items.iter().map(|item| &item.name)) {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
        names
    }

    /// Has the skins of an item called `was` follow it to its new name.
    fn renamed_item(&mut self, ui: &mut Ui, was: &str, name: &str) {
        // Another mesh may still be of the item it was.
        if self.item_names().iter().any(|item| item == was) {
            return;
        }
        for skin in self.skins.iter_mut().filter(|skin| skin.item.as_deref() == Some(was)) {
            skin.item = Some(name.to_string());
        }
        for (node, control) in &mut self.controls {
            let Control::SkinFor(_, items) = control else { continue };
            if let Some(at) = items.iter().position(|item| item == was) {
                items[at] = name.to_string();
                let options: Vec<&str> =
                    std::iter::once(FOR_THE_MODEL).chain(items.iter().map(String::as_str)).collect();
                ui.set_options(*node, &options);
            }
        }
    }

    /// The materials a skin has pictures for: the model's, or those of the
    /// file its item comes from.
    fn materials_of(&self, item: Option<&String>) -> Vec<(String, String)> {
        let from = item.and_then(|item| self.items.iter().find(|file| file.name == *item)).map(|item| &item.file);
        let has = from.or(self.model.as_ref()).and_then(|file| self.contents.get(&file.path)?.as_ref().ok());
        has.map(|has| has.materials.clone()).unwrap_or_default()
    }

    /// The fields and buttons pressed this frame.
    fn pressed(&mut self, ui: &mut Ui) -> Option<MakeEvent> {
        let mut emptied = None;
        for field in &self.fields {
            if field.clear.is_some_and(|clear| ui.clicked(clear)) {
                emptied = Some(field.which.clone());
            }
            if let Some(source) = ui.dropped_onto(field.slot.field) {
                return Some(MakeEvent::Drop(field.which.clone(), source));
            }
            if ui.clicked(field.slot.arrow) {
                return Some(MakeEvent::Browse(field.which.clone(), field.slot.field));
            }
            if let Some(path) = field.path.clone().filter(|_| ui.clicked(field.slot.field)) {
                return Some(MakeEvent::Ping(path));
            }
        }
        if self.adds.iter().any(|(button, which)| *which == MakeField::Skin(None) && ui.clicked(*button)) {
            self.skins.push(Skin::default());
            self.stale = true;
            return None;
        }
        for (button, which) in &self.adds {
            if let Some(source) = ui.dropped_onto(*button) {
                return Some(MakeEvent::Drop(which.clone(), source));
            }
            if ui.clicked(*button) {
                return Some(MakeEvent::Browse(which.clone(), *button));
            }
        }
        emptied =
            emptied.or_else(|| self.removes.iter().find(|(button, _)| ui.clicked(*button)).map(|(_, w)| w.clone()));
        if let Some(which) = emptied {
            self.set(&which, None);
        }
        if self.add_bone.is_some_and(|add| ui.clicked(add)) {
            // The first not among them yet.
            let changes = &self.settings.bones;
            let bones = self.bones();
            let free = bones.iter().find(|bone| changes.iter().all(|change| change.bone != bone.name));
            if let Some(bone) = free {
                self.settings.bones.push(BoneChange { bone: bone.name.clone(), ..BoneChange::default() });
                self.stale = true;
            }
        }
        if let Some(at) = self.remove_bones.iter().position(|button| ui.clicked(*button)) {
            self.settings.bones.remove(at);
            self.stale = true;
        }
        if self.add_on.is_some_and(|add| ui.clicked(add)) {
            let bone = self.bones().first().map(|bone| bone.name.clone());
            let free = |mesh: &&mut Mesh| mesh.on.is_none() && mesh.made != MeshUse::LeftOut;
            if let Some(mesh) = self.meshes.iter_mut().find(free) {
                mesh.on = bone;
                self.stale = true;
            }
        }
        if let Some(&(_, mesh)) = self.remove_on.iter().find(|(button, _)| ui.clicked(*button)) {
            self.meshes[mesh].on = None;
            self.stale = true;
        }
        self.follow_eye_buttons(ui);
        if ui.clicked(self.make) && self.problem().is_none() {
            return self.source().map(|source| MakeEvent::Make(self.path.clone(), Box::new(source)));
        }
        None
    }

    /// Takes what was typed, ticked and chosen this frame.
    fn follow_controls(&mut self, ui: &mut Ui) {
        let controls = self.controls.clone();
        let (bones, shapes) = (self.bones(), self.shapes());
        for (node, control) in controls {
            let settings = &mut self.settings;
            let typed = changed_number(ui, node);
            let whole = |value: f32, most: u32| (value.round().max(0.0) as u32).min(most);
            match control {
                Control::Cubes => {
                    if let Some(value) = typed {
                        settings.cubes = whole(value, MOST_BOX_MODEL_CUBES).max(1);
                    }
                }
                Control::Colours => {
                    if let Some(value) = typed {
                        settings.colours = whole(value, MOST_BOX_MODEL_COLOURS).max(1);
                    }
                }
                Control::Walls => {
                    if let Some(value) = typed {
                        settings.walls = whole(value, MOST_BOX_MODEL_CUBES);
                    }
                }
                Control::FindEyes if ui.changed(node) => settings.find_eyes = ui.is_checked(node),
                Control::EyePosition(at, fields) => read_vector(ui, fields, &mut settings.eyes[at].at),
                Control::EyeSize(at) => {
                    if let Some(value) = typed {
                        settings.eyes[at].size = value.max(0.0);
                    }
                }
                Control::Gaps(item, part) if ui.changed(node) => {
                    let pictures = item.map_or(&mut self.pictures, |item| &mut self.items[item].pictures);
                    if let Some(picture) = pictures.get_mut(&part) {
                        picture.gaps = ui.is_checked(node);
                    }
                }
                Control::Overlap => {
                    if let Some(value) = typed {
                        settings.overlap = whole(value, 8);
                    }
                }
                Control::Measure if ui.changed(node) => {
                    settings.measure = [CubeMeasure::Across, CubeMeasure::PerMetre][ui.selected_option(node).min(1)];
                }
                Control::Stretch if ui.changed(node) => {
                    settings.stretch = ui.is_checked(node);
                    self.stale = true;
                }
                Control::InBetween if ui.changed(node) => settings.in_between = ui.is_checked(node),
                Control::Roles if ui.changed(node) => settings.roles = ui.is_checked(node),
                Control::Path if ui.changed(node) => self.path = ui.text(node).trim().to_string(),
                Control::MeshUse(at) if ui.changed(node) => {
                    self.meshes[at].made = USES[ui.selected_option(node).min(USES.len() - 1)].1;
                    self.stale = true;
                }
                Control::MeshItem(at) if ui.changed(node) => {
                    let was = std::mem::replace(&mut self.meshes[at].item, ui.text(node).to_string());
                    self.renamed_item(ui, &was, &ui.text(node).to_string());
                }
                Control::ItemName(at) if ui.changed(node) => {
                    let was = std::mem::replace(&mut self.items[at].name, ui.text(node).to_string());
                    self.renamed_item(ui, &was, &ui.text(node).to_string());
                }
                Control::SkinFor(at, items) if ui.changed(node) => {
                    let item = ui.selected_option(node).checked_sub(1).and_then(|item| items.get(item).cloned());
                    if self.skins[at].item != item {
                        self.skins[at].item = item;
                        // Another file's parts are its own.
                        self.skins[at].pictures.clear();
                        self.stale = true;
                    }
                }
                Control::SkinName(at) if ui.changed(node) => self.skins[at].name = ui.text(node).to_string(),
                Control::ItemMesh(at) if ui.changed(node) => {
                    let meshes = mesh_names(&self.contents, &self.items[at].file.path);
                    self.items[at].mesh = ui.selected_option(node).checked_sub(1).and_then(|m| meshes.get(m).cloned());
                }
                Control::ItemBone(at) if ui.changed(node) => {
                    self.items[at].bone = picked_bone(ui, node, &bones);
                    self.stale = true;
                }
                Control::MeshOn(at) if ui.changed(node) => {
                    self.meshes[at].on = bones.get(ui.selected_option(node)).map(|bone| bone.name.clone());
                }
                Control::OnMesh(at) if ui.changed(node) => {
                    // The bone goes from the mesh it was for to the one picked.
                    let bone = self.meshes[at].on.take();
                    if let Some(mesh) = self.meshes.get_mut(ui.selected_option(node)) {
                        mesh.on = bone;
                    }
                    self.stale = true;
                }
                Control::Bone(at) if ui.changed(node) => {
                    if let Some(bone) = bones.get(ui.selected_option(node)) {
                        settings.bones[at].bone = bone.name.clone();
                        self.stale = true;
                    }
                }
                Control::BoneInto(at) if ui.changed(node) => {
                    settings.bones[at].into = picked_bone(ui, node, &bones);
                    self.stale = true;
                }
                Control::BoneName(at) if ui.changed(node) => {
                    let name = ui.text(node).trim().to_string();
                    settings.bones[at].name = (!name.is_empty()).then_some(name);
                }
                Control::BoneUnder(at) if ui.changed(node) => {
                    settings.bones[at].under = picked_bone(ui, node, &bones);
                }
                Control::BoneRole(at) if ui.changed(node) => {
                    let picked = ui.selected_option(node).checked_sub(1);
                    settings.bones[at].role = picked.and_then(|at| BoneRole::ALL.get(at).copied());
                }
                Control::BoneMoved(at, fields) => read_vector(ui, fields, &mut settings.bones[at].moved),
                Control::Shape(name, field) => {
                    let slid = ui.changed(node).then(|| (ui.slider_value(node) * 100.0).round() / 100.0);
                    let Some(weight) = slid.or(changed_number(ui, field)) else { continue };
                    let weight = weight.clamp(-MOST_WORN, MOST_WORN);
                    if slid.is_some() {
                        ui.set_text(field, &number(weight));
                    } else {
                        ui.set_slider_value(node, weight);
                    }
                    settings.shapes.retain(|shape| shape.name != name);
                    if weight != 0.0 {
                        settings.shapes.push(ShapeWorn { name, weight });
                    }
                }
                Control::ShapeLive(name) if ui.changed(node) => {
                    settings.live_shapes.retain(|live| *live != name);
                    if ui.is_checked(node) {
                        settings.live_shapes.push(name);
                    }
                    self.stale = true;
                }
                Control::AllLive if ui.changed(node) => {
                    settings.live_shapes = if ui.is_checked(node) { shapes.clone() } else { Vec::new() };
                    self.stale = true;
                }
                Control::ItemPosition(at, fields) => read_vector(ui, fields, &mut self.items[at].position),
                Control::ItemRotation(at, fields) => read_vector(ui, fields, &mut self.items[at].rotation),
                Control::ItemScale(at) => {
                    if let Some(value) = typed {
                        self.items[at].scale = value.clamp(0.001, 1000.0);
                    }
                }
                _ => {}
            }
        }
    }

    /// Fills its sections with what it holds.
    fn show(&mut self, ui: &mut Ui) {
        self.stale = false;
        self.controls.clear();
        self.fields.clear();
        self.adds.clear();
        self.removes.clear();
        self.remove_bones.clear();
        self.remove_on.clear();
        let Sections { model, cubes, eyes, meshes, items, bones, shapes, clips, pictures, skins } = self.sections;
        for rows in [model, cubes, eyes, meshes, items, bones, shapes, clips, pictures, skins] {
            for child in ui.children(rows) {
                ui.remove(child);
            }
        }
        self.show_model(ui, model);
        self.show_cubes(ui, cubes);
        self.show_eyes(ui, eyes);
        self.show_meshes(ui, meshes);
        self.show_items(ui, items);
        self.show_bones(ui, bones);
        self.show_shapes(ui, shapes);
        self.show_clips(ui, clips);
        self.show_pictures(ui, pictures);
        self.show_skins(ui, skins);
    }

    fn show_model(&mut self, ui: &mut Ui, rows: NodeId) {
        let field = slot(ui, rows, "Model", "box");
        let path = self.model.as_ref().map(|model| model.path.clone());
        show_slot(ui, field, path.as_deref(), "Model");
        ui.set_name(field.field, "box-make-model");
        self.fields.push(Field { which: MakeField::Model, slot: field, path, clear: None });
        let row = prop(ui, rows, "Saved To");
        let path = ui.text_field(row, &self.path);
        ui.add_class(path, "value-input");
        ui.set_name(path, "box-make-path");
        ui.set_tooltip(row, "Its items are saved beside it, as Horse Saddle.boxmodel beside Horse.boxmodel", None);
        self.controls.push((path, Control::Path));
    }

    fn show_cubes(&mut self, ui: &mut Ui, rows: NodeId) {
        let settings = self.settings.clone();
        let cubes = number_row(ui, rows, "Cubes", "", settings.cubes as f32);
        ui.set_name(cubes, "box-make-cubes");
        tip(ui, cubes, &format!("Up to {MOST_BOX_MODEL_CUBES} across the model's longest side"));
        self.controls.push((cubes, Control::Cubes));
        let row = prop(ui, rows, "Measured");
        let measure =
            ui.dropdown(row, &["Across", "Per Metre"], usize::from(settings.measure == CubeMeasure::PerMetre));
        ui.add_class(measure, "value-choice");
        ui.set_tooltip(
            row,
            "Across the model's longest side, or a metre: models made per metre have cubes of one size",
            None,
        );
        self.controls.push((measure, Control::Measure));
        let colours = number_row(ui, rows, "Colours", "", settings.colours as f32);
        tip(ui, colours, &format!("The most its cubes are in, up to {MOST_BOX_MODEL_COLOURS}"));
        self.controls.push((colours, Control::Colours));
        let walls = number_row(ui, rows, "Walls", "", settings.walls as f32);
        ui.set_name(walls, "box-make-walls");
        tip(ui, walls, "How many cubes thick they are, hollow inside, as an egg's shell. 0 is solid");
        self.controls.push((walls, Control::Walls));
        let stretch = toggle(ui, rows, "Stretch", settings.stretch);
        ui.set_name(stretch, "box-make-stretch");
        tip(
            ui,
            stretch,
            "Cubes stretch between the bones that move them, so no gap opens at a joint. Off, each goes whole with one bone",
        );
        self.controls.push((stretch, Control::Stretch));
        if !settings.stretch {
            let overlap = number_row(ui, rows, "Overlap", "", settings.overlap as f32);
            ui.set_name(overlap, "box-make-overlap");
            tip(
                ui,
                overlap,
                "How many cubes round its own each bone takes in of the bones it joins, so bent joints show fewer gaps",
            );
            self.controls.push((overlap, Control::Overlap));
            let between = toggle(ui, rows, "In-Between Bones", settings.in_between);
            tip(
                ui,
                between,
                "Skin two bones share, as a wing's, goes to bones part of the way between them, and opens in steps",
            );
            self.controls.push((between, Control::InBetween));
        }
        let roles = toggle(ui, rows, "Bone Roles", settings.roles);
        tip(
            ui,
            roles,
            "Legs, arms, head, tail and wings from the bones' names, so Mob Motion and Block Mob walk it without clips",
        );
        self.controls.push((roles, Control::Roles));
    }

    fn show_meshes(&mut self, ui: &mut Ui, rows: NodeId) {
        for (at, mesh) in self.meshes.iter().enumerate() {
            let row = prop(ui, rows, &mesh.name);
            ui.set_class(row, "box-make-hidden", mesh.hidden);
            let hidden = if mesh.hidden { "Not drawn on the model, " } else { "" };
            ui.set_tooltip(row, &format!("{}: {hidden}{} triangles", mesh.name, mesh.triangles), None);
            let holder = ui.panel(row, Style::row());
            ui.add_class(holder, "prop-value");
            let picked = USES.iter().position(|(_, made)| *made == mesh.made).unwrap_or_default();
            let choice = ui.dropdown(holder, &USES.map(|(name, _)| name), picked);
            ui.add_class(choice, "value-choice");
            ui.add_class(choice, "box-make-use");
            ui.set_name(choice, &format!("box-make-mesh-{}", mesh.name));
            self.controls.push((choice, Control::MeshUse(at)));
            if mesh.made == MeshUse::Item {
                let row = prop(ui, rows, "");
                let name = ui.text_field(row, &mesh.item);
                ui.add_class(name, "value-input");
                ui.set_placeholder(name, "Item's name");
                ui.set_tooltip(name, "The item's name. Meshes of one name are one item", None);
                ui.set_name(name, &format!("box-make-item-{}", mesh.name));
                self.controls.push((name, Control::MeshItem(at)));
            }
        }
        if self.meshes.is_empty() {
            text(ui, rows, "Meshes", "None");
        }
    }

    fn show_items(&mut self, ui: &mut Ui, rows: NodeId) {
        let list = collection::collection(ui, rows, self.items.len(), true, Some("Add an Item"));
        ui.set_reorderable(list.items, false);
        ui.set_text(list.empty, "None");
        if let Some(add) = list.add {
            ui.set_name(add, "box-make-add-item");
            ui.accept_drops(add, true);
            ui.set_tooltip(add, "A model made to go on this one, as horns, a mane or wings", None);
            self.adds.push((add, MakeField::ItemFile(None)));
        }
        let bones = self.bones();
        for (at, item) in self.items.iter().enumerate() {
            let shown = collection::fixed_item(ui, list.items, at);
            self.removes.extend(shown.remove.map(|button| (button, MakeField::ItemFile(Some(at)))));
            let body = shown.body;
            let row = prop(ui, body, "Name");
            let name = ui.text_field(row, &item.name);
            ui.add_class(name, "value-input");
            self.controls.push((name, Control::ItemName(at)));
            let file = slot(ui, body, "File", "box");
            show_slot(ui, file, Some(&item.file.path), "Model");
            let path = Some(item.file.path.clone());
            self.fields.push(Field { which: MakeField::ItemFile(Some(at)), slot: file, path, clear: None });
            match self.contents.get(&item.file.path) {
                None => text(ui, body, "Meshes", "Reading"),
                Some(Err(error)) => text(ui, body, "Meshes", error),
                Some(Ok(_)) => {
                    let meshes = mesh_names(&self.contents, &item.file.path);
                    let row = prop(ui, body, "Mesh");
                    let mut options = vec!["All It Shows"];
                    options.extend(meshes.iter().map(String::as_str));
                    let picked = item.mesh.as_ref().and_then(|mesh| meshes.iter().position(|name| name == mesh));
                    let choice = ui.dropdown(row, &options, picked.map_or(0, |at| at + 1));
                    ui.add_class(choice, "value-choice");
                    self.controls.push((choice, Control::ItemMesh(at)));
                }
            }
            let row = prop(ui, body, "On");
            let bone = bone_choice(ui, row, Some("Where It Is Modelled"), &bones, item.bone.as_deref());
            ui.set_name(bone, &format!("box-make-bone-{at}"));
            ui.set_tooltip(row, "The bone it goes on, for one modelled at its own origin", None);
            self.controls.push((bone, Control::ItemBone(at)));
            if item.bone.is_some() {
                let vector = |ui: &mut Ui, label: &str, value: [f32; 3]| {
                    let (_, fields) = vector_below(ui, body, label);
                    fields.iter().zip(value).for_each(|(field, value)| ui.set_text(*field, &number(value)));
                    fields
                };
                let position = vector(ui, "Position", item.position);
                let rotation = vector(ui, "Rotation", item.rotation);
                self.controls.push((position[0], Control::ItemPosition(at, position)));
                self.controls.push((rotation[0], Control::ItemRotation(at, rotation)));
                let scale = number_row(ui, body, "Scale", "", item.scale);
                self.controls.push((scale, Control::ItemScale(at)));
            }
            if let Some(Ok(has)) = self.contents.get(&item.file.path) {
                for (part, name) in &has.materials {
                    let which = MakeField::ItemPicture(at, part.clone());
                    let picture = item.pictures.get(part);
                    self.fields.push(picture_field(ui, body, part, name, which, picture));
                    self.controls.extend(gaps_row(ui, body, Some(at), part, picture));
                }
            }
        }
    }

    fn show_shapes(&mut self, ui: &mut Ui, rows: NodeId) {
        let shapes = self.shapes();
        if shapes.is_empty() {
            return text(ui, rows, "In the Model", "None");
        }
        let settings = self.settings.clone();
        if settings.stretch {
            let all = toggle(ui, rows, "All Live", shapes.iter().all(|name| settings.live_shapes.contains(name)));
            ui.set_name(all, "box-make-all-live");
            tip(ui, all, "Every shape stays a slider on the Obj's Model Renderer. Each makes the file larger");
            self.controls.push((all, Control::AllLive));
        }
        for name in shapes {
            let worn = settings.shapes.iter().find(|shape| shape.name == name).map_or(0.0, |shape| shape.weight);
            let row = prop(ui, rows, &name);
            let holder = ui.panel(row, Style::row());
            ui.add_class(holder, "attr-range");
            ui.add_class(holder, "box-make-shape");
            let slider = ui.slider(holder, 0.0, 1.0, worn);
            ui.add_class(slider, "attr-slider");
            ui.set_name(slider, &format!("box-make-shape-{name}"));
            let field = ui.text_field(holder, &number(worn));
            for class in ["value-input", "number-input", "attr-range-input"] {
                ui.add_class(field, class);
            }
            ui.set_name(field, &format!("box-make-weight-{name}"));
            ui.set_tooltip(slider, "How much of the shape its cubes are made in", None);
            if settings.stretch {
                let live = ui.toggle(holder, "Live", settings.live_shapes.contains(&name));
                ui.add_class(live, "box-make-live");
                ui.set_name(live, &format!("box-make-live-{name}"));
                ui.set_tooltip(live, "Stays a slider on the Obj's Model Renderer, the cubes stretching to it", None);
                self.controls.push((live, Control::ShapeLive(name.clone())));
            }
            self.controls.push((slider, Control::Shape(name, field)));
        }
    }

    /// The model's other shapes, by name.
    fn shapes(&self) -> Vec<String> {
        let has = self.model.as_ref().and_then(|model| self.contents.get(&model.path)?.as_ref().ok());
        has.map(|has| has.shapes.clone()).unwrap_or_default()
    }

    fn show_bones(&mut self, ui: &mut Ui, rows: NodeId) {
        let bones = self.bones();
        text(ui, rows, "In the Model", &bones.len().to_string());
        let changes = &self.settings.bones;
        let list = collection::collection(ui, rows, changes.len(), true, Some("Change a Bone"));
        ui.set_reorderable(list.items, false);
        ui.set_text(list.empty, "As in the model");
        self.add_bone = list.add;
        if let Some(add) = list.add {
            ui.set_name(add, "box-make-add-bone");
            ui.set_enabled(add, changes.len() < bones.len());
            ui.set_tooltip(add, "Merge a bone into another, hang it elsewhere, rename it or move where it turns", None);
        }
        for (at, change) in changes.iter().enumerate() {
            let shown = collection::fixed_item(ui, list.items, at);
            self.remove_bones.extend(shown.remove);
            let body = shown.body;
            let row = prop(ui, body, "Bone");
            let bone = bone_choice(ui, row, None, &bones, Some(&change.bone));
            ui.set_name(bone, &format!("box-make-change-{at}"));
            self.controls.push((bone, Control::Bone(at)));
            let row = prop(ui, body, "Merge Into");
            let into = bone_choice(ui, row, Some("Nothing"), &bones, change.into.as_deref());
            ui.set_name(into, &format!("box-make-into-{at}"));
            ui.set_tooltip(row, "Its cubes go to that bone, and it is left out, as a twist bone into its arm", None);
            self.controls.push((into, Control::BoneInto(at)));
            if change.into.is_some() {
                continue;
            }
            let own = bones.iter().find(|bone| bone.name == change.bone);
            let row = prop(ui, body, "Name");
            let name = ui.text_field(row, change.name.as_deref().unwrap_or_default());
            ui.add_class(name, "value-input");
            ui.set_placeholder(name, &change.bone);
            ui.set_name(name, &format!("box-make-name-{at}"));
            self.controls.push((name, Control::BoneName(at)));
            let row = prop(ui, body, "Under");
            let parent = own.and_then(|own| bones.get(own.parent?)).map_or("None", |parent| parent.name.as_str());
            let under = bone_choice(ui, row, Some(&format!("As It Is ({parent})")), &bones, change.under.as_deref());
            ui.set_tooltip(row, "The bone it hangs from, and moves with", None);
            self.controls.push((under, Control::BoneUnder(at)));
            let row = prop(ui, body, "Role");
            let named = own.map_or(BoneRole::None, |own| own.role).label();
            let named = format!("From Its Name ({named})");
            let mut options = vec![named.as_str()];
            options.extend(BoneRole::ALL.iter().map(|role| role.label()));
            let picked = change.role.and_then(|role| BoneRole::ALL.iter().position(|other| *other == role));
            let role = ui.dropdown(row, &options, picked.map_or(0, |at| at + 1));
            ui.add_class(role, "value-choice");
            ui.set_tooltip(row, "The part of the body it moves, for walking without clips", None);
            self.controls.push((role, Control::BoneRole(at)));
            let (_, moved) = vector_below(ui, body, "Pivot Moved");
            moved.iter().zip(change.moved).for_each(|(field, value)| ui.set_text(*field, &number(value)));
            if let Some(row) = ui.parent(moved[0]) {
                ui.set_tooltip(row, "How far the point it turns about is moved, in metres", None);
            }
            self.controls.push((moved[0], Control::BoneMoved(at, moved)));
        }
        // The meshes that go whole with one bone.
        let on: Vec<usize> = (0..self.meshes.len()).filter(|&mesh| self.meshes[mesh].on.is_some()).collect();
        let list = collection::collection(ui, rows, on.len(), true, Some("Put a Mesh on a Bone"));
        ui.set_reorderable(list.items, false);
        ui.set_text(list.empty, "Every mesh on its own bones");
        self.add_on = list.add;
        if let Some(add) = list.add {
            ui.set_name(add, "box-make-add-on");
            ui.set_enabled(add, !bones.is_empty() && on.len() < self.meshes.len());
            ui.set_tooltip(add, "A mesh that follows the wrong bone, as antlers, goes whole with the one picked", None);
        }
        let names: Vec<&str> = self.meshes.iter().map(|mesh| mesh.name.as_str()).collect();
        for (at, mesh) in on.into_iter().enumerate() {
            let shown = collection::fixed_item(ui, list.items, at);
            self.remove_on.extend(shown.remove.map(|button| (button, mesh)));
            let row = prop(ui, shown.body, "Mesh");
            let which = ui.dropdown(row, &names, mesh);
            ui.add_class(which, "value-choice");
            self.controls.push((which, Control::OnMesh(mesh)));
            let row = prop(ui, shown.body, "Bone");
            let bone = bone_choice(ui, row, None, &bones, self.meshes[mesh].on.as_deref());
            ui.set_name(bone, &format!("box-make-on-{}", names[mesh]));
            self.controls.push((bone, Control::MeshOn(mesh)));
        }
    }

    fn show_clips(&mut self, ui: &mut Ui, rows: NodeId) {
        let own = self.model.as_ref().and_then(|model| self.contents.get(&model.path)?.as_ref().ok());
        text(ui, rows, "Its Own", &own.map_or(0, |has| has.clips).to_string());
        let list = collection::collection(ui, rows, self.clips.len(), true, Some("Add a File"));
        ui.set_reorderable(list.items, false);
        ui.set_text(list.empty, "None from other files");
        if let Some(add) = list.add {
            ui.set_name(add, "box-make-add-clip");
            ui.accept_drops(add, true);
            ui.set_tooltip(add, "A model of the same bones whose clips it plays too", None);
            self.adds.push((add, MakeField::Clip(None)));
        }
        for (at, clip) in self.clips.iter().enumerate() {
            let shown = collection::fixed_item(ui, list.items, at);
            self.removes.extend(shown.remove.map(|button| (button, MakeField::Clip(Some(at)))));
            let field = slot(ui, shown.body, "", "play");
            if let Some(row) = ui.parent(field.field) {
                ui.add_class(row, "no-label");
            }
            show_slot(ui, field, Some(&clip.path), "Model");
            let path = Some(clip.path.clone());
            self.fields.push(Field { which: MakeField::Clip(Some(at)), slot: field, path, clear: None });
        }
    }

    fn show_pictures(&mut self, ui: &mut Ui, rows: NodeId) {
        let materials = self.model.as_ref().and_then(|model| self.contents.get(&model.path)?.as_ref().ok());
        let materials = materials.map(|has| has.materials.clone()).unwrap_or_default();
        for (part, name) in &materials {
            let which = MakeField::Picture(part.clone());
            let picture = self.pictures.get(part);
            self.fields.push(picture_field(ui, rows, part, name, which, picture));
            self.controls.extend(gaps_row(ui, rows, None, part, picture));
        }
        if materials.is_empty() {
            text(ui, rows, "Materials", "None");
        }
    }

    fn show_skins(&mut self, ui: &mut Ui, rows: NodeId) {
        let items = self.item_names();
        let list = collection::collection(ui, rows, self.skins.len(), true, Some("Add a Skin"));
        ui.set_reorderable(list.items, false);
        ui.set_text(list.empty, "Only the one");
        if let Some(add) = list.add {
            ui.set_name(add, "box-make-add-skin");
            ui.set_enabled(add, !self.materials_of(None).is_empty() || !items.is_empty());
            ui.set_tooltip(add, "Another set of pictures, for an Obj to wear as its Model Renderer's Sheet", None);
            self.adds.push((add, MakeField::Skin(None)));
        }
        for (at, skin) in self.skins.iter().enumerate() {
            let shown = collection::fixed_item(ui, list.items, at);
            self.removes.extend(shown.remove.map(|button| (button, MakeField::Skin(Some(at)))));
            let row = prop(ui, shown.body, "Name");
            let name = ui.text_field(row, &skin.name);
            ui.add_class(name, "value-input");
            ui.set_name(name, &format!("box-make-skin-{at}"));
            ui.set_tooltip(row, "Saved beside the model, as Horse Black.png beside Horse.boxmodel", None);
            self.controls.push((name, Control::SkinName(at)));
            if !items.is_empty() || skin.item.is_some() {
                let row = prop(ui, shown.body, "For");
                let mut items = items.clone();
                items.extend(skin.item.clone().filter(|item| !items.contains(item)));
                let options: Vec<&str> =
                    std::iter::once(FOR_THE_MODEL).chain(items.iter().map(String::as_str)).collect();
                let picked = skin.item.as_ref().and_then(|item| items.iter().position(|name| name == item));
                let choice = ui.dropdown(row, &options, picked.map_or(0, |at| at + 1));
                ui.add_class(choice, "value-choice");
                ui.set_name(choice, &format!("box-make-skin-for-{at}"));
                ui.set_tooltip(row, "An item with skins of its own comes in those alone, not the model's", None);
                self.controls.push((choice, Control::SkinFor(at, items)));
            }
            for (part, name) in &self.materials_of(skin.item.as_ref()) {
                let which = MakeField::SkinPicture(at, part.clone());
                let field = picture_field(ui, shown.body, part, name, which, skin.pictures.get(part));
                if field.path.is_none() {
                    ui.set_text(field.slot.label, "As the Model");
                }
                self.fields.push(field);
            }
        }
    }
}

/// A field for the picture a material is coloured from, with its cross.
fn picture_field(
    ui: &mut Ui,
    rows: NodeId,
    part: &str,
    name: &str,
    which: MakeField,
    picture: Option<&PartPicture>,
) -> Field {
    let shown = slot(ui, rows, if name.is_empty() { part } else { name }, "texture");
    let path = picture.map(|picture| picture.picked.path.clone());
    show_slot(ui, shown, path.as_deref(), "Texture");
    if path.is_none() {
        ui.set_text(shown.label, "Its Own");
    }
    let row = ui.parent(shown.field).expect("a slot is in its row");
    ui.set_tooltip(row, "The picture its cubes are coloured from, in place of the file's", None);
    let clear = path.is_some().then(|| {
        let clear = ui.icon_button(shown.field, "close");
        ui.add_class(clear, "slot-clear");
        ui.set_tooltip(clear, "None", None);
        clear
    });
    Field { which, slot: shown, path, clear }
}

/// Under a picture picked for a part, whether it has gaps.
fn gaps_row(
    ui: &mut Ui,
    rows: NodeId,
    item: Option<usize>,
    part: &str,
    picture: Option<&PartPicture>,
) -> Option<(NodeId, Control)> {
    let gaps = toggle(ui, rows, "Gaps", picture?.gaps);
    ui.set_name(gaps, &format!("box-make-gaps-{part}"));
    tip(ui, gaps, "No cubes where the picture is see-through, as between feathers");
    Some((gaps, Control::Gaps(item, part.to_string())))
}

/// A mesh of the model as `settings` have it made.
fn mesh_as_set(settings: &BoxModelFromModel, name: &str, hidden: bool) -> Mesh {
    let named = |names: &[String]| names.iter().any(|other| other == name);
    let item = settings.items.iter().find(|item| item.file.is_none() && named(&item.meshes));
    let left_out = if hidden { !named(&settings.bring_in) } else { named(&settings.leave_out) };
    let made = match (item, left_out) {
        (Some(_), _) => MeshUse::Item,
        (None, true) => MeshUse::LeftOut,
        (None, false) => MeshUse::Body,
    };
    Mesh {
        name: name.to_string(),
        triangles: 0,
        hidden,
        made,
        item: item.map_or(name, |item| &item.name).to_string(),
        on: settings.on_bones.iter().find(|on| on.mesh == name).map(|on| on.bone.clone()),
    }
}

/// The bone a dropdown of bones after one other choice has picked.
fn picked_bone(ui: &Ui, dropdown: NodeId, bones: &[SourceBone]) -> Option<String> {
    let at = ui.selected_option(dropdown).checked_sub(1)?;
    bones.get(at).map(|bone| bone.name.clone())
}

/// A dropdown of the model's bones, after `first` where none is picked.
fn bone_choice(ui: &mut Ui, holder: NodeId, first: Option<&str>, bones: &[SourceBone], picked: Option<&str>) -> NodeId {
    let mut options: Vec<&str> = first.into_iter().collect();
    options.extend(bones.iter().map(|bone| bone.name.as_str()));
    let at = picked.and_then(|picked| options.iter().skip(first.iter().len()).position(|name| *name == picked));
    let choice = ui.dropdown(holder, &options, at.map_or(0, |at| at + first.iter().len()));
    ui.add_class(choice, "value-choice");
    choice
}

/// Picks a part's picture, or none. Another in place of one has gaps where
/// that had them.
fn set_picture(pictures: &mut Pictures, part: &str, picked: Option<Picked>) {
    let was = pictures.remove(part);
    if let Some(picked) = picked {
        pictures.insert(part.to_string(), PartPicture { picked, gaps: was.is_some_and(|was| was.gaps) });
    }
}

fn pictures_of(pictures: &Pictures) -> Vec<VoxelPrintPicture> {
    let given = |(part, picture): (&String, &PartPicture)| VoxelPrintPicture {
        part: part.clone(),
        picture: picture.picked.reference.clone(),
        gaps: picture.gaps,
    };
    pictures.iter().map(given).collect()
}

/// The names of the meshes of a model that has been read.
fn mesh_names(contents: &HashMap<String, Result<ModelContents, String>>, path: &str) -> Vec<String> {
    let has = contents.get(path).and_then(|has| has.as_ref().ok());
    has.map(|has| has.meshes.iter().map(|mesh| mesh.name.clone()).collect()).unwrap_or_default()
}

/// A file's name without its folder or its ending.
fn file_name(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// Takes the numbers typed in a vector's fields.
fn read_vector(ui: &Ui, fields: [NodeId; 3], value: &mut [f32; 3]) {
    for (field, value) in fields.into_iter().zip(value) {
        if let Some(typed) = changed_number(ui, field) {
            *value = typed;
        }
    }
}

/// A row of three numbers under its label, as beside it a narrow dock has
/// no room for them.
fn vector_below(ui: &mut Ui, rows: NodeId, label: &str) -> (NodeId, [NodeId; 3]) {
    let (row, fields) = vector_row(ui, rows, label);
    ui.add_class(row, "box-make-vector");
    (row, fields)
}

fn toggle(ui: &mut Ui, rows: NodeId, label: &str, on: bool) -> NodeId {
    let row = prop(ui, rows, label);
    ui.toggle(row, "", on)
}

fn text(ui: &mut Ui, rows: NodeId, label: &str, value: &str) {
    let row = prop(ui, rows, label);
    let value = ui.add_label(row, value);
    ui.add_class(value, "value");
}

fn tip(ui: &mut Ui, control: NodeId, tip: &str) {
    if let Some(row) = ui.parent(control) {
        ui.set_tooltip(row, tip, None);
    }
}
