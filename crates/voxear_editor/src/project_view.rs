//! The Project panel, laid out as Unity's two-column Project window: the
//! project's folders as a tree on the left, and what is in the open folder
//! on the right, its folders first, as tiles, or as rows with each file's
//! size at the smallest size. Selecting a folder in the
//! tree opens it, as does double-clicking one on the right. Assets on the
//! right can be dragged onto the Inspector's asset fields, and prefabs,
//! models and scenes onto the Hierarchy and the Scene view. An Obj dragged
//! from the Hierarchy onto the files makes a prefab in the open folder, or
//! onto a folder's tile or a folder in the tree, in that folder.
//!
//! Files and folders dragged onto a folder, its tile or row or its place in
//! the tree, move into it with their `.meta`, so references to them keep
//! working; onto a folder higher up the tree, they move out. A slider over
//! the files sets how big the tiles are, the smallest being rows, as in
//! Unity's Project window.
//!
//! Selecting an item shows it in the Inspector, and double-clicking a file
//! opens it, through [`ProjectEvent`]s. A context click on an item, on the
//! space around them, or on a folder in the tree offers Open (and for a
//! scene, Open Additively, alongside the scenes open), Show in Files, Copy
//! Path, Rename, Duplicate and Delete, and new folders, scenes, levels,
//! materials and C# scripts (see `project_files`). Rename, and anything new,
//! opens a bar over the files to type the name in: Enter keeps it, and going
//! elsewhere leaves the old one. Open Fab shows Megascans' page on Fab in
//! the browser; a download from there dropped on the panel is imported
//! whole (see `megascans`).
//!
//! Materials, prefabs and models show previews of themselves in place of
//! their icons once the editor has them drawn (see [`ProjectView::set_previews`]).
//!
//! A model has an arrow that opens it out, as Unity's Project window does,
//! to show its meshes and materials after it, which the editor reads from
//! the model when it is first opened out ([`ProjectEvent::WantsParts`]).
//! A part can be dragged onto a field that takes one, as a mesh onto a Mesh
//! Renderer's Mesh. With the setting on, a prefab opens out to its Objs.
//!
//! Folders can be coloured, from Folder Colour in their menu, and any file
//! or folder added to Favourites, which sits at the top of the tree and
//! lists them wherever they are, to find them again quickly. The editor
//! keeps both for the project (see [`ProjectMarks`]).
//!
//! Below the project's folder in the tree, as in Unity's Project window, a
//! Packages section has a folder for each of the project's packages, under
//! its title, with its assets and scripts, by `Packages/<name>/…` paths. Their
//! assets drag onto fields as the project's do. A package from the package
//! cache is read-only: nothing in it is renamed, moved, deleted or made, and
//! nothing dropped on it lands there. A folder package is the developer's
//! own, and its files change as the project's do, in its own folder.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
};

use voxear_assets::{Access, AssetDb, AssetKind, Mount, Mounts, PACKAGES_FOLDER};
use voxear_engine::script_types::ScriptMenuItem;
use voxear_ui::{Color, DragSource, ImageRef, ListItems, MenuItem, NodeId, Style, TreeItems, Ui};

use crate::project_files::{self, NewFile};

/// The colours a folder can be given, by name, with the class that colours
/// its icon and the colour itself, as Editor.vss gives the class, for the
/// swatches of the folder's menu, which open outside the editor's sheet;
/// the first leaves it as it is.
pub const FOLDER_COLOURS: [(&str, &str, Option<Color>); 9] = [
    ("None", "", None),
    ("Red", "folder-red", Some(Color::rgb(0xe5, 0x53, 0x4b))),
    ("Orange", "folder-orange", Some(Color::rgb(0xe8, 0x95, 0x5a))),
    ("Yellow", "folder-yellow", Some(Color::rgb(0xe2, 0xb3, 0x40))),
    ("Green", "folder-green", Some(Color::rgb(0x4c, 0xb7, 0x82))),
    ("Teal", "folder-teal", Some(Color::rgb(0x3f, 0xb5, 0xb0))),
    ("Blue", "folder-blue", Some(Color::rgb(0x5e, 0x8b, 0xf0))),
    ("Purple", "folder-purple", Some(Color::rgb(0x9a, 0x7c, 0xf0))),
    ("Pink", "folder-pink", Some(Color::rgb(0xe0, 0x6b, 0xb0))),
];

/// What the Project panel marks: each coloured folder's colour, by its
/// path and the colour's name (see [`FOLDER_COLOURS`]), and the favourite
/// files and folders by path, in the order they were added.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ProjectMarks {
    pub folder_colours: std::collections::BTreeMap<String, String>,
    pub favourites: Vec<String>,
}

impl ProjectMarks {
    /// The class that colours the folder at `path`'s icon, if it is coloured.
    fn colour_class(&self, path: &str) -> Option<&'static str> {
        let name = self.folder_colours.get(path)?;
        FOLDER_COLOURS.iter().find(|(known, ..)| known == name).map(|(_, class, _)| *class).filter(|c| !c.is_empty())
    }
}

/// What the Favourites section is kept at among the folders, by a path no
/// folder can have.
const FAVOURITES_PATH: &str = ":favourites";

/// An item of the project, as the panel tells the editor about it.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectItem {
    /// From the project's folder; empty for the project's own folder.
    pub path: String,
    pub name: String,
    pub kind: ItemKind,
    /// In bytes; 0 for a folder.
    pub size: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ItemKind {
    Folder,
    Script,
    Asset(AssetKind),
}

/// What the panel asks of the editor.
#[derive(Clone, Debug, PartialEq)]
pub enum ProjectEvent {
    /// A script's menu item was picked on a file: the item, and the file's path.
    RunMenuItem(ScriptMenuItem, String),
    /// An item was selected, to show in the Inspector.
    Selected(ProjectItem),
    /// A file was opened: double-clicked, or Open from its menu.
    Open(ProjectItem),
    /// A scene was opened alongside those open, from its menu.
    OpenAdditively(ProjectItem),
    /// Files changed on disk: the editor looks at the assets again and calls
    /// [`ProjectView::refresh`], selecting `select`, and with `rename`,
    /// starting to rename it.
    Changed { select: Option<String>, rename: bool },
    /// Something to say in the status bar.
    Notice(String),
    /// Something was dropped on the files, a folder's tile or a folder in
    /// the tree, such as an Obj from the Hierarchy to make a prefab of, in
    /// `folder` (from the project's folder).
    Dropped { source: DragSource, folder: String },
    /// A model was opened out before its parts were known: the editor reads
    /// them and hands them to [`ProjectView::set_parts`].
    WantsParts(String),
    /// Import New Asset was chosen: the editor asks for files to copy into
    /// `folder` (from the project's folder).
    Import { folder: String },
    /// New Shader was chosen: the editor offers what a shader can start as,
    /// under `anchor`, to make the one picked in `folder` (from the
    /// project's folder).
    NewShader { folder: String, anchor: NodeId },
    /// New Particle Effect was chosen: the editor offers the starters under
    /// `anchor`, to make a copy of the one picked in `folder` (from the
    /// project's folder).
    NewEffect { folder: String, anchor: NodeId },
    /// New Dimension was chosen: the editor offers the kinds of dimension
    /// under `anchor`, to make one of the kind picked in `folder` (from the
    /// project's folder).
    NewDimension { folder: String, anchor: NodeId },
    /// New Data Asset was chosen: the editor offers the scripts'
    /// Definitions under `anchor`, to make a data asset of the one picked in
    /// `folder` (from the project's folder).
    NewDataAsset { folder: String, anchor: NodeId },
    /// A file or folder of the panel's was dragged onto a folder, by their
    /// paths, to move it there.
    Move { path: String, folder: String },
    /// Make Voxel Print was chosen on the model at this path: the editor
    /// makes a print of it beside it.
    MakeVoxelPrint(String),
    /// Make Box Model was chosen on the rigged model at this path: the
    /// editor makes a box model of cubes of it beside it, with its clips.
    MakeBoxModel(String),
    /// Create Material Variant was chosen on the material at this path: the
    /// editor makes a variant of it beside it.
    MakeMaterialVariant(String),
}

/// A part of a model, or an Obj of a prefab, shown after it when it is
/// opened out.
#[derive(Clone, Debug, PartialEq)]
pub struct AssetPart {
    pub name: String,
    pub icon: &'static str,
    /// What a field takes for it, as `Models/Crate.gltf#mesh0.0`, or `None`
    /// for an Obj inside a prefab, which no field takes on its own.
    pub reference: Option<String>,
}

/// The scripts' items for the menu (`[ProjectMenuItem]`), and whether each
/// applies to a file, by its path.
pub struct ScriptMenu<'a> {
    pub items: &'a [ScriptMenuItem],
    pub applies: &'a dyn Fn(&ScriptMenuItem, &str) -> bool,
}

impl ScriptMenu<'_> {
    /// None, for a panel without scripts.
    pub const NONE: ScriptMenu<'static> = ScriptMenu { items: &[], applies: &|_, _| false };
}

/// What a context menu's item does, or each of its submenu's items do.
#[derive(Clone, Debug, Default)]
struct MenuActions {
    action: Option<MenuAction>,
    items: Vec<Option<MenuAction>>,
}

/// A context menu's items and what each does, as they are added.
#[derive(Default)]
struct MenuBuilder {
    items: Vec<MenuItem>,
    actions: Vec<MenuActions>,
}

impl MenuBuilder {
    fn add(&mut self, item: MenuItem, action: MenuAction) {
        self.items.push(item);
        self.actions.push(MenuActions { action: Some(action), items: Vec::new() });
    }

    fn separator(&mut self) {
        self.items.push(MenuItem::separator());
        self.actions.push(MenuActions::default());
    }

    fn submenu(&mut self, label: &str, of: Vec<(MenuItem, MenuAction)>) {
        let (items, actions): (Vec<MenuItem>, Vec<Option<MenuAction>>) =
            of.into_iter().map(|(item, action)| (item, Some(action))).unzip();
        self.items.push(MenuItem::submenu(label, items));
        self.actions.push(MenuActions { action: None, items: actions });
    }
}

/// Adds the scripts' `items` to a menu: those naming a submenu in it, in the
/// order each submenu is first named, and the rest as items of their own.
fn add_script_items(menu: &mut MenuBuilder, items: &[ScriptMenuItem]) {
    let mut submenus: Vec<(&str, Vec<(MenuItem, MenuAction)>)> = Vec::new();
    for (at, item) in items.iter().enumerate() {
        let (submenu, name) = item.place();
        match submenu {
            Some(submenu) => match submenus.iter_mut().find(|(named, _)| *named == submenu) {
                Some((_, of)) => of.push((MenuItem::new(name), MenuAction::Script(at))),
                None => submenus.push((submenu, vec![(MenuItem::new(name), MenuAction::Script(at))])),
            },
            None => menu.add(MenuItem::new(name), MenuAction::Script(at)),
        }
    }
    for (submenu, of) in submenus {
        menu.submenu(submenu, of);
    }
}

/// Something the menu makes: a file of a kind, or one of the kinds that ask
/// what the new one starts as.
#[derive(Clone, Copy)]
enum NewItem {
    File(NewFile),
    Shader,
    Effect,
    Dimension,
    DataAsset,
}

