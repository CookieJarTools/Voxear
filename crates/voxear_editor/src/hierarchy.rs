//! The Hierarchy panel: each open scene under a header of its own, as in
//! Unity, with its Objs in the scene's order, as a tree by parent. A scene's
//! order is the order its file keeps its Objs, so it is saved as it is
//! shown. Each row has an icon for what the Obj is and how many Objs are in
//! it; an Obj with a behaviour that is an `IInstance` has a badge, and the
//! names of prefab instances are tinted. A filter narrows it to Objs whose
//! names match, as a flat list.
//!
//! The rows are listed afresh only when what they show may have changed:
//! an Obj made, deleted or given a component or losing one, a name, parent,
//! script or dimension written, the scenes or their order, the scripts'
//! types, the filter or the listed models' parts. The world's change ticks
//! tell what was written, so a frame where nothing was costs about the same
//! with thousands of Objs as with a few.
//!
//! Its + button makes new Objs, as Unity's GameObject menu does. A context
//! click on an Obj offers to duplicate or delete it, or make an Obj inside
//! it, and on a prefab instance's root to unpack it; on a scene's header or
//! the space below, to make one at the top. A double click on an Obj frames
//! it in the Scene view. A
//! scene opened alongside the open level is marked "Not in level", and its
//! header's menu offers to add it to the level; any scene's, while more than
//! one is open, to close it.
//! A `.dimension` file open alongside is marked "Dimension", and each
//! dimension made by code, as a dungeon opened from its gate, has a header
//! of its own marked "Not saved", its Objs under it.
//! Dragging an Obj onto the middle of another puts it inside; near another's
//! top or bottom edge, beside it, before or after; onto a scene's header, at
//! the top of that scene; and below the rest, at the top of its own scene.
//! The editor carries these out (see [`ObjAction`]).
//!
//! An Obj drawing a whole model has a button of its own on its row, apart
//! from its arrow, that lists the model's parts under it, greyed: they are
//! the model's, not Objs, so they cannot be dragged, and clicking one
//! selects the model. Its menu, and theirs, offer to unpack the model to
//! Objs, as its Inspector does.
//!
//! While the editor lets it ([`Hierarchy::take_drops`]), as it does while a
//! prefab or model is dragged from the Project, the rows take drops from
//! elsewhere too, landing in the same places, except that below the rest is
//! the top of the active scene ([`Hierarchy::dropped_from_elsewhere`]).

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    rc::Rc,
};

use voxear_assets::AssetGuid;
use voxear_ecs::{ComponentId, Entity, World};
use voxear_engine::{
    Content, EditBehaviours, Levels,
    audio::AudioSource,
    modules::Modules,
    prefab::{FromPrefab, PrefabInstance},
    script_types::{ScriptMenuItem, ScriptTypes},
};
use voxear_render::{Camera, Light, LodGroup, MeshRenderer, ModelRenderer};
use voxear_scene::{Destroying, InDimension, Inactive, InstanceMarker, Name, Parent};
use voxear_ui::{DragSource, DropPlace, MenuItem, NodeId, TreeItems, Ui};

use crate::objs::{Destination, NEW_OBJS};

/// Objs the editor made for itself, such as its Scene camera, which the
/// Hierarchy leaves out and level changes leave alone.
pub use voxear_scene::EditorOnly;

/// The interface whose behaviours an Obj's badge marks.
const INSTANCE: &str = "Voxear.IInstance";

/// A scene's header is an item of its own: its place among the open scenes,
/// counted from 1. An Obj's item is its entity, whose bits are never this
/// small, as a live entity's generation is never 0.
fn is_header(item: u64) -> bool {
    item < 1 << 32
}

/// A model's part is an item of its own too, with the top bit set, which a
/// live entity's never has: its Obj's index, then its node in the model.
const PART: u64 = 1 << 63;
const NODE_BITS: u64 = 20;

fn part_item(owner: Entity, node: u32) -> u64 {
    PART | (u64::from(owner.index()) << NODE_BITS) | u64::from(node)
}

fn node_of(item: u64) -> u32 {
    (item & ((1 << NODE_BITS) - 1)) as u32
}

fn is_part(item: u64) -> bool {
    item & PART != 0
}

/// What a row shows.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    name: String,
    icon: &'static str,
    header: bool,
    /// "Instance" for an Obj with an `IInstance` behaviour.
    badge: &'static str,
    /// A prefab instance's root, or an Obj inside one.
    prefab: Option<bool>,
    /// Whether it draws a whole model, so has a button to list its parts,
    /// and whether they are listed.
    model: Option<bool>,
    /// A part of a model, listed under its Obj.
    part: bool,
    /// Switched off, by its own tick or one above it, and shown dimmed.
    inactive: bool,
}

/// What the tree shows, rebuilt from the world when it changes.
#[derive(Default, PartialEq)]
struct Snapshot {
    roots: Vec<u64>,
    children: HashMap<u64, Vec<u64>>,
    rows: HashMap<u64, Row>,
    /// Each header's scene, and those of scenes opened alongside the level.
    scenes: HashMap<u64, AssetGuid>,
    alongside: HashSet<u64>,
    /// The open level's name, when a level is open.
    level: Option<String>,
    /// Each model part's Obj, by the part's item.
    owners: HashMap<u64, Entity>,
    /// The row each row is listed under, a header's or an Obj's.
    parents: HashMap<u64, u64>,
}

impl Snapshot {
    /// The header an Obj shows under, through its parents.
    fn header_of(&self, item: u64) -> Option<u64> {
        let mut at = item;
        for _ in 0..1024 {
            let parent = *self.parents.get(&at)?;
            if is_header(parent) {
                return Some(parent);
            }
            at = parent;
        }
        None
    }
}

/// How long a pinged row stays lit, in seconds.
const PING: f32 = 1.5;

