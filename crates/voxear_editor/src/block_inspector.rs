//! A Block in the Inspector, laid out as a material's is. Its **Look**: its
//! colour, the material every face is drawn with and those its top and
//! bottom have of their own, the block it shows as while covered, its shape
//! (a cube, a cube with tufts of leaves, or a vine), and which liquid it is (a liquid is drawn in its colour
//! alone, so its materials and its shape go). **Breaking**: how long it takes
//! by hand, the kind of tool that breaks it fast, and the tier of that tool
//! that gets its drops, and for a log, how many hits cut it through and
//! whether that fells the tree it holds up. A sapling has the **Plant** it
//! grows into. Its **Ground Cover**, the plants growing on its top, each a
//! model, how many to a block, how large and how far off they show. Its
//! **Drops**, each an item, how many and how often. Its **Sounds**, and the **Data** asset a game gives it. A block of
//! parts has its **Use** (whether a player uses it, how long a button stays
//! on, how far a hanging block swings), its **Motion**'s keys, and a block
//! of its own boxes its **Boxes**. Each
//! change is saved as it is made, and every world of blocks listing the
//! block takes it up at once (see `editor::blocks`).

use voxear_terrain::blocks::{
    block::{
        BlockDef, BlockDrop, BlockHeat, BlockNavArea, BlockShape, BlockTint, BoxHinge, GroundCover, Liquid,
        MAX_HEAT_REACH, MOST_BLOCK_LIGHT, MOST_COVER,
    },
    shape::{BlockFacing, BlockMotion, BoxDef, MOST_BOXES, MOST_KEYS, MOST_SWING, MotionEase, MotionKey, UseKind},
    signals::Signal,
};
use voxear_ui::{DragSource, NodeId, PickedColor, Style, Ui};

use crate::{
    asset_inspector::{Slot, part, show_slot, slot},
    collection::{self, Collection},
    inspector::{color_row, number, prop},
};

/// What was done to a block's fields this frame.
pub enum BlockChange {
    /// A value typed: saved as it is shown.
    Typed,
    /// What it shows changed: saved, and shown again.
    Shape,
    /// The arrow of a field naming an asset, to open the picker under.
    Browse(BlockRef, NodeId),
    /// Something dragged onto such a field.
    Drop(BlockRef, DragSource),
    /// A click on a field naming an asset: show it in the Project panel.
    Ping(String),
    /// Make Item: an item that places the block, made and dropped by it.
    MakeItem,
}

/// One of a block's fields naming an asset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockRef {
    Material,
    Top,
    Bottom,
    /// The kind of tool that breaks it fast.
    Tool,
    /// The item of the drop at this place in its list.
    Drop(usize),
    BreakSound,
    PlaceSound,
    StepSound,
    Data,
    /// The plant a sapling grows into.
    Grows,
    /// The block it shows as while a block covers its top.
    Covered,
    /// The plant of the ground cover at this place in its list.
    Cover(usize),
    /// The model it is drawn as in place of its faces.
    Model,
    /// The clip of its model played while it is open or on.
    OpenClip,
}