impl NewItem {
    fn label(self) -> &'static str {
        match self {
            NewItem::File(kind) => kind.label().strip_prefix("New ").unwrap_or(kind.label()),
            NewItem::Shader => "Shader…",
            NewItem::Effect => "Particle Effect…",
            NewItem::Dimension => "Dimension…",
            NewItem::DataAsset => "Data Asset…",
        }
    }

    fn action(self) -> MenuAction {
        match self {
            NewItem::File(kind) => MenuAction::New(kind),
            NewItem::Shader => MenuAction::NewShader,
            NewItem::Effect => MenuAction::NewEffect,
            NewItem::Dimension => MenuAction::NewDimension,
            NewItem::DataAsset => MenuAction::NewDataAsset,
        }
    }

    fn module(self) -> Option<voxear_engine::modules::Module> {
        match self {
            NewItem::File(kind) => kind.module(),
            _ => None,
        }
    }
}

/// The Project menu's submenus of what it makes, by the kind of work each
/// is for. A New File kind left out of these is not offered.
const NEW_CATEGORIES: [(&str, &[NewItem]); 6] = [
    ("Scenes", &[NewItem::File(NewFile::Scene), NewItem::File(NewFile::Level), NewItem::Dimension]),
    (
        "Look",
        &[
            NewItem::File(NewFile::Material),
            NewItem::Shader,
            NewItem::File(NewFile::Lighting),
            NewItem::File(NewFile::LookPack),
            NewItem::File(NewFile::TexturePack),
            NewItem::Effect,
        ],
    ),
    ("Models", &[NewItem::File(NewFile::BoxModel)]),
    ("Animation", &[NewItem::File(NewFile::MotionSet), NewItem::File(NewFile::AnimationGraph), NewItem::File(NewFile::GunHandling)]),
    (
        "World",
        &[
            NewItem::File(NewFile::Terrain),
            NewItem::File(NewFile::WorldGen),
            NewItem::File(NewFile::Block),
            NewItem::File(NewFile::GlassBlock),
            NewItem::File(NewFile::Biome),
        ],
    ),
    ("Scripting", &[NewItem::File(NewFile::Script), NewItem::DataAsset, NewItem::File(NewFile::PromptIcons)]),
];

/// What a context menu's item does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum MenuAction {
    Open,
    OpenAdditively,
    Reveal,
    CopyPath,
    Rename,
    Duplicate,
    Delete,
    Favourite,
    /// A colour from [`FOLDER_COLOURS`], by its place.
    FolderColour(usize),
    /// A script's item, by its place among those the menu was opened with.
    Script(usize),
    Import,
    OpenFab,
    New(NewFile),
    NewShader,
    NewEffect,
    NewDimension,
    NewDataAsset,
    MakeVoxelPrint,
    MakeBoxModel,
    MakeMaterialVariant,
}

/// How long a pinged file stays lit, in seconds.
const PING: f32 = 1.5;
/// What a tile takes across beside its picture, with the gap after it, and
/// down beside it, for its name.
const TILE_SIDES: f32 = 28.0;
const TILE_BELOW: f32 = 32.0;
/// A file row's height, as `item-height` gives it in Editor.vui.
const ROW: f32 = 24.0;
/// How big a preview shows in a row, as Editor.vss sizes `row-thumb`.
const ROW_PREVIEW: f32 = 16.0;
/// The size slider's value below which the files show as rows, and the
/// smallest and largest a tile's picture is past it, in logical pixels.
const ROWS_BELOW: f32 = 0.05;
const TILE_PICTURES: (f32, f32) = (36.0, 128.0);
/// How long a hovered tile's long name waits at each end, in seconds, and
/// how fast it scrolls between them, in pixels a second.
const NAME_WAIT: f32 = 0.6;
const NAME_SPEED: f32 = 40.0;

/// How big a tile's picture is at the size slider's `value`, or `None` for
/// rows.
fn tile_picture(value: f32) -> Option<f32> {
    let (least, most) = TILE_PICTURES;
    let along = (value - ROWS_BELOW) / (1.0 - ROWS_BELOW);
    (value >= ROWS_BELOW).then(|| (least + along.clamp(0.0, 1.0) * (most - least)).round())
}

#[derive(Clone, Copy, PartialEq)]
enum FileKind {
    Asset(AssetKind),
    Script,
}

struct Folder {
    name: String,
    /// From the project's folder; empty for the project's own, and
    /// `Packages/<name>/…` in a package.
    path: String,
    parent: Option<usize>,
    folders: Vec<usize>,
    files: Vec<usize>,
    /// What is in it never changes: a package's from the package cache, or
    /// the Packages section, which holds only the packages.
    read_only: bool,
    /// It is not renamed, moved or deleted: the Packages section, or a
    /// package's own folder, which the Package Manager adds and removes.
    fixed: bool,
}

struct File {
    name: String,
    /// From the project's folder, as the asset database names it.
    path: String,
    kind: FileKind,
    size: u64,
    /// In a package from the package cache.
    read_only: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Entry {
    Folder(usize),
    File(usize),
    /// A part of an opened-out file: the file, and which part.
    Part(usize, usize),
}

/// The project as folders and files, and what the right side shows.
struct Contents {
    folders: Vec<Folder>,
    files: Vec<File>,
    /// The open folder's folders, then its files.
    listing: Vec<Entry>,
    /// Tiles across a row, or 0 for rows, and how big a tile's picture is.
    columns: usize,
    picture: f32,
    /// The entry the Inspector shows.
    selected: Option<Entry>,
    /// Entries selected besides it with Ctrl or Shift, dragged with it.
    also: Vec<Entry>,
    /// The entry lit by a ping, as a log line about it asks.
    pinged: Option<Entry>,
    /// Each tile made, with the place in `listing` it shows, for clicks.
    tiles: Vec<(NodeId, Option<usize>)>,
    /// The name scrolling along under the pointer, too long for its tile, and when the pointer came.
    scrolling: Option<(NodeId, f32)>,
    /// Previews drawn so far, by path, shown in place of icons.
    previews: HashMap<String, ImageRef>,
    /// Each model's or prefab's parts, by its path, once known.
    parts: HashMap<String, Vec<AssetPart>>,
    /// The models and prefabs opened out, by path.
    opened: HashSet<String>,
    /// Whether prefabs open out to their Objs, as a setting says.
    prefab_parts: bool,
    /// Each opening arrow made, with the place in `listing` it opens.
    arrows: Vec<(NodeId, Option<usize>)>,
    /// The Packages section beside the project's folder, when the project
    /// has packages, and each package's folder in it by the package's name.
    packages: Option<usize>,
    package_folders: HashMap<String, usize>,
    /// The Favourites section at the top of the tree, and what is marked.
    favourites: usize,
    marks: ProjectMarks,
}

impl Contents {
    fn icon(&self, entry: Entry) -> &'static str {
        match entry {
            Entry::Folder(_) => "folder",
            Entry::Part(file, part) => self.part(file, part).map_or("file", |p| p.icon),
            Entry::File(file) => match self.files[file].kind {
                FileKind::Script => "code",
                FileKind::Asset(AssetKind::Level) => "level",
                FileKind::Asset(AssetKind::Scene) => "scene",
                FileKind::Asset(AssetKind::Dimension) => "globe",
                FileKind::Asset(AssetKind::Prefab) => "cube",
                FileKind::Asset(AssetKind::Model) => "box",
                FileKind::Asset(AssetKind::Material) => "material",
                FileKind::Asset(AssetKind::Texture) => "texture",
                FileKind::Asset(AssetKind::Ui) => "panels",
                FileKind::Asset(AssetKind::Sound) => "audio",
                FileKind::Asset(AssetKind::InputActions) => "gamepad",
                FileKind::Asset(AssetKind::Strings | AssetKind::AssetTable) => "globe",
                FileKind::Asset(AssetKind::Font) => "edit",
                FileKind::Asset(AssetKind::Paths) => "branch",
                FileKind::Asset(AssetKind::ReflectionProbes) => "globe",
                FileKind::Asset(AssetKind::Lightmaps) => "light",
                FileKind::Asset(AssetKind::LightProfile) => "light",
                FileKind::Asset(AssetKind::Shader) => "shader",
                FileKind::Asset(AssetKind::VoxShade) => "nodes",
                FileKind::Asset(AssetKind::MotionSet) => "play",
                FileKind::Asset(AssetKind::AnimationGraph) => "play",
                FileKind::Asset(AssetKind::GunHandling) => "crosshair",
                FileKind::Asset(AssetKind::Particles) => "particles",
                FileKind::Asset(AssetKind::PromptIcons) => "gamepad",
                FileKind::Asset(AssetKind::Terrain) => "mountain",
                FileKind::Asset(AssetKind::WorldGen) => "sprout",
                FileKind::Asset(AssetKind::BlockWorld) => "blocks",
                FileKind::Asset(AssetKind::Block) => "block",
                FileKind::Asset(AssetKind::Biome) => "sprout",
                FileKind::Asset(AssetKind::Structure) => "block",
                FileKind::Asset(AssetKind::Plant) => "sprout",
                FileKind::Asset(AssetKind::VoxModel) => "blocks",
                FileKind::Asset(AssetKind::VoxelPrint) => "box",
                FileKind::Asset(AssetKind::SpriteSheet) => "texture",
                FileKind::Asset(AssetKind::Tile) => "grid",
                FileKind::Asset(AssetKind::SpriteAtlas) => "layers",
                FileKind::Asset(AssetKind::Lighting) => "light",
                FileKind::Asset(AssetKind::LookPack) => "eye",
                FileKind::Asset(AssetKind::ShaderPack) => "layers",
                FileKind::Asset(AssetKind::TexturePack) => "image",
                FileKind::Asset(AssetKind::Data) => "file",
            },
        }
    }

    /// What an entry shows in its thumbnail: its preview once drawn, or
    /// else its icon.
    fn show_thumb(&self, ui: &mut Ui, thumb: NodeId, entry: Entry) {
        let parts = ui.children(thumb);
        let preview = match entry {
            Entry::File(file) => self.previews.get(&self.files[file].path).copied(),
            Entry::Folder(_) | Entry::Part(..) => None,
        };
        ui.set_icon(parts[0], self.icon(entry));
        self.colour_icon(ui, parts[0], entry);
        ui.set_visible(parts[0], preview.is_none());
        ui.set_image(parts[1], preview);
        ui.set_visible(parts[1], preview.is_some());
    }

    fn name(&self, entry: Entry) -> &str {
        match entry {
            Entry::Folder(folder) => &self.folders[folder].name,
            Entry::File(file) => &self.files[file].name,
            Entry::Part(file, part) => self.part(file, part).map_or("", |p| &p.name),
        }
    }

    fn part(&self, file: usize, part: usize) -> Option<&AssetPart> {
        self.parts.get(&self.files[file].path)?.get(part)
    }

    /// Whether a file opens out: a model, or a prefab while the setting says.
    fn opens(&self, file: usize) -> bool {
        match self.files[file].kind {
            FileKind::Asset(AssetKind::Model) => true,
            FileKind::Asset(AssetKind::Prefab) => self.prefab_parts,
            _ => false,
        }
    }

    /// What `folder` shows: its folders, then its files, each opened out
    /// one followed by its parts.
    fn list(&self, folder: usize) -> Vec<Entry> {
        if folder == self.favourites {
            return self.marks.favourites.iter().filter_map(|path| self.entry_at(path)).collect();
        }
        let at = &self.folders[folder];
        let mut listing: Vec<Entry> = at.folders.iter().map(|&f| Entry::Folder(f)).collect();
        for &file in &at.files {
            listing.push(Entry::File(file));
            let path = &self.files[file].path;
            if self.opens(file) && self.opened.contains(path) {
                let parts = self.parts.get(path).map_or(0, Vec::len);
                listing.extend((0..parts).map(|part| Entry::Part(file, part)));
            }
        }
        listing
    }