/// What the tree shows, the row lit by a ping, if any, and each row's parts
/// button with the item it is bound to.
struct Items(Rc<RefCell<Snapshot>>, Rc<Cell<Option<u64>>>, Rc<RefCell<Vec<(NodeId, Option<u64>)>>>);

impl TreeItems for Items {
    fn children(&self, parent: Option<u64>) -> Vec<u64> {
        let snapshot = self.0.borrow();
        match parent {
            None => snapshot.roots.clone(),
            Some(parent) => snapshot.children.get(&parent).cloned().unwrap_or_default(),
        }
    }

    fn has_children(&self, item: u64) -> bool {
        self.0.borrow().children.get(&item).is_some_and(|c| !c.is_empty())
    }

    fn make(&mut self, ui: &mut Ui, row: NodeId) {
        let icon = ui.icon(row, "obj");
        ui.add_class(icon, "row-icon");
        let name = ui.add_label(row, "");
        ui.add_class(name, "row-name");
        let badge = ui.add_label(row, "");
        ui.add_class(badge, "row-badge");
        let count = ui.add_label(row, "");
        ui.add_class(count, "row-count");
        let parts = ui.icon_button(row, "box");
        ui.add_class(parts, "row-parts");
        ui.set_tooltip(parts, "Show the model's parts", None);
        self.2.borrow_mut().push((parts, None));
    }

    fn bind(&mut self, ui: &mut Ui, row: NodeId, item: u64) {
        let snapshot = self.0.borrow();
        let Some(shown) = snapshot.rows.get(&item) else { return };
        let parts = ui.children(row);
        ui.set_class(row, "scene-header", shown.header);
        ui.set_icon(parts[0], shown.icon);
        // Each kind of row's icon in a colour of its own (see `.kind-*` in Editor.vss).
        let kind = KIND_CLASSES.iter().find(|(icon, _)| *icon == shown.icon).map(|(_, class)| *class);
        for (_, class) in KIND_CLASSES {
            ui.set_class(parts[0], class, kind == Some(class));
        }
        ui.set_text(parts[1], &shown.name);
        for part in [parts[0], parts[1]] {
            ui.set_class(part, "prefab-root", shown.prefab == Some(true));
            ui.set_class(part, "prefab-member", shown.prefab == Some(false));
        }
        ui.set_text(parts[2], shown.badge);
        ui.set_visible(parts[2], !shown.badge.is_empty());
        let inside = snapshot.children.get(&item).map_or(0, Vec::len);
        let count = if inside > 0 && !shown.header { inside.to_string() } else { String::new() };
        ui.set_text(parts[3], &count);
        ui.set_class(row, "pinged", self.1.get() == Some(item));
        ui.set_class(row, "model-part", shown.part);
        ui.set_visible(parts[4], shown.model.is_some());
        ui.set_checked(parts[4], shown.model == Some(true));
        if let Some(button) = self.2.borrow_mut().iter_mut().find(|(button, _)| *button == parts[4]) {
            button.1 = Some(item);
        }
        ui.set_class(row, "inactive", shown.inactive);
    }
}

/// What the Hierarchy asks the editor to do to Objs and scenes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjAction {
    /// Make one of `NEW_OBJS`, inside an Obj, or at the top of a scene (the
    /// parent's, or the given one, or the active one).
    Create {
        kind: usize,
        parent: Option<Entity>,
        scene: Option<AssetGuid>,
    },
    /// Make the Objs of a prefab the scripts add to the menu, by its place
    /// among their `[CreateObject]`s, as `Create` makes one of `NEW_OBJS`.
    CreateFrom {
        entry: usize,
        parent: Option<Entity>,
        scene: Option<AssetGuid>,
    },
    Duplicate(Entity),
    Delete(Entity),
    /// Move an Obj, keeping where it is in the world.
    Move(Entity, Destination),
    /// Open the prefab an Obj is an instance of, or part of one, on its own.
    OpenPrefab(Entity),
    /// Make a prefab instance's Objs Objs of the scene, by its root.
    Unpack(Entity),
    /// Make an Obj drawing a whole model an Obj for each of its parts.
    UnpackModel(Entity),
    /// Show an Obj in the Scene view, as Frame Selected does.
    Frame(Entity),
    /// Run a script's menu item (`[ObjMenuItem]`) on an Obj, by the item's
    /// place among the scripts'.
    RunMenuItem {
        item: usize,
        obj: Entity,
    },
    /// Add a scene opened alongside the level to the level's file.
    AddToLevel(AssetGuid),
    /// Close an open scene, unloading its Objs.
    CloseScene(AssetGuid),
}

pub struct Hierarchy {
    tree: NodeId,
    filter: NodeId,
    add: NodeId,
    shown: Rc<RefCell<Snapshot>>,
    /// The row lit by a ping, and how many seconds it stays lit.
    pinged: Rc<Cell<Option<u64>>>,
    ping_left: f32,
    /// Headers opened once, so a scene starts open but can be closed.
    opened: HashSet<u64>,
    /// What each item of the menu open now does, and each of a submenu's.
    menu: Vec<Option<ObjAction>>,
    submenus: Vec<Vec<Option<ObjAction>>>,
    /// The scripts' menu items (`[ObjMenuItem]`).
    script_items: Vec<ScriptMenuItem>,
    /// Each row's parts button, with the item it shows now.
    part_buttons: Rc<RefCell<Vec<(NodeId, Option<u64>)>>>,
    /// The Objs whose models' parts are listed.
    showing_parts: HashSet<Entity>,
    /// The project's modules, whose Objs the menu offers.
    modules: Modules,
    /// The prefabs the scripts add to the menu (`[CreateObject]`), each by
    /// its place among the scripts' with its folder and name, in order.
    script_objects: Vec<(usize, String, String)>,
    /// What of the scripts' types the rows and the menu show, as a hash.
    types_seen: u64,
    /// The world's change tick when it was last looked at: what was written
    /// after it is new.
    checked: u32,
    /// What the rows were last listed from, besides what the world's change
    /// ticks tell, as a hash.
    inputs: u64,
    /// Whether the rows must be listed afresh whatever changed.
    stale: bool,
    /// How many times the rows were listed afresh.
    rebuilds: u64,
}