impl BlockRef {
    const FACES: [(BlockRef, &'static str); 3] =
        [(BlockRef::Material, "Material"), (BlockRef::Top, "Top"), (BlockRef::Bottom, "Bottom")];
    const SOUNDS: [(BlockRef, &'static str); 3] =
        [(BlockRef::BreakSound, "Break"), (BlockRef::PlaceSound, "Place"), (BlockRef::StepSound, "Step")];

    /// The reference the field holds in `block`.
    fn of(self, block: &BlockDef) -> Option<&str> {
        match self {
            BlockRef::Material => block.material.as_deref(),
            BlockRef::Top => block.top.as_deref(),
            BlockRef::Bottom => block.bottom.as_deref(),
            BlockRef::Tool => block.tool.as_deref(),
            BlockRef::Drop(at) => block.drops.get(at)?.item.as_deref(),
            BlockRef::BreakSound => block.sounds.broken.as_deref(),
            BlockRef::PlaceSound => block.sounds.placed.as_deref(),
            BlockRef::StepSound => block.sounds.step.as_deref(),
            BlockRef::Data => block.data.as_deref(),
            BlockRef::Grows => block.grows.as_deref(),
            BlockRef::Covered => block.covered.as_deref(),
            BlockRef::Cover(at) => Some(block.ground_cover.get(at)?.plant.as_str()).filter(|plant| !plant.is_empty()),
            BlockRef::Model => block.model.as_deref(),
            BlockRef::OpenClip => block.open_clip.as_deref(),
        }
    }

    /// Puts `reference` in the field of `block`.
    pub fn set(self, block: &mut BlockDef, reference: Option<String>) {
        match self {
            BlockRef::Material => block.material = reference,
            BlockRef::Top => block.top = reference,
            BlockRef::Bottom => block.bottom = reference,
            BlockRef::Tool => block.tool = reference,
            BlockRef::Drop(at) => {
                if let Some(drop) = block.drops.get_mut(at) {
                    drop.item = reference;
                }
            }
            BlockRef::BreakSound => block.sounds.broken = reference,
            BlockRef::PlaceSound => block.sounds.placed = reference,
            BlockRef::StepSound => block.sounds.step = reference,
            BlockRef::Data => block.data = reference,
            BlockRef::Grows => block.grows = reference,
            BlockRef::Covered => block.covered = reference,
            BlockRef::Model => block.model = reference,
            BlockRef::OpenClip => block.open_clip = reference,
            BlockRef::Cover(at) => {
                if let Some(cover) = block.ground_cover.get_mut(at) {
                    cover.plant = reference.unwrap_or_default();
                }
            }
        }
    }

    /// What the field says it holds when it holds nothing, and its icon.
    fn kind(self) -> (&'static str, &'static str) {
        match self {
            BlockRef::Material | BlockRef::Top | BlockRef::Bottom => ("Material", "material"),
            BlockRef::Tool => ("Tool Kind", "file"),
            BlockRef::Drop(_) => ("Item", "file"),
            BlockRef::BreakSound | BlockRef::PlaceSound | BlockRef::StepSound => ("Sound", "audio"),
            BlockRef::Data => ("Data Asset", "file"),
            BlockRef::Grows => ("Plant", "sprout"),
            BlockRef::Covered => ("Block", "block"),
            BlockRef::Cover(_) => ("Model", "sprout"),
            BlockRef::Model => ("Model", "cube"),
            BlockRef::OpenClip => ("Clip", "play"),
        }
    }
}

const LIQUIDS: [(Liquid, &str); 2] = [(Liquid::None, "None"), (Liquid::Water, "Water")];

/// One drop's row: the fields of how many, from and to, and how often.
struct DropRow {
    count: [NodeId; 2],
    chance: NodeId,
    remove: Option<NodeId>,
}

/// One kind of ground cover's row: how many to a block, its smallest and
/// largest size, and how far off it shows.
struct CoverRow {
    density: NodeId,
    sizes: [NodeId; 2],
    distance: NodeId,
    remove: Option<NodeId>,
}

/// A key's row of a block's motion: when, how far turned and moved, and
/// how the way on goes.
struct KeyRow {
    time: NodeId,
    turn: NodeId,
    shift: NodeId,
    ease: NodeId,
    remove: Option<NodeId>,
}

/// A box's row of a block of its own boxes: from and to, in sixteenths, and
/// whether it moves.
struct BoxRow {
    from: [NodeId; 3],
    to: [NodeId; 3],
    moves: NodeId,
    remove: Option<NodeId>,
}

/// A block of parts' fields: whether it is used, a button's time, a hanging
/// block's swing and whether one of its own boxes hangs; its motion's keys;
/// and its own boxes, with what their moving ones turn about.
#[derive(Default)]
struct PartFields {
    usable: Option<NodeId>,
    signal: Option<NodeId>,
    press: Option<NodeId>,
    swing: Option<NodeId>,
    hangs: Option<NodeId>,
    keys: Option<Collection>,
    key_rows: Vec<KeyRow>,
    boxes: Option<Collection>,
    box_rows: Vec<BoxRow>,
    pivot: Option<[NodeId; 3]>,
    axis: Option<NodeId>,
}

/// A row of three numbers side by side, as a vector's.
fn three(ui: &mut Ui, rows: NodeId, label: &str, values: [f32; 3]) -> [NodeId; 3] {
    let row = prop(ui, rows, label);
    let trio = ui.panel(row, Style::row());
    ui.add_class(trio, "vector");
    values.map(|value| {
        let shown = ui.text_field(trio, &number(value));
        ui.add_class(shown, "value-input");
        ui.add_class(shown, "number-input");
        shown
    })
}

/// A block's fields, and the block as they show it.
pub struct BlockFields {
    pub block: BlockDef,
    color: [NodeId; 3],
    swatch: NodeId,
    liquid: NodeId,
    hardness: NodeId,
    unbreakable: NodeId,
    /// Whether it sways in the wind; none for a liquid.
    sways: Option<NodeId>,
    tint: Option<NodeId>,
    /// What ground it makes for navigation, and whether it is climbed.
    nav_area: NodeId,
    climbable: NodeId,
    holds: NodeId,
    /// Whether its faces' small cubes sink as deep as it says, in place of
    /// the world's Relief, and how deep; none for a liquid.
    own_relief: Option<NodeId>,
    relief: Option<NodeId>,
    /// How far up the order of blocks that meet it lies; none for a liquid.
    overlap: Option<NodeId>,
    /// How much light it gives.
    light: NodeId,
    /// Its shape; none for a liquid.
    shape: Option<NodeId>,
    tier: NodeId,
    /// For a log: how many hits cut a whole one through, and whether that
    /// fells what it holds up.
    chops: Option<NodeId>,
    fells: Option<NodeId>,
    /// For leaves: whether they wither once no log holds them.
    withers: Option<NodeId>,
    /// Whether it is hot or cold, and how much and how far when it is.
    heat: NodeId,
    celsius: Option<NodeId>,
    reach: Option<NodeId>,
    covers: Collection,
    cover_rows: Vec<CoverRow>,
    drops: Collection,
    drop_rows: Vec<DropRow>,
    make_item: Option<NodeId>,
    /// Every field naming an asset, with the path of what it names.
    slots: Vec<(BlockRef, Slot, Option<String>)>,
    parts: PartFields,
}

impl BlockFields {
    /// The fields of `block` under `root`; `path_of` gives the project path
    /// of the asset a reference names, and `carried` says whether an item
    /// places the block already.
    pub fn new(
        ui: &mut Ui,
        root: NodeId,
        block: BlockDef,
        path_of: &dyn Fn(&str) -> Option<String>,
        carried: bool,
    ) -> Self {
        let mut slots = Vec::new();
        let mut field = |ui: &mut Ui, rows: NodeId, which: BlockRef, label: &str| {
            let (kind, icon) = which.kind();
            let shown = slot(ui, rows, label, icon);
            // A clip shows by its name, the model it is of being the block's Model.
            let path = match which {
                BlockRef::OpenClip => which.of(&block).map(|clip| clip.rsplit(':').next().unwrap_or(clip).to_string()),
                _ => which.of(&block).and_then(path_of),
            };
            show_slot(ui, shown, path.as_deref(), kind);
            slots.push((which, shown, path));
            shown
        };

        let rows = part(ui, root, "Look", "block");
        let (color, swatch) = color_row(ui, rows, "Color");
        for (shown, value) in color.iter().zip(block.color) {
            ui.set_text(*shown, &number(value));
        }
        if block.liquid.is_none() {
            for (which, label) in BlockRef::FACES {
                field(ui, rows, which, label);
            }
        }
        let sways = block.liquid.is_none().then(|| {
            let row = prop(ui, rows, "Sways in wind");
            let tip = "Its corners that touch no still block move with the level's wind, as leaves do. A block drawn \
                       with a foliage material sways without this";
            ui.set_tooltip(row, tip, None);
            ui.toggle(row, "", block.sways)
        });
        let tint = block.liquid.is_none().then(|| {
            let row = prop(ui, rows, "Tint");
            let tip = "Takes its biome's colour, fading from one biome's to the next where they meet. Grass: the \
                       biome's grass tint all over, as a tuft. Grass Top: on its top alone, as a block of grass. \
                       Foliage: the biome's foliage tint, as leaves";
            ui.set_tooltip(row, tip, None);
            let picked = BlockTint::ALL.iter().position(|tint| *tint == block.tint).unwrap_or_default();
            let tint = ui.dropdown(row, &BlockTint::ALL.map(BlockTint::name), picked);
            ui.add_class(tint, "value-choice");
            tint
        });
        let overlap = block.liquid.is_none().then(|| {
            let field = number_field(ui, rows, "Overlap", f32::from(block.overlap));
            let tip = "Where it lies beside a block with a lower Overlap, in one plane, its picture creeps over that \
                       block's edge: 2 for grass, 1 for dirt and 0 for rock has grass over both and dirt over rock";
            if let Some(row) = ui.parent(field) {
                ui.set_tooltip(row, tip, None);
            }
            field
        });
        let light = number_field(ui, rows, "Light", f32::from(block.light));
        if let Some(row) = ui.parent(light) {
            let tip = "How much light it gives, from 0 for none to 15: a torch 14, lava 15. It floods out through the \
                       blocks round it that let light pass, a step less each block, and lights Block Worlds lit by \
                       Block Light";
            ui.set_tooltip(row, tip, None);
        }
        let row = prop(ui, rows, "Nav Area");
        let tip = "What ground it makes for things that find their way: As It Is (plain ground, water waded, a door), \
                   or an area whose cost Project Settings ▸ Navigation sets. A Road is sought out, Not Walkable is \
                   never stood on, as lava or a crop field";
        ui.set_tooltip(row, tip, None);
        let picked = BlockNavArea::ALL.iter().position(|area| *area == block.nav_area).unwrap_or_default();
        let nav_area = ui.dropdown(row, &BlockNavArea::ALL.map(BlockNavArea::name), picked);
        ui.add_class(nav_area, "value-choice");
        let row = prop(ui, rows, "Climbable");
        let tip = "Whether things that find their way climb it, up and down, as a ladder. Vines, ropes and chains \
                   are climbed whatever this says";
        ui.set_tooltip(row, tip, None);
        let climbable = ui.toggle(row, "", block.climbable);
        let row = prop(ui, rows, "Holds");
        ui.set_tooltip(row, "Whether it holds an item a game puts on it, shown standing there: a shelf, a stand", None);
        let holds = ui.toggle(row, "", block.holds);
        let own_relief = block.liquid.is_none().then(|| {
            let row = prop(ui, rows, "Own Relief");
            let tip = "Whether its faces' small cubes sink as deep as its Relief says, in place of the Block World's";
            ui.set_tooltip(row, tip, None);
            ui.toggle(row, "", block.relief.is_some())
        });
        let relief = block.relief.filter(|_| block.liquid.is_none()).map(|relief| {
            let field = number_field(ui, rows, "Relief", relief);
            if let Some(row) = ui.parent(field) {
                ui.set_tooltip(row, "How many small cubes deep its deepest sink, from 0 for flat to 4", None);
            }
            field
        });
        if block.liquid.is_none() {
            field(ui, rows, BlockRef::Covered, "Covered");
        }
        let shape = block.liquid.is_none().then(|| {
            let row = prop(ui, rows, "Shape");
            let tip = "Cube: a block as most are. Bushy: a cube with tufts of leaves reaching out past it. Vine: thin \
                       sheets on the blocks beside it, or hanging; walked through. The rest are blocks of parts: slabs, \
                       stairs, fences, walls and panes that join what is beside them, doors, trap doors, gates, levers \
                       and buttons a player uses, chains and ropes that hang, or Boxes of the block's own. Log: whole, \
                       or as thin as it is placed, thinner a slice each hit. Sapling: grows into a tree";
            ui.set_tooltip(row, tip, None);
            let picked = BlockShape::ALL.iter().position(|shape| *shape == block.shape).unwrap_or_default();
            let shape = ui.dropdown(row, &BlockShape::ALL.map(BlockShape::name), picked);
            ui.add_class(shape, "value-choice");
            shape
        });
        if block.liquid.is_none() {
            let model = field(ui, rows, BlockRef::Model, "Model");
            if let Some(row) = ui.parent(model.field) {
                let tip = "A model drawn in place of its faces, with its own pictures: a box model of a chest, a \
                           lantern, a barrel. It turns the way it is put down and collides as its Boxes, or as a \
                           whole block where it has none";
                ui.set_tooltip(row, tip, None);
            }
            if block.model.is_some() {
                field(ui, rows, BlockRef::OpenClip, "Open clip");
            }
        }
        let row = prop(ui, rows, "Liquid");
        let picked = LIQUIDS.iter().position(|(liquid, _)| *liquid == block.liquid).unwrap_or_default();
        let liquid = ui.dropdown(row, &LIQUIDS.map(|(_, name)| name), picked);
        ui.add_class(liquid, "value-choice");

        let parts = if block.liquid.is_none() { part_fields(ui, root, &block) } else { PartFields::default() };

        let rows = part(ui, root, "Breaking", "settings");
        let hardness = number_field(ui, rows, "Hardness", block.hardness);
        let row = prop(ui, rows, "Unbreakable");
        let unbreakable = ui.toggle(row, "", block.unbreakable);
        field(ui, rows, BlockRef::Tool, "Tool");
        let tier = number_field(ui, rows, "Tier", block.tier as f32);
        let log = block.liquid.is_none() && block.shape == BlockShape::Log;
        let chops = log.then(|| {
            let field = number_field(ui, rows, "Chops", f32::from(block.chops));
            let tip = "How many hits cut a whole log through, a slice off it each, drawn thinner: 0 breaks at once";
            if let Some(row) = ui.parent(field) {
                ui.set_tooltip(row, tip, None);
            }
            field
        });
        let fells = log.then(|| {
            let row = prop(ui, rows, "Fells");
            ui.set_tooltip(row, "Cut through, the tree it holds up topples and breaks into its drops", None);
            ui.toggle(row, "", block.fells)
        });
        let leafy = block.liquid.is_none() && (block.shape == BlockShape::Bushy || block.sways) && !log;
        let withers = leafy.then(|| {
            let row = prop(ui, rows, "Withers");
            ui.set_tooltip(row, "Withers once no log holds it, after a log near it is taken out", None);
            ui.toggle(row, "", block.withers)
        });
        if block.liquid.is_none() && block.shape == BlockShape::Sapling {
            let rows = part(ui, root, "Sapling", "sprout");
            field(ui, rows, BlockRef::Grows, "Grows into");
        }

        let rows = part(ui, root, "Heat", "sun");
        let row = prop(ui, rows, "Hot or Cold");
        let heat = ui.toggle(row, "", block.heat.is_some());
        let celsius = block.heat.map(|heat| number_field(ui, rows, "Temperature", heat.celsius));
        let reach = block.heat.map(|heat| number_field(ui, rows, "Reach", heat.reach));

        let rows = part(ui, root, "Ground Cover", "sprout");
        let covers = collection::collection(ui, rows, block.ground_cover.len(), true, Some("Add Plant"));
        ui.set_reorderable(covers.items, false);
        ui.set_text(covers.empty, "Grows nothing on its top");
        let mut cover_rows = Vec::new();
        for (place, cover) in block.ground_cover.iter().enumerate() {
            let item = collection::fixed_item(ui, covers.items, place);
            field(ui, item.body, BlockRef::Cover(place), "Plant");
            let density = number_field(ui, item.body, "Density", cover.density);
            let row = prop(ui, item.body, "Size");
            let pair = ui.panel(row, Style::row());
            ui.add_class(pair, "vector");
            let sizes = cover.scale.map(|size| {
                let shown = ui.text_field(pair, &number(size));
                ui.add_class(shown, "value-input");
                ui.add_class(shown, "number-input");
                shown
            });
            let distance = number_field(ui, item.body, "Draw Distance", cover.draw_distance);
            cover_rows.push(CoverRow { density, sizes, distance, remove: item.remove });
        }

        let rows = part(ui, root, "Drops", "box");
        let drops = collection::collection(ui, rows, block.drops.len(), true, Some("Add Drop"));
        ui.set_reorderable(drops.items, false);
        ui.set_text(drops.empty, "Drops nothing");
        let mut drop_rows = Vec::new();
        for (place, drop) in block.drops.iter().enumerate() {
            let item = collection::fixed_item(ui, drops.items, place);
            field(ui, item.body, BlockRef::Drop(place), "Item");
            let row = prop(ui, item.body, "Count");
            let pair = ui.panel(row, Style::row());
            ui.add_class(pair, "vector");
            let count = drop.count.map(|count| {
                let shown = ui.text_field(pair, &count.to_string());
                ui.add_class(shown, "value-input");
                ui.add_class(shown, "number-input");
                shown
            });
            let chance = number_field(ui, item.body, "Chance", drop.chance);
            drop_rows.push(DropRow { count, chance, remove: item.remove });
        }
        // A block carried is an item that places it: made here where it has none.
        let make_item =
            drops.footer.filter(|_| !carried).map(|footer| collection::footer_button(ui, footer, "Make Item"));

        let rows = part(ui, root, "Sounds", "audio");
        for (which, label) in BlockRef::SOUNDS {
            field(ui, rows, which, label);
        }
        let rows = part(ui, root, "Data", "file");
        field(ui, rows, BlockRef::Data, "Data");

        let fields = Self {
            block,
            color,
            swatch,
            liquid,
            hardness,
            unbreakable,
            sways,
            tint,
            nav_area,
            climbable,
            holds,
            own_relief,
            relief,
            overlap,
            light,
            shape,
            tier,
            chops,
            fells,
            withers,
            heat,
            celsius,
            reach,
            covers,
            cover_rows,
            drops,
            drop_rows,
            make_item,
            slots,
            parts,
        };
        let covered = fields.slots.iter().find(|(which, ..)| *which == BlockRef::Covered);
        if let Some(row) = covered.and_then(|(_, shown, _)| ui.parent(shown.field)) {
            let tip = "What it shows as while a block lies on it, as grass is dirt under a block: a block of the same \
                       shape. Whole blocks, water, low slabs and stairs cover it; leaves, glass and plants do not";
            ui.set_tooltip(row, tip, None);
        }
        fields.show_swatch(ui);
        fields
    }

    /// What was done this frame, the block changed to match.
    pub fn update(&mut self, ui: &mut Ui) -> Option<BlockChange> {
        for (which, field, path) in &self.slots {
            if let Some(source) = ui.dropped_onto(field.field) {
                return Some(BlockChange::Drop(*which, source));
            }
            if ui.clicked(field.arrow) {
                return Some(BlockChange::Browse(*which, field.field));
            }
            if let Some(path) = path.clone().filter(|_| ui.clicked(field.field)) {
                return Some(BlockChange::Ping(path));
            }
        }
        if self.make_item.is_some_and(|button| ui.clicked(button)) {
            return Some(BlockChange::MakeItem);
        }
        if self.covers.add.is_some_and(|add| ui.clicked(add)) {
            self.block.ground_cover.push(GroundCover::default());
            return Some(BlockChange::Shape);
        }
        if let Some(gone) = self.cover_rows.iter().position(|row| row.remove.is_some_and(|remove| ui.clicked(remove))) {
            self.block.ground_cover.remove(gone);
            return Some(BlockChange::Shape);
        }
        if self.drops.add.is_some_and(|add| ui.clicked(add)) {
            self.block.drops.push(BlockDrop::default());
            return Some(BlockChange::Shape);
        }
        if let Some(gone) = self.drop_rows.iter().position(|row| row.remove.is_some_and(|remove| ui.clicked(remove))) {
            self.block.drops.remove(gone);
            return Some(BlockChange::Shape);
        }
        if ui.changed(self.liquid) {
            let liquid = LIQUIDS[ui.selected_option(self.liquid).min(LIQUIDS.len() - 1)].0;
            if liquid != self.block.liquid {
                self.block.liquid = liquid;
                return Some(BlockChange::Shape);
            }
        }
        if ui.changed(self.heat) {
            self.block.heat = ui.is_checked(self.heat).then(BlockHeat::default);
            return Some(BlockChange::Shape);
        }
        if let Some(own) = self.own_relief.filter(|&own| ui.changed(own)) {
            let deepest = voxear_terrain::blocks::file::DEEPEST_RELIEF;
            self.block.relief = ui.is_checked(own).then_some(voxear_render::BlockVoxels::default().relief.min(deepest));
            return Some(BlockChange::Shape);
        }
        if let Some(shape) = self.shape.filter(|&shape| ui.changed(shape)) {
            let picked = BlockShape::ALL[ui.selected_option(shape).min(BlockShape::ALL.len() - 1)];
            if picked != self.block.shape {
                self.block.shape = picked;
                // A block of its own boxes starts as one, a box half a block high, to shape from.
                if picked == BlockShape::Boxes && self.block.boxes.is_empty() {
                    self.block.boxes.push(BoxDef { from: [2, 0, 2], to: [14, 8, 14], moves: false });
                }
                return Some(BlockChange::Shape);
            }
        }
        if let Some(change) = self.update_parts(ui) {
            return Some(change);
        }
        let mut typed = false;
        let block = &mut self.block;
        if let Some(heat) = block.heat.as_mut() {
            if let Some(celsius) = self.celsius.and_then(|field| changed_number(ui, field)) {
                (heat.celsius, typed) = (celsius.clamp(-273.0, 5000.0), true);
            }
            if let Some(reach) = self.reach.and_then(|field| changed_number(ui, field)) {
                (heat.reach, typed) = (reach.clamp(0.0, MAX_HEAT_REACH), true);
            }
        }
        if self.color.iter().any(|&field| ui.changed(field)) {
            for (at, field) in self.color.iter().enumerate() {
                block.color[at] = ui.text(*field).trim().parse::<f32>().unwrap_or(block.color[at]).clamp(0.0, 1.0);
            }
            typed = true;
        }
        if let Some(seconds) = changed_number(ui, self.hardness) {
            (block.hardness, typed) = (seconds.max(0.0), true);
        }
        if ui.changed(self.unbreakable) {
            (block.unbreakable, typed) = (ui.is_checked(self.unbreakable), true);
        }
        if let Some(overlap) = self.overlap.and_then(|overlap| changed_number(ui, overlap)) {
            (block.overlap, typed) = (overlap.round().clamp(0.0, 255.0) as u8, true);
        }
        if let Some(light) = changed_number(ui, self.light) {
            (block.light, typed) = (light.round().clamp(0.0, f32::from(MOST_BLOCK_LIGHT)) as u8, true);
        }
        if let Some(sways) = self.sways.filter(|&sways| ui.changed(sways)) {
            (block.sways, typed) = (ui.is_checked(sways), true);
        }
        if ui.changed(self.nav_area) {
            let picked = ui.selected_option(self.nav_area).min(BlockNavArea::ALL.len() - 1);
            (block.nav_area, typed) = (BlockNavArea::ALL[picked], true);
        }
        if ui.changed(self.climbable) {
            (block.climbable, typed) = (ui.is_checked(self.climbable), true);
        }
        if ui.changed(self.holds) {
            (block.holds, typed) = (ui.is_checked(self.holds), true);
        }
        if let Some(relief) = self.relief.and_then(|field| changed_number(ui, field)) {
            let deepest = voxear_terrain::blocks::file::DEEPEST_RELIEF;
            (block.relief, typed) = (Some(relief.clamp(0.0, deepest)), true);
        }
        if let Some(tint) = self.tint.filter(|&tint| ui.changed(tint)) {
            (block.tint, typed) = (BlockTint::ALL[ui.selected_option(tint).min(BlockTint::ALL.len() - 1)], true);
        }
        if let Some(tier) = changed_number(ui, self.tier) {
            (block.tier, typed) = (tier.round().clamp(0.0, 1000.0) as u32, true);
        }
        if let Some(chops) = self.chops.and_then(|chops| changed_number(ui, chops)) {
            (block.chops, typed) = (chops.round().clamp(0.0, 8.0) as u8, true);
        }
        if let Some(fells) = self.fells.filter(|&fells| ui.changed(fells)) {
            (block.fells, typed) = (ui.is_checked(fells), true);
        }
        if let Some(withers) = self.withers.filter(|&withers| ui.changed(withers)) {
            (block.withers, typed) = (ui.is_checked(withers), true);
        }
        for (row, cover) in self.cover_rows.iter().zip(&mut block.ground_cover) {
            if let Some(density) = changed_number(ui, row.density) {
                (cover.density, typed) = (density.clamp(0.0, MOST_COVER), true);
            }
            let sizes = row.sizes.map(|field| changed_number(ui, field));
            if sizes.iter().any(Option::is_some) {
                let [low, high] = [0, 1].map(|at| sizes[at].map_or(cover.scale[at], |size| size.max(0.0)));
                (cover.scale, typed) = ([low.min(high), low.max(high)], true);
            }
            if let Some(distance) = changed_number(ui, row.distance) {
                (cover.draw_distance, typed) = (distance.clamp(0.0, 1000.0), true);
            }
        }
        for (row, drop) in self.drop_rows.iter().zip(&mut block.drops) {
            let counts = row.count.map(|field| changed_number(ui, field));
            if counts.iter().any(Option::is_some) {
                let [low, high] = [0, 1].map(|at| counts[at].map_or(drop.count[at], |count| count.max(0.0) as u32));
                (drop.count, typed) = ([low.min(high), low.max(high)], true);
            }
            if let Some(chance) = changed_number(ui, row.chance) {
                (drop.chance, typed) = (chance.clamp(0.0, 1.0), true);
            }
        }
        if typed {
            self.show_swatch(ui);
        }
        typed.then_some(BlockChange::Typed)
    }

    /// What was done to its parts' fields this frame, the block changed to
    /// match.
    fn update_parts(&mut self, ui: &mut Ui) -> Option<BlockChange> {
        let parts = &self.parts;
        let block = &mut self.block;
        if let Some(keys) = &parts.keys {
            if keys.add.is_some_and(|add| ui.clicked(add)) {
                let mut motion = shown_motion(block);
                let last = motion.keys.last().copied().unwrap_or_default();
                motion.keys.push(MotionKey { time: last.time + 0.1, ..last });
                block.motion = Some(motion);
                return Some(BlockChange::Shape);
            }
            if let Some(gone) = parts.key_rows.iter().position(|row| row.remove.is_some_and(|remove| ui.clicked(remove))) {
                let mut motion = shown_motion(block);
                motion.keys.remove(gone);
                block.motion = Some(motion);
                return Some(BlockChange::Shape);
            }
        }
        if let Some(boxes) = &parts.boxes {
            if boxes.add.is_some_and(|add| ui.clicked(add)) && block.boxes.len() < MOST_BOXES {
                block.boxes.push(BoxDef { from: [6, 0, 6], to: [10, 4, 10], moves: false });
                return Some(BlockChange::Shape);
            }
            if let Some(gone) = parts.box_rows.iter().position(|row| row.remove.is_some_and(|remove| ui.clicked(remove))) {
                block.boxes.remove(gone);
                return Some(BlockChange::Shape);
            }
        }
        let mut typed = false;
        if let Some(usable) = parts.usable.filter(|&usable| ui.changed(usable)) {
            (block.usable, typed) = (ui.is_checked(usable), true);
        }
        if let Some(signal) = parts.signal.filter(|&signal| ui.changed(signal)) {
            block.signal = Signal::ALL[ui.selected_option(signal).min(Signal::ALL.len() - 1)];
            return Some(BlockChange::Shape);
        }
        if let Some(seconds) = parts.press.and_then(|press| changed_number(ui, press)) {
            (block.press_time, typed) = (Some(seconds.clamp(0.05, 60.0)), true);
        }
        if let Some(degrees) = parts.swing.and_then(|swing| changed_number(ui, swing)) {
            (block.swing, typed) = (Some(degrees.clamp(0.0, MOST_SWING)), true);
        }
        if let Some(hangs) = parts.hangs.filter(|&hangs| ui.changed(hangs)) {
            block.hangs = ui.is_checked(hangs);
            return Some(BlockChange::Shape);
        }
        // A key changed makes the motion the block's own, from what it showed.
        let mut motion = shown_motion(block);
        let mut moved = false;
        for (row, key) in parts.key_rows.iter().zip(&mut motion.keys) {
            if let Some(time) = changed_number(ui, row.time) {
                (key.time, moved) = (time, true);
            }
            if let Some(turn) = changed_number(ui, row.turn) {
                (key.turn, moved) = (turn, true);
            }
            if let Some(shift) = changed_number(ui, row.shift) {
                (key.shift, moved) = (shift, true);
            }
            if ui.changed(row.ease) {
                (key.ease, moved) = (MotionEase::ALL[ui.selected_option(row.ease).min(2)], true);
            }
        }
        if moved {
            block.motion = Some(motion.tidied());
            typed = true;
        }
        for (row, part) in parts.box_rows.iter().zip(&mut block.boxes) {
            for axis in 0..3 {
                if let Some(from) = changed_number(ui, row.from[axis]) {
                    (part.from[axis], typed) = (from.round().clamp(0.0, 16.0) as u8, true);
                }
                if let Some(to) = changed_number(ui, row.to[axis]) {
                    (part.to[axis], typed) = (to.round().clamp(0.0, 16.0) as u8, true);
                }
            }
            if ui.changed(row.moves) {
                (part.moves, typed) = (ui.is_checked(row.moves), true);
            }
        }
        if let Some(pivot) = parts.pivot {
            let mut hinge = block.hinge.unwrap_or_default();
            for axis in 0..3 {
                if let Some(at) = changed_number(ui, pivot[axis]) {
                    (hinge.pivot[axis], typed) = (at.clamp(0.0, 15.5), true);
                    block.hinge = Some(hinge);
                }
            }
        }
        if let Some(axis) = parts.axis.filter(|&axis| ui.changed(axis)) {
            let mut hinge: BoxHinge = block.hinge.unwrap_or_default();
            hinge.axis = BlockFacing::ALL[ui.selected_option(axis).min(5)];
            (block.hinge, typed) = (Some(hinge), true);
        }
        typed.then_some(BlockChange::Typed)
    }

    /// Its colour's swatch where it was clicked, with the colour as the
    /// picker shows it.
    pub fn color_clicked(&self, ui: &Ui) -> Option<(NodeId, PickedColor)> {
        ui.clicked(self.swatch).then(|| (self.swatch, PickedColor::srgb(self.block.color)))
    }

    /// Sets its colour from the colour picker, in its fields and swatch.
    pub fn set_color(&mut self, ui: &mut Ui, color: PickedColor) {
        self.block.color = color.srgb;
        for (field, value) in self.color.into_iter().zip(color.srgb) {
            ui.set_text(field, &number(value));
        }
        self.show_swatch(ui);
    }

    fn show_swatch(&self, ui: &mut Ui) {
        let hex = PickedColor::srgb(self.block.color).hex();
        ui.set_inline_style(self.swatch, &format!("background-color: {hex}"));
    }
}

/// The motion a block shows: its own, or its shape's where it has none.
fn shown_motion(block: &BlockDef) -> BlockMotion {
    block.motion.clone().or_else(|| BlockMotion::default_for(block.shape)).unwrap_or_else(|| BlockMotion {
        keys: vec![MotionKey::default(), MotionKey { time: 0.3, turn: 90.0, ..MotionKey::default() }],
    })
}

/// The fields of `block` as a block of parts, under `root`: **Use** for one
/// a player uses or that hangs, **Motion** for one that moves, and
/// **Boxes** for one of its own boxes. None for a cube.
fn part_fields(ui: &mut Ui, root: NodeId, block: &BlockDef) -> PartFields {
    let mut fields = PartFields::default();
    let shape = block.shape;
    let looks = block.part_look();
    let opens = !matches!(UseKind::of(shape, false, false), UseKind::None);
    // Use, where it has a row: a door, a gate and a lever are used whatever they say, so show none of their own.
    let has_use = !opens || shape == BlockShape::Button || shape == BlockShape::Boxes || looks.hangs;
    if (shape.is_part() || block.usable) && has_use {
        let rows = part(ui, root, "Use", "settings");
        if !opens {
            let row = prop(ui, rows, "Usable");
            ui.set_tooltip(row, "A player can use it, and scripts hear it was used", None);
            fields.usable = Some(ui.toggle(row, "", block.usable));
            // Its part in a circuit: a pressure plate, a wire, a delay or a gate.
            let row = prop(ui, rows, "Signal");
            ui.set_tooltip(row, "Its part in a circuit of levers, plates, wires, delays and gates", None);
            let picked = Signal::ALL.iter().position(|signal| *signal == block.signal).unwrap_or(0);
            let signal = ui.dropdown(row, &Signal::ALL.map(Signal::name), picked);
            ui.add_class(signal, "value-choice");
            ui.add_class(signal, "block-signal");
            fields.signal = Some(signal);
        }
        if shape == BlockShape::Button {
            fields.press = Some(number_field(ui, rows, "Press Time", looks.press_time));
        }
        if block.signal == Signal::Delay {
            let field = number_field(ui, rows, "Delay", looks.press_time);
            if let Some(row) = ui.parent(field) {
                ui.set_tooltip(row, "How long it waits before it sends on what came in to it, in seconds", None);
            }
            fields.press = Some(field);
        }
        if shape == BlockShape::Boxes {
            let row = prop(ui, rows, "Hangs");
            fields.hangs = Some(ui.toggle(row, "", block.hangs));
        }
        if looks.hangs {
            let field = number_field(ui, rows, "Swing", looks.swing);
            if let Some(row) = ui.parent(field) {
                ui.set_tooltip(row, "The most it swings in the wind and as things brush past it, in degrees", None);
            }
            fields.swing = Some(field);
        }
    }
    if shape == BlockShape::Boxes {
        let rows = part(ui, root, "Boxes", "box");
        let boxes = collection::collection(ui, rows, block.boxes.len(), true, Some("Add Box"));
        ui.set_reorderable(boxes.items, false);
        ui.set_text(boxes.empty, "No boxes");
        for (place, def) in block.boxes.iter().enumerate() {
            let item = collection::fixed_item(ui, boxes.items, place);
            let from = three(ui, item.body, "From", def.from.map(f32::from));
            let to = three(ui, item.body, "To", def.to.map(f32::from));
            let row = prop(ui, item.body, "Moves");
            let moves = ui.toggle(row, "", def.moves);
            fields.box_rows.push(BoxRow { from, to, moves, remove: item.remove });
        }
        fields.boxes = Some(boxes);
        let hinge = block.hinge.unwrap_or_default();
        fields.pivot = Some(three(ui, rows, "Pivot", hinge.pivot));
        let row = prop(ui, rows, "Axis");
        let picked = BlockFacing::ALL.iter().position(|way| *way == hinge.axis).unwrap_or(4);
        let axis = ui.dropdown(row, &BlockFacing::ALL.map(BlockFacing::name), picked);
        ui.add_class(axis, "value-choice");
        fields.axis = Some(axis);
    }
    let moves = looks.motion.is_some() || shape == BlockShape::Boxes && block.boxes.iter().any(|part| part.moves);
    if moves {
        let rows = part(ui, root, "Motion", "play");
        let motion = shown_motion(block);
        let room = motion.keys.len() < MOST_KEYS;
        let keys = collection::collection(ui, rows, motion.keys.len(), true, room.then_some("Add Key"));
        ui.set_reorderable(keys.items, false);
        ui.set_text(keys.empty, "No keys");
        for (place, key) in motion.keys.iter().enumerate() {
            let item = collection::fixed_item(ui, keys.items, place);
            let time = number_field(ui, item.body, "Time", key.time);
            let turn = number_field(ui, item.body, "Turn", key.turn);
            let shift = number_field(ui, item.body, "Move", key.shift);
            let row = prop(ui, item.body, "Ease");
            let picked = MotionEase::ALL.iter().position(|ease| *ease == key.ease).unwrap_or(1);
            let ease = ui.dropdown(row, &MotionEase::ALL.map(MotionEase::name), picked);
            ui.add_class(ease, "value-choice");
            fields.key_rows.push(KeyRow { time, turn, shift, ease, remove: item.remove });
        }
        fields.keys = Some(keys);
    }
    fields
}

fn number_field(ui: &mut Ui, rows: NodeId, label: &str, value: f32) -> NodeId {
    let row = prop(ui, rows, label);
    let field = ui.text_field(row, &number(value));
    ui.add_class(field, "value-input");
    ui.add_class(field, "number-input");
    field
}

fn changed_number(ui: &Ui, field: NodeId) -> Option<f32> {
    ui.changed(field).then(|| ui.text(field).trim().parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use voxear_ui::{Key, Modifiers};

    use super::*;

    /// Types `text` over what `field` holds, as a user does, in a frame of its own.
    fn type_in(ui: &mut Ui, field: NodeId, text: &str) {
        ui.frame(800, 600, 1.0);
        ui.focus(field);
        ui.set_modifiers(Modifiers { shift: false, control: true });
        ui.key_down(Key::Char('a'));
        ui.set_modifiers(Modifiers::default());
        ui.text_input(text);
    }

    #[test]
    fn a_blocks_model_shows_in_its_field_and_its_open_clip_by_name_once_it_has_one() {
        let slots_of = |block: BlockDef| {
            let mut ui = Ui::new();
            let root = ui.root();
            let fields = BlockFields::new(&mut ui, root, block, &|reference| Some(reference.to_string()), false);
            fields.slots.into_iter().map(|(which, _, path)| (which, path)).collect::<Vec<_>>()
        };
        let plain = slots_of(BlockDef::default());
        assert!(plain.contains(&(BlockRef::Model, None)));
        assert!(!plain.iter().any(|(which, _)| *which == BlockRef::OpenClip), "no clip without a model");
        let chest = BlockDef {
            model: Some("Models/Chest.boxmodel".into()),
            open_clip: Some("Models/Chest.boxmodel#clip:Open".into()),
            ..BlockDef::default()
        };
        let shown = slots_of(chest.clone());
        assert!(shown.contains(&(BlockRef::Model, Some("Models/Chest.boxmodel".into()))));
        assert!(shown.contains(&(BlockRef::OpenClip, Some("Open".into()))), "the clip by its name");
        let mut cleared = chest;
        BlockRef::Model.set(&mut cleared, None);
        BlockRef::OpenClip.set(&mut cleared, None);
        assert_eq!((cleared.model, cleared.open_clip), (None, None));
    }

    #[test]
    fn a_blocks_ground_cover_rows_show_each_plant_and_keep_what_is_typed_within_bounds() {
        let mut ui = Ui::new();
        let root = ui.root();
        let rows = ui.panel(root, Style::column().width(320.0));
        let tufts = GroundCover { plant: "Plants/Tuft.boxmodel".into(), density: 2.0, ..GroundCover::default() };
        let block = BlockDef { ground_cover: vec![tufts], ..BlockDef::default() };
        let mut fields = BlockFields::new(&mut ui, rows, block, &|reference| Some(reference.to_string()), false);
        assert_eq!(fields.cover_rows.len(), 1);
        let shown =
            fields.slots.iter().find(|(which, ..)| *which == BlockRef::Cover(0)).map(|(_, _, path)| path.clone());
        assert_eq!(shown, Some(Some("Plants/Tuft.boxmodel".to_string())), "its plant in a field of its own");
        assert_eq!(ui.text(fields.cover_rows[0].distance), "60");

        // A density past the most is held to it; sizes typed the wrong way round are put the right way.
        type_in(&mut ui, fields.cover_rows[0].density, "12");
        assert!(matches!(fields.update(&mut ui), Some(BlockChange::Typed)));
        assert_eq!(fields.block.ground_cover[0].density, MOST_COVER);
        type_in(&mut ui, fields.cover_rows[0].sizes[1], "0.5");
        assert!(matches!(fields.update(&mut ui), Some(BlockChange::Typed)));
        assert_eq!(fields.block.ground_cover[0].scale, [0.5, 0.8]);

        // Picked, or cleared, the plant goes into the row's own place in the list.
        BlockRef::Cover(0).set(&mut fields.block, Some("Plants/Fern.boxmodel".into()));
        assert_eq!(fields.block.ground_cover[0].plant, "Plants/Fern.boxmodel");
        BlockRef::Cover(0).set(&mut fields.block, None);
        assert_eq!(BlockRef::Cover(0).of(&fields.block), None);
        BlockRef::Cover(3).set(&mut fields.block, Some("Plants/Lost.boxmodel".into()));
        assert_eq!(fields.block.ground_cover.len(), 1, "a row that is not there is left alone");
    }
}