    /// The file or folder at a path, from the project's folder.
    fn entry_at(&self, path: &str) -> Option<Entry> {
        let file = self.files.iter().position(|f| f.path == path).map(Entry::File);
        file.or_else(|| self.folders.iter().position(|f| f.path == path && !path.is_empty()).map(Entry::Folder))
    }

    /// The project path a file or folder is marked by.
    fn mark_path(&self, entry: Entry) -> Option<&str> {
        match entry {
            Entry::Folder(folder) if folder != self.favourites => Some(&self.folders[folder].path),
            Entry::File(file) => Some(&self.files[file].path),
            _ => None,
        }
    }

    /// Colours a folder's icon as it is marked, or a file's not at all.
    fn colour_icon(&self, ui: &mut Ui, icon: NodeId, entry: Entry) {
        let class = match entry {
            Entry::Folder(folder) => self.marks.colour_class(&self.folders[folder].path),
            _ => None,
        };
        for (_, known, _) in FOLDER_COLOURS.iter().skip(1) {
            ui.set_class(icon, known, class == Some(*known));
        }
    }

    /// What an entry is, as the Inspector shows it: a part shows the file
    /// it is part of.
    fn item(&self, entry: Entry) -> ProjectItem {
        match entry {
            Entry::Part(file, _) => self.item(Entry::File(file)),
            Entry::Folder(at) => {
                let folder = &self.folders[at];
                ProjectItem { path: folder.path.clone(), name: folder.name.clone(), kind: ItemKind::Folder, size: 0 }
            }
            Entry::File(at) => {
                let file = &self.files[at];
                let kind = match file.kind {
                    FileKind::Script => ItemKind::Script,
                    FileKind::Asset(kind) => ItemKind::Asset(kind),
                };
                ProjectItem { path: file.path.clone(), name: file.name.clone(), kind, size: file.size }
            }
        }
    }

    /// Shows an entry's opening arrow, pointing down while it is opened
    /// out, and notes the place in the listing it opens.
    fn bind_arrow(&mut self, ui: &mut Ui, arrow: NodeId, entry: Entry, at: usize) {
        let opens = match entry {
            Entry::File(file) => self.opens(file).then(|| self.opened.contains(&self.files[file].path)),
            _ => None,
        };
        // A row keeps its place when there is nothing to open, so that each row's size lines up; a tile hides it.
        let tile = ui.parent(arrow).is_some_and(|parent| ui.has_class(parent, "tile"));
        ui.set_visible(arrow, opens.is_some() || !tile);
        ui.set_class(arrow, "unused", opens.is_none());
        if let Some(&icon) = ui.children(arrow).first() {
            ui.set_icon(icon, if opens == Some(true) { "chevron-down" } else { "chevron-right" });
        }
        if let Some(slot) = self.arrows.iter_mut().find(|(node, _)| *node == arrow) {
            slot.1 = opens.map(|_| at);
        }
    }

    /// Whether an entry stays as it is: not renamed, moved or deleted. A
    /// part is never a file of its own.
    fn is_fixed(&self, entry: Entry) -> bool {
        match entry {
            Entry::Folder(folder) => self.folders[folder].fixed || self.folders[folder].read_only,
            Entry::File(file) => self.files[file].read_only,
            Entry::Part(..) => true,
        }
    }

    /// The project path of a file or folder, but not of the project's own
    /// folder or of a part of a file.
    fn is_selected(&self, entry: Entry) -> bool {
        self.selected == Some(entry) || self.also.contains(&entry)
    }

    /// What a field takes of an entry: a file's asset path, or a part's
    /// reference. Not a folder or a script.
    fn reference(&self, entry: Entry) -> Option<String> {
        match entry {
            Entry::File(file) => {
                let file = &self.files[file];
                matches!(file.kind, FileKind::Asset(_)).then(|| file.path.clone())
            }
            Entry::Part(file, part) => self.part(file, part)?.reference.clone(),
            Entry::Folder(_) => None,
        }
    }

    /// Selects `entry` with Ctrl or Shift held on a tile: Ctrl adds or takes
    /// it out, Shift selects every entry from the one shown to it.
    fn extend_selection(&mut self, entry: Entry, range: bool) {
        let Some(shown) = self.selected else {
            self.selected = Some(entry);
            return;
        };
        let place = |entry: Entry| self.listing.iter().position(|&e| e == entry);
        if let (true, Some(from), Some(to)) = (range, place(shown), place(entry)) {
            let between = self.listing[from.min(to)..=from.max(to)].iter().copied();
            self.also = between.filter(|&e| e != shown).collect();
            return;
        }
        match self.also.iter().position(|&e| e == entry) {
            Some(at) => drop(self.also.remove(at)),
            None if entry == shown && !self.also.is_empty() => self.selected = Some(self.also.remove(0)),
            None if entry != shown => self.also.push(entry),
            None => {}
        }
    }

    fn entry_path(&self, entry: Entry) -> Option<String> {
        match entry {
            Entry::Folder(folder) => Some(self.folders[folder].path.clone()).filter(|path| !path.is_empty()),
            Entry::File(file) => Some(self.files[file].path.clone()),
            Entry::Part(..) => None,
        }
    }

    /// How many list rows the listing takes.
    fn rows(&self) -> usize {
        match self.columns {
            0 => self.listing.len(),
            columns => self.listing.len().div_ceil(columns),
        }
    }
}

type Shared = Rc<RefCell<Contents>>;

/// The folders' tree rows: each row's content, and the folder it shows.
type FolderRows = Rc<RefCell<Vec<(NodeId, u64)>>>;

struct FolderItems(Shared, FolderRows);

impl TreeItems for FolderItems {
    fn children(&self, parent: Option<u64>) -> Vec<u64> {
        match parent {
            // The project's folder, and the Packages section after it, as in Unity's Project window.
            // Favourites first, as Unity's Project window has them.
            None => {
                let contents = self.0.borrow();
                [contents.favourites, 0].into_iter().chain(contents.packages).map(|f| f as u64).collect()
            }
            Some(parent) => self.0.borrow().folders[parent as usize].folders.iter().map(|&f| f as u64).collect(),
        }
    }

    fn has_children(&self, item: u64) -> bool {
        !self.0.borrow().folders[item as usize].folders.is_empty()
    }

    fn make(&mut self, ui: &mut Ui, row: NodeId) {
        ui.add_class(row, "folder-row");
        let icon = ui.icon(row, "folder");
        ui.add_class(icon, "row-icon");
        let name = ui.add_label(row, "");
        ui.add_class(name, "row-name");
        self.1.borrow_mut().push((row, 0));
    }

    fn bind(&mut self, ui: &mut Ui, row: NodeId, item: u64) {
        let parts = ui.children(row);
        let contents = self.0.borrow();
        let favourites = item as usize == contents.favourites;
        ui.set_icon(parts[0], if favourites { "star" } else { "folder" });
        ui.set_class(parts[0], "favourites-icon", favourites);
        contents.colour_icon(ui, parts[0], Entry::Folder(item as usize));
        ui.set_text(parts[1], &contents.folders[item as usize].name);
        drop(contents);
        if let Some(slot) = self.1.borrow_mut().iter_mut().find(|(node, _)| *node == row) {
            slot.1 = item;
        }
    }
}

/// An icon, or the preview in its place, in a box of its own. Returns the
/// box and the icon.
fn thumb(ui: &mut Ui, parent: NodeId, class: &str, icon_class: &str) -> (NodeId, NodeId) {
    let thumb = ui.panel(parent, Style::default());
    ui.add_class(thumb, class);
    let icon = ui.icon(thumb, "file");
    ui.add_class(icon, icon_class);
    let image = ui.image(thumb);
    ui.add_class(image, "thumb-image");
    ui.set_visible(image, false);
    (thumb, icon)
}

/// The open folder's entries as rows: an icon or preview, the name, and a
/// file's size.
struct FileRows(Shared);

impl ListItems for FileRows {
    fn make(&mut self, ui: &mut Ui, row: NodeId) {
        thumb(ui, row, "row-thumb", "row-icon");
        let name = ui.add_label(row, "");
        ui.add_class(name, "row-name");
        let size = ui.add_label(row, "");
        ui.add_class(size, "file-size");
        let arrow = ui.icon_button(row, "chevron-right");
        ui.add_class(arrow, "part-arrow");
        self.0.borrow_mut().arrows.push((arrow, None));
    }

    fn bind(&mut self, ui: &mut Ui, row: NodeId, index: usize) {
        let mut contents = self.0.borrow_mut();
        let Some(&entry) = contents.listing.get(index) else { return };
        let parts = ui.children(row);
        contents.show_thumb(ui, parts[0], entry);
        ui.set_text(parts[1], contents.name(entry));
        let size = match entry {
            Entry::Folder(_) | Entry::Part(..) => String::new(),
            Entry::File(file) => file_size(contents.files[file].size),
        };
        ui.set_text(parts[2], &size);
        ui.set_class(row, "pinged", contents.pinged == Some(entry));
        ui.set_class(row, "part", matches!(entry, Entry::Part(..)));
        contents.bind_arrow(ui, parts[3], entry, index);
    }
}

/// The open folder's entries as rows of tiles: a big icon or preview over
/// the name.
struct TileRows(Shared);

impl ListItems for TileRows {
    fn make(&mut self, ui: &mut Ui, row: NodeId) {
        ui.add_class(row, "tile-row");
        let (columns, picture) = (self.0.borrow().columns, self.0.borrow().picture);
        for _ in 0..columns {
            let tile = ui.panel(row, Style::column());
            ui.add_class(tile, "tile");
            ui.set_draggable(tile, true);
            ui.set_inline_style(tile, &format!("width: {}px", picture + TILE_SIDES - 2.0));
            let (thumb, icon) = thumb(ui, tile, "tile-thumb", "tile-icon");
            ui.set_inline_style(thumb, &format!("width: {picture}px; height: {picture}px"));
            let icon_size = (picture * 0.6).round();
            ui.set_inline_style(icon, &format!("width: {icon_size}px; height: {icon_size}px"));
            // The name in a box that cuts it at the right, to scroll along it while the tile is hovered.
            let clip = ui.panel(tile, Style::row());
            ui.add_class(clip, "tile-name-clip");
            let name = ui.add_label(clip, "");
            ui.add_class(name, "tile-name");
            let arrow = ui.icon_button(tile, "chevron-right");
            ui.add_class(arrow, "part-arrow");
            let mut contents = self.0.borrow_mut();
            contents.tiles.push((tile, None));
            contents.arrows.push((arrow, None));
        }
    }

    fn bind(&mut self, ui: &mut Ui, row: NodeId, index: usize) {
        let mut contents = self.0.borrow_mut();
        let tiles: Vec<NodeId> = ui.children(row).into_iter().filter(|&n| ui.has_class(n, "tile")).collect();
        for (column, tile) in tiles.into_iter().enumerate() {
            let at = index * contents.columns + column;
            let entry = contents.listing.get(at).copied();
            if let Some(slot) = contents.tiles.iter_mut().find(|(node, _)| *node == tile) {
                slot.1 = entry.map(|_| at);
            }
            ui.set_visible(tile, entry.is_some());
            let Some(entry) = entry else { continue };
            let parts = ui.children(tile);
            contents.show_thumb(ui, parts[0], entry);
            let name = ui.children(parts[1])[0];
            ui.set_text(name, contents.name(entry));
            ui.set_checked(tile, contents.is_selected(entry));
            ui.set_class(tile, "pinged", contents.pinged == Some(entry));
            ui.set_class(tile, "part", matches!(entry, Entry::Part(..)));
            contents.bind_arrow(ui, parts[2], entry, at);
        }
    }
}