impl Hierarchy {
    pub fn new(ui: &mut Ui, tree: NodeId, filter: NodeId, add: NodeId) -> Self {
        let shown = Rc::new(RefCell::new(Snapshot::default()));
        let pinged = Rc::new(Cell::new(None));
        let part_buttons = Rc::new(RefCell::new(Vec::new()));
        ui.bind_tree(tree, Items(shown.clone(), pinged.clone(), part_buttons.clone()));
        ui.set_rows_draggable(tree, true);
        let (opened, menu, showing_parts) = (HashSet::new(), Vec::new(), HashSet::new());
        let modules = Modules::all();
        Self {
            tree,
            filter,
            add,
            shown,
            pinged,
            ping_left: 0.0,
            opened,
            menu,
            part_buttons,
            showing_parts,
            modules,
            script_objects: Vec::new(),
            submenus: Vec::new(),
            script_items: Vec::new(),
            types_seen: 0,
            checked: 0,
            inputs: 0,
            stale: true,
            rebuilds: 0,
        }
    }

    /// What the + button, a context click or a dropped row asks for.
    pub fn action(&mut self, ui: &mut Ui, world: &World) -> Option<ObjAction> {
        let toggled = self.part_buttons.borrow().iter().find_map(|&(button, item)| item.filter(|_| ui.clicked(button)));
        if let Some(item) = toggled {
            let owner = Entity::from_bits(item);
            if !self.showing_parts.remove(&owner) {
                self.showing_parts.insert(owner);
                ui.set_expanded(self.tree, item, true);
            }
            return None;
        }
        if let Some((item, onto)) = ui.dropped_item(self.tree) {
            return self.dropped(item, onto);
        }
        if let Some((index, sub)) = ui.menu_sub_choice(self.add).or_else(|| ui.menu_sub_choice(self.tree)) {
            return self.submenus.get(index).and_then(|items| items.get(sub)).copied().flatten();
        }
        if let Some(index) = ui.menu_choice(self.add).or_else(|| ui.menu_choice(self.tree)) {
            return self.menu.get(index).copied().flatten();
        }
        if ui.clicked(self.add) {
            let [x, y, _, height] = ui.rect(self.add);
            self.open_menu(ui, world, self.add, (x, y + height + 4.0), None);
        } else if let Some(item) = ui.item_at_pointer(self.tree).filter(|&item| !is_header(item))
            && ui.double_clicked(self.tree)
        {
            return self.obj_of(item).map(ObjAction::Frame);
        } else if ui.clicked(self.tree) && ui.item_at_pointer(self.tree).is_none() {
            // A click on the space below the rows selects nothing, as in Unity.
            self.clear(ui);
        } else if ui.context_clicked(self.tree) {
            let on = ui.item_at_pointer(self.tree);
            if on.is_none_or(is_header) {
                self.clear(ui);
            }
            let at = ui.pointer_position().unwrap_or_default();
            self.open_menu(ui, world, self.tree, at, on);
        }
        None
    }

    /// Where a row let go of takes its Obj. A scene's header is not moved.
    fn dropped(&self, item: u64, onto: Option<(u64, DropPlace)>) -> Option<ObjAction> {
        if is_header(item) || is_part(item) || onto.is_some_and(|(target, _)| is_part(target)) {
            return None;
        }
        let entity = Entity::from_bits(item);
        let shown = self.shown.borrow();
        let to = match onto {
            Some((target, place)) => destination(&shown, target, place)?,
            // Below the rows: at the top of its own scene.
            None => Destination::SceneEnd(*shown.scenes.get(&shown.header_of(item)?)?),
        };
        Some(ObjAction::Move(entity, to))
    }

    /// Lets the rows take what is dragged from elsewhere, or stops them.
    pub fn take_drops(&self, ui: &mut Ui, take: bool) {
        ui.accept_row_drops(self.tree, take);
    }

    /// Something dragged from elsewhere and let go of on the rows since the
    /// last frame, and where it lands: inside an Obj, beside one, at the top
    /// of a scene, or `None` for the top of the active scene.
    pub fn dropped_from_elsewhere(&self, ui: &Ui) -> Option<(DragSource, Option<Destination>)> {
        let (source, onto) = ui.dropped_on_item(self.tree)?;
        let to = onto.and_then(|(target, place)| destination(&self.shown.borrow(), target, place));
        Some((source, to))
    }