pub struct ProjectView {
    folder_tree: NodeId,
    folder_rows: FolderRows,
    files: NodeId,
    path: NodeId,
    count: NodeId,
    contents: Shared,
    open: usize,
    /// The project's folder and name, for its files and the tree's top, and
    /// the namespace new scripts go in.
    root: PathBuf,
    name: String,
    namespace: String,
    /// Where the files are on disk: the project's, and its packages'.
    mounts: Mounts,
    /// The rename bar and its field, and what is being renamed.
    rename_bar: NodeId,
    rename_field: NodeId,
    renaming: Option<String>,
    /// The rename bar was just shown; its field takes focus once it can.
    focus_rename: bool,
    /// The open context menu: what it was opened on (nothing for the open
    /// folder), and what each of its items does.
    menu: Option<(NodeId, Option<Entry>, Vec<MenuActions>)>,
    /// The scripts' items the open menu shows.
    script_items: Vec<ScriptMenuItem>,
    /// Whether the marks changed here since the editor last took them.
    marks_changed: bool,
    /// How many seconds the pinged entry stays lit.
    ping_left: f32,
    /// The slider for how big the tiles are, the smallest being rows.
    size: NodeId,
    /// Its padlock, and whether it is locked: a locked panel stays on its
    /// folder, and pings pass it by.
    lock: NodeId,
    locked: bool,
    /// The project's modules, whose files the menu offers to make.
    modules: voxear_engine::modules::Modules,
}

impl ProjectView {
    /// Fills the Project panel in `document` with the assets in `db` and the
    /// scripts under `root`, opening the top folder, named `name`.
    pub fn new(ui: &mut Ui, document: NodeId, name: &str, root: &Path, db: &AssetDb, namespace: &str) -> Self {
        let find = |ui: &Ui, part: &str| ui.find(document, part).unwrap_or_else(|| panic!("Editor.vui has no {part}"));
        let (folder_tree, files) = (find(ui, "project-folders"), find(ui, "project-files"));
        let (path, count) = (find(ui, "project-path"), find(ui, "project-count"));
        let (rename_bar, rename_field) = (find(ui, "project-rename"), find(ui, "project-rename-field"));
        let size = find(ui, "project-size");
        let lock = find(ui, "project-lock");
        ui.set_tooltip(lock, "Lock: pings leave this panel on its folder", None);
        ui.set_visible(rename_bar, false);
        let contents = Rc::new(RefCell::new(scan(name, root, db)));
        let mounts = db.mounts().clone();
        let folder_rows = FolderRows::default();
        ui.bind_tree(folder_tree, FolderItems(contents.clone(), folder_rows.clone()));
        ui.set_expanded(folder_tree, 0, true);
        ui.bind_list(files, 0, FileRows(contents.clone()));
        ui.set_rows_draggable(files, true);
        ui.accept_drops(files, true);
        let mut view = Self {
            folder_tree,
            folder_rows,
            files,
            path,
            count,
            contents,
            open: usize::MAX,
            root: root.to_path_buf(),
            name: name.to_string(),
            namespace: namespace.to_string(),
            mounts,
            rename_bar,
            rename_field,
            renaming: None,
            focus_rename: false,
            menu: None,
            script_items: Vec::new(),
            marks_changed: false,
            ping_left: 0.0,
            lock,
            locked: false,
            modules: voxear_engine::modules::Modules::all(),
            size,
        };
        view.open(ui, 0);
        view
    }

    /// Follows clicks and menus, and shows tiles or rows for the room there
    /// is. Returns what the editor is asked to do.
    /// Tells it the project's modules, whose files its menu offers.
    pub fn set_modules(&mut self, modules: voxear_engine::modules::Modules) {
        self.modules = modules;
    }

    /// Scrolls the name of the tile under the pointer along, when it is
    /// too long to show whole: it waits a moment, runs to its end, waits,
    /// and runs back. The name before goes back to its start.
    fn scroll_hovered_name(&mut self, ui: &mut Ui) {
        let hovered = self.contents.borrow().tiles.iter().map(|&(tile, _)| tile).find(|&tile| ui.is_hovered(tile));
        let name =
            hovered.and_then(|tile| ui.children(tile).get(1).and_then(|&clip| ui.children(clip).first().copied()));
        let scrolling = self.contents.borrow().scrolling;
        if scrolling.map(|(was, _)| was) != name {
            if let Some((was, _)) = scrolling {
                ui.set_inline_property(was, "margin-left", "");
            }
            self.contents.borrow_mut().scrolling = name.map(|name| (name, ui.time()));
        }
        let Some((name, since)) = self.contents.borrow().scrolling else { return };
        let Some(clip) = ui.parent(name) else { return };
        let over = ui.rect(name)[2] - ui.rect(clip)[2];
        if over <= 0.5 {
            return;
        }
        let (wait, run) = (NAME_WAIT, over / NAME_SPEED);
        let at = (ui.time() - since) % (2.0 * (wait + run));
        let along = match at {
            at if at < wait => 0.0,
            at if at < wait + run => (at - wait) / run,
            at if at < 2.0 * wait + run => 1.0,
            at => 1.0 - (at - 2.0 * wait - run) / run,
        };
        ui.set_inline_property(name, "margin-left", &format!("{:.1}px", -over * along));
    }

    pub fn update(&mut self, ui: &mut Ui, scripts: &ScriptMenu) -> Vec<ProjectEvent> {
        let mut events = Vec::new();
        if ui.clicked(self.lock) {
            self.locked = !self.locked;
            ui.set_checked(self.lock, self.locked);
        }
        // The panel picks folders itself, opening them; only another one
        // picked in the tree is shown in the Inspector.
        if ui.selection_changed(self.folder_tree)
            && let Some(&folder) = ui.selected_items(self.folder_tree).first()
            && folder as usize != self.open
        {
            self.open(ui, folder as usize);
            events.push(ProjectEvent::Selected(self.contents.borrow().item(Entry::Folder(folder as usize))));
        }
        self.fit(ui);
        self.scroll_hovered_name(ui);
        let columns = self.contents.borrow().columns;
        let arrow = self.arrow_clicked(ui);
        if let Some(file) = arrow {
            events.extend(self.open_out(ui, file));
        }
        let picked = if columns == 0 { self.row_clicks(ui) } else { self.tile_clicks(ui) };
        if columns == 0 && ui.selection_changed(self.files) {
            self.rows_selected(ui);
        }
        let held = ui.modifiers();
        if let Some((entry, twice)) = picked.filter(|_| arrow.is_none()) {
            match (twice, entry) {
                (false, _) if columns > 0 && (held.control || held.shift) => {
                    let shown = self.contents.borrow().selected;
                    self.contents.borrow_mut().extend_selection(entry, held.shift);
                    ui.refresh_list(self.files);
                    let now = self.contents.borrow().selected;
                    if let Some(entry) = now.filter(|&now| Some(now) != shown) {
                        events.push(ProjectEvent::Selected(self.contents.borrow().item(entry)));
                    }
                }
                (true, Entry::Folder(folder)) => self.open(ui, folder),
                (true, Entry::File(_)) => events.push(ProjectEvent::Open(self.contents.borrow().item(entry))),
                _ if self.contents.borrow().selected != Some(entry) => {
                    self.contents.borrow_mut().selected = Some(entry);
                    if columns > 0 {
                        self.contents.borrow_mut().also.clear();
                    }
                    ui.refresh_list(self.files);
                    events.push(ProjectEvent::Selected(self.contents.borrow().item(entry)));
                }
                _ if columns > 0 && !self.contents.borrow().also.is_empty() => {
                    self.contents.borrow_mut().also.clear();
                    ui.refresh_list(self.files);
                }
                _ => {}
            }
        }
        self.open_menus(ui, scripts);
        // Before the context menu, whose pick of Folder Colour… opens it with the same owner this frame.
        events.extend(self.menu_choice(ui));
        if let Some((source, folder)) = self.dropped(ui) {
            events.push(ProjectEvent::Dropped { source, folder });
        }
        events.extend(self.row_moved(ui));
        if let Some(event) = self.update_rename(ui) {
            events.push(event);
        }
        events
    }

    /// Something let go of on the panel, and the folder it was let go of in:
    /// a folder's tile or a folder in the tree, or else the open folder.
    fn dropped(&self, ui: &Ui) -> Option<(DragSource, String)> {
        let contents = self.contents.borrow();
        let on_tile = contents.tiles.iter().find_map(|&(tile, at)| {
            let source = ui.dropped_onto(tile)?;
            match contents.listing.get(at?)? {
                Entry::Folder(folder) => Some((source, *folder)),
                Entry::File(_) | Entry::Part(..) => None,
            }
        });
        let in_tree = || {
            let rows = self.folder_rows.borrow();
            rows.iter().find_map(|&(row, folder)| Some((ui.dropped_onto(row)?, folder as usize)))
        };
        let in_open = || Some((ui.dropped_onto(self.files)?, self.open));
        let (source, folder) = on_tile.or_else(in_tree).or_else(in_open)?;
        Some((source, contents.folders.get(folder)?.path.clone()))
    }

    /// A row of the files dragged onto a folder's row, as rows show them, to
    /// move it there.
    fn row_moved(&self, ui: &Ui) -> Option<ProjectEvent> {
        let (index, Some((onto, _))) = ui.dropped(self.files)? else { return None };
        let contents = self.contents.borrow();
        let (Some(&from), Some(&Entry::Folder(folder))) = (contents.listing.get(index), contents.listing.get(onto))
        else {
            return None;
        };
        let path = contents.entry_path(from).filter(|_| from != Entry::Folder(folder) && !contents.is_fixed(from))?;
        Some(ProjectEvent::Move { path, folder: contents.folders[folder].path.clone() })
    }

    /// The folder under `point`, in the UI's units: a folder's tile or a
    /// folder in the tree, or else the folder open, when the point is over
    /// the panel at all. Files dropped from outside the editor go there.
    pub fn folder_at(&self, ui: &Ui, [x, y]: [f32; 2]) -> Option<String> {
        let over = |node: NodeId| {
            let [left, top, width, height] = ui.rect(node);
            ui.is_visible(node) && (left..left + width).contains(&x) && (top..top + height).contains(&y)
        };
        let contents = self.contents.borrow();
        let tile = contents.tiles.iter().find_map(|&(tile, at)| match contents.listing.get(at?)? {
            Entry::Folder(folder) if over(tile) => Some(*folder),
            _ => None,
        });
        let row = || self.folder_rows.borrow().iter().find_map(|&(row, folder)| over(row).then_some(folder as usize));
        let open = || (over(self.files) || over(self.folder_tree)).then_some(self.open);
        let folder = tile.or_else(row).or_else(open)?;
        contents.folders.get(folder).map(|folder| folder.path.clone())
    }

    /// The project path of the folder open, `""` for the project's own.
    pub fn open_folder(&self) -> String {
        self.contents.borrow().folders.get(self.open).map(|folder| folder.path.clone()).unwrap_or_default()
    }

    /// Lets the folders, as tiles and in the tree, take what is dragged onto
    /// them, or stops them: while an Obj is dragged from the Hierarchy, to
    /// make a prefab in the folder it is let go of on.
    pub fn take_drops(&self, ui: &mut Ui, take: bool) {
        let contents = self.contents.borrow();
        let open = |folder: usize| !contents.folders.get(folder).is_some_and(|f| f.read_only);
        for &(tile, at) in &contents.tiles {
            let folder = at.and_then(|at| contents.listing.get(at)).and_then(|e| match e {
                Entry::Folder(folder) => Some(*folder),
                _ => None,
            });
            ui.accept_drops(tile, take && folder.is_some_and(open));
        }
        for &(row, folder) in self.folder_rows.borrow().iter() {
            ui.accept_drops(row, take && open(folder as usize));
        }
    }

    /// Reads the project's files again, as they are after something changed
    /// them, keeping the open folder, and selects `select` when given.
    pub fn refresh(&mut self, ui: &mut Ui, db: &AssetDb, select: Option<&str>) {
        let open = self.contents.borrow().folders.get(self.open).map(|f| f.path.clone()).unwrap_or_default();
        let mut contents = scan(&self.name, &self.root, db);
        self.mounts = db.mounts().clone();
        // So the rows are made again for the new contents, whichever kind fits.
        contents.columns = usize::MAX;
        {
            let mut kept = self.contents.borrow_mut();
            contents.opened = std::mem::take(&mut kept.opened);
            contents.parts = std::mem::take(&mut kept.parts);
            contents.prefab_parts = kept.prefab_parts;
            contents.marks = std::mem::take(&mut kept.marks);
        }
        *self.contents.borrow_mut() = contents;
        let folder = self.contents.borrow().folders.iter().position(|f| f.path == open).unwrap_or(0);
        ui.refresh_list(self.folder_tree);
        self.fit(ui);
        self.open = usize::MAX;
        self.open(ui, folder);
        if let Some(path) = select {
            self.reveal(ui, path);
        }
    }

    /// The file or folder at a path, from the project's folder.
    pub fn item(&self, path: &str) -> Option<ProjectItem> {
        let contents = self.contents.borrow();
        let file = contents.files.iter().position(|f| f.path == path).map(Entry::File);
        let entry = file.or_else(|| contents.folders.iter().position(|f| f.path == path).map(Entry::Folder))?;
        Some(contents.item(entry))
    }

    /// The open folder's materials, prefabs, models and pictures, by path:
    /// what can show a preview, at [`preview_size`](Self::preview_size). As
    /// tiles, only those on screen, so a big folder asks for a screenful at
    /// a time.
    pub fn previewable(&self, ui: &Ui) -> Vec<String> {
        let contents = self.contents.borrow();
        let kinds = voxear_engine::previews::AssetPreviews::shows;
        let shown: Vec<Entry> = if contents.columns == 0 {
            contents.listing.clone()
        } else {
            let on_screen = contents.tiles.iter().filter(|(tile, _)| ui.is_visible(*tile));
            on_screen.filter_map(|(_, at)| contents.listing.get((*at)?).copied()).collect()
        };
        shown
            .into_iter()
            .filter_map(|entry| match entry {
                Entry::File(file) => Some(&contents.files[file]),
                Entry::Folder(_) | Entry::Part(..) => None,
            })
            .filter(|file| matches!(file.kind, FileKind::Asset(kind) if kinds(kind)))
            .map(|file| file.path.clone())
            .collect()
    }

    /// How big a preview shows, in logical pixels: a tile's, or a row's.
    pub fn preview_size(&self) -> f32 {
        let contents = self.contents.borrow();
        if contents.columns == 0 { ROW_PREVIEW } else { contents.picture }
    }

    /// How big the tiles are, from 0 for rows to 1 for the largest, as the
    /// slider over the files sets it.
    pub fn tile_size(&self, ui: &Ui) -> f32 {
        ui.slider_value(self.size)
    }

    pub fn set_tile_size(&mut self, ui: &mut Ui, size: f32) {
        ui.set_slider_value(self.size, size);
    }

    /// Whether the size slider is being dragged.
    pub fn resizing(&self, ui: &Ui) -> bool {
        ui.is_pressed(self.size)
    }

    /// Shows these previews, by path, in place of icons; anything not among
    /// them shows its icon.
    pub fn set_previews(&mut self, ui: &mut Ui, previews: HashMap<String, ImageRef>) {
        if self.contents.borrow().previews == previews {
            return;
        }
        self.contents.borrow_mut().previews = previews;
        ui.refresh_list(self.files);
    }

    /// Opens the rename bar on the selected item, with its name to type
    /// over: a file's without its extension, which it keeps, as in Unity.
    pub fn start_rename(&mut self, ui: &mut Ui) {
        let Some(entry) = self.contents.borrow().selected else { return };
        let item = self.contents.borrow().item(entry);
        if item.path.is_empty() || self.contents.borrow().is_fixed(entry) {
            return;
        }
        let name = match item.kind {
            ItemKind::Folder => item.name.as_str(),
            _ => item.name.rsplit_once('.').map_or(item.name.as_str(), |(stem, _)| stem),
        };
        ui.set_visible(self.rename_bar, true);
        ui.set_text(self.rename_field, name);
        self.renaming = Some(item.path);
        self.focus_rename = true;
    }

    /// The rename bar: Enter renames, and leaving the field gives up.
    fn update_rename(&mut self, ui: &mut Ui) -> Option<ProjectEvent> {
        let path = self.renaming.clone()?;
        // Shown last frame, so it can take focus now, with its name selected to type over.
        if std::mem::take(&mut self.focus_rename) {
            ui.focus(self.rename_field);
            ui.select_all_text(self.rename_field);
            return None;
        }
        if ui.submitted(self.rename_field) {
            self.end_rename(ui);
            let name = ui.text(self.rename_field);
            let renamed = project_files::item_place(&self.mounts, &path)
                .and_then(|at| project_files::rename(&at.root, &at.path, &name).map(|renamed| at.back(&renamed)));
            return Some(match renamed {
                Ok(renamed) => ProjectEvent::Changed { select: Some(renamed), rename: false },
                Err(error) => ProjectEvent::Notice(format!("{error:#}")),
            });
        }
        if ui.focused() != Some(self.rename_field) {
            self.end_rename(ui);
        }
        None
    }

    fn end_rename(&mut self, ui: &mut Ui) {
        self.renaming = None;
        ui.set_visible(self.rename_bar, false);
    }

    /// Opens a context menu on what was context-clicked: a tile or row, the
    /// space around them, or a folder in the tree.
    fn open_menus(&mut self, ui: &mut Ui, scripts: &ScriptMenu) {
        let tile = {
            let contents = self.contents.borrow();
            let clicked = contents.tiles.iter().find(|(tile, at)| at.is_some() && ui.context_clicked(*tile));
            clicked.and_then(|(_, at)| contents.listing.get((*at)?).copied())
        };
        let target = if let Some(entry) = tile {
            let mut contents = self.contents.borrow_mut();
            if !contents.is_selected(entry) {
                contents.also.clear();
            }
            contents.selected = Some(entry);
            drop(contents);
            ui.refresh_list(self.files);
            Some((self.files, Some(entry)))
        } else if ui.context_clicked(self.files) {
            let contents = self.contents.borrow();
            let row = ui.selection(self.files).first().and_then(|&at| contents.listing.get(at).copied());
            let row = row.filter(|_| contents.columns == 0);
            drop(contents);
            self.contents.borrow_mut().selected = row;
            Some((self.files, row))
        } else if ui.context_clicked(self.folder_tree) {
            let folder = ui.selected_items(self.folder_tree).first().map(|&f| f as usize).unwrap_or(self.open);
            Some((self.folder_tree, Some(Entry::Folder(folder))))
        } else {
            None
        };
        // A part is not a file of its own, to rename or delete.
        let Some((owner, entry)) = target.filter(|(_, entry)| !matches!(entry, Some(Entry::Part(..)))) else { return };
        let mut menu = MenuBuilder::default();
        let is_root = entry == Some(Entry::Folder(0));
        // A package from the cache, and the Packages section, change in the Package Manager alone.
        let (fixed, open_to_new) = {
            let contents = self.contents.borrow();
            let folder = match entry {
                Some(Entry::Folder(folder)) => folder,
                _ => self.open,
            };
            let fixed = entry.is_some_and(|entry| contents.is_fixed(entry));
            (fixed, !contents.folders.get(folder).is_some_and(|f| f.read_only))
        };
        if let Some(entry) = entry {
            menu.add(MenuItem::new("Open"), MenuAction::Open);
            let contents = self.contents.borrow();
            let scene =
                matches!(entry, Entry::File(file) if contents.files[file].kind == FileKind::Asset(AssetKind::Scene));
            let model =
                matches!(entry, Entry::File(file) if contents.files[file].kind == FileKind::Asset(AssetKind::Model));
            let material =
                matches!(entry, Entry::File(file) if contents.files[file].kind == FileKind::Asset(AssetKind::Material));
            let duplicates = matches!(entry, Entry::File(_)) && open_to_new;
            drop(contents);
            if scene {
                menu.add(MenuItem::new("Open Additively"), MenuAction::OpenAdditively);
            }
            if model {
                menu.add(MenuItem::new("Make Voxel Print").enabled(open_to_new), MenuAction::MakeVoxelPrint);
                // A box model opens the window as it was made itself.
                let again = voxear_render::is_box_model(&self.contents.borrow().item(entry).path);
                let label = if again { "Make Again…" } else { "Make Box Model…" };
                menu.add(MenuItem::new(label).enabled(open_to_new), MenuAction::MakeBoxModel);
            }
            if material {
                let variant = MenuItem::new("Create Material Variant").enabled(open_to_new);
                menu.add(variant, MenuAction::MakeMaterialVariant);
            }
            menu.add(MenuItem::new("Show in Files"), MenuAction::Reveal);
            menu.add(MenuItem::new("Copy Path"), MenuAction::CopyPath);
            let contents = self.contents.borrow();
            if let Some(path) = contents.mark_path(entry) {
                let liked = contents.marks.favourites.iter().any(|f| f == path);
                let label = if liked { "Remove from Favourites" } else { "Add to Favourites" };
                let folder = matches!(entry, Entry::Folder(_));
                let now = contents.marks.folder_colours.get(path).cloned();
                drop(contents);
                menu.add(MenuItem::new(label), MenuAction::Favourite);
                if folder && !is_root {
                    let now = now.as_deref().unwrap_or("None");
                    let colours = FOLDER_COLOURS.iter().enumerate().map(|(at, &(name, class, colour))| {
                        let item = MenuItem::new(name).icon("folder", class, colour).checked(now == name);
                        (item, MenuAction::FolderColour(at))
                    });
                    menu.submenu("Folder Colour", colours.collect());
                    // A row of the folder's icon in each colour, to pick from.
                    if let Some(last) = menu.items.last_mut() {
                        last.swatches = true;
                    }
                }
            }
            menu.separator();
            menu.add(MenuItem::new("Rename").enabled(!is_root && !fixed), MenuAction::Rename);
            menu.add(MenuItem::new("Duplicate").enabled(duplicates && !fixed), MenuAction::Duplicate);
            menu.add(MenuItem::new("Delete").enabled(!is_root && !fixed), MenuAction::Delete);
            // The scripts' items for a file of its kind, after a line, each in its submenu.
            let path = self.contents.borrow().item(entry).path;
            self.script_items = scripts.items.iter().filter(|item| (scripts.applies)(item, &path)).cloned().collect();
            if !self.script_items.is_empty() {
                menu.separator();
                add_script_items(&mut menu, &self.script_items);
            }
        } else {
            menu.add(MenuItem::new("Show in Files"), MenuAction::Reveal);
            menu.add(MenuItem::new("Copy Path"), MenuAction::CopyPath);
        }
        menu.separator();
        menu.add(MenuItem::new("Import New Asset…").enabled(open_to_new), MenuAction::Import);
        menu.add(MenuItem::new("Open Fab"), MenuAction::OpenFab);
        menu.separator();
        menu.add(MenuItem::new("New Folder").enabled(open_to_new), MenuAction::New(NewFile::Folder));
        // What can be made, in a submenu for each kind of work, leaving out what the project's modules don't have.
        for (category, kinds) in NEW_CATEGORIES {
            let made: Vec<(MenuItem, MenuAction)> = kinds
                .iter()
                .filter(|new| !new.module().is_some_and(|module| !self.modules.has(module)))
                .map(|new| (MenuItem::new(new.label()).enabled(open_to_new), new.action()))
                .collect();
            if !made.is_empty() {
                menu.submenu(category, made);
            }
        }
        let MenuBuilder { items, actions } = menu;
        let at = ui.pointer_position().unwrap_or_default();
        ui.open_menu(owner, at, &items);
        self.menu = Some((owner, entry, actions));
    }