    /// The menu of what can be done to the Obj or scene `on`, or made at
    /// the top.
    fn open_menu(&mut self, ui: &mut Ui, world: &World, owner: NodeId, at: (f32, f32), on: Option<u64>) {
        let mut items = Vec::new();
        self.menu.clear();
        self.submenus.clear();
        let shown = self.shown.borrow();
        let row = on.and_then(|item| shown.rows.get(&item));
        let obj = on.filter(|_| row.is_some_and(|row| !row.header && !row.part)).map(Entity::from_bits);
        let scripts = obj.map(|obj| scripts_of(world, obj));
        let name = row.map(|row| row.name.clone()).unwrap_or_default();
        let in_prefab = row.is_some_and(|row| row.prefab.is_some());
        let instance_root = row.is_some_and(|row| row.prefab == Some(true));
        let (parent, scene) = match on {
            Some(item) if is_header(item) => (None, shown.scenes.get(&item).copied()),
            Some(item) => (shown.owners.get(&item).copied().or(Some(Entity::from_bits(item))), None),
            None => (None, None),
        };
        let model = parent.filter(|owner| shown.rows.get(&owner.to_bits()).is_some_and(|row| row.model.is_some()));
        let header = on.filter(|&item| is_header(item));
        let add_to_level = header.filter(|item| shown.alongside.contains(item)).and(shown.level.clone()).zip(scene);
        let closes = header.and(scene).filter(|_| shown.scenes.len() > 1);
        drop(shown);
        if let Some((level, scene)) = &add_to_level {
            items.push(MenuItem::new(&format!("Add to the {level} Level")));
            self.menu.push(Some(ObjAction::AddToLevel(*scene)));
        }
        if let Some(scene) = closes {
            items.push(MenuItem::new("Close Scene"));
            self.menu.push(Some(ObjAction::CloseScene(scene)));
        }
        if add_to_level.is_some() || closes.is_some() {
            items.push(MenuItem::separator());
            self.menu.push(None);
        }
        if let Some(entity) = parent.filter(|_| in_prefab) {
            items.push(MenuItem::new("Open Prefab"));
            self.menu.push(Some(ObjAction::OpenPrefab(entity)));
            if instance_root {
                items.push(MenuItem::new("Unpack Prefab"));
                self.menu.push(Some(ObjAction::Unpack(entity)));
            }
            items.push(MenuItem::separator());
            self.menu.push(None);
        }
        if let Some(entity) = model {
            items.push(MenuItem::new("Unpack to Objs"));
            self.menu.push(Some(ObjAction::UnpackModel(entity)));
            items.push(MenuItem::separator());
            self.menu.push(None);
        }
        if let Some(entity) = parent {
            let entries = [
                (MenuItem::new("Duplicate").shortcut("Ctrl+D"), Some(ObjAction::Duplicate(entity))),
                (MenuItem::new("Delete").shortcut("Delete"), Some(ObjAction::Delete(entity))),
                (MenuItem::separator(), None),
            ];
            for (item, action) in entries {
                items.push(item);
                self.menu.push(action);
            }
            if let Some(scripts) = &scripts {
                self.add_script_items(&mut items, entity, scripts);
            }
        }
        if on.is_some() {
            items.push(MenuItem::new(&format!("New in {name}")).enabled(false));
            self.menu.push(None);
        }
        // Those of no group first, then each group in a submenu, in the order they first come.
        let offered: Vec<(usize, &str, &str)> = (NEW_OBJS.iter().enumerate())
            .filter(|(_, (.., module))| module.is_none_or(|module| self.modules.has(module)))
            .map(|(kind, (group, label, ..))| (kind, *group, *label))
            .collect();
        for &(kind, _, label) in offered.iter().filter(|(_, group, _)| group.is_empty()) {
            items.push(MenuItem::new(label));
            self.menu.push(Some(ObjAction::Create { kind, parent, scene }));
        }
        let mut groups: Vec<&str> = Vec::new();
        for &(_, group, _) in &offered {
            if !group.is_empty() && !groups.contains(&group) {
                groups.push(group);
            }
        }
        for group in groups {
            let of: Vec<(usize, &str)> =
                offered.iter().filter(|(_, g, _)| *g == group).map(|&(kind, _, label)| (kind, label)).collect();
            self.submenus.resize(items.len(), Vec::new());
            items.push(MenuItem::submenu(group, of.iter().map(|(_, label)| MenuItem::new(label)).collect()));
            self.menu.push(None);
            self.submenus.push(of.iter().map(|&(kind, _)| Some(ObjAction::Create { kind, parent, scene })).collect());
        }
        // The scripts' prefabs after a line, each folder's under its name.
        let mut folder = None;
        for (entry, within, name) in &self.script_objects {
            if folder != Some(within) {
                items.push(MenuItem::separator());
                self.menu.push(None);
                if !within.is_empty() {
                    items.push(MenuItem::new(within).enabled(false));
                    self.menu.push(None);
                }
                folder = Some(within);
            }
            items.push(MenuItem::new(name));
            self.menu.push(Some(ObjAction::CreateFrom { entry: *entry, parent, scene }));
        }
        // A submenu's items are found by its place in the menu, so every item has a list, if only an empty one.
        self.submenus.resize(items.len(), Vec::new());
        ui.open_menu(owner, at, &items);
    }

    /// Adds the scripts' items for `obj` to a menu, which has `scripts`:
    /// those for one of them or for every Obj, each in its submenu, after
    /// a line.
    fn add_script_items(&mut self, items: &mut Vec<MenuItem>, obj: Entity, scripts: &[String]) {
        let applies = |item: &ScriptMenuItem| item.for_script.as_ref().is_none_or(|script| scripts.contains(script));
        let mut grouped: Vec<(Option<&str>, Vec<(usize, &str)>)> = Vec::new();
        for (at, item) in self.script_items.iter().enumerate().filter(|(_, item)| applies(item)) {
            let (submenu, name) = item.place();
            match grouped.iter_mut().find(|(named, _)| submenu.is_some() && *named == submenu) {
                Some((_, of)) => of.push((at, name)),
                None => grouped.push((submenu, vec![(at, name)])),
            }
        }
        if grouped.is_empty() {
            return;
        }
        let run = |&(item, _): &(usize, &str)| Some(ObjAction::RunMenuItem { item, obj });
        for (submenu, of) in &grouped {
            self.submenus.resize(items.len(), Vec::new());
            match submenu {
                Some(submenu) => {
                    items.push(MenuItem::submenu(submenu, of.iter().map(|(_, name)| MenuItem::new(name)).collect()));
                    self.menu.push(None);
                    self.submenus.push(of.iter().map(run).collect());
                }
                None => {
                    items.push(MenuItem::new(of[0].1));
                    self.menu.push(run(&of[0]));
                }
            }
        }
        items.push(MenuItem::separator());
        self.menu.push(None);
    }