    /// Colours a folder by its place in [`FOLDER_COLOURS`]; None takes its colour away.
    fn set_folder_colour(&mut self, ui: &mut Ui, path: String, choice: usize) {
        {
            let mut contents = self.contents.borrow_mut();
            let colours = &mut contents.marks.folder_colours;
            match FOLDER_COLOURS.get(choice) {
                Some((name, class, _)) if !class.is_empty() => {
                    colours.insert(path, name.to_string());
                }
                _ => {
                    colours.remove(&path);
                }
            }
        }
        self.marks_shown(ui);
    }

    /// Shows the marks again, and notes they changed for the editor to keep.
    fn marks_shown(&mut self, ui: &mut Ui) {
        self.marks_changed = true;
        self.show_marks(ui);
    }

    fn show_marks(&mut self, ui: &mut Ui) {
        ui.refresh_list(self.folder_tree);
        if self.open == self.contents.borrow().favourites {
            self.relist(ui);
        } else {
            ui.refresh_list(self.files);
        }
    }

    /// The folders' colours and the favourites.
    pub fn marks(&self) -> ProjectMarks {
        self.contents.borrow().marks.clone()
    }

    /// Colours folders and lists favourites as the editor kept them.
    pub fn set_marks(&mut self, ui: &mut Ui, marks: &ProjectMarks) {
        if self.contents.borrow().marks == *marks {
            return;
        }
        self.contents.borrow_mut().marks = marks.clone();
        self.show_marks(ui);
    }

    /// Whether folders were coloured or favourites changed here since the
    /// last call, for the editor to keep.
    pub fn take_marks_changed(&mut self) -> bool {
        std::mem::take(&mut self.marks_changed)
    }

    /// Does what was chosen in a context menu.
    fn menu_choice(&mut self, ui: &mut Ui) -> Vec<ProjectEvent> {
        let Some((owner, entry, actions)) = self.menu.as_ref() else { return Vec::new() };
        let owner = *owner;
        let picked = match ui.menu_sub_choice(owner) {
            Some((parent, sub)) => actions.get(parent).and_then(|a| a.items.get(sub).copied().flatten()),
            None => match ui.menu_choice(owner) {
                Some(choice) => actions.get(choice).and_then(|a| a.action),
                None => return Vec::new(),
            },
        };
        let (entry, action) = (*entry, picked);
        self.menu = None;
        // Nothing chosen on an item means the open folder.
        let item = self.contents.borrow().item(entry.unwrap_or(Entry::Folder(self.open)));
        let folder = match entry {
            Some(Entry::Folder(folder)) => folder,
            _ => self.open,
        };
        let failed = |error: anyhow::Error| vec![ProjectEvent::Notice(format!("{error:#}"))];
        let Some(action) = action else { return Vec::new() };
        match action {
            MenuAction::Open => match entry {
                Some(Entry::Folder(folder)) => {
                    self.open(ui, folder);
                    Vec::new()
                }
                _ => vec![ProjectEvent::Open(item)],
            },
            MenuAction::OpenAdditively => vec![ProjectEvent::OpenAdditively(item)],
            MenuAction::MakeVoxelPrint => vec![ProjectEvent::MakeVoxelPrint(item.path.clone())],
            MenuAction::MakeBoxModel => vec![ProjectEvent::MakeBoxModel(item.path.clone())],
            MenuAction::MakeMaterialVariant => vec![ProjectEvent::MakeMaterialVariant(item.path.clone())],
            MenuAction::Favourite => {
                let mut contents = self.contents.borrow_mut();
                let Some(path) = entry.and_then(|entry| contents.mark_path(entry).map(str::to_string)) else {
                    return Vec::new();
                };
                let favourites = &mut contents.marks.favourites;
                match favourites.iter().position(|f| *f == path) {
                    Some(at) => {
                        favourites.remove(at);
                    }
                    None => favourites.push(path),
                }
                drop(contents);
                self.marks_shown(ui);
                Vec::new()
            }
            MenuAction::Script(at) => match self.script_items.get(at) {
                Some(script) => vec![ProjectEvent::RunMenuItem(script.clone(), item.path.clone())],
                None => Vec::new(),
            },
            MenuAction::FolderColour(colour) => {
                let path = entry.and_then(|entry| self.contents.borrow().mark_path(entry).map(str::to_string));
                if let Some(path) = path {
                    self.set_folder_colour(ui, path, colour);
                }
                Vec::new()
            }
            MenuAction::Reveal => {
                let shown = if item.kind == ItemKind::Folder { item.path.as_str() } else { parent(&item.path) };
                let folder = self.mounts.file(shown);
                // The Packages section is no folder of its own; the project's is shown for it.
                show_in_files(if folder.is_dir() { &folder } else { &self.root });
                Vec::new()
            }
            MenuAction::CopyPath => {
                ui.copy_text(&item.path);
                vec![ProjectEvent::Notice(format!("Copied {}", item.path))]
            }
            MenuAction::Rename => {
                self.start_rename(ui);
                Vec::new()
            }
            MenuAction::Duplicate => {
                let copied = project_files::item_place(&self.mounts, &item.path)
                    .and_then(|at| project_files::duplicate(&at.root, &at.path).map(|copy| at.back(&copy)));
                match copied {
                    Ok(copy) => vec![ProjectEvent::Changed { select: Some(copy), rename: false }],
                    Err(error) => failed(error),
                }
            }
            MenuAction::Delete => {
                let trashed = project_files::item_place(&self.mounts, &item.path)
                    .and_then(|at| project_files::trash(&at.root, &at.path, &self.root));
                match trashed {
                    Ok(_) => vec![
                        ProjectEvent::Changed { select: None, rename: false },
                        ProjectEvent::Notice(format!("Moved {} to .voxear/Trash", item.name)),
                    ],
                    Err(error) => failed(error),
                }
            }
            MenuAction::Import => vec![ProjectEvent::Import { folder: self.contents.borrow().folders[folder].path.clone() }],
            MenuAction::OpenFab => {
                open_with_desktop(std::ffi::OsStr::new(crate::megascans::FAB_URL));
                vec![ProjectEvent::Notice("Drop a Fab download here to import it".to_string())]
            }
            MenuAction::NewShader => {
                let folder = self.contents.borrow().folders[folder].path.clone();
                vec![ProjectEvent::NewShader { folder, anchor: self.path }]
            }
            MenuAction::NewDimension => {
                let folder = self.contents.borrow().folders[folder].path.clone();
                vec![ProjectEvent::NewDimension { folder, anchor: self.path }]
            }
            MenuAction::NewEffect => {
                let folder = self.contents.borrow().folders[folder].path.clone();
                vec![ProjectEvent::NewEffect { folder, anchor: self.path }]
            }
            MenuAction::NewDataAsset => {
                let folder = self.contents.borrow().folders[folder].path.clone();
                vec![ProjectEvent::NewDataAsset { folder, anchor: self.path }]
            }
            MenuAction::New(kind) => {
                let at = self.contents.borrow().folders[folder].path.clone();
                let made = project_files::place(&self.mounts, &at).and_then(|at| {
                    project_files::create(&at.root, &at.path, kind, &self.namespace).map(|made| at.back(&made))
                });
                match made {
                    Ok(made) => vec![ProjectEvent::Changed { select: Some(made), rename: true }],
                    Err(error) => failed(error),
                }
            }
        }
    }

    /// Opens the folder a file is in and selects the file, as a link to it
    /// from VoxDocs does. `path` is from the project's folder.
    pub fn reveal(&mut self, ui: &mut Ui, path: &str) {
        let Some((index, entry)) = self.open_folder_of(ui, path) else { return };
        let columns = self.contents.borrow().columns;
        self.contents.borrow_mut().selected = Some(entry);
        self.contents.borrow_mut().also.clear();
        if columns == 0 {
            ui.set_selection(self.files, &[index]);
        }
        ui.scroll_to_index(self.files, index.checked_div(columns).unwrap_or(index));
        ui.refresh_list(self.files);
    }

    /// Whether its padlock is on, so pings pass it by.
    pub fn is_locked(&self) -> bool {
        self.locked
    }

    /// The file lit by a ping, while it is.
    pub fn pinged(&self) -> Option<String> {
        let contents = self.contents.borrow();
        contents.pinged.and_then(|entry| contents.entry_path(entry))
    }

    /// Opens the folder a file is in and lights the file for a moment,
    /// leaving what is selected as it is, as a log line about it asks.
    pub fn ping(&mut self, ui: &mut Ui, path: &str) {
        let Some((index, entry)) = self.open_folder_of(ui, path) else { return };
        let columns = self.contents.borrow().columns;
        self.contents.borrow_mut().pinged = Some(entry);
        self.ping_left = PING;
        ui.scroll_to_index(self.files, index.checked_div(columns).unwrap_or(index));
        ui.refresh_list(self.files);
    }

    /// Counts a ping down by a frame's `delta` seconds, and puts its light
    /// out once it is over.
    pub fn fade_ping(&mut self, ui: &mut Ui, delta: f32) {
        if self.ping_left <= 0.0 {
            return;
        }
        self.ping_left -= delta;
        if self.ping_left <= 0.0 {
            self.contents.borrow_mut().pinged = None;
            ui.refresh_list(self.files);
        }
    }

    /// Opens the folder `path` is in, and finds the file there: its place
    /// in the listing, and its entry.
    fn open_folder_of(&mut self, ui: &mut Ui, path: &str) -> Option<(usize, Entry)> {
        // A package's files are found from its folder in the Packages section.
        let (mount, local) = self.mounts.locate(path);
        let (mut folder, path) = match mount.package() {
            Some(package) => (*self.contents.borrow().package_folders.get(package)?, local),
            None => (0, path),
        };
        let mut parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        let name = parts.pop().unwrap_or_default();
        for part in parts {
            let contents = self.contents.borrow();
            let child = contents.folders[folder].folders.iter().find(|&&f| contents.folders[f].name == part)?;
            folder = *child;
        }
        self.open(ui, folder);
        let contents = self.contents.borrow();
        let index = contents.listing.iter().position(|e| contents.name(*e) == name)?;
        Some((index, contents.listing[index]))
    }