    /// Shows the world as it is now, if anything changed. `types` say which
    /// scripts are `IInstance`s while their behaviours are not running.
    /// Starts a new change tick in `world`, so what is written after this
    /// look is told from what was written before it.
    pub fn update(
        &mut self,
        ui: &mut Ui,
        world: &mut World,
        (levels, content): (&Levels, &Content),
        types: &ScriptTypes,
    ) {
        self.modules = world.resource::<Modules>().copied().unwrap_or_else(Modules::all);
        self.take_types(types);
        let filter = ui.text(self.filter).to_lowercase();
        self.showing_parts.retain(|&owner| world.has::<ModelRenderer>(owner));
        let written = written_since(world, self.checked, !self.showing_parts.is_empty());
        self.checked = world.change_tick();
        world.advance_tick();
        let inputs = inputs(world, (levels, content), &filter, &self.showing_parts, self.types_seen);
        if !written && !self.stale && inputs == self.inputs {
            return;
        }
        (self.stale, self.inputs) = (false, inputs);
        self.rebuilds += 1;
        let snapshot = snapshot(world, (levels, content), types, (&filter, &self.showing_parts));
        if *self.shown.borrow() == snapshot {
            return;
        }
        let headers: Vec<u64> = snapshot.roots.iter().copied().filter(|&item| is_header(item)).collect();
        *self.shown.borrow_mut() = snapshot;
        for header in headers {
            if self.opened.insert(header) {
                ui.set_expanded(self.tree, header, true);
            }
        }
        ui.refresh_list(self.tree);
    }

    /// Lists the rows afresh at the next [`update`](Self::update), whatever
    /// changed.
    pub fn refresh(&mut self) {
        self.stale = true;
    }

    /// How many times the rows were listed afresh, which a frame where
    /// nothing they show changed does not do.
    pub fn rebuilds(&self) -> u64 {
        self.rebuilds
    }

    /// Takes the scripts' menu items and the prefabs they add to the menu,
    /// when they changed, and notes which types are `IInstance`s.
    fn take_types(&mut self, types: &ScriptTypes) {
        let mut hasher = DefaultHasher::new();
        types.create_objects.iter().for_each(|made| made.place().hash(&mut hasher));
        let instances = types.behaviours.iter().filter(|behaviour| behaviour.is_a(INSTANCE));
        instances.for_each(|behaviour| behaviour.name.hash(&mut hasher));
        let seen = hasher.finish();
        if self.script_items != types.menu_items.objs {
            self.script_items = types.menu_items.objs.clone();
        }
        if seen == self.types_seen && self.script_objects.len() == types.create_objects.len() {
            return;
        }
        self.types_seen = seen;
        let mut objects: Vec<(usize, String, String)> = (types.create_objects.iter().enumerate())
            .map(|(entry, made)| (entry, made.place().0.to_string(), made.place().1.to_string()))
            .collect();
        objects.sort_by(|a, b| (&a.1, &a.2).cmp(&(&b.1, &b.2)));
        self.script_objects = objects;
    }

    /// The Obj being dragged, when it is a row of this tree, as the
    /// Inspector's reference fields take it.
    pub fn dragged(&self, source: &DragSource) -> Option<Entity> {
        match *source {
            DragSource::Row { list, item: Some(item), .. } if list == self.tree => {
                (!is_header(item) && !is_part(item)).then(|| Entity::from_bits(item))
            }
            _ => None,
        }
    }

    /// Selects nothing, as clicking empty space in the Scene view does.
    pub fn clear(&mut self, ui: &mut Ui) {
        ui.set_selection(self.tree, &[]);
    }

    /// The selected Obj, when the selection changed since the last frame.
    /// A scene's header selects no Obj.
    pub fn selection_changed(&self, ui: &Ui) -> Option<Option<Entity>> {
        if !ui.selection_changed(self.tree) {
            return None;
        }
        let item = ui.selected_items(self.tree).first().copied().filter(|&item| !is_header(item));
        Some(item.and_then(|item| self.obj_of(item)))
    }

    /// Every Obj selected, in the tree's order; a scene's header is none,
    /// and a model's part its model's Obj.
    pub fn selected_objs(&self, ui: &Ui) -> Vec<Entity> {
        let mut objs: Vec<Entity> = Vec::new();
        for obj in ui.selected_items(self.tree).into_iter().filter_map(|item| self.obj_of(item)) {
            if !objs.contains(&obj) {
                objs.push(obj);
            }
        }
        objs
    }

    /// The model's part selected, by its Obj and node, when a part is what
    /// is selected.
    pub fn selected_part(&self, ui: &Ui) -> Option<(Entity, u32)> {
        let item = ui.selected_items(self.tree).first().copied().filter(|&item| is_part(item))?;
        Some((self.shown.borrow().owners.get(&item).copied()?, node_of(item)))
    }

    /// Selects a model's part, by its Obj and node, when its row is listed,
    /// and otherwise its Obj.
    pub fn select_part(&mut self, ui: &mut Ui, world: &World, (owner, node): (Entity, u32)) {
        self.open_to(ui, world, owner);
        ui.set_expanded(self.tree, owner.to_bits(), true);
        if !ui.select_item(self.tree, part_item(owner, node)) {
            ui.select_item(self.tree, owner.to_bits());
        }
    }

    /// The Obj an item is: none for a scene's header, and its model's Obj
    /// for a model's part.
    fn obj_of(&self, item: u64) -> Option<Entity> {
        match (is_header(item), is_part(item)) {
            (true, _) => None,
            (_, true) => self.shown.borrow().owners.get(&item).copied(),
            _ => Some(Entity::from_bits(item)),
        }
    }

    /// Selects these Objs, opening their scenes and the Objs they are in.
    pub fn select_many(&mut self, ui: &mut Ui, world: &World, entities: &[Entity]) {
        for &entity in entities {
            self.open_to(ui, world, entity);
        }
        let items: Vec<u64> = entities.iter().map(|entity| entity.to_bits()).collect();
        ui.select_items(self.tree, &items);
    }

    /// Selects the Obj, opening its scene and the Objs it is in.
    pub fn select(&mut self, ui: &mut Ui, world: &World, entity: Entity) {
        self.open_to(ui, world, entity);
        ui.select_item(self.tree, entity.to_bits());
    }

    /// Shows the Obj without selecting it, as a log line about it asks, like
    /// Unity's ping: its scene and the Objs it is in open, the tree scrolls
    /// to it, and its row is lit for a moment.
    pub fn ping(&mut self, ui: &mut Ui, world: &World, entity: Entity) {
        self.open_to(ui, world, entity);
        ui.scroll_to_item(self.tree, entity.to_bits());
        self.pinged.set(Some(entity.to_bits()));
        self.ping_left = PING;
        ui.refresh_list(self.tree);
    }

    /// Counts a ping down by a frame's `delta` seconds, and puts its light
    /// out once it is over.
    pub fn fade_ping(&mut self, ui: &mut Ui, delta: f32) {
        if self.ping_left <= 0.0 {
            return;
        }
        self.ping_left -= delta;
        if self.ping_left <= 0.0 {
            self.pinged.set(None);
            ui.refresh_list(self.tree);
        }
    }

    /// Opens the Obj's scene and the Objs it is in.
    fn open_to(&mut self, ui: &mut Ui, world: &World, entity: Entity) {
        let mut parent = world.get::<Parent>(entity).map(|p| p.0);
        while let Some(at) = parent {
            ui.set_expanded(self.tree, at.to_bits(), true);
            parent = world.get::<Parent>(at).map(|p| p.0);
        }
        if let Some(header) = self.shown.borrow().header_of(entity.to_bits()) {
            ui.set_expanded(self.tree, header, true);
        }
    }
}

/// Where something let go of on a row lands: on a scene's header, at the
/// top of that scene; otherwise inside the row's Obj, or beside it.
fn destination(shown: &Snapshot, target: u64, place: DropPlace) -> Option<Destination> {
    if is_header(target) {
        return shown.scenes.get(&target).map(|scene| Destination::SceneEnd(*scene));
    }
    if is_part(target) {
        return None;
    }
    let entity = Entity::from_bits(target);
    Some(match place {
        DropPlace::Onto => Destination::Into(entity),
        DropPlace::Before => Destination::Before(entity),
        DropPlace::After => Destination::After(entity),
    })
}

/// The icons whose rows colour them, and the class that does.
const KIND_CLASSES: [(&str, &str); 10] = [
    ("scene", "kind-scene"),
    ("globe", "kind-scene"),
    ("map-dungeon", "kind-scene"),
    ("obj", "kind-obj"),
    ("camera", "kind-camera"),
    ("light", "kind-light"),
    ("cube", "kind-mesh"),
    ("box", "kind-mesh"),
    ("audio", "kind-audio"),
    ("lod", "kind-lod"),
];

/// The icon for an Obj with a camera, a light, a mesh, a whole model, an
/// Audio Source or a LOD Group, the first it has in that order, or else the
/// plain Obj's.
pub fn icon(world: &World, entity: Entity) -> &'static str {
    if world.has::<Camera>(entity) {
        "camera"
    } else if world.has::<Light>(entity) {
        "light"
    } else if world.has::<MeshRenderer>(entity) {
        "cube"
    } else if world.has::<ModelRenderer>(entity) {
        "box"
    } else if world.has::<AudioSource>(entity) {
        "audio"
    } else if world.has::<LodGroup>(entity) {
        "lod"
    } else {
        "obj"
    }
}