    /// Shows what is in `folder`, and marks it in the tree.
    fn open(&mut self, ui: &mut Ui, folder: usize) {
        if folder == self.open {
            return;
        }
        self.open = folder;
        let mut contents = self.contents.borrow_mut();
        contents.listing = contents.list(folder);
        contents.selected = None;
        contents.also.clear();
        let mut crumbs = vec![contents.folders[folder].name.clone()];
        let (mut parent, mut above) = (contents.folders[folder].parent, Vec::new());
        while let Some(at) = parent {
            crumbs.push(contents.folders[at].name.clone());
            parent = contents.folders[at].parent;
            above.push(at);
        }
        crumbs.reverse();
        ui.set_text(self.path, &crumbs.join("  /  "));
        let items = contents.listing.len();
        ui.set_text(self.count, &format!("{items} {}", if items == 1 { "item" } else { "items" }));
        let rows = contents.rows();
        drop(contents);
        // Expanding asks the tree's rows for their folders, which needs the contents back.
        for at in above {
            ui.set_expanded(self.folder_tree, at as u64, true);
        }
        ui.set_list_count(self.files, rows);
        ui.set_selection(self.files, &[]);
        ui.refresh_list(self.files);
        ui.scroll_to_index(self.files, 0);
        if ui.selected_items(self.folder_tree).first() != Some(&(folder as u64)) {
            ui.select_item(self.folder_tree, folder as u64);
        }
    }

    /// Tiles of the size the slider sets, as many across as fit and smaller
    /// when not even one does, or rows at its smallest, rebuilding the
    /// list's rows when that changes.
    fn fit(&mut self, ui: &mut Ui) {
        let width = ui.rect(self.files)[2];
        let picture = tile_picture(ui.slider_value(self.size))
            .map(|picture| picture.min((width - 12.0 - TILE_SIDES).floor()).max(TILE_PICTURES.0));
        let fits = |picture: f32| ((width - 12.0) / (picture + TILE_SIDES)).floor().max(1.0) as usize;
        let columns = picture.map_or(0, fits);
        let picture = picture.unwrap_or_default();
        if (columns, picture) == (self.contents.borrow().columns, self.contents.borrow().picture) {
            return;
        }
        {
            let mut contents = self.contents.borrow_mut();
            (contents.columns, contents.picture) = (columns, picture);
            contents.tiles.clear();
            contents.arrows.clear();
        }
        let rows = self.contents.borrow().rows();
        // Rows of files drag one by one, and land on a folder's row to move
        // into it; a row of tiles does not, its tiles do. Either way the list
        // takes what is dragged from elsewhere, such as an Obj to make a prefab of.
        ui.set_rows_draggable(self.files, columns == 0);
        ui.accept_row_drops(self.files, columns == 0);
        ui.accept_drops(self.files, true);
        if columns == 0 {
            ui.set_item_height(self.files, ROW);
            ui.bind_list(self.files, rows, FileRows(self.contents.clone()));
        } else {
            ui.set_item_height(self.files, picture + TILE_BELOW);
            ui.bind_list(self.files, rows, TileRows(self.contents.clone()));
        }
    }

    /// The project path of a file or folder being dragged, when it is one of
    /// this view's: a tile, or a row of the open folder's, to move.
    pub fn dragged_entry(&self, source: &DragSource) -> Option<String> {
        let contents = self.contents.borrow();
        let at = match *source {
            DragSource::Row { list, index, .. } if list == self.files && contents.columns == 0 => index,
            DragSource::Element(tile) => contents.tiles.iter().find(|(node, _)| *node == tile)?.1?,
            _ => return None,
        };
        let entry = *contents.listing.get(at)?;
        // A package's files from the cache, and packages themselves, stay where they are.
        if contents.is_fixed(entry) {
            return None;
        }
        contents.entry_path(entry)
    }

    /// The project path of the asset being dragged, when it is one of this
    /// view's: a tile or a row of the open folder's files. Not a folder or a
    /// script, which no field takes.
    pub fn dragged(&self, source: &DragSource) -> Option<String> {
        let contents = self.contents.borrow();
        contents.reference(self.dragged_at(source)?)
    }

    /// Every asset being dragged: the one picked up, and when it is
    /// selected, every other selected with it, in the folder's order.
    pub fn dragged_all(&self, source: &DragSource) -> Vec<String> {
        let contents = self.contents.borrow();
        let Some(entry) = self.dragged_at(source) else { return Vec::new() };
        if !contents.is_selected(entry) {
            return contents.reference(entry).into_iter().collect();
        }
        let selected = contents.listing.iter().copied().filter(|&entry| contents.is_selected(entry));
        selected.filter_map(|entry| contents.reference(entry)).collect()
    }

    fn dragged_at(&self, source: &DragSource) -> Option<Entry> {
        let contents = self.contents.borrow();
        let at = match *source {
            DragSource::Row { list, index, .. } if list == self.files && contents.columns == 0 => index,
            DragSource::Element(tile) => contents.tiles.iter().find(|(node, _)| *node == tile)?.1?,
            _ => return None,
        };
        contents.listing.get(at).copied()
    }

    /// Shows a model's or prefab's parts, by its path, as the editor read
    /// them when it was opened out.
    pub fn set_parts(&mut self, ui: &mut Ui, path: &str, parts: Vec<AssetPart>) {
        self.contents.borrow_mut().parts.insert(path.to_string(), parts);
        self.relist(ui);
    }

    /// Lets prefabs open out to their Objs, or closes those opened, as the
    /// setting says.
    pub fn set_prefab_parts(&mut self, ui: &mut Ui, on: bool) {
        let mut contents = self.contents.borrow_mut();
        if contents.prefab_parts == on {
            return;
        }
        contents.prefab_parts = on;
        drop(contents);
        self.relist(ui);
    }

    /// The file whose opening arrow was clicked.
    fn arrow_clicked(&self, ui: &Ui) -> Option<usize> {
        let contents = self.contents.borrow();
        let (_, at) = contents.arrows.iter().find(|(arrow, at)| at.is_some() && ui.clicked(*arrow))?;
        match contents.listing.get((*at)?)? {
            Entry::File(file) => Some(*file),
            _ => None,
        }
    }

    /// Opens a file out to its parts, or closes it. A prefab's are read from
    /// its file; a model's the editor is asked for, the first time.
    fn open_out(&mut self, ui: &mut Ui, file: usize) -> Option<ProjectEvent> {
        let mut contents = self.contents.borrow_mut();
        let (path, kind) = (contents.files[file].path.clone(), contents.files[file].kind);
        if !contents.opened.remove(&path) {
            contents.opened.insert(path.clone());
            if kind == FileKind::Asset(AssetKind::Prefab) {
                let objs = prefab_objs(&self.mounts.file(&path));
                contents.parts.insert(path.clone(), objs);
            }
        }
        let wants = contents.opened.contains(&path) && !contents.parts.contains_key(&path);
        drop(contents);
        self.relist(ui);
        wants.then_some(ProjectEvent::WantsParts(path))
    }

    /// Lists the open folder again, as after a file was opened out or
    /// closed, keeping the place.
    fn relist(&mut self, ui: &mut Ui) {
        let mut contents = self.contents.borrow_mut();
        contents.listing = contents.list(self.open);
        let rows = contents.rows();
        let listed = contents.listing.clone();
        contents.also.retain(|entry| listed.contains(entry));
        let selected: Vec<usize> = (0..listed.len()).filter(|&at| contents.is_selected(listed[at])).collect();
        let columns = contents.columns;
        drop(contents);
        ui.set_list_count(self.files, rows);
        if columns == 0 {
            ui.set_selection(self.files, &selected);
        }
        ui.refresh_list(self.files);
    }

    /// Keeps the rows selected with Ctrl or Shift besides the first, the one
    /// the Inspector shows, to drag with it.
    fn rows_selected(&mut self, ui: &Ui) {
        let mut contents = self.contents.borrow_mut();
        let rows = ui.selection(self.files);
        let entries: Vec<Entry> = rows.iter().filter_map(|&at| contents.listing.get(at).copied()).collect();
        contents.also = entries.into_iter().skip(1).collect();
    }

    /// A row picked in the list, and whether it was a double click.
    fn row_clicks(&self, ui: &Ui) -> Option<(Entry, bool)> {
        let index = *ui.selection(self.files).first()?;
        let entry = *self.contents.borrow().listing.get(index)?;
        let twice = ui.double_clicked(self.files);
        (ui.selection_changed(self.files) || twice).then_some((entry, twice))
    }

    /// A tile clicked, and whether it was a double click.
    fn tile_clicks(&self, ui: &Ui) -> Option<(Entry, bool)> {
        let contents = self.contents.borrow();
        let (tile, at) = contents.tiles.iter().find(|(tile, at)| at.is_some() && ui.clicked(*tile))?;
        let entry = *contents.listing.get((*at)?)?;
        Some((entry, ui.double_clicked(*tile)))
    }
}

/// A prefab's Objs, by name, as its file lists them.
fn prefab_objs(file: &Path) -> Vec<AssetPart> {
    let Ok(table) = std::fs::read_to_string(file).unwrap_or_default().parse::<toml::Table>() else { return Vec::new() };
    let objs = table.get("obj").and_then(|objs| objs.as_array()).cloned().unwrap_or_default();
    let names = objs.iter().filter_map(|obj| obj.get("name")?.as_str().map(str::to_string));
    names.map(|name| AssetPart { name, icon: "obj", reference: None }).collect()
}