/// The scenes and their Objs as a tree, or with a filter, the Objs whose
/// names contain it as a flat list, in the scenes' order either way.
fn snapshot(
    world: &World,
    (levels, content): (&Levels, &Content),
    types: &ScriptTypes,
    (filter, showing_parts): (&str, &HashSet<Entity>),
) -> Snapshot {
    let mut snapshot = Snapshot::default();
    let scenes = levels.scene_order();
    // Each Obj's place: its scene, then its place there. Objs no scene keeps
    // show at the end of the active scene, where a save would put them.
    let active = levels.active_scene_guid().and_then(|guid| scenes.iter().position(|(g, ..)| *g == guid)).unwrap_or(0);
    let mut places: HashMap<Entity, (usize, usize)> = HashMap::new();
    for (scene, (_, _, entities)) in scenes.iter().enumerate() {
        places.extend(entities.iter().enumerate().map(|(at, entity)| (*entity, (scene, at))));
    }
    // A dimension made by code, as a dungeon's, is in no scene: its Objs show under a header of its own, after the
    // scenes'.
    let made: Vec<voxear_engine::dimensions::DimensionId> = world
        .resource::<voxear_engine::dimensions::Dimensions>()
        .map(|dimensions| dimensions.made().map(|made| made.id).collect())
        .unwrap_or_default();
    let made: Vec<_> = made.into_iter().filter(|id| levels.dimension_scene(*id).is_none()).collect();
    let dimensioned = voxear_scene::Dimensioned::of(world);
    let objs = world.query_ref::<(Entity, &Name, Option<&Parent>)>().without::<EditorOnly>().without::<Destroying>();
    let switched = voxear_scene::Switched::of(world);
    let mut all: Vec<(Entity, Option<Entity>, Place)> = Vec::new();
    for (entity, name, parent) in objs {
        if !filter.is_empty() && !name.0.to_lowercase().contains(filter) {
            continue;
        }
        let prefab = prefab(world, entity);
        // A prefab instance shows Unity's prefab cube, tinted.
        let icon = if prefab == Some(true) { "cube" } else { icon(world, entity) };
        let badge = if is_instance(world, types, entity) { "Instance" } else { "" };
        let model = world.has::<ModelRenderer>(entity).then(|| showing_parts.contains(&entity));
        let inactive = !switched.is_active(entity);
        let row = Row { name: name.0.clone(), icon, header: false, badge, prefab, model, part: false, inactive };
        snapshot.rows.insert(entity.to_bits(), row);
        let own = || {
            let at = made.iter().position(|id| *id == dimensioned.of_obj(entity))?;
            Some((scenes.len() + at, usize::MAX))
        };
        let (scene, at) = places.get(&entity).copied().or_else(own).unwrap_or((active, usize::MAX));
        all.push((entity, parent.map(|p| p.0), (scene, at, entity.index())));
    }
    all.sort_by_key(|(.., place)| *place);
    if !filter.is_empty() {
        snapshot.roots = all.iter().map(|(entity, ..)| entity.to_bits()).collect();
        return snapshot;
    }
    // A level's path ends in .level; a scene or prefab may be open on its own instead.
    snapshot.level = levels.current().filter(|path| path.ends_with(".level")).map(|path| stem(path).to_string());
    for (index, (guid, path, _)) in scenes.iter().enumerate() {
        let header = index as u64 + 1;
        // A dimension's file is in no level: it is made as something leads into it.
        let dimension = levels.dimension_of_scene(*guid).is_some_and(|id| !id.is_level());
        let alongside = snapshot.level.is_some() && levels.opened_alongside(*guid) && !dimension;
        let badge = match (dimension, alongside) {
            (true, _) => "Dimension",
            (false, true) => "Not in level",
            (false, false) => "",
        };
        snapshot
            .rows
            .insert(header, Row {
                name: stem(path).to_string(),
                icon: if dimension { "globe" } else { "scene" },
                header: true,
                badge,
                prefab: None,
                model: None,
                part: false,
                inactive: false,
            });
        snapshot.scenes.insert(header, *guid);
        if alongside {
            snapshot.alongside.insert(header);
        }
        snapshot.roots.push(header);
        snapshot.children.insert(header, Vec::new());
    }
    for (at, id) in made.iter().enumerate() {
        let header = (scenes.len() + at) as u64 + 1;
        let made = world.resource::<voxear_engine::dimensions::Dimensions>().and_then(|made| made.get(*id));
        let dungeon = made.is_some_and(|made| {
            made.asset.is_none() && made.settings.kind == voxear_engine::dimensions::DimensionKind::Dungeon
        });
        snapshot.rows.insert(header, Row {
            name: voxear_engine::dimensions::name_of(world, content, *id),
            icon: if dungeon { "map-dungeon" } else { "globe" },
            header: true,
            badge: "Not saved",
            prefab: None,
            model: None,
            part: false,
            inactive: false,
        });
        snapshot.roots.push(header);
        snapshot.children.insert(header, Vec::new());
    }
    for (entity, parent, (scene, ..)) in all {
        let under = match parent.filter(|p| snapshot.rows.contains_key(&p.to_bits())) {
            Some(parent) => parent.to_bits(),
            None if scenes.is_empty() => {
                snapshot.roots.push(entity.to_bits());
                continue;
            }
            None => scene as u64 + 1,
        };
        snapshot.children.entry(under).or_default().push(entity.to_bits());
        snapshot.parents.insert(entity.to_bits(), under);
    }
    // A listed model's parts, after its own Objs.
    let listed: Vec<Entity> =
        showing_parts.iter().copied().filter(|owner| snapshot.rows.contains_key(&owner.to_bits())).collect();
    for owner in listed {
        let Some(model) = world.get::<ModelRenderer>(owner) else { continue };
        let names = part_names(content, model);
        for part in model.parts.iter() {
            let item = part_item(owner, part.node);
            let name = names.get(part.node as usize).filter(|name| !name.is_empty()).cloned();
            let name = name.unwrap_or_else(|| format!("Part {}", part.node + 1));
            let inactive = !switched.is_active(owner);
            let row =
                Row { name, icon: "box", header: false, badge: "", prefab: None, model: None, part: true, inactive };
            snapshot.rows.insert(item, row);
            snapshot.owners.insert(item, owner);
            snapshot.children.entry(owner.to_bits()).or_default().push(item);
            snapshot.parents.insert(item, owner.to_bits());
        }
    }
    snapshot
}

/// Whether a name, parent, script or dimension of an Obj was written after
/// the change tick `since`, or with `models`, an Obj's model. The ticks are
/// kept per chunk, so this looks at chunks, not Objs.
fn written_since(world: &World, since: u32, models: bool) -> bool {
    let components = world.components();
    let mut watched: Vec<ComponentId> = [
        components.id_of::<Name>(),
        components.id_of::<Parent>(),
        components.id_of::<EditBehaviours>(),
        components.id_of::<InDimension>(),
    ]
    .into_iter()
    .flatten()
    .collect();
    if models {
        watched.extend(components.id_of::<ModelRenderer>());
    }
    world.archetypes().iter().any(|archetype| {
        let ids: Vec<ComponentId> = watched.iter().copied().filter(|&id| archetype.has(id)).collect();
        !ids.is_empty()
            && (0..archetype.chunk_count())
                .any(|chunk| ids.iter().any(|&id| archetype.chunk_version(chunk, id).is_some_and(|v| v > since)))
    })
}