/// The project's folders and files: its assets, its C# scripts, and every
/// folder, empty ones too, leaving out build output and hidden folders such
/// as `.voxear`. Then the Packages section, when the project has packages:
/// a folder for each, under its title, with its assets, scripts and folders.
fn scan(name: &str, root: &Path, db: &AssetDb) -> Contents {
    let top = Folder {
        name: name.to_string(),
        path: String::new(),
        parent: None,
        folders: Vec::new(),
        files: Vec::new(),
        read_only: false,
        fixed: true,
    };
    let mut contents = Contents {
        folders: vec![top],
        files: Vec::new(),
        listing: Vec::new(),
        columns: 0,
        picture: 0.0,
        selected: None,
        also: Vec::new(),
        pinged: None,
        tiles: Vec::new(),
        scrolling: None,
        previews: HashMap::new(),
        parts: HashMap::new(),
        opened: HashSet::new(),
        prefab_parts: false,
        arrows: Vec::new(),
        packages: None,
        package_folders: HashMap::new(),
        favourites: 0,
        marks: ProjectMarks::default(),
    };
    let mounts = db.mounts();
    // Folder packages kept in the project's folder show in the Packages section, not twice.
    let inside: Vec<PathBuf> = mounts.packages().iter().filter_map(|p| p.root.canonicalize().ok()).collect();
    let is_package = |folder: &Path| !inside.is_empty() && folder.canonicalize().is_ok_and(|f| inside.contains(&f));
    // A Packages folder that only holds them is not shown empty beside the section.
    let packages_folder = root.join(PACKAGES_FOLDER);
    let only_packages = !inside.is_empty()
        && std::fs::read_dir(&packages_folder).is_ok_and(|entries| {
            entries.flatten().all(|e| e.file_name().to_string_lossy().starts_with('.') || is_package(&e.path()))
        });
    let skip = |folder: &Path| is_package(folder) || (only_packages && folder == packages_folder);
    let own = db.entries().filter(|e| e.mount == Mount::Project);
    let mut paths: Vec<(String, FileKind)> = own.map(|e| (e.path.clone(), FileKind::Asset(e.kind))).collect();
    let mut folders = Vec::new();
    scripts(root, root, &mut paths, &mut folders, &skip);
    fill(&mut contents, 0, folders, paths, |path| root.join(path));
    contents.folders.push(Folder {
        name: "Favourites".to_string(),
        path: FAVOURITES_PATH.to_string(),
        parent: None,
        folders: Vec::new(),
        files: Vec::new(),
        read_only: true,
        fixed: true,
    });
    contents.favourites = contents.folders.len() - 1;

    let mut packages = mounts.packages().to_vec();
    if packages.is_empty() {
        return contents;
    }
    packages.sort_by_key(|package| package.title.to_lowercase());
    let section = Folder {
        name: PACKAGES_FOLDER.to_string(),
        path: PACKAGES_FOLDER.to_string(),
        parent: None,
        folders: Vec::new(),
        files: Vec::new(),
        read_only: true,
        fixed: true,
    };
    contents.folders.push(section);
    let section = contents.folders.len() - 1;
    contents.packages = Some(section);
    for package in packages {
        let mount = package.mount();
        contents.folders.push(Folder {
            name: package.title.clone(),
            path: mount.content_path(""),
            parent: Some(section),
            folders: Vec::new(),
            files: Vec::new(),
            read_only: package.access == Access::ReadOnly,
            fixed: true,
        });
        let folder = contents.folders.len() - 1;
        contents.folders[section].folders.push(folder);
        contents.package_folders.insert(package.name.clone(), folder);
        let assets = db.entries().filter(|e| e.mount == mount);
        let prefix = format!("{}/", mount.content_path(""));
        let local = |path: &str| path.strip_prefix(&prefix).unwrap_or(path).to_string();
        let mut paths: Vec<(String, FileKind)> = assets.map(|e| (local(&e.path), FileKind::Asset(e.kind))).collect();
        let mut folders = Vec::new();
        // A package's pages and samples are read in VoxDocs and the Package Manager, not here.
        let extra = |folder: &Path| folder.parent() == Some(package.root.as_path()) && is_package_extra(folder);
        scripts(&package.root, &package.root, &mut paths, &mut folders, &extra);
        let paths = paths.into_iter().map(|(path, kind)| (mount.content_path(&path), kind)).collect();
        let folders = folders.into_iter().map(|path| mount.content_path(&path)).collect();
        fill(&mut contents, folder, folders, paths, |path| mounts.file(path));
    }
    contents
}

/// Whether a folder at a package's top holds its VoxDocs pages or samples.
fn is_package_extra(folder: &Path) -> bool {
    folder.file_name().is_some_and(|name| name == "Docs" || name == "Samples")
}

/// Puts folders and files, by their paths, into `top` and the folders below
/// it, a package's from its own folder. `file` says where each is on disk,
/// for its size.
fn fill(
    contents: &mut Contents,
    top: usize,
    mut folders: Vec<String>,
    mut paths: Vec<(String, FileKind)>,
    file: impl Fn(&str) -> PathBuf,
) {
    let base = contents.folders[top].path.clone();
    let prefix = format!("{base}/");
    let within = |path: &str| -> String {
        if base.is_empty() { path.to_string() } else { path.strip_prefix(&prefix).unwrap_or(path).to_string() }
    };
    folders.sort_by_key(|path| path.to_lowercase());
    for path in folders {
        let mut folder = top;
        for part in within(&path).split('/') {
            folder = child_folder(contents, folder, part);
        }
    }
    paths.sort_by_key(|(path, _)| path.to_lowercase());
    for (path, kind) in paths {
        let size = std::fs::metadata(file(&path)).map_or(0, |m| m.len());
        let inside = within(&path);
        let mut parts: Vec<&str> = inside.split('/').collect();
        let file_name = parts.pop().unwrap_or_default().to_string();
        let mut folder = top;
        for part in parts {
            folder = child_folder(contents, folder, part);
        }
        let read_only = contents.folders[folder].read_only;
        contents.files.push(File { name: file_name, path: path.clone(), kind, size, read_only });
        let file = contents.files.len() - 1;
        contents.folders[folder].files.push(file);
    }
}

/// The folder called `name` in `parent`, made if it is not there yet.
fn child_folder(contents: &mut Contents, parent: usize, name: &str) -> usize {
    let found = contents.folders[parent].folders.iter().copied().find(|&f| contents.folders[f].name == name);
    found.unwrap_or_else(|| {
        let at = &contents.folders[parent].path;
        let path = if at.is_empty() { name.to_string() } else { format!("{at}/{name}") };
        let read_only = contents.folders[parent].read_only;
        contents.folders.push(Folder {
            name: name.to_string(),
            path,
            parent: Some(parent),
            folders: Vec::new(),
            files: Vec::new(),
            read_only,
            fixed: false,
        });
        let folder = contents.folders.len() - 1;
        contents.folders[parent].folders.push(folder);
        folder
    })
}

/// C# scripts and folders under `dir`, relative to `root`, leaving out build
/// output, hidden folders such as `.voxear`, and folders `skip` says to.
fn scripts(
    root: &Path,
    dir: &Path,
    found: &mut Vec<(String, FileKind)>,
    folders: &mut Vec<String>,
    skip: &dyn Fn(&Path) -> bool,
) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if !name.starts_with('.') && name != "bin" && name != "obj" && !skip(&path) {
                if let Ok(relative) = path.strip_prefix(root) {
                    folders.push(relative.to_string_lossy().replace('\\', "/"));
                }
                scripts(root, &path, found, folders, skip);
            }
        } else if name.ends_with(".cs")
            && let Ok(relative) = path.strip_prefix(root)
        {
            found.push((relative.to_string_lossy().replace('\\', "/"), FileKind::Script));
        }
    }
}

/// A size as file managers write it.
fn file_size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.1} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

/// The folder a path is in, from the project's folder.
fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// Opens a folder in the system's file manager.
pub(crate) fn show_in_files(folder: &Path) {
    open_with_desktop(folder.as_os_str());
}

/// Opens a folder or a web page as the desktop does: a folder in its file
/// manager, a page in its browser.
fn open_with_desktop(target: &std::ffi::OsStr) {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    match std::process::Command::new(program).arg(target).spawn() {
        // Waited on elsewhere, so it does not linger once it ends.
        Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
        Err(error) => tracing::warn!("could not open {}: {error}", target.to_string_lossy()),
    }
}

#[cfg(test)]
mod tests {
    use voxear_assets::PackageMount;

    use super::*;

    fn touch(root: &Path, file: &str) {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "").unwrap();
    }

    #[test]
    fn ctrl_adds_shift_reaches_and_the_selection_drags_in_order() {
        let project = tempfile::tempdir().unwrap();
        for file in ["Clips/A.material", "Clips/B.material", "Clips/C.material", "Clips/D.material"] {
            touch(project.path(), file);
        }
        let (db, _) = AssetDb::scan_mounted(Mounts::new(project.path(), Vec::new())).unwrap();
        let mut contents = scan("Game", project.path(), &db);
        let folder = contents.folders.iter().position(|f| f.name == "Clips").unwrap();
        contents.listing = contents.list(folder);
        let at = |contents: &Contents, name: &str| {
            let path = format!("Clips/{name}.material");
            *contents.listing.iter().find(|&&e| contents.reference(e) == Some(path.clone())).expect("listed")
        };
        let (a, b, c, d) = (at(&contents, "A"), at(&contents, "B"), at(&contents, "C"), at(&contents, "D"));
        let chosen = |contents: &Contents| -> Vec<String> {
            let selected = contents.listing.iter().copied().filter(|&e| contents.is_selected(e));
            selected.filter_map(|e| contents.reference(e)).collect()
        };

        contents.extend_selection(c, false);
        assert_eq!(contents.selected, Some(c), "with nothing selected, the first is the one shown");
        contents.extend_selection(a, false);
        assert_eq!(chosen(&contents), ["Clips/A.material", "Clips/C.material"], "Ctrl adds, in the folder's order");
        contents.extend_selection(a, false);
        assert_eq!(chosen(&contents), ["Clips/C.material"], "and takes out again");
        contents.extend_selection(b, true);
        assert_eq!(chosen(&contents), ["Clips/B.material", "Clips/C.material"], "Shift reaches from the one shown");
        contents.extend_selection(d, true);
        assert_eq!(chosen(&contents), ["Clips/C.material", "Clips/D.material"]);
        assert_eq!(contents.selected, Some(c), "the Inspector still shows the first picked");
    }

    #[test]
    fn packages_show_in_a_section_of_their_own_and_a_cached_one_is_read_only() {
        let (project, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        touch(project.path(), "Scenes/Main.scene");
        let mine = project.path().join("Packages/my-tools");
        for file in ["package.toml", "Rocks/Rock.png", "Scripts/Rocks.cs"] {
            touch(&mine, file);
        }
        let orbit = cache.path().join("orbit-tools-1a2b");
        for file in ["package.toml", "Prefabs/Rig.prefab", "Scripts/Orbit.cs", "Docs/Orbit.md", "Samples/A/A.level"] {
            touch(&orbit, file);
        }
        let package = |name: &str, title: &str, root: &Path, access| PackageMount {
            name: name.into(),
            title: title.into(),
            root: root.to_path_buf(),
            access,
        };
        let mounts = Mounts::new(
            project.path(),
            vec![
                package("orbit-tools", "Orbit Tools", &orbit, Access::ReadOnly),
                package("my-tools", "My Tools", &mine, Access::Editable),
            ],
        );
        let (db, _) = AssetDb::scan_mounted(mounts).unwrap();
        let contents = scan("Game", project.path(), &db);

        let top = |folder: usize| -> Vec<&str> {
            contents.folders[folder].folders.iter().map(|&f| contents.folders[f].name.as_str()).collect()
        };
        assert_eq!(top(0), ["Scenes"], "a folder package in the project shows once, as a package");
        let section = contents.packages.expect("a Packages section");
        assert_eq!(top(section), ["My Tools", "Orbit Tools"], "by title");

        let orbit = contents.package_folders["orbit-tools"];
        assert_eq!(contents.folders[orbit].path, "Packages/orbit-tools");
        assert_eq!(top(orbit), ["Prefabs", "Scripts"], "not its pages or samples");
        let file = |path: &str| contents.files.iter().position(|f| f.path == path).map(Entry::File);
        let rig = file("Packages/orbit-tools/Prefabs/Rig.prefab").expect("its prefab");
        assert!(contents.is_fixed(rig), "a cached package's file stays as it is");
        assert!(file("Packages/orbit-tools/Scripts/Orbit.cs").is_some_and(|script| contents.is_fixed(script)));
        assert!(contents.is_fixed(Entry::Folder(orbit)) && contents.is_fixed(Entry::Folder(section)));

        let rock = file("Packages/my-tools/Rocks/Rock.png").expect("a folder package's picture");
        assert!(!contents.is_fixed(rock), "a folder package's files change");
        let mine = contents.package_folders["my-tools"];
        assert!(contents.is_fixed(Entry::Folder(mine)), "but the package itself is removed in the Package Manager");
        assert!(!contents.folders[mine].read_only, "and files can be made in it");
    }
}