/// A hash of what the rows show besides what [`written_since`] tells: how
/// many Objs each kind of Obj has, which changes as one is made, deleted, or
/// given a component or loses one; the open scenes, their Objs in order and
/// the level; the dimensions made by code; the filter, the listed models'
/// parts and the scripts' types.
fn inputs(
    world: &World,
    (levels, content): (&Levels, &Content),
    filter: &str,
    showing_parts: &HashSet<Entity>,
    types: u64,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    (world.id(), filter, types).hash(&mut hasher);
    let components = world.components();
    let kinds = [
        components.id_of::<Name>(),
        components.id_of::<Parent>(),
        components.id_of::<Inactive>(),
        components.id_of::<InDimension>(),
    ];
    for (at, archetype) in world.archetypes().iter().enumerate() {
        if kinds.iter().flatten().any(|&id| archetype.has(id)) {
            (at, archetype.len()).hash(&mut hasher);
        }
    }
    (levels.current(), levels.active_scene_guid()).hash(&mut hasher);
    for (guid, path, objs) in levels.scene_order() {
        // Thousands of Objs, so folded by hand rather than hashed one by one.
        let order = objs.iter().fold(0u64, |order, obj| (order ^ obj.to_bits()).wrapping_mul(0x100_0000_01b3));
        (guid, path, order, objs.len(), levels.opened_alongside(guid)).hash(&mut hasher);
        levels.dimension_of_scene(guid).hash(&mut hasher);
    }
    if let Some(dimensions) = world.resource::<voxear_engine::dimensions::Dimensions>() {
        for made in dimensions.made() {
            let dungeon = made.settings.kind == voxear_engine::dimensions::DimensionKind::Dungeon;
            (made.id, made.asset.is_none(), dungeon, levels.dimension_scene(made.id)).hash(&mut hasher);
            voxear_engine::dimensions::name_of(world, content, made.id).hash(&mut hasher);
        }
    }
    let mut listed: Vec<u64> = showing_parts.iter().map(|owner| owner.to_bits()).collect();
    listed.sort_unstable();
    for owner in listed {
        listed_parts(world, content, Entity::from_bits(owner)).hash(&mut hasher);
    }
    hasher.finish()
}

/// A listed model's Obj and the names of its parts, as far as they are
/// loaded.
fn listed_parts(world: &World, content: &Content, owner: Entity) -> (u64, Vec<String>, usize) {
    let model = world.get::<ModelRenderer>(owner);
    let names = model.map(|model| part_names(content, model)).unwrap_or_default();
    (owner.to_bits(), names, model.map_or(0, |model| model.parts.len()))
}

/// The names a model gives its nodes, in order; none when it is not
/// loaded. A name many nodes share, as a model whose every node is `mesh`,
/// is told apart by each node's material's name.
pub(crate) fn part_names(content: &Content, model: &ModelRenderer) -> Vec<String> {
    let guid = model.parts.first().and_then(|part| content.mesh_ref(part.mesh)).and_then(|mesh| mesh.guid());
    let Some(guid) = guid else { return Vec::new() };
    let nodes = content.loaded_model(guid).unwrap_or_default();
    let materials = content.loaded_model_materials(guid).unwrap_or_default();
    let shared = |name: &str| nodes.iter().filter(|node| node.name == name).count() > 1;
    nodes
        .iter()
        .map(|node| {
            let material = node.material_part.as_ref().and_then(|part| materials.iter().find(|(p, _)| p == part));
            match material.map(|(_, name)| name.as_str()).filter(|name| !name.is_empty()) {
                Some(material) if node.name.is_empty() => material.to_string(),
                Some(material) if shared(&node.name) => format!("{} · {material}", node.name),
                _ => node.name.clone(),
            }
        })
        .collect()
}

/// A file's name without its folder or extension.
fn stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// Where an Obj shows: its scene's place among the open scenes, its place in
/// that scene, and its entity's index for Objs no scene keeps.
type Place = (usize, usize, u32);

/// Whether an Obj has a behaviour that is an `IInstance`: marked so while
/// it runs, or in edit mode, of a type the scripts' description says is one.
fn is_instance(world: &World, types: &ScriptTypes, entity: Entity) -> bool {
    if world.has::<InstanceMarker>(entity) {
        return true;
    }
    let Some(kept) = world.get::<EditBehaviours>(entity) else { return false };
    kept.0.iter().any(|spec| types.behaviour(&spec.type_name).is_some_and(|b| b.is_a(INSTANCE)))
}

/// `Some(true)` for a prefab instance's root, `Some(false)` for an Obj
/// inside one.
fn prefab(world: &World, entity: Entity) -> Option<bool> {
    if world.has::<PrefabInstance>(entity) {
        return Some(true);
    }
    world.has::<FromPrefab>(entity).then_some(false)
}

/// The full names of an Obj's scripts: those kept while editing, and those
/// running while the game plays.
pub(crate) fn scripts_of(world: &World, entity: Entity) -> Vec<String> {
    let kept = world.get::<EditBehaviours>(entity).into_iter().flat_map(|kept| kept.0.iter());
    let kept = kept.map(|spec| spec.type_name.clone());
    let running = world.get::<voxear_scene::Behaviours>(entity).into_iter().flat_map(|b| b.type_names().map(String::from));
    let mut names: Vec<String> = kept.chain(running).collect();
    names.dedup();
    names
}

#[cfg(test)]
mod tests {
    use voxear_core::math::Vec3;

    use super::*;

    #[test]
    fn an_obj_shows_the_icon_of_what_it_has() {
        let mut world = World::new();
        let plain = world.spawn((Name("Obj".into()),));
        let sound = world.spawn((Name("Waterfall".into()), AudioSource::default()));
        let lamp = world.spawn((Name("Lamp".into()), AudioSource::default(), Light::point(Vec3::ONE, 1.0, 5.0)));
        assert_eq!(icon(&world, plain), "obj");
        assert_eq!(icon(&world, sound), "audio", "an Obj with only an Audio Source");
        assert_eq!(icon(&world, lamp), "light", "a light comes before a sound");
    }
}
