//! The Inspector for what is selected in the Project panel: its icon, name
//! and kind, where it is (path, GUID and size), and what its kind holds. A
//! material's colour, metallic, roughness and emission, and the pictures its
//! maps read, are edited in place and saved to its file, showing at once
//! where it is drawn. A model lists its materials, each with the `.material`
//! asset it draws with in place of the file's, and extracts them into
//! `.material` assets to edit (see `editor::model_materials`). A script shows
//! the fields of the behaviour it declares, with their starting values, as
//! its last build describes them, then its code, coloured as a code editor
//! colours it, as a UI document shows its markup. A prefab and a scene list
//! their Objs, and a scene its lighting, as the Lighting page shows the open
//! scene's: the lighting settings it names, and theirs to change. A
//! level shows the level it stands on, a reference picked or dropped as a
//! scene is, and its own scenes, each a reference to a scene with whether
//! it is the active one, whether it is required, whether it loads again on
//! every level change and what it counts for while the level loads, and a
//! button to take it out. As an Obj's references do, a scene's field
//! pings the scene in the Project on a click, opens the object picker from
//! its arrow to put another in its place, and takes a scene dropped on it;
//! Add Scene opens the picker for a new one, and takes a scene dropped on it
//! too (see `level_files`).
//! Levels, scenes, prefabs, scripts and input actions have an Open button; a
//! prefab opens on its own, to edit, and input actions on the Input page. A
//! material, prefab or model shows a large preview of itself under its
//! name, which a drag turns.
//!
//! A model, a picture and a sound show their import settings, as Unity's
//! importers do (see `import_fields`), and a picture its size in pixels. A
//! sound shows how long it is, its channels and sample rate, and a button
//! to listen to it, which plays it outside the game's volumes.

use std::path::PathBuf;

use voxear_assets::{AssetDb, AssetGuid, AssetKind, ClipSettings, MaterialRemap};
use voxear_engine::{Game, MaterialData, MaterialMap, localization::StringTable, script_types::ScriptTypes};
use voxear_render::{Glow, Leaves};
use voxear_ui::{DragSource, NodeId, PickedColor, Style, Ui};

use crate::{
    collection,
    lighting_panel::{self, ColorClicked, LightingAction, LightingFields, LightingPanel},
    import_fields::{ClipFields, ImportFields, ImportSettings},
    inspector::{color_row, number, prop},
    level_files::{self, LevelEdit},
    project_view::{ItemKind, ProjectItem},
    shader_fields::{ShaderEdit, ShaderFields},
    gun_handling_inspector::{GunHandlingFields, HandlingChange, HandlingClip},
    animation_graph_inspector::{GraphChange, GraphClip, GraphFields},
    motion_set_inspector::{ClipSlot, MotionSetFields, SetChange},
    prompt_icons_inspector::{IconSlot, IconsChange, PromptIconsFields},
    strings_inspector::{StringsChange, StringsFields},
};

/// What a model's material slot says, when the pointer rests on it, while it
/// draws with the model's own material.
const EMBEDDED_TIP: &str =
    "The model's own material. Pick or drop a .material to draw with it instead, or Extract Materials.";

/// How many lines of a file's code the Inspector shows.
const CODE_LINES: usize = 200;

/// The alpha a material clips below when alpha clipping is first turned on.
const ALPHA_THRESHOLD: f32 = 0.5;

/// What the asset view asks of the editor.
#[derive(Clone, Debug, PartialEq)]
pub enum AssetAction {
    Open(ProjectItem),
    /// A shader pack's page: wear it or take it off, or set an option.
    ShaderPack(crate::shader_pack_inspector::PackChange),
    /// A setting of the lighting settings shown, written into their file.
    Lighting(LightingAction),
    /// A setting of a look pack's look shader, written into its file at
    /// this path: the shader it names, or one of its properties, with its
    /// value as the file writes it, or none to take it out.
    LookShader(std::path::PathBuf, Vec<String>, Option<String>),
    /// A change to the lighting of the scene at this path: the lighting
    /// settings it names, a setting of theirs, or a copy of them.
    SceneLighting(String, LightingAction),
    SaveMaterial(String, MaterialData),
    /// Write these settings into the `.dimension` file at this path.
    SaveDimension(String, voxear_engine::dimensions::DimensionSettings),
    /// Change the scenes of the level at this path.
    EditLevel(String, LevelEdit),
    /// Write these import settings for the asset at this path, and import
    /// it, and what reads it, again.
    Import(String, ImportSettings),
    /// Write these clip settings for the model at this path, and play its
    /// clips with them.
    SaveClips(String, ClipSettings),
    /// Write the Motion Set at this path as this, and when `rebuild`, show
    /// it again.
    SaveMotionSet {
        path: String,
        set: voxear_engine::animation::MotionSet,
        rebuild: bool,
    },
    /// Open the object picker under `anchor` for a clip field of the Motion
    /// Set at this path.
    BrowseClip {
        set: String,
        slot: ClipSlot,
        anchor: NodeId,
    },
    /// Something was dragged onto a clip field of the Motion Set at this path.
    DropClip {
        set: String,
        slot: ClipSlot,
        source: DragSource,
    },
    /// Write the Animation Graph at this path as this, and when `rebuild`,
    /// show it again.
    SaveGraph {
        path: String,
        graph: voxear_engine::animation::AnimationGraph,
        rebuild: bool,
    },
    /// Open the object picker under `anchor` for a clip field of the
    /// Animation Graph at this path.
    BrowseGraphClip {
        graph: String,
        slot: GraphClip,
        anchor: NodeId,
    },
    /// Something was dragged onto a clip field of the Animation Graph at
    /// this path.
    DropGraphClip {
        graph: String,
        slot: GraphClip,
        source: DragSource,
    },
    /// Open the object picker under `anchor` for a control's picture in the
    /// Prompt Icons at this path.
    BrowsePromptIcon {
        icons: String,
        slot: IconSlot,
        anchor: NodeId,
    },
    /// Something was dragged onto a control's row of the Prompt Icons at
    /// this path.
    DropPromptIcon {
        icons: String,
        slot: IconSlot,
        source: DragSource,
    },
    /// Write the World Generator at this path as this, and make the terrains
    /// generated from it again. `reshaped` when a preset was picked, which
    /// takes the place of its whole shape.
    SaveWorldGen {
        path: String,
        world: voxear_terrain::generate::WorldGen,
        reshaped: bool,
    },
    /// Show the graph of the World Generator at this path in the Generator
    /// panel.
    OpenGraph(String),
    /// Write the block at this path as this, for the worlds of blocks
    /// listing it to take up, and when `rebuild`, show it again.
    SaveBlock {
        path: String,
        block: voxear_terrain::blocks::block::BlockDef,
        rebuild: bool,
    },
    /// Open the object picker under `anchor` for one of the fields naming
    /// an asset of the block at this path, or take what was dragged onto it.
    BrowseBlockRef {
        block: String,
        field: crate::block_inspector::BlockRef,
        anchor: NodeId,
    },
    DropBlockRef {
        block: String,
        field: crate::block_inspector::BlockRef,
        source: DragSource,
    },
    /// Make an item that places the block at this path, which drops it.
    MakeBlockItem(String),
    /// Write the plant at this path as this, for the worlds growing it to
    /// grow it anew, and when `rebuild`, show it again.
    SavePlant {
        path: String,
        plant: voxear_terrain::blocks::plant::PlantDef,
        rebuild: bool,
    },
    /// Open the object picker under `anchor` for one of the blocks of the
    /// plant at this path, or take what was dragged onto it.
    BrowsePlantRef {
        plant: String,
        field: crate::plant_inspector::PlantRef,
        anchor: NodeId,
    },
    DropPlantRef {
        plant: String,
        field: crate::plant_inspector::PlantRef,
        source: DragSource,
    },
    /// Open the object picker under `anchor` for a field of the Voxel Print
    /// at this path, or take what was dragged onto it.
    BrowseVoxelPrintRef {
        print: String,
        field: crate::voxel_print_inspector::PrintRef,
        anchor: NodeId,
    },
    DropVoxelPrintRef {
        print: String,
        field: crate::voxel_print_inspector::PrintRef,
        source: DragSource,
    },
    /// Make the Voxel Print at this path from its model as these say.
    MakeVoxelPrint {
        path: String,
        settings: voxear_render::VoxelPrintSettings,
    },
    /// Make these the colours of the Voxel Print at this path that are
    /// glass or lights.
    SetVoxelPrintMaterials {
        path: String,
        materials: Vec<voxear_render::VoxelPrintMaterial>,
    },
    /// Write the biome at this path as this, for the worlds of blocks
    /// listing it to make their ground again, and when `rebuild`, show it
    /// again.
    SaveBiome {
        path: String,
        biome: voxear_terrain::generate::BiomeDef,
        rebuild: bool,
    },
    /// Open the object picker under `anchor` for one of the blocks of the
    /// biome at this path, or take what was dragged onto it.
    BrowseBiomeRef {
        biome: String,
        field: crate::biome_inspector::BiomeRef,
        anchor: NodeId,
    },
    DropBiomeRef {
        biome: String,
        field: crate::biome_inspector::BiomeRef,
        source: DragSource,
    },
    /// Write the Gun Handling at this path as this, and when `rebuild`, show
    /// it again.
    SaveGunHandling {
        path: String,
        handling: voxear_engine::guns::handling::GunHandling,
        rebuild: bool,
    },
    /// Open the object picker under `anchor` for one of the clip fields of
    /// the Gun Handling at this path, or take one dragged onto it.
    BrowseGunClip {
        handling: String,
        field: HandlingClip,
        anchor: NodeId,
    },
    DropGunClip {
        handling: String,
        field: HandlingClip,
        source: DragSource,
    },
    /// Open the object picker under `anchor` for the scene at this place in
    /// the level at this path, or for a new one.
    BrowseScene {
        level: String,
        at: Option<usize>,
        anchor: NodeId,
    },
    /// Something was dragged onto the scene at this place in the level at
    /// this path, or onto Add Scene.
    DropScene {
        level: String,
        at: Option<usize>,
        source: DragSource,
    },
    /// Open the object picker under `anchor` for the level the level at
    /// this path stands on.
    BrowseStandsOn {
        level: String,
        anchor: NodeId,
    },
    /// Something was dragged onto the level a level stands on.
    DropStandsOn {
        level: String,
        source: DragSource,
    },
    /// Bake the sound paths of the level at this path.
    BakePaths(String),
    /// Bake the reflection probes of the level at this path.
    BakeProbes(String),
    /// Bake the nav mesh of the level at this path.
    BakeNav(String),
    /// Bake the far meshes of the level at this path.
    BakeFarMeshes(String),
    /// Cut the sprite sheet at this path into sprites: by islands of pixels, or by a grid.
    SliceSprites { sheet: String, islands: bool },
    /// Bake the reverb probes of the level at this path.
    BakeReverb(String),
    /// Show where the asset at this path is in the Project panel.
    Ping(String),
    /// Play the sound at this path in the editor, or stop it.
    Listen(String),
    StopListening,
    /// Open the object picker under `anchor` for a picture for a map of the
    /// material at this path.
    BrowseMap {
        material: String,
        map: MaterialMap,
        anchor: NodeId,
    },
    /// Something was dragged onto a map of the material at this path.
    DropMap {
        material: String,
        map: MaterialMap,
        source: DragSource,
    },
    /// Open the object picker under `anchor` for the material the one at
    /// this path is a variant of.
    BrowseParent { material: String, anchor: NodeId },
    /// Something was dragged onto the Parent of the material at this path.
    DropParent { material: String, source: DragSource },
    /// Open the object picker under `anchor` for the `.material` a part of
    /// the model at this path draws with.
    BrowseRemap {
        model: String,
        part: String,
        anchor: NodeId,
    },
    /// Something was dragged onto a model's material.
    DropRemap {
        model: String,
        part: String,
        source: DragSource,
    },
    /// Write the model's materials out as `.material` assets, and draw it
    /// with them.
    ExtractMaterials(String),
    /// Open the object picker under `anchor` for the custom shader the
    /// material at this path is drawn with.
    BrowseShader { material: String, anchor: NodeId },
    /// Something was dragged onto a material's Shader field.
    DropShader { material: String, source: DragSource },
    /// Open the object picker under `anchor` for a picture property of the
    /// material at this path's custom shader.
    BrowseShaderPicture { material: String, property: String, anchor: NodeId },
    /// Something was dragged onto a material's picture property.
    DropShaderPicture { material: String, property: String, source: DragSource },
    /// Write a string table to the file at this path, and when its entries
    /// came, went or moved, show it again.
    SaveStrings {
        path: String,
        table: voxear_engine::localization::StringTable,
        rebuild: bool,
    },
    /// Say something in the status bar.
    Notice(String),
}

pub struct AssetView {
    item: ProjectItem,
    open: Option<NodeId>,
    material: Option<MaterialFields>,
    level: Option<LevelFields>,
    import: Option<ImportFields>,
    /// A model's materials, filled once the model is loaded.
    remaps: Option<ModelMaterials>,
    /// A model's clips' settings, filled once its clips are read: the
    /// section's rows, whether it is filled, and the fields when it has
    /// clips.
    clips: Option<(NodeId, bool, Option<ClipFields>)>,
    /// A Motion Set's states and actions.
    motion_set: Option<MotionSetFields>,
    /// An Animation Graph's parameters and layers.
    graph: Option<GraphFields>,
    /// A Gun Handling's holds and actions.
    gun_handling: Option<GunHandlingFields>,
    /// A World Generator's own rows.
    world_gen: Option<crate::world_gen_inspector::WorldFields>,
    block: Option<crate::block_inspector::BlockFields>,
    biome: Option<crate::biome_inspector::BiomeFields>,
    plant: Option<crate::plant_inspector::PlantFields>,
    /// A Voxel Print's size and how it is made.
    voxel_print: Option<crate::voxel_print_inspector::VoxelPrintFields>,
    dimension: Option<crate::dimension_inspector::DimensionFields>,
    /// Prompt Icons' pictures, by device and control.
    prompt_icons: Option<PromptIconsFields>,
    /// The preview's frame, which takes drags, and its image.
    preview: Option<(NodeId, NodeId)>,
    /// A sound's play button, and whether it shows that the sound plays.
    listen: Option<(Listen, bool)>,
    strings: Option<StringsFields>,
    /// A level's Bake Paths button.
    bake: Option<NodeId>,
    /// A level's Bake Probes button.
    bake_probes: Option<NodeId>,
    bake_nav: Option<NodeId>,
    /// A level's Bake Reverb button.
    bake_reverb: Option<NodeId>,
    /// Lighting settings' every setting, changed in their file, and that file.
    lighting: Option<(LightingFields, PathBuf)>,
    /// A shader's state, compiled or not, and the state it shows.
    shader_state: Option<(NodeId, voxear_render::CustomShaderState)>,
    /// A shader pack's page: whether it is worn, its passes and options.
    shader_pack: Option<crate::shader_pack_inspector::ShaderPackFields>,
    /// A look pack's look shader, and the pack's file.
    look_shader: Option<(crate::look_shader_inspector::LookShaderFields, std::path::PathBuf)>,
    /// A level's own ray-traced audio.
    level_audio: Option<LevelAudioFields>,
    /// A level's far mesh settings, and its Bake Far Meshes button.
    far_meshes: Option<(FarMeshFields, NodeId)>,
    /// A scene's lighting: the lighting settings it names, and theirs.
    scene_lighting: Option<LightingPanel>,
    /// Whether server builds take it whole, for what they leave out or
    /// trim, and the `.meta` that says so.
    server: Option<(NodeId, PathBuf)>,
    /// A sprite sheet's Grid and Islands buttons.
    slice: Option<(NodeId, NodeId)>,
}

/// A sound's play button, with its icon and its words.
#[derive(Clone, Copy)]
struct Listen {
    button: NodeId,
    icon: NodeId,
    label: NodeId,
}

/// The level a level stands on, with its path, and its own scenes, in the
/// file's order, in a collection field whose items drag into a new order,
/// with Add Scene under it.
struct LevelFields {
    stands_on: (Slot, Option<String>),
    items: NodeId,
    scenes: Vec<SceneRow>,
    add: NodeId,
}

/// One of a level's scenes: its reference field and the field's arrow, the
/// scene's project path, its Active, Required and Reload boxes, its weight
/// with the value it was shown with, and its remove button.
struct SceneRow {
    field: NodeId,
    arrow: NodeId,
    path: String,
    active: NodeId,
    required: NodeId,
    reload: NodeId,
    weight: (NodeId, f32),
    remove: NodeId,
}

/// A material's fields, and the values they were last saved with.
struct MaterialFields {
    data: MaterialData,
    /// The material it is a variant of, with its path.
    parent: (Slot, Option<String>),
    color: [NodeId; 3],
    metallic: NodeId,
    roughness: NodeId,
    emissive: [NodeId; 3],
    /// The colour's and the emission's swatches, which open the colour picker.
    swatches: [NodeId; 2],
    /// Each map's picture, in [`MaterialMap::ALL`]'s order, with its path.
    maps: [(Slot, Option<String>); 6],
    /// How far its height map moves it, and how finely it is diced.
    displacement: NodeId,
    detail: NodeId,
    /// Whether its colour map's pixels are drawn sharp, and whether its
    /// maps are the five tiles of a block's face that joins those beside it.
    pixels: NodeId,
    connected: NodeId,
    foliage: NodeId,
    /// How much it bends in the wind, and its leaves flutter.
    wind: [NodeId; 2],
    /// What its leaves do through the year.
    leaves: NodeId,
    /// How its emission moves, and how fast.
    glow: NodeId,
    glow_speed: NodeId,
    /// Whether it clips by its colour map's alpha, and where.
    alpha_clip: NodeId,
    threshold: NodeId,
    /// Whether it is drawn from both sides.
    two_sided: NodeId,
    glass: NodeId,
    ior: NodeId,
    /// How far up a model's foot it blends into the ground.
    ground: NodeId,
    /// What sound hears it as: guessed from the look, first, or a preset.
    acoustic: NodeId,
    /// Its custom shader and the shader's properties.
    shader: ShaderFields,
}

/// A field naming an asset, as an Obj's references show one: its icon and
/// name, which ping the asset, and an arrow for the object picker.
#[derive(Clone, Copy)]
pub(crate) struct Slot {
    pub field: NodeId,
    pub arrow: NodeId,
    pub icon: NodeId,
    pub label: NodeId,
}

/// A model's materials, each with the `.material` it draws with instead of
/// the file's, and Extract Materials.
struct ModelMaterials {
    rows: NodeId,
    /// Filled once the model is loaded, which names its materials.
    filled: bool,
    /// Each material's part, its slot and the remapped asset's path.
    parts: Vec<(String, Slot, Option<String>)>,
    extract: Option<NodeId>,
}

/// Which of a material's colours: its colour, picked as sRGB, or its
/// emission, an HDR colour kept as linear light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialColor {
    Base,
    Emission,
    /// A colour property of its custom shader, by its place.
    Property(usize),
}

impl AssetView {
    /// The box of a level's scenes, whose items drag into a new order.
    pub fn level_items(&self) -> Option<NodeId> {
        self.level.as_ref().map(|level| level.items)
    }

    /// A string table's box of entries, when it shows one.
    pub fn strings_items(&self) -> Option<NodeId> {
        self.strings.as_ref().map(StringsFields::items)
    }

    /// Shows `item` in `root`, which is emptied first.
    pub fn build(ui: &mut Ui, root: NodeId, item: &ProjectItem, game: &Game, types: &ScriptTypes, dark: bool) -> Self {
        for child in ui.children(root) {
            ui.remove(child);
        }
        header(ui, root, item);
        let previewed =
            matches!(item.kind, ItemKind::Asset(AssetKind::Material | AssetKind::Prefab | AssetKind::Model));
        let preview = previewed.then(|| {
            let frame = ui.panel(root, Style::default());
            ui.add_class(frame, "asset-preview");
            let image = ui.image(frame);
            ui.add_class(image, "asset-preview-image");
            ui.set_visible(image, false);
            let hint = ui.add_label(frame, "Drag to turn");
            ui.add_class(hint, "asset-preview-hint");
            (frame, image)
        });
        let rows = part(ui, root, "Asset", "info");
        let guid = game.content.db().guid_of(&item.path).map(|g| g.to_string());
        let box_model = item.kind == ItemKind::Asset(AssetKind::Model) && voxear_render::is_box_model(&item.path);
        let kind = if box_model { "Box Model" } else { kind_name(item.kind) };
        let mut info = vec![("Kind", kind.to_string())];
        if !item.path.is_empty() {
            info.push(("Path", item.path.clone()));
        }
        if let Some(guid) = guid {
            info.push(("GUID", guid));
        }
        if item.kind != ItemKind::Folder {
            info.push(("Size", size(item.size)));
        }
        if item.kind == ItemKind::Asset(AssetKind::Texture)
            && let Ok((width, height)) = image::image_dimensions(game.content.db().file(&item.path))
        {
            info.push(("Pixels", format!("{width} × {height}")));
        }
        for (label, value) in info {
            text_row(ui, rows, label, &value);
        }

        // In the project's folder or a package's, with its import settings in the `.meta` they are read from.
        let file = game.content.db().file(&item.path);
        let meta = game.content.db().mounts().meta_file(&item.path);
        let mut view = Self {
            item: item.clone(),
            open: None,
            material: None,
            level: None,
            import: None,
            remaps: None,
            clips: None,
            motion_set: None,
            graph: None,
            gun_handling: None,
            world_gen: None,
            block: None,
            biome: None,
            plant: None,
            voxel_print: None,
            dimension: None,
            prompt_icons: None,
            preview,
            listen: None,
            strings: None,
            bake: None,
            bake_probes: None,
            bake_nav: None,
            bake_reverb: None,
            lighting: None,
            scene_lighting: None,
            shader_state: None,
            shader_pack: None,
            look_shader: None,
            level_audio: None,
            far_meshes: None,
            server: None,
            slice: None,
        };
        match item.kind {
            ItemKind::Asset(AssetKind::Material) => view.material = material(ui, root, &file, game),
            ItemKind::Asset(AssetKind::MotionSet) => {
                let text = std::fs::read_to_string(&file).unwrap_or_default();
                let set = toml::from_str(&text).unwrap_or_default();
                let label = |clip: &str| crate::props::clip_label(game, clip);
                let bones = |clip: &str| crate::props::clip_bones(game, clip);
                view.motion_set = Some(MotionSetFields::new(ui, root, set, &label, &bones));
            }
            ItemKind::Asset(AssetKind::AnimationGraph) => {
                let text = std::fs::read_to_string(&file).unwrap_or_default();
                let graph = toml::from_str(&text).unwrap_or_default();
                let label = |clip: &str| crate::props::clip_label(game, clip);
                let bones = |clip: &str| crate::props::clip_bones(game, clip);
                view.graph = Some(GraphFields::new(ui, root, graph, &label, &bones));
            }
            ItemKind::Asset(AssetKind::GunHandling) => {
                let text = std::fs::read_to_string(&file).unwrap_or_default();
                let handling = toml::from_str(&text).unwrap_or_default();
                let label = |clip: &str| crate::props::clip_label(game, clip);
                let bones = |clip: &str| crate::props::clip_bones(game, clip);
                view.gun_handling = Some(GunHandlingFields::new(ui, root, handling, &label, &bones));
            }
            ItemKind::Asset(AssetKind::WorldGen) => {
                let text = std::fs::read_to_string(&file).unwrap_or_default();
                let world = voxear_terrain::generate::WorldGen::parse(&text).unwrap_or_default();
                view.world_gen = Some(crate::world_gen_inspector::WorldFields::new(ui, root, world));
            }
            ItemKind::Asset(AssetKind::Block) => {
                let text = std::fs::read_to_string(&file).unwrap_or_default();
                let block = voxear_terrain::blocks::block::BlockDef::parse(&text).unwrap_or_default();
                let db = game.content.db();
                let path_of = |reference: &str| {
                    let guid = game.content.parse(reference).ok()?.guid()?;
                    Some(db.get(guid)?.path.clone())
                };
                let carried = db.guid_of(&item.path).is_some_and(|guid| crate::block_props::placed_by(game, guid));
                view.block = Some(crate::block_inspector::BlockFields::new(ui, root, block, &path_of, carried));
            }
            ItemKind::Asset(AssetKind::Biome) => {
                let text = std::fs::read_to_string(&file).unwrap_or_default();
                let biome = voxear_terrain::generate::BiomeDef::parse(&text).unwrap_or_default();
                let db = game.content.db();
                let path_of = |reference: &str| {
                    let guid = game.content.parse(reference).ok()?.guid()?;
                    Some(db.get(guid)?.path.clone())
                };
                view.biome = Some(crate::biome_inspector::BiomeFields::new(ui, root, biome, &path_of));
            }
            ItemKind::Asset(AssetKind::Plant) => {
                let text = std::fs::read_to_string(&file).unwrap_or_default();
                let plant = voxear_terrain::blocks::plant::PlantDef::parse(&text).unwrap_or_default();
                let db = game.content.db();
                let path_of = |reference: &str| {
                    let guid = game.content.parse(reference).ok()?.guid()?;
                    Some(db.get(guid)?.path.clone())
                };
                view.plant = Some(crate::plant_inspector::PlantFields::new(ui, root, plant, &path_of));
            }
            ItemKind::Asset(AssetKind::VoxelPrint) => {
                let bytes = std::fs::read(&file).unwrap_or_default();
                let print = voxear_render::VoxelPrint::from_bytes(&bytes).ok();
                let db = game.content.db();
                let path_of = |reference: &str| {
                    let guid = game.content.parse(reference).ok()?.guid()?;
                    Some(db.get(guid)?.path.clone())
                };
                let fields = crate::voxel_print_inspector::VoxelPrintFields::new;
                view.voxel_print = Some(fields(ui, root, print.as_ref(), bytes.len(), &path_of));
            }
            ItemKind::Asset(AssetKind::Dimension) => {
                let text = std::fs::read_to_string(&file).unwrap_or_default();
                let read = voxear_engine::dimensions::DimensionFile::parse(&text, &item.path);
                let settings = read.map(|file| file.settings).unwrap_or_default();
                view.dimension = Some(crate::dimension_inspector::DimensionFields::new(ui, root, settings));
                objs(ui, root, "Objs", &file);
            }
            ItemKind::Asset(AssetKind::Particles) => particle_effect(ui, root, &file),
            ItemKind::Asset(AssetKind::SpriteSheet) => view.slice = sprite_sheet_rows(ui, root, game, &file),
            ItemKind::Asset(AssetKind::Tile) => tile_rows(ui, root, game, &file),
            ItemKind::Asset(AssetKind::SpriteAtlas) => sprite_atlas_rows(ui, root, game, &file),
            ItemKind::Asset(AssetKind::PromptIcons) => {
                let text = std::fs::read_to_string(&file).unwrap_or_default();
                let icons = toml::from_str(&text).unwrap_or_default();
                view.prompt_icons = Some(PromptIconsFields::new(ui, root, icons, game.content.db()));
            }
            ItemKind::Asset(AssetKind::Model) if box_model => box_model_rows(ui, root, &file),
            ItemKind::Asset(AssetKind::Model) => {
                let rows = part(ui, root, "Import Settings", "box");
                view.import = Some(ImportFields::model(ui, rows, &meta));
                let rows = part(ui, root, "Materials", "material");
                view.remaps = Some(ModelMaterials { rows, filled: false, parts: Vec::new(), extract: None });
                view.clips = Some((part(ui, root, "Clips", "play"), false, None));
            }
            ItemKind::Asset(AssetKind::Texture) => {
                let rows = part(ui, root, "Import Settings", "texture");
                view.import = Some(ImportFields::texture(ui, rows, &meta));
            }
            ItemKind::Asset(AssetKind::Sound) => {
                view.listen = Some((sound(ui, root, &file), false));
                let rows = part(ui, root, "Import Settings", "audio");
                view.import = Some(ImportFields::sound(ui, rows, &meta));
            }
            ItemKind::Script => {
                script(ui, root, item, types);
                code(ui, root, &file, "csharp", dark);
            }
            ItemKind::Asset(AssetKind::Ui) => code(ui, root, &file, "vui", dark),
            ItemKind::Asset(AssetKind::Shader) => {
                view.shader_state = shader(ui, root, game, &item.path);
                code(ui, root, &file, "slang", dark);
            }
            // A graph's state and properties as a shader's, and the Slang it compiles into.
            ItemKind::Asset(AssetKind::VoxShade) => {
                view.shader_state = shader(ui, root, game, &item.path);
                let found = game.content.shaders().shaders.iter().find(|shader| shader.path == item.path);
                let particles = game.content.shaders().particle_graphs.iter().find(|graph| graph.path == item.path);
                if let Some(graph) = particles {
                    particle_graph(ui, root, graph, dark);
                } else if found.is_none() {
                    sub_graph(ui, root, &file, dark);
                }
                if let Some(compiled) = found.map(|shader| shader.source.as_str()).filter(|source| !source.is_empty()) {
                    code_text(ui, root, compiled, "slang", dark);
                }
            }
            ItemKind::Asset(AssetKind::AssetTable) => code(ui, root, &file, "toml", dark),
            // As lighting settings are shown, a tab for each group: a row is empty where the pack leaves a setting
            // to the level.
            ItemKind::Asset(AssetKind::LookPack) => {
                let rows = part(ui, root, "Look Pack", "eye");
                let tabs = ui.panel(rows, Style::row());
                ui.add_class(tabs, "lighting-asset-tabs");
                let body = ui.panel(rows, Style::column());
                let mut fields = LightingFields::for_pack(ui, tabs, body);
                fields.set_pictures(ui, lighting_panel::pictures(game));
                fields.show_file(ui, &file);
                view.lighting = Some((fields, file.clone()));
                view.look_shader = Some((crate::look_shader_inspector::rows(ui, root, game, &file), file.clone()));
            }
            ItemKind::Asset(AssetKind::TexturePack) => {
                texture_pack_rows(ui, root, game, &file);
                code(ui, root, &file, "toml", dark);
            }
            // Its passes and options, then its manifest's text.
            ItemKind::Asset(AssetKind::ShaderPack) => {
                let guid = game.content.db().guid_of(&item.path);
                let reference = guid.map_or_else(|| item.path.clone(), |guid| guid.to_string());
                view.shader_pack = crate::shader_pack_inspector::rows(ui, root, &reference, &file);
                code(ui, root, &file, "toml", dark);
            }
            // Every setting to change in place, a tab for each group, not the file's text.
            ItemKind::Asset(AssetKind::Lighting) => {
                let rows = part(ui, root, "Lighting", "light");
                let tabs = ui.panel(rows, Style::row());
                ui.add_class(tabs, "lighting-asset-tabs");
                let body = ui.panel(rows, Style::column());
                let mut fields = LightingFields::new(ui, tabs, body);
                fields.set_pictures(ui, lighting_panel::pictures(game));
                fields.show_file(ui, &file);
                view.lighting = Some((fields, file.clone()));
            }
            ItemKind::Asset(AssetKind::Prefab) => objs(ui, root, "Objs", &file),
            ItemKind::Asset(AssetKind::Scene) => {
                view.scene_lighting = Some(scene_lighting(ui, root, game, &item.path));
                objs(ui, root, "Objs", &file);
            }
            ItemKind::Asset(AssetKind::Level) => {
                view.level = scenes(ui, root, &file, game);
                view.level_audio = Some(level_audio(ui, root, &file));
                view.bake = Some(sound_paths(ui, root, &item.path, game));
                view.bake_nav = Some(navigation_bake(ui, root, &item.path, game));
                view.far_meshes = Some(far_meshes(ui, root, &item.path, &file, game));
                view.bake_probes = Some(reflection_probes(ui, root, &item.path, game));
                view.bake_reverb = Some(reverb_probes(ui, root, &item.path, game));
            }
            ItemKind::Asset(AssetKind::Font) => font_sample(ui, root, game, &item.path),
            ItemKind::Asset(AssetKind::Strings) => {
                let read = std::fs::read_to_string(&file).map_err(anyhow::Error::from);
                match read.and_then(|text| StringTable::parse(&text)) {
                    Ok(table) => {
                        let languages = &game.project.file.localization.languages;
                        view.strings = Some(StringsFields::build(ui, root, table, languages, file.clone()));
                    }
                    Err(error) => {
                        text_row(ui, rows, "Error", &format!("{error:#}"));
                        code(ui, root, &file, "toml", dark);
                    }
                }
            }
            _ => {}
        }
        // What a server build leaves out, or ships without its pictures, can be kept whole there.
        if let ItemKind::Asset(kind) = item.kind
            && (kind == AssetKind::Model || !voxear_engine::content_build::server_reads(kind))
        {
            let rows = part(ui, root, "Builds", "globe");
            let row = prop(ui, rows, "Server builds");
            let toggle = ui.toggle(row, "", voxear_assets::BuildInclusion::read_meta(&meta).server);
            ui.set_tooltip(toggle, "Ship whole in dedicated server builds, which leave it out or trim it otherwise", None);
            view.server = Some((toggle, meta.clone()));
        }
        let opens = matches!(
            item.kind,
            ItemKind::Script
                | ItemKind::Asset(
                    AssetKind::Level
                        | AssetKind::Scene
                        | AssetKind::Dimension
                        | AssetKind::Prefab
                        | AssetKind::InputActions
                        | AssetKind::VoxShade
                )
        );
        if opens {
            let label = if item.kind == ItemKind::Script { "Open in Code Editor" } else { "Open" };
            let button = ui.button(root, label);
            ui.add_class(button, "add-component");
            view.open = Some(button);
        }
        view
    }

    /// Only an asset's fields to change, a material's, for where it shows
    /// outside the Inspector, as under its picture on a VoxDocs page. None
    /// for an asset without them.
    pub fn fields(ui: &mut Ui, root: NodeId, item: &ProjectItem, game: &Game) -> Option<Self> {
        if item.kind != ItemKind::Asset(AssetKind::Material) {
            return None;
        }
        let material = material(ui, root, &game.content.db().file(&item.path), game)?;
        Some(Self {
            item: item.clone(),
            open: None,
            material: Some(material),
            level: None,
            import: None,
            remaps: None,
            clips: None,
            motion_set: None,
            graph: None,
            gun_handling: None,
            world_gen: None,
            block: None,
            biome: None,
            plant: None,
            voxel_print: None,
            dimension: None,
            prompt_icons: None,
            preview: None,
            listen: None,
            strings: None,
            bake: None,
            bake_probes: None,
            bake_nav: None,
            bake_reverb: None,
            lighting: None,
            scene_lighting: None,
            shader_state: None,
            shader_pack: None,
            look_shader: None,
            level_audio: None,
            far_meshes: None,
            server: None,
            slice: None,
        })
    }

    /// What was asked of the editor this frame: Open, a material changed, a
    /// level's scenes, or a model's import settings applied.
    pub fn update(&mut self, ui: &mut Ui) -> Option<AssetAction> {
        if let Some(action) = self.lighting.as_mut().and_then(|(fields, _)| fields.update(ui)) {
            return Some(AssetAction::Lighting(action));
        }
        if let Some(action) = self.scene_lighting.as_mut().and_then(|panel| panel.update(ui)) {
            return Some(AssetAction::SceneLighting(self.item.path.clone(), action));
        }
        if self.open.is_some_and(|button| ui.clicked(button)) {
            return Some(AssetAction::Open(self.item.clone()));
        }
        if let Some(change) = self.shader_pack.as_mut().and_then(|fields| fields.update(ui)) {
            return Some(AssetAction::ShaderPack(change));
        }
        if let Some((fields, bake)) = self.far_meshes.as_mut() {
            if ui.clicked(*bake) {
                return Some(AssetAction::BakeFarMeshes(self.item.path.clone()));
            }
            if let Some(far) = fields.update(ui) {
                return Some(AssetAction::EditLevel(
                    self.item.path.clone(),
                    crate::level_files::LevelEdit::FarMeshes(far),
                ));
            }
        }
        if let Some(audio) = self.level_audio.as_mut().and_then(|fields| fields.update(ui)) {
            return Some(AssetAction::EditLevel(self.item.path.clone(), crate::level_files::LevelEdit::Audio(audio)));
        }
        if let Some((fields, file)) = self.look_shader.as_mut() {
            if let Some((path, value)) = fields.update(ui) {
                let written = value.map(|value| value.to_string().trim().to_string());
                return Some(AssetAction::LookShader(file.clone(), path, written));
            }
        }
        if let Some((toggle, meta)) = self.server.as_ref().filter(|(toggle, _)| ui.changed(*toggle)) {
            let server = ui.is_checked(*toggle);
            let written = voxear_assets::BuildInclusion { server }.write_meta(meta);
            return Some(AssetAction::Notice(match written {
                Ok(()) if server => format!("{} ships whole in server builds", self.item.path),
                Ok(()) => format!("Server builds go without {}", self.item.path),
                Err(error) => format!("Could not change {}: {error:#}", meta.display()),
            }));
        }
        if self.bake.is_some_and(|button| ui.clicked(button)) {
            return Some(AssetAction::BakePaths(self.item.path.clone()));
        }
        if let Some((grid, islands)) = self.slice
            && (ui.clicked(grid) || ui.clicked(islands))
        {
            return Some(AssetAction::SliceSprites { sheet: self.item.path.clone(), islands: ui.clicked(islands) });
        }
        if self.bake_nav.is_some_and(|button| ui.clicked(button)) {
            return Some(AssetAction::BakeNav(self.item.path.clone()));
        }
        if self.bake_probes.is_some_and(|button| ui.clicked(button)) {
            return Some(AssetAction::BakeProbes(self.item.path.clone()));
        }
        if self.bake_reverb.is_some_and(|button| ui.clicked(button)) {
            return Some(AssetAction::BakeReverb(self.item.path.clone()));
        }
        if let Some((listen, playing)) = self.listen
            && ui.clicked(listen.button)
        {
            return Some(if playing {
                AssetAction::StopListening
            } else {
                AssetAction::Listen(self.item.path.clone())
            });
        }
        if let Some(settings) = self.import.as_mut().and_then(|import| import.update(ui)) {
            return Some(AssetAction::Import(self.item.path.clone(), settings));
        }
        if let Some(action) = self.level.as_ref().and_then(|level| level.update(ui, &self.item.path)) {
            return Some(action);
        }
        if let Some(action) = self.remaps.as_ref().and_then(|remaps| remaps.update(ui, &self.item.path)) {
            return Some(action);
        }
        if let Some(fields) = self.motion_set.as_mut()
            && let Some(change) = fields.update(ui)
        {
            let (path, set) = (self.item.path.clone(), fields.set.clone());
            return Some(match change {
                SetChange::Typed => AssetAction::SaveMotionSet { path, set, rebuild: false },
                SetChange::Shape => AssetAction::SaveMotionSet { path, set, rebuild: true },
                SetChange::Browse(slot, anchor) => AssetAction::BrowseClip { set: path, slot, anchor },
                SetChange::Drop(slot, source) => AssetAction::DropClip { set: path, slot, source },
            });
        }
        if let Some(fields) = self.graph.as_mut()
            && let Some(change) = fields.update(ui)
        {
            let (path, graph) = (self.item.path.clone(), fields.graph.clone());
            return Some(match change {
                GraphChange::Typed => AssetAction::SaveGraph { path, graph, rebuild: false },
                GraphChange::Shape => AssetAction::SaveGraph { path, graph, rebuild: true },
                GraphChange::Browse(slot, anchor) => AssetAction::BrowseGraphClip { graph: path, slot, anchor },
                GraphChange::Drop(slot, source) => AssetAction::DropGraphClip { graph: path, slot, source },
            });
        }
        if let Some(fields) = self.gun_handling.as_mut()
            && let Some(change) = fields.update(ui)
        {
            let (path, handling) = (self.item.path.clone(), fields.handling.clone());
            return Some(match change {
                HandlingChange::Typed => AssetAction::SaveGunHandling { path, handling, rebuild: false },
                HandlingChange::Shape => AssetAction::SaveGunHandling { path, handling, rebuild: true },
                HandlingChange::Browse(field, anchor) => AssetAction::BrowseGunClip { handling: path, field, anchor },
                HandlingChange::Drop(field, source) => AssetAction::DropGunClip { handling: path, field, source },
            });
        }
        if let Some(fields) = self.world_gen.as_mut()
            && let Some(change) = fields.update(ui)
        {
            let path = self.item.path.clone();
            use crate::world_gen_inspector::WorldChange;
            let world = fields.world.clone();
            return Some(match change {
                WorldChange::Typed => AssetAction::SaveWorldGen { path, world, reshaped: false },
                WorldChange::Preset => AssetAction::SaveWorldGen { path, world, reshaped: true },
                WorldChange::OpenGraph => AssetAction::OpenGraph(path),
            });
        }
        if let Some(fields) = self.block.as_mut()
            && let Some(change) = fields.update(ui)
        {
            use crate::block_inspector::BlockChange;
            let (path, block) = (self.item.path.clone(), fields.block.clone());
            return Some(match change {
                BlockChange::Typed => AssetAction::SaveBlock { path, block, rebuild: false },
                BlockChange::Shape => AssetAction::SaveBlock { path, block, rebuild: true },
                BlockChange::Browse(field, anchor) => AssetAction::BrowseBlockRef { block: path, field, anchor },
                BlockChange::Drop(field, source) => AssetAction::DropBlockRef { block: path, field, source },
                BlockChange::Ping(path) => AssetAction::Ping(path),
                BlockChange::MakeItem => AssetAction::MakeBlockItem(path),
            });
        }
        if let Some(fields) = self.dimension.as_mut()
            && fields.update(ui)
        {
            return Some(AssetAction::SaveDimension(self.item.path.clone(), fields.settings.clone()));
        }
        if let Some(fields) = self.plant.as_mut()
            && let Some(change) = fields.update(ui)
        {
            use crate::plant_inspector::PlantChange;
            let (path, plant) = (self.item.path.clone(), fields.plant.clone());
            return Some(match change {
                PlantChange::Typed => AssetAction::SavePlant { path, plant, rebuild: false },
                PlantChange::Shape => AssetAction::SavePlant { path, plant, rebuild: true },
                PlantChange::Browse(field, anchor) => AssetAction::BrowsePlantRef { plant: path, field, anchor },
                PlantChange::Drop(field, source) => AssetAction::DropPlantRef { plant: path, field, source },
                PlantChange::Ping(path) => AssetAction::Ping(path),
            });
        }
        if let Some(change) = self.voxel_print.as_mut().and_then(|fields| fields.update(ui)) {
            use crate::voxel_print_inspector::PrintChange;
            let print = self.item.path.clone();
            return Some(match change {
                PrintChange::Browse(field, anchor) => AssetAction::BrowseVoxelPrintRef { print, field, anchor },
                PrintChange::Drop(field, source) => AssetAction::DropVoxelPrintRef { print, field, source },
                PrintChange::Ping(path) => AssetAction::Ping(path),
                PrintChange::Make(settings) => AssetAction::MakeVoxelPrint { path: print, settings },
                PrintChange::Materials(materials) => AssetAction::SetVoxelPrintMaterials { path: print, materials },
            });
        }
        if let Some(fields) = self.biome.as_mut()
            && let Some(change) = fields.update(ui)
        {
            use crate::biome_inspector::BiomeChange;
            let (path, biome) = (self.item.path.clone(), fields.biome.clone());
            return Some(match change {
                BiomeChange::Typed => AssetAction::SaveBiome { path, biome, rebuild: false },
                BiomeChange::Shape => AssetAction::SaveBiome { path, biome, rebuild: true },
                BiomeChange::Browse(field, anchor) => AssetAction::BrowseBiomeRef { biome: path, field, anchor },
                BiomeChange::Drop(field, source) => AssetAction::DropBiomeRef { biome: path, field, source },
                BiomeChange::Ping(path) => AssetAction::Ping(path),
            });
        }
        if let Some(change) = self.prompt_icons.as_mut().and_then(|fields| fields.update(ui)) {
            let icons = self.item.path.clone();
            return Some(match change {
                IconsChange::Browse(slot, anchor) => AssetAction::BrowsePromptIcon { icons, slot, anchor },
                IconsChange::Drop(slot, source) => AssetAction::DropPromptIcon { icons, slot, source },
            });
        }
        if let Some(settings) = self.clips.as_mut().and_then(|(_, _, fields)| fields.as_mut()?.update(ui)) {
            return Some(AssetAction::SaveClips(self.item.path.clone(), settings));
        }
        if let Some(strings) = self.strings.as_mut() {
            let path = self.item.path.clone();
            return match strings.update(ui)? {
                StringsChange::Typed => {
                    Some(AssetAction::SaveStrings { path, table: strings.table.clone(), rebuild: false })
                }
                StringsChange::Entries => {
                    Some(AssetAction::SaveStrings { path, table: strings.table.clone(), rebuild: true })
                }
                StringsChange::Refused(key) => Some(AssetAction::Notice(match key.is_empty() {
                    true => "A key cannot be empty".to_string(),
                    false => format!("Another entry has the key {key}"),
                })),
                StringsChange::Notice(notice) => Some(AssetAction::Notice(notice)),
            };
        }
        let fields = self.material.as_mut()?;
        let material = self.item.path.clone();
        match fields.shader.update(ui, &mut fields.data) {
            Some(ShaderEdit::BrowseShader(anchor)) => return Some(AssetAction::BrowseShader { material, anchor }),
            Some(ShaderEdit::DropShader(source)) => return Some(AssetAction::DropShader { material, source }),
            Some(ShaderEdit::Ping(path)) => return Some(AssetAction::Ping(path)),
            Some(ShaderEdit::BrowsePicture { property, anchor }) => {
                return Some(AssetAction::BrowseShaderPicture { material, property, anchor });
            }
            Some(ShaderEdit::DropPicture { property, source }) => {
                return Some(AssetAction::DropShaderPicture { material, property, source });
            }
            Some(ShaderEdit::Changed) => return Some(AssetAction::SaveMaterial(material, fields.data.clone())),
            None => {}
        }
        let (slot, path) = &fields.parent;
        if let Some(source) = ui.dropped_onto(slot.field) {
            return Some(AssetAction::DropParent { material, source });
        }
        if ui.clicked(slot.arrow) {
            return Some(AssetAction::BrowseParent { material, anchor: slot.field });
        }
        if let Some(path) = path.clone().filter(|_| ui.clicked(slot.field)) {
            return Some(AssetAction::Ping(path));
        }
        for (map, (slot, path)) in MaterialMap::ALL.into_iter().zip(&fields.maps) {
            let material = self.item.path.clone();
            if let Some(source) = ui.dropped_onto(slot.field) {
                return Some(AssetAction::DropMap { material, map, source });
            }
            if ui.clicked(slot.arrow) {
                return Some(AssetAction::BrowseMap { material, map, anchor: slot.field });
            }
            if let Some(path) = path.clone().filter(|_| ui.clicked(slot.field)) {
                return Some(AssetAction::Ping(path));
            }
        }
        let changed = fields.color.iter().chain(&fields.emissive)
            .chain([&fields.metallic, &fields.roughness, &fields.foliage, &fields.leaves, &fields.glass, &fields.ior])
            .chain([&fields.glow, &fields.glow_speed, &fields.displacement, &fields.detail])
            .chain([&fields.pixels, &fields.connected, &fields.acoustic])
            .chain([&fields.alpha_clip, &fields.threshold, &fields.two_sided])
            .chain(&fields.wind);
        if !changed.into_iter().any(|&field| ui.changed(field)) {
            return None;
        }
        let read = |field: NodeId, was: f32| ui.text(field).trim().parse::<f32>().unwrap_or(was);
        let data = &mut fields.data;
        for (i, field) in fields.color.iter().enumerate() {
            data.color[i] = read(*field, data.color[i]).clamp(0.0, 1.0);
        }
        for (i, field) in fields.emissive.iter().enumerate() {
            data.emissive[i] = read(*field, data.emissive[i]).max(0.0);
        }
        data.metallic = read(fields.metallic, data.metallic).clamp(0.0, 1.0);
        data.roughness = read(fields.roughness, data.roughness).clamp(0.0, 1.0);
        let foliage = ui.is_checked(fields.foliage);
        // Foliage that turns on or off brings its own wind, unless the wind was changed this frame.
        let [bend, flutter] = fields.wind;
        if ui.changed(bend) {
            data.wind_bend = Some(read(bend, data.wind_bend()).clamp(0.0, 4.0));
        }
        if ui.changed(flutter) {
            data.wind_flutter = Some(read(flutter, data.wind_flutter()).clamp(0.0, 4.0));
        }
        data.foliage = foliage;
        data.leaves = Leaves::ALL[ui.selected_option(fields.leaves).min(Leaves::ALL.len() - 1)];
        data.glow = Glow::ALL[ui.selected_option(fields.glow).min(Glow::ALL.len() - 1)];
        data.glow_speed = read(fields.glow_speed, data.glow_speed).clamp(0.0, 30.0);
        data.cutout = ui
            .is_checked(fields.alpha_clip)
            .then(|| read(fields.threshold, data.cutout.unwrap_or(ALPHA_THRESHOLD)).clamp(0.01, 1.0));
        data.two_sided = ui.is_checked(fields.two_sided);
        data.glass = ui.is_checked(fields.glass);
        (data.pixels, data.connected) = (ui.is_checked(fields.pixels), ui.is_checked(fields.connected));
        data.ior = read(fields.ior, data.ior).clamp(1.0, 3.0);
        let acoustic = ui.selected_option(fields.acoustic);
        data.acoustic = acoustic.checked_sub(1).and_then(|at| voxear_engine::physics::Acoustic::ALL.get(at)).copied();
        data.displacement = read(fields.displacement, data.displacement).clamp(-4.0, 4.0);
        data.detail = read(fields.detail, data.detail).clamp(1.0, 64.0);
        data.ground_blend = read(fields.ground, data.ground_blend).clamp(0.0, 10.0);
        let data = data.clone();
        fields.show_what_applies(ui);
        Some(AssetAction::SaveMaterial(self.item.path.clone(), data))
    }

    /// Sets the picture a map of the material shown reads, or none, and
    /// asks for the material to be saved.
    pub fn set_map(&mut self, ui: &mut Ui, map: MaterialMap, picture: Option<(AssetGuid, String)>) -> Option<AssetAction> {
        let fields = self.material.as_mut()?;
        let at = MaterialMap::ALL.iter().position(|&m| m == map)?;
        fields.data.set_map(map, picture.as_ref().map(|(guid, _)| *guid));
        let (slot, path) = &mut fields.maps[at];
        *path = picture.map(|(_, path)| path);
        show_slot(ui, *slot, path.as_deref(), "Texture");
        // A height map shows how far it moves the surface.
        fields.show_what_applies(ui);
        Some(AssetAction::SaveMaterial(self.item.path.clone(), fields.data.clone()))
    }

    /// Whether a model is shown whose clips wait to be read.
    pub fn wants_clips(&self) -> bool {
        self.clips.as_ref().is_some_and(|(_, filled, _)| !filled)
    }

    /// Lists the model's clips, each with how it moves and loops.
    pub fn fill_clips(&mut self, ui: &mut Ui, names: &[String], settings: ClipSettings) {
        let Some((rows, filled, fields)) = self.clips.as_mut() else { return };
        match names.is_empty() {
            true => text_row(ui, *rows, "Clips", "None"),
            false => *fields = Some(ClipFields::build(ui, *rows, names, settings)),
        }
        *filled = true;
    }

    /// The fields of the Voxel Print shown, if one is.
    pub fn voxel_print(&mut self) -> Option<&mut crate::voxel_print_inspector::VoxelPrintFields> {
        self.voxel_print.as_mut()
    }

    /// Whether a model is shown whose materials wait for it to load.
    pub fn wants_materials(&self) -> bool {
        self.remaps.as_ref().is_some_and(|remaps| !remaps.filled)
    }

    /// Lists the model's materials, by part and name, each with the
    /// `.material` its `.meta` remaps it to, and Extract Materials.
    pub fn fill_materials(&mut self, ui: &mut Ui, materials: &[(String, String)], remap: &MaterialRemap, db: &AssetDb) {
        let Some(remaps) = self.remaps.as_mut() else { return };
        for child in ui.children(remaps.rows) {
            ui.remove(child);
        }
        remaps.parts.clear();
        for (number, (part, name)) in materials.iter().enumerate() {
            let label = if name.is_empty() { format!("Material {number}") } else { name.clone() };
            let path = remap.get(part).and_then(|guid| db.get(guid)).map(|entry| entry.path.clone());
            let slot = slot(ui, remaps.rows, &label, "material");
            match &path {
                Some(path) => show_slot(ui, slot, Some(path), "Material"),
                // The model's own material, until a `.material` takes its place.
                None => {
                    ui.set_text(slot.label, &label);
                    ui.add_class(slot.field, "picker-embedded");
                    ui.set_tooltip(slot.field, EMBEDDED_TIP, None);
                }
            }
            let ping = path.clone().unwrap_or_else(|| self.item.path.clone());
            remaps.parts.push((part.clone(), slot, Some(ping)));
        }
        if materials.is_empty() {
            text_row(ui, remaps.rows, "Materials", "None");
        } else {
            let extract = ui.button(remaps.rows, "Extract Materials");
            ui.add_class(extract, "add-component");
            remaps.extract = Some(extract);
        }
        remaps.filled = true;
    }

    /// The material colour whose swatch was clicked, with the swatch and the
    /// colour as the picker shows it.
    pub fn color_clicked(&self, ui: &Ui) -> Option<(MaterialColor, NodeId, PickedColor)> {
        // A block's colour is picked as a material's is, and a biome's.
        if let Some((swatch, color)) = self.block.as_ref().and_then(|fields| fields.color_clicked(ui)) {
            return Some((MaterialColor::Base, swatch, color));
        }
        if let Some((swatch, color)) = self.biome.as_ref().and_then(|fields| fields.color_clicked(ui)) {
            return Some((MaterialColor::Base, swatch, color));
        }
        let fields = self.material.as_ref()?;
        if let Some((at, swatch, color)) = fields.shader.color_clicked(ui, &fields.data) {
            return Some((MaterialColor::Property(at), swatch, color));
        }
        let which = [MaterialColor::Base, MaterialColor::Emission];
        let (which, swatch) = which.into_iter().zip(fields.swatches).find(|&(_, swatch)| ui.clicked(swatch))?;
        Some((which, swatch, fields.picked(which)))
    }

    /// Sets a material colour from the colour picker, in its fields and
    /// swatch, and asks for the material to be saved.
    pub fn set_color(&mut self, ui: &mut Ui, which: MaterialColor, color: PickedColor) -> Option<AssetAction> {
        if let Some(fields) = self.block.as_mut() {
            fields.set_color(ui, color);
            let (path, block) = (self.item.path.clone(), fields.block.clone());
            return Some(AssetAction::SaveBlock { path, block, rebuild: false });
        }
        if let Some(fields) = self.biome.as_mut() {
            fields.set_color(ui, color);
            let (path, biome) = (self.item.path.clone(), fields.biome.clone());
            return Some(AssetAction::SaveBiome { path, biome, rebuild: false });
        }
        let fields = self.material.as_mut()?;
        let (values, targets) = match which {
            MaterialColor::Base => (color.srgb, &mut fields.data.color),
            MaterialColor::Emission => (color.to_linear(), &mut fields.data.emissive),
            MaterialColor::Property(at) => {
                fields.shader.set_color(ui, at, color, &mut fields.data);
                return Some(AssetAction::SaveMaterial(self.item.path.clone(), fields.data.clone()));
            }
        };
        *targets = values;
        let shown = if which == MaterialColor::Base { fields.color } else { fields.emissive };
        for (field, value) in shown.into_iter().zip(values) {
            ui.set_text(field, &number(value));
        }
        fields.show_swatches(ui);
        Some(AssetAction::SaveMaterial(self.item.path.clone(), fields.data.clone()))
    }

    /// Shows the material's colours in their swatches again, as after typing.
    pub fn show_swatches(&self, ui: &mut Ui) {
        if let Some(fields) = &self.material {
            fields.show_swatches(ui);
        }
    }

    /// The colour setting of lighting settings whose swatch was clicked.
    pub fn lighting_color_clicked(&self, ui: &Ui) -> Option<ColorClicked> {
        let scene = || self.scene_lighting.as_ref().and_then(|panel| panel.color_clicked(ui));
        self.lighting.as_ref().and_then(|(fields, _)| fields.color_clicked(ui)).or_else(scene)
    }

    /// Shows lighting settings, or a scene's lighting, again as they now
    /// are, after a change to them.
    pub fn refresh_lighting(&mut self, ui: &mut Ui, game: &Game) {
        if let Some((fields, file)) = &mut self.lighting {
            fields.set_pictures(ui, lighting_panel::pictures(game));
            fields.show_file(ui, file);
        }
        if let Some(panel) = &mut self.scene_lighting {
            show_scene_lighting(ui, panel, game, &self.item.path);
        }
    }

    /// Shows on a shader pack's page whether it is worn, how it compiled, and
    /// its options as worn.
    /// Shows how many of the open level's far mesh cells are out of date,
    /// on the Far Meshes of a level, the open one.
    pub fn show_far_stale(&mut self, ui: &mut Ui, game: &Game) {
        let Some((fields, _)) = &mut self.far_meshes else { return };
        let open = game.levels.current() == Some(self.item.path.as_str());
        let far = game.engine.world.resource::<voxear_render::FarMeshes>().filter(|_| open);
        fields.show_stale(ui, far.map_or(0, |far| far.stale.cells()));
    }

    pub fn show_shader_pack(&mut self, ui: &mut Ui, game: &Game) {
        if let Some(fields) = &mut self.shader_pack {
            fields.show(ui, game);
        }
    }

    /// Shows whether the project's shaders compiled, and if not, the error
    /// where it is this shader's.
    pub fn show_shader_state(&mut self, ui: &mut Ui, state: &voxear_render::CustomShaderState) {
        let path = self.item.path.clone();
        let Some((label, shown)) = &mut self.shader_state else { return };
        if shown == state {
            return;
        }
        *shown = state.clone();
        use voxear_render::CustomShaderState;
        let text = match state {
            CustomShaderState::None | CustomShaderState::Ready => "Compiled".to_string(),
            CustomShaderState::Compiling => "Compiling…".to_string(),
            // Slang names the file and line of each error; another shader's errors are its own.
            CustomShaderState::Failed(error) if error.contains(&path) => {
                let lines: Vec<&str> = error.lines().filter(|line| !line.trim().is_empty()).take(8).collect();
                lines.join("\n")
            }
            CustomShaderState::Failed(_) => "Another shader does not compile".to_string(),
        };
        ui.set_text(*label, &text);
        let failed = matches!(state, CustomShaderState::Failed(error) if error.contains(&path));
        ui.set_class(*label, "shader-error", failed);
    }

    /// Shows on a sound's button whether it is playing now: the editor plays
    /// one sound at a time, so another starting stops this one.
    pub fn show_listening(&mut self, ui: &mut Ui, playing: Option<&str>) {
        let Some((listen, shown)) = &mut self.listen else { return };
        let playing = playing == Some(self.item.path.as_str());
        if *shown != playing {
            *shown = playing;
            ui.set_text(listen.label, if playing { "Stop" } else { "Play" });
            ui.set_icon(listen.icon, if playing { "stop" } else { "play" });
        }
    }

    /// The large preview's frame, which takes drags to turn it, and its
    /// image, for an asset that has one.
    pub fn preview(&self) -> Option<(NodeId, NodeId)> {
        self.preview
    }

    pub fn item(&self) -> &ProjectItem {
        &self.item
    }

    /// A World Generator's own rows, when that is what it shows.
    pub fn world_fields(&mut self) -> Option<&mut crate::world_gen_inspector::WorldFields> {
        self.world_gen.as_mut()
    }
}

/// The asset's icon and name over its sections.
fn header(ui: &mut Ui, root: NodeId, item: &ProjectItem) {
    let header = ui.panel(root, Style::column());
    ui.add_class(header, "inspector-header");
    let top = ui.panel(header, Style::row());
    ui.add_class(top, "header-row");
    let tile = ui.panel(top, Style::row());
    ui.add_class(tile, "obj-tile");
    ui.icon(tile, icon(item.kind));
    let name = ui.add_label(top, if item.name.is_empty() { "Project" } else { &item.name });
    ui.add_class(name, "asset-name");
}

/// A section, headed by its icon and title, returning where its rows go.
pub(crate) fn part(ui: &mut Ui, root: NodeId, title: &str, icon: &str) -> NodeId {
    let line = ui.panel(root, Style::default());
    ui.add_class(line, "divider");
    let foldout = ui.foldout(root, title, true);
    ui.add_class(foldout, "section");
    ui.set_foldout_icon(foldout, icon);
    ui.foldout_content(foldout).expect("a foldout has content")
}

/// A particle effect's emitters: each by name, with what it draws with, how many particles it has room for and
/// whether it is simulated; or why its file could not be read.
fn particle_effect(ui: &mut Ui, root: NodeId, file: &std::path::Path) {
    let rows = part(ui, root, "Emitters", "particles");
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let effect = match voxear_render::ParticleEffect::from_toml(&text) {
        Ok(effect) => effect,
        Err(error) => return text_row(ui, rows, "Error", &error),
    };
    for emitter in &effect.emitters {
        let system = &emitter.system;
        let texture = match system.texture {
            voxear_render::ParticleTexture::Builtin(texture) => texture.name(),
            voxear_render::ParticleTexture::Asset(_) => "Picture",
        };
        let simulated = system.is_simulated();
        let room = if simulated { system.capacity() } else { system.slots() };
        let how = if simulated { "simulated" } else { "by age" };
        text_row(ui, rows, &emitter.name, &format!("{texture} · {room} · {how}"));
    }
    if effect.emitters.is_empty() {
        text_row(ui, rows, "Emitters", "None");
    }
}

/// What a texture pack says of itself and how much of the project it
/// draws, over its file's text: the blocks and materials it names that are
/// there, and how many it names that are not.
fn texture_pack_rows(ui: &mut Ui, root: NodeId, game: &Game, file: &std::path::Path) {
    let rows = part(ui, root, "Texture Pack", "image");
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let pack = match voxear_engine::texture_packs::TexturePackFile::parse(&text) {
        Ok(pack) => pack,
        Err(error) => return text_row(ui, rows, "Not read", &format!("{error:#}")),
    };
    text_row(ui, rows, "Description", if pack.description.is_empty() { "None" } else { &pack.description });
    text_row(ui, rows, "Pixels", if pack.pixels { "Sharp" } else { "Smooth" });
    // How many of those it names are in the project, and how many are not.
    let found = |named: &mut dyn Iterator<Item = &str>, kind: AssetKind| {
        let db = game.content.db();
        let is = |named: &str| {
            let guid = game.content.parse(named).ok().and_then(|parsed| parsed.guid());
            guid.and_then(|guid| db.get(guid)).is_some_and(|entry| entry.kind == kind)
        };
        let (there, missing): (Vec<&str>, Vec<&str>) = named.partition(|named| is(named));
        match missing.len() {
            0 => there.len().to_string(),
            missing => format!("{}, {missing} not found", there.len()),
        }
    };
    text_row(ui, rows, "Blocks", &found(&mut pack.blocks.iter().map(|entry| entry.block.as_str()), AssetKind::Block));
    let materials = &mut pack.materials.iter().map(|entry| entry.material.as_str());
    text_row(ui, rows, "Materials", &found(materials, AssetKind::Material));
    let grain = pack.grain.map(|grain| format!("{} px", grain.pixels));
    text_row(ui, rows, "Grain", grain.as_deref().unwrap_or("None"));
}

/// A box model's size on its sheet and in the world, and how much it is
/// made of.
fn box_model_rows(ui: &mut Ui, root: NodeId, file: &std::path::Path) {
    let rows = part(ui, root, "Box Model", "box");
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let model = match voxear_render::BoxModel::parse(&text) {
        Ok(model) => model,
        Err(error) => return text_row(ui, rows, "Not read", &format!("{error:#}")),
    };
    let boxes: usize = model.bones.iter().map(|bone| bone.boxes.len()).sum();
    text_row(ui, rows, "Scale", &format!("{} px per block", model.pixels_per_block));
    text_row(ui, rows, "Sheet", &format!("{} × {} px", model.sheet.width, model.sheet.height));
    text_row(ui, rows, "Bones", &model.bones.len().to_string());
    text_row(ui, rows, "Boxes", &boxes.to_string());
}

/// A font's languages, those whose text falls back to it, and lines in
/// it, as the game draws them.
fn font_sample(ui: &mut Ui, root: NodeId, game: &Game, path: &str) {
    let guid = game.content.db().guid_of(path).map(|guid| guid.to_string()).unwrap_or_default();
    let fonts = &game.project.file.localization.fonts;
    let languages: Vec<&str> = (fonts.iter())
        .filter(|(_, faces)| faces.iter().any(|face| *face == guid || face == path))
        .map(|(language, _)| language.as_str())
        .collect();
    let rows = part(ui, root, "Font", "edit");
    let face = voxear_ui::fonts::face(path);
    text_row(ui, rows, "Read", if face.is_loaded() { "Yes" } else { "No" });
    text_row(ui, rows, "Languages", &if languages.is_empty() { "None".to_string() } else { languages.join(", ") });
    let sample = ui.panel(root, Style::column());
    ui.add_class(sample, "font-sample");
    let sheet = format!(
        ".font-sample > Label {{ font-family: url(\"{path}\"); font-size: 22px; padding: 4px 12px; }}\n\
         .font-sample > Label.small {{ font-size: 14px; }}"
    );
    ui.add_sheet(sample, voxear_ui::StyleSheet::parse("Font.vss", &sheet));
    ui.add_label(sample, "The quick brown fox jumps over the lazy dog");
    let small = ui.add_label(sample, "ABCDEFGHIJKLM nopqrstuvwxyz 0123456789 ?!&@");
    ui.add_class(small, "small");
}

/// An asset's path, by its GUID, or None.
fn guid_path(game: &Game, guid: Option<voxear_assets::AssetGuid>) -> String {
    let path = guid.and_then(|guid| game.content.db().get(guid).map(|entry| entry.path.clone()));
    path.unwrap_or_else(|| "None".to_string())
}

/// A sprite sheet's picture and sprites, and the buttons that cut it: by a
/// grid of cells as large as a metre of it, or round each patch of pixels.
fn sprite_sheet_rows(ui: &mut Ui, root: NodeId, game: &Game, file: &std::path::Path) -> Option<(NodeId, NodeId)> {
    let rows = part(ui, root, "Sprite Sheet", "texture");
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let sheet = match voxear_engine::two_d::sheets::SpriteSheet::from_toml(&text) {
        Ok(sheet) => sheet,
        Err(error) => {
            text_row(ui, rows, "Not read", &format!("{error:#}"));
            return None;
        }
    };
    text_row(ui, rows, "Picture", &guid_path(game, sheet.picture));
    text_row(ui, rows, "Normal Map", &guid_path(game, sheet.normal_map));
    text_row(ui, rows, "Pixels Per Unit", &sheet.pixels_per_unit.to_string());
    text_row(ui, rows, "Filter", if sheet.filter == voxear_engine::two_d::sheets::SpriteFilter::Smooth { "Smooth" } else { "Point" });
    text_row(ui, rows, "Sprites", &sheet.sprites.len().to_string());
    for sprite in sheet.sprites.iter().take(64) {
        let [x, y, w, h] = sprite.rect;
        text_row(ui, rows, &format!("{} · {}", sprite.id, sprite.name), &format!("{w} × {h} at {x}, {y}"));
    }
    let cell = sheet.pixels_per_unit.round().max(1.0);
    let grid = ui.button(rows, "Slice by Grid");
    ui.add_class(grid, "add-component");
    ui.set_tooltip(grid, &format!("Cuts the picture into cells of {cell} by {cell} pixels, leaving out empty ones"), None);
    let islands = ui.button(rows, "Slice by Islands");
    ui.add_class(islands, "add-component");
    ui.set_tooltip(islands, "Cuts round each patch of pixels that are not see-through", None);
    Some((grid, islands))
}

/// A tile's kind and what it draws.
fn tile_rows(ui: &mut Ui, root: NodeId, game: &Game, file: &std::path::Path) {
    let rows = part(ui, root, "Tile", "grid");
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let tile = match voxear_engine::two_d::tiles::TileAsset::from_toml(&text) {
        Ok(tile) => tile,
        Err(error) => return text_row(ui, rows, "Not read", &format!("{error:#}")),
    };
    use voxear_engine::two_d::tiles::TileKind;
    text_row(ui, rows, "Kind", tile.kind.label());
    text_row(ui, rows, "Sprite", &crate::two_d_props::sprite_label(game, tile.sprite));
    text_row(ui, rows, "Collider", if tile.collider { "Yes" } else { "No" });
    match tile.kind {
        TileKind::Rule => text_row(ui, rows, "Rules", &tile.rules.len().to_string()),
        TileKind::Terrain => {
            text_row(ui, rows, "Priority", &tile.priority.to_string());
            match &tile.dual {
                Some(dual) => text_row(ui, rows, "Dual Set", &format!("{} from {}", guid_path(game, Some(dual.sheet)), dual.first)),
                None => {
                    text_row(ui, rows, "Roughness", &tile.roughness.to_string());
                    text_row(ui, rows, "Noise Scale", &format!("{} px", tile.noise_scale));
                }
            }
        }
        TileKind::Plain => {}
    }
}

/// A sprite atlas's sheets, packed together at build.
fn sprite_atlas_rows(ui: &mut Ui, root: NodeId, game: &Game, file: &std::path::Path) {
    let rows = part(ui, root, "Sprite Atlas", "layers");
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let atlas = match voxear_engine::two_d::atlases::SpriteAtlas::from_toml(&text) {
        Ok(atlas) => atlas,
        Err(error) => return text_row(ui, rows, "Not read", &format!("{error:#}")),
    };
    for (at, sheet) in atlas.sheets.iter().enumerate() {
        text_row(ui, rows, &format!("Sheet {}", at + 1), &guid_path(game, Some(*sheet)));
    }
    text_row(ui, rows, "Padding", &format!("{} px", atlas.padding));
    text_row(ui, rows, "Max Size", &format!("{} px", atlas.max_size));
}

fn text_row(ui: &mut Ui, rows: NodeId, label: &str, value: &str) {
    let row = prop(ui, rows, label);
    let value = ui.add_label(row, value);
    ui.add_class(value, "value");
}

/// Whether a level's sound paths are baked, and the button that bakes
/// them, which this returns.
fn sound_paths(ui: &mut Ui, root: NodeId, level: &str, game: &Game) -> NodeId {
    let rows = part(ui, root, "Sound Paths", "branch");
    let file = game.project.root.join(voxear_engine::acoustics::paths_file(level));
    let baked = std::fs::metadata(file).map(|meta| meta.len()).ok();
    text_row(
        ui,
        rows,
        "Paths",
        &baked.map_or_else(|| "Not baked".to_string(), |bytes| format!("Baked · {}", size(bytes))),
    );
    let button = ui.button(rows, "Bake Paths");
    ui.add_class(button, "add-component");
    button
}

/// Whether a level's nav mesh is baked, and the button that bakes it,
/// which this returns.
fn navigation_bake(ui: &mut Ui, root: NodeId, level: &str, game: &Game) -> NodeId {
    let rows = part(ui, root, "Navigation", "map-arrow");
    let file = game.project.root.join(voxear_engine::navigation::nav_file(level));
    let baked = std::fs::metadata(file).map(|meta| meta.len()).ok();
    text_row(
        ui,
        rows,
        "Nav Mesh",
        &baked.map_or_else(|| "Not baked".to_string(), |bytes| format!("Baked · {}", size(bytes))),
    );
    let button = ui.button(rows, "Bake Navigation");
    ui.add_class(button, "add-component");
    let tip = "Bakes where things can walk on the level's still colliders (neither triggers nor moved by physics), \
               for Nav Agents and Block Mobs on levels of models. Worlds of blocks need no bake";
    ui.set_tooltip(button, tip, None);
    button
}

/// A level's far mesh settings: whether they are drawn, its cells' size,
/// from how far, and each cell's triangle budget.
struct FarMeshFields {
    enabled: NodeId,
    cell_size: NodeId,
    distance: NodeId,
    triangles: NodeId,
    shown: voxear_render::FarMeshSettings,
    /// The row saying how many cells are out of date, shown while any are.
    stale: (NodeId, NodeId, usize),
}

/// A level's Far Meshes: its settings, whether they are baked, and the
/// button that bakes them.
fn far_meshes(ui: &mut Ui, root: NodeId, level: &str, file: &std::path::Path, game: &Game) -> (FarMeshFields, NodeId) {
    let read = std::fs::read_to_string(file).ok();
    let shown = read.and_then(|text| crate::level_files::far_meshes(&text).ok()).unwrap_or_default();
    let rows = part(ui, root, "Far Meshes", "globe");
    let tip = |ui: &mut Ui, row: NodeId, text: &str| {
        if let Some(&label) = ui.children(row).first() {
            ui.set_tooltip(label, text, None);
        }
    };
    let row = crate::inspector::prop(ui, rows, "Enabled");
    let enabled = ui.toggle(row, "", shown.enabled);
    tip(ui, row, "Draws each cell's far mesh in place of its Objs past the distance");
    let number = |ui: &mut Ui, label: &str, value: f32, text: &str| {
        let row = crate::inspector::prop(ui, rows, label);
        let field = ui.text_field(row, &crate::inspector::number(value));
        ui.add_class(field, "value-input");
        ui.add_class(field, "number-input");
        tip(ui, row, text);
        field
    };
    let cell_size = number(ui, "Cell Size", shown.cell_size, "How wide each square cell is, in metres");
    let distance = number(ui, "Distance", shown.distance, "Metres from the camera to a cell before its far mesh shows");
    let triangles = number(ui, "Triangles", shown.triangles as f32, "The most triangles a cell's far mesh has");
    let path = game.project.root.join(voxear_engine::far_meshes::far_meshes_file(level));
    let baked = std::fs::metadata(path).map(|meta| meta.len()).ok();
    let state = baked.map_or_else(|| "Not baked".to_string(), |bytes| format!("Baked · {}", size(bytes)));
    text_row(ui, rows, "Far Meshes", &state);
    let stale_row = prop(ui, rows, "Out of Date");
    let stale = ui.add_label(stale_row, "");
    ui.add_class(stale, "value");
    ui.set_visible(stale_row, false);
    let about = "Cells an Obj of which has moved, gone or changed since the bake: they draw their Objs till baked";
    tip(ui, stale_row, about);
    let button = ui.button(rows, "Bake Far Meshes");
    ui.add_class(button, "add-component");
    let about = "Merges the level's still models, cell by cell, into one simplified mesh for each material, \
                 drawn in place of them far off";
    ui.set_tooltip(button, about, None);
    let stale = (stale_row, stale, 0);
    (FarMeshFields { enabled, cell_size, distance, triangles, shown, stale }, button)
}

impl FarMeshFields {
    /// Shows `cells` out of date, the row hidden at none.
    fn show_stale(&mut self, ui: &mut Ui, cells: usize) {
        let (row, label, shown) = &mut self.stale;
        if *shown == cells {
            return;
        }
        *shown = cells;
        ui.set_visible(*row, cells > 0);
        ui.set_text(*label, &format!("{cells} {} · Bake", if cells == 1 { "cell" } else { "cells" }));
    }

    /// The settings as the rows now say, when one changed.
    fn update(&mut self, ui: &mut Ui) -> Option<voxear_render::FarMeshSettings> {
        let fields = [self.enabled, self.cell_size, self.distance, self.triangles];
        if !fields.iter().any(|&field| ui.changed(field)) {
            return None;
        }
        let number = |ui: &Ui, field: NodeId| ui.text(field).trim().parse::<f32>().ok();
        let far = voxear_render::FarMeshSettings {
            enabled: ui.is_checked(self.enabled),
            cell_size: number(ui, self.cell_size)?,
            distance: number(ui, self.distance)?,
            triangles: number(ui, self.triangles)?.max(0.0) as u32,
        }
        .bounded();
        (far != self.shown).then(|| {
            self.shown = far;
            far
        })
    }
}

/// Whether a level's reflection probes are baked, and the button that
/// bakes them, which this returns.
fn reflection_probes(ui: &mut Ui, root: NodeId, level: &str, game: &Game) -> NodeId {
    let rows = part(ui, root, "Reflection Probes", "globe");
    let file = game.project.root.join(voxear_engine::reflection_bakes::probes_file(level));
    let baked = std::fs::metadata(file).map(|meta| meta.len()).ok();
    text_row(
        ui,
        rows,
        "Probes",
        &baked.map_or_else(|| "Not baked".to_string(), |bytes| format!("Baked · {}", size(bytes))),
    );
    let button = ui.button(rows, "Bake Probes");
    ui.add_class(button, "add-component");
    button
}

/// Whether a level's reverb probes are baked and how many, its own
/// ray-traced audio over the project's, and the button that bakes them,
/// which this returns.
fn reverb_probes(ui: &mut Ui, root: NodeId, level: &str, game: &Game) -> NodeId {
    use voxear_engine::reverb_probes::{BakedReverb, reverb_file};
    let rows = part(ui, root, "Sound", "audio");
    let bytes = std::fs::read(game.project.root.join(reverb_file(level))).ok();
    let baked = bytes.as_deref().map(BakedReverb::read);
    let text = match baked {
        None => "Not baked".to_string(),
        Some(Ok(baked)) => format!("{} · {}", baked.probes(), size(bytes.map_or(0, |b| b.len() as u64))),
        Some(Err(_)) => "Bake again".to_string(),
    };
    text_row(ui, rows, "Reverb probes", &text);
    let file = std::fs::read_to_string(game.project.root.join(level)).ok();
    let own = file.and_then(|text| toml::from_str::<voxear_engine::LevelFile>(&text).ok()).and_then(|f| f.audio);
    let project = game.project.file.audio.sound_tracing();
    let settings = own.unwrap_or_default().over(project);
    let whose = if own.is_some_and(|own| !own.is_empty()) { "Level" } else { "Project" };
    let traced = if settings.on { format!("On · {}", settings.quality.label()) } else { "Off".to_string() };
    text_row(ui, rows, "Ray-traced", &format!("{traced} · {whose}"));
    let button = ui.button(rows, "Bake Reverb");
    ui.add_class(button, "add-component");
    button
}

/// What a sound file holds, and the button that plays it, which this
/// returns.
fn sound(ui: &mut Ui, root: NodeId, file: &std::path::Path) -> Listen {
    let rows = part(ui, root, "Sound", "audio");
    let extension = file.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    let read = std::fs::read(file).map_err(anyhow::Error::from);
    match read.and_then(|bytes| voxear_engine::audio::probe(&bytes, extension.as_deref())) {
        Ok(info) => {
            text_row(ui, rows, "Length", &length(info.seconds()));
            let channels = match info.channels {
                1 => "Mono".to_string(),
                2 => "Stereo".to_string(),
                more => format!("{more}, played as stereo"),
            };
            text_row(ui, rows, "Channels", &channels);
            text_row(ui, rows, "Sample rate", &format!("{} Hz", info.sample_rate));
        }
        Err(error) => text_row(ui, rows, "Problem", &format!("{error:#}")),
    }
    let button = ui.icon_button(rows, "play");
    ui.remove_class(button, "icon-button");
    ui.add_class(button, "listen");
    ui.set_name(button, "listen");
    let icon = ui.children(button)[0];
    let label = ui.add_label(button, "Play");
    Listen { button, icon, label }
}

/// A length as players show one: `0:04.2`, or `2:01` past a minute.
fn length(seconds: f64) -> String {
    let whole = seconds.max(0.0);
    let minutes = (whole / 60.0).floor();
    match minutes {
        0.0 => format!("0:{:04.1}", whole),
        _ => format!("{}:{:02}", minutes as u64, (whole - minutes * 60.0).floor() as u64),
    }
}

/// A material's values, to edit.
fn material(ui: &mut Ui, root: NodeId, file: &std::path::Path, game: &Game) -> Option<MaterialFields> {
    let text = std::fs::read_to_string(file).ok()?;
    let db = game.content.db();
    // A variant shows its parent's values where it sets none of its own.
    let parent_text = |guid| {
        let entry = db.get(guid).ok_or_else(|| anyhow::anyhow!("no material {guid}"))?;
        Ok(std::fs::read_to_string(db.file(&entry.path))?)
    };
    let data = voxear_engine::material_variants::resolve(&text, parent_text).ok()?;
    let rows = part(ui, root, "Material", "material");
    let parent_slot = slot(ui, rows, "Parent", "material");
    let parent_path = data.parent.and_then(|guid| db.get(guid)).map(|entry| entry.path.clone());
    show_slot(ui, parent_slot, parent_path.as_deref(), "Material");
    ui.set_tooltip(
        ui.parent(parent_slot.field).unwrap_or(parent_slot.field),
        "The material this one is a variant of: it takes that one's values where it sets none of its own",
        None,
    );
    // Built once the material's own rows are, so its section follows theirs; the Shader field goes first.
    let shader_row = ui.panel(rows, Style::column());
    let (color, color_swatch) = color_row(ui, rows, "Colour");
    let (emissive, emission_swatch) = color_row(ui, rows, "Emission");
    let row = prop(ui, rows, "Glow");
    let glow = ui.dropdown(row, &Glow::ALL.map(Glow::name), Glow::ALL.iter().position(|&g| g == data.glow).unwrap_or_default());
    ui.add_class(glow, "value-input");
    let one = |ui: &mut Ui, label: &str, value: f32| {
        let row = prop(ui, rows, label);
        let field = ui.text_field(row, &number(value));
        ui.add_class(field, "value-input");
        ui.add_class(field, "number-input");
        field
    };
    let glow_speed = one(ui, "Glow speed", data.glow_speed);
    let (metallic, roughness) = (one(ui, "Metallic", data.metallic), one(ui, "Roughness", data.roughness));
    for (fields, values) in [(&color, data.color), (&emissive, data.emissive)] {
        for (field, value) in fields.iter().zip(values) {
            ui.set_text(*field, &number(value));
        }
    }
    let labels = ["Colour Map", "Metallic Map", "Normal Map", "Emission Map", "Height Map", "Tint Mask"];
    let maps = MaterialMap::ALL.map(|map| {
        let at = MaterialMap::ALL.iter().position(|&m| m == map).unwrap_or_default();
        let slot = slot(ui, rows, labels[at], "texture");
        let path = data.map(map).and_then(|guid| db.get(guid)).map(|entry| entry.path.clone());
        show_slot(ui, slot, path.as_deref(), "Texture");
        (slot, path)
    });
    let (displacement, detail) = (one(ui, "Displacement", data.displacement), one(ui, "Detail", data.detail));
    let row = prop(ui, rows, "Sharp pixels");
    ui.set_tooltip(row, "Draws the colour map's pixels sharp however near, as pixel art is", None);
    let pixels = ui.toggle(row, "", data.pixels);
    ui.add_class(pixels, "checkbox");
    let row = prop(ui, rows, "Connected tiles");
    let tip = "Its maps are five tiles side by side, and a block's faces drawn with it join those of its kind \
               beside them: alone, filled, joined left and right, joined up and down, joined all round";
    ui.set_tooltip(row, tip, None);
    let connected = ui.toggle(row, "", data.connected);
    ui.add_class(connected, "checkbox");
    let row = prop(ui, rows, "Foliage");
    let foliage = ui.toggle(row, "", data.foliage);
    ui.add_class(foliage, "checkbox");
    let wind = [one(ui, "Wind bend", data.wind_bend()), one(ui, "Leaf flutter", data.wind_flutter())];
    let row = prop(ui, rows, "Leaves");
    let names = Leaves::ALL.map(Leaves::name);
    let leaves = ui.dropdown(row, &names, Leaves::ALL.iter().position(|&l| l == data.leaves).unwrap_or_default());
    ui.add_class(leaves, "value-input");
    let row = prop(ui, rows, "Alpha clip");
    let alpha_clip = ui.toggle(row, "", data.cutout.is_some());
    ui.add_class(alpha_clip, "checkbox");
    let threshold = one(ui, "Threshold", data.cutout.unwrap_or(ALPHA_THRESHOLD));
    let row = prop(ui, rows, "Two sided");
    let two_sided = ui.toggle(row, "", data.two_sided);
    ui.add_class(two_sided, "checkbox");
    let row = prop(ui, rows, "Glass");
    let glass = ui.toggle(row, "", data.glass);
    ui.add_class(glass, "checkbox");
    let ior = one(ui, "IOR", data.ior);
    let ground = one(ui, "Ground blend", data.ground_blend);
    let row = prop(ui, rows, "Acoustic");
    ui.set_tooltip(row, "What sound hears it as with ray-traced audio: By look guesses metal, glass or generic", None);
    let acoustics = voxear_engine::physics::Acoustic::ALL;
    let names: Vec<&str> = std::iter::once("By look").chain(acoustics.iter().map(|a| a.label())).collect();
    let picked = data.acoustic.and_then(|a| acoustics.iter().position(|&known| known == a)).map_or(0, |at| at + 1);
    let acoustic = ui.dropdown(row, &names, picked);
    ui.add_class(acoustic, "value-input");
    let swatches = [color_swatch, emission_swatch];
    let shader = ShaderFields::build(ui, (shader_row, root), &data, game.content.shaders(), db);
    let fields = MaterialFields {
        data,
        parent: (parent_slot, parent_path),
        color,
        metallic,
        roughness,
        emissive,
        swatches,
        maps,
        displacement,
        detail,
        pixels,
        connected,
        foliage,
        wind,
        leaves,
        glow,
        glow_speed,
        alpha_clip,
        threshold,
        two_sided,
        glass,
        ior,
        ground,
        acoustic,
        shader,
    };
    fields.show_swatches(ui);
    fields.show_what_applies(ui);
    Some(fields)
}

/// A row with a field naming an asset.
pub(crate) fn slot(ui: &mut Ui, rows: NodeId, label: &str, icon: &str) -> Slot {
    let row = prop(ui, rows, label);
    let field = ui.panel(row, Style::row());
    ui.add_class(field, "value-picker");
    ui.accept_drops(field, true);
    let icon = ui.icon(field, icon);
    ui.add_class(icon, "picker-icon");
    let label = ui.add_label(field, "");
    ui.add_class(label, "picker-label");
    let arrow = ui.icon_button(field, "chevron-down");
    ui.add_class(arrow, "picker-arrow");
    Slot { field, arrow, icon, label }
}

/// Shows the asset at `path` in a slot by its name, or none of `kind`.
pub(crate) fn show_slot(ui: &mut Ui, slot: Slot, path: Option<&str>, kind: &str) {
    let name = path.map(|path| path.rsplit('/').next().unwrap_or(path));
    let name = name.map(|name| name.rsplit_once('.').map_or(name, |(stem, _)| stem));
    ui.set_text(slot.label, &name.map_or_else(|| format!("None ({kind})"), str::to_string));
    ui.set_visible(slot.icon, path.is_some());
}

impl ModelMaterials {
    /// What was asked this frame of the model at `model`: a material's
    /// field clicked, its arrow, something dropped on it, or Extract
    /// Materials.
    fn update(&self, ui: &mut Ui, model: &str) -> Option<AssetAction> {
        let model = model.to_string();
        if self.extract.is_some_and(|button| ui.clicked(button)) {
            return Some(AssetAction::ExtractMaterials(model));
        }
        for (part, slot, path) in &self.parts {
            let part = part.clone();
            if let Some(source) = ui.dropped_onto(slot.field) {
                return Some(AssetAction::DropRemap { model, part, source });
            }
            if ui.clicked(slot.arrow) {
                return Some(AssetAction::BrowseRemap { model, part, anchor: slot.field });
            }
            if let Some(path) = path.clone().filter(|_| ui.clicked(slot.field)) {
                return Some(AssetAction::Ping(path));
            }
        }
        None
    }
}

impl MaterialFields {
    /// Hides the rows that do nothing as the material stands: glow speed
    /// for a steady glow, leaves for what is not foliage, the threshold for
    /// what does not clip, and the index of refraction for what is not glass.
    fn show_what_applies(&self, ui: &mut Ui) {
        let rows = [
            (self.glow_speed, self.data.glow != Glow::Steady),
            (self.leaves, self.data.foliage),
            (self.threshold, self.data.cutout.is_some()),
            (self.ior, self.data.glass),
            (self.displacement, self.data.height_map.is_some()),
            (self.detail, self.data.height_map.is_some()),
        ];
        for (field, applies) in rows {
            if let Some(row) = ui.parent(field) {
                ui.set_visible(row, applies);
            }
        }
    }

    /// A colour as the picker edits it: the colour as it is, the emission
    /// split into a colour and its intensity.
    fn picked(&self, which: MaterialColor) -> PickedColor {
        match which {
            MaterialColor::Emission => PickedColor::from_linear(self.data.emissive),
            MaterialColor::Base | MaterialColor::Property(_) => PickedColor::srgb(self.data.color),
        }
    }

    fn show_swatches(&self, ui: &mut Ui) {
        for (which, swatch) in [MaterialColor::Base, MaterialColor::Emission].into_iter().zip(self.swatches) {
            ui.set_inline_style(swatch, &format!("background-color: {}", self.picked(which).hex()));
        }
    }
}

/// The behaviour a script declares, by its file's name, with its fields and
/// what they start as.
fn script(ui: &mut Ui, root: NodeId, item: &ProjectItem, types: &ScriptTypes) {
    let class = item.name.trim_end_matches(".cs");
    let Some(behaviour) = types.behaviours.iter().find(|b| b.short_name() == class) else {
        let rows = part(ui, root, "Script", "code");
        text_row(ui, rows, "Behaviour", "None that the last build describes");
        return;
    };
    let rows = part(ui, root, &behaviour.name, "code");
    if behaviour.fields.is_empty() {
        text_row(ui, rows, "Fields", "None");
    }
    for field in &behaviour.fields {
        let value = field.default.as_ref().map_or("None".to_string(), |v| v.to_string());
        text_row(ui, rows, &crate::props::nice_name(&field.name), &value);
    }
}

/// A file's text, as a code editor colours it: the first lines of it, with
/// how many more there are, so a long file does not make the Inspector slow.
fn code(ui: &mut Ui, root: NodeId, file: &std::path::Path, language: &str, dark: bool) {
    let Ok(text) = std::fs::read_to_string(file) else { return };
    code_text(ui, root, &text, language, dark);
}

/// Code shown as `code` shows a file's.
fn code_text(ui: &mut Ui, root: NodeId, text: &str, language: &str, dark: bool) {
    let lines: Vec<&str> = text.lines().collect();
    let shown = lines[..lines.len().min(CODE_LINES)].join("\n");
    let rows = part(ui, root, "Code", "code");
    let code = ui.rich_label(
        rows,
        &voxear_docs::highlight::colored(language, &voxear_docs::highlight::expand_tabs(&shown), dark),
    );
    ui.add_class(code, "code-preview");
    if lines.len() > CODE_LINES {
        let more = ui.add_label(rows, &format!("… {} more lines", lines.len() - CODE_LINES));
        ui.add_class(more, "asset-line");
    }
}

/// The Objs a prefab or scene holds, by name.
fn objs(ui: &mut Ui, root: NodeId, title: &str, file: &std::path::Path) {
    let Ok(text) = std::fs::read_to_string(file) else { return };
    let Ok(table) = text.parse::<toml::Table>() else { return };
    let names: Vec<String> = table
        .get("obj")
        .and_then(|objs| objs.as_array())
        .map(|objs| objs.iter().filter_map(|o| o.get("name")?.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let rows = part(ui, root, &format!("{title} · {}", names.len()), "obj");
    for name in names.iter().take(64) {
        let row = ui.add_label(rows, name);
        ui.add_class(row, "asset-line");
    }
}

/// A scene's lighting, as the Lighting page shows the open scene's: the
/// lighting settings it names, picked from a menu, and below, a tab for each
/// group of their settings.
fn scene_lighting(ui: &mut Ui, root: NodeId, game: &Game, path: &str) -> LightingPanel {
    let rows = part(ui, root, "Lighting", "light");
    let top = ui.panel(rows, Style::column());
    let tabs = ui.panel(rows, Style::row());
    ui.add_class(tabs, "lighting-asset-tabs");
    let body = ui.panel(rows, Style::column());
    let mut panel = LightingPanel::new(ui, top, tabs, body);
    show_scene_lighting(ui, &mut panel, game, path);
    panel
}

fn show_scene_lighting(ui: &mut Ui, panel: &mut LightingPanel, game: &Game, path: &str) {
    let (current, own) = match lighting_panel::scene_lighting(game, path) {
        Ok((current, own)) => (current, Ok(own)),
        Err(error) => (None, Err(error)),
    };
    let open = game.levels.own_scene_path() == Some(path);
    panel.show_scene(ui, game, current, own, open);
}

/// A shader's name, functions and properties, as it declares them, and its
/// state, which the editor fills in; or why it does not read. Returns the
/// state's label.
fn shader(ui: &mut Ui, root: NodeId, game: &Game, path: &str) -> Option<(NodeId, voxear_render::CustomShaderState)> {
    let found = game.content.shaders().shaders.iter().find(|shader| shader.path == path)?;
    let rows = part(ui, root, "Shader", "shader");
    let info = match &found.info {
        Ok(info) => info,
        Err(error) => {
            text_row(ui, rows, "Error", error);
            return None;
        }
    };
    text_row(ui, rows, "Name", &info.name);
    let mut does = Vec::new();
    if info.unlit {
        does.push("Unlit");
    }
    for (has, name) in [(info.surface, "Surface"), (info.vertex, "Vertex"), (info.light, "Light"), (info.ui, "UI"), (info.look, "Look")] {
        if has {
            does.push(name);
        }
    }
    text_row(ui, rows, "Functions", &does.join(", "));
    let row = prop(ui, rows, "State");
    let label = ui.add_label(row, "");
    ui.add_class(label, "value");
    if !info.properties.is_empty() {
        let rows = part(ui, root, "Properties", "shader");
        for property in &info.properties {
            text_row(ui, rows, &property.name, &kind_label(property.kind));
        }
    }
    // Never a state the renderer has, so the first frame shows its own.
    Some((label, voxear_render::CustomShaderState::Failed(String::new())))
}

/// A VoxShade particle graph: which stages it has, whether it compiles,
/// and the Slang it compiles into.
fn particle_graph(ui: &mut Ui, root: NodeId, graph: &voxear_engine::shaders::ParticleGraph, dark: bool) {
    let rows = part(ui, root, "Particle Graph", "particles");
    if let Some(error) = &graph.error {
        text_row(ui, rows, "Error", error);
        return;
    }
    let stages: Vec<&str> = [(graph.update, "Update"), (graph.look, "Look")]
        .into_iter()
        .filter(|(has, _)| *has)
        .map(|(_, name)| name)
        .collect();
    text_row(ui, rows, "Stages", &stages.join(", "));
    text_row(ui, rows, "Simulated", if graph.update { "Yes, for its Update" } else { "No" });
    code_text(ui, root, &graph.source, "slang", dark);
}

/// A VoxShade sub-graph: its name, inputs and outputs, and its work as a
/// Slang function of them.
fn sub_graph(ui: &mut Ui, root: NodeId, file: &std::path::Path, dark: bool) {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let Ok(graph) = voxear_voxshade::Graph::from_toml(&text) else { return };
    let rows = part(ui, root, "Sub-graph", "nodes");
    text_row(ui, rows, "Name", &graph.name);
    let pins = |pins: &[voxear_voxshade::Pin]| {
        let listed: Vec<String> = pins.iter().map(|pin| format!("{} ({})", pin.name, pin.ty.name())).collect();
        if listed.is_empty() { "None".to_string() } else { listed.join(", ") }
    };
    text_row(ui, rows, "Inputs", &pins(&graph.inputs));
    text_row(ui, rows, "Outputs", &pins(&graph.outputs));
    if let Ok(compiled) = voxear_voxshade::compile(&graph) {
        code_text(ui, root, &compiled.source, "slang", dark);
    }
}

/// A property's kind as the shader's Inspector names it.
fn kind_label(kind: voxear_engine::shaders::PropertyKind) -> String {
    use voxear_engine::shaders::PropertyKind;
    match kind {
        PropertyKind::Float => "Number",
        PropertyKind::Float2 => "Vector 2",
        PropertyKind::Float3 => "Vector 3",
        PropertyKind::Float4 => "Vector 4",
        PropertyKind::Color { alpha: false } => "Colour",
        PropertyKind::Color { alpha: true } => "Colour and alpha",
        PropertyKind::Toggle => "Toggle",
        PropertyKind::Picture => "Picture",
    }
    .to_string()
}

/// The level a level stands on, and its own scenes, to change.
/// A level's own ray-traced audio, each row the project's where it leaves
/// it: whether sound is traced by rays, how finely, and its budget.
struct LevelAudioFields {
    traced: NodeId,
    quality: NodeId,
    budget: NodeId,
    shown: voxear_engine::sound_tracing::LevelAudio,
}

const PROJECTS_OWN: &str = "Project's";

fn level_audio(ui: &mut Ui, root: NodeId, file: &std::path::Path) -> LevelAudioFields {
    use voxear_engine::sound_tracing::RayQualityName;
    let read = std::fs::read_to_string(file).ok();
    let shown = read.and_then(|text| crate::level_files::audio(&text).ok()).unwrap_or_default();
    let rows = part(ui, root, "Audio", "audio");
    let tip = |ui: &mut Ui, row: NodeId, text: &str| {
        if let Some(&label) = ui.children(row).first() {
            ui.set_tooltip(label, text, None);
        }
    };
    let row = crate::inspector::prop(ui, rows, "Ray Traced");
    let on = match shown.ray_traced {
        None => 0,
        Some(true) => 1,
        Some(false) => 2,
    };
    let traced = ui.dropdown(row, &[PROJECTS_OWN, "On", "Off"], on);
    ui.add_class(traced, "value-choice");
    tip(ui, row, "Whether sound in this level is traced by rays on the GPU, over Project Settings' Audio");
    let row = crate::inspector::prop(ui, rows, "Ray Quality");
    let at = match shown.ray_quality {
        None => 0,
        Some(RayQualityName::Low) => 1,
        Some(RayQualityName::Medium) => 2,
        Some(RayQualityName::High) => 3,
    };
    let quality = ui.dropdown(row, &[PROJECTS_OWN, "Low", "Medium", "High"], at);
    ui.add_class(quality, "value-choice");
    tip(ui, row, "How many rays at most");
    let row = crate::inspector::prop(ui, rows, "Ray Budget");
    let text = shown.ray_budget.map(crate::inspector::number).unwrap_or_default();
    let budget = ui.text_field(row, &text);
    ui.add_class(budget, "value-input");
    ui.add_class(budget, "number-input");
    tip(ui, row, "The most GPU time a frame, in milliseconds; empty for the project's");
    LevelAudioFields { traced, quality, budget, shown }
}

impl LevelAudioFields {
    /// The level's audio as the rows now say, when one changed.
    fn update(&mut self, ui: &mut Ui) -> Option<voxear_engine::sound_tracing::LevelAudio> {
        use voxear_engine::sound_tracing::RayQualityName;
        if !(ui.changed(self.traced) || ui.changed(self.quality) || ui.changed(self.budget)) {
            return None;
        }
        let budget = ui.text(self.budget).trim().to_string();
        let audio = voxear_engine::sound_tracing::LevelAudio {
            ray_traced: [None, Some(true), Some(false)].get(ui.selected_option(self.traced)).copied().flatten(),
            ray_quality: [None, Some(RayQualityName::Low), Some(RayQualityName::Medium), Some(RayQualityName::High)]
                .get(ui.selected_option(self.quality))
                .copied()
                .flatten(),
            ray_budget: match budget.is_empty() {
                true => None,
                false => Some(budget.parse::<f32>().ok()?.max(0.0)),
            },
        };
        (audio != self.shown).then(|| {
            self.shown = audio;
            audio
        })
    }
}

fn scenes(ui: &mut Ui, root: NodeId, file: &std::path::Path, game: &Game) -> Option<LevelFields> {
    let text = std::fs::read_to_string(file).ok()?;
    let table = text.parse::<toml::Table>().ok()?;
    let entries = level_files::entries(&text).ok()?;
    let rows = part(ui, root, "Scenes", "scene");
    let stands_on = slot(ui, rows, "Stands on", "level");
    let base = table.get("stands_on").and_then(|v| v.as_str()).map(|base| asset_path(game, base));
    show_slot(ui, stands_on, base.as_deref(), "Level");
    let list = collection::collection(ui, rows, entries.len(), true, Some("Add Scene"));
    let mut scenes = Vec::new();
    for (place, entry) in entries.iter().enumerate() {
        let found = game.content.parse(&entry.scene).ok().and_then(|r| r.guid()).and_then(|g| game.content.db().get(g));
        let path = found.map_or_else(|| entry.scene.clone(), |found| found.path.clone());
        let item = collection::item(ui, list.items, place, true);
        let row = item.body;
        ui.add_class(row, "level-scene");
        let top = ui.panel(row, Style::row());
        ui.add_class(top, "level-scene-top");
        let field = ui.panel(top, Style::row());
        ui.add_class(field, "value-picker");
        ui.accept_drops(field, true);
        let icon = ui.icon(field, "scene");
        ui.add_class(icon, "picker-icon");
        let name = path.rsplit('/').next().unwrap_or(&path);
        let name = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
        let label = ui.add_label(field, &if found.is_some() { name.to_string() } else { format!("Missing ({name})") });
        ui.add_class(label, "picker-label");
        let arrow = ui.icon_button(field, "chevron-down");
        ui.add_class(arrow, "picker-arrow");
        let remove = item.remove.expect("a level's scenes can be taken out");
        let flags = ui.panel(row, Style::row());
        ui.add_class(flags, "level-scene-flags");
        let mut check = |label: &str, on: bool| {
            let toggle = ui.toggle(flags, label, on);
            ui.add_class(toggle, "checkbox");
            ui.add_class(toggle, "level-flag");
            toggle
        };
        let (active, required) = (check("Active", entry.active), check("Required", entry.required));
        let reload = check("Reload", entry.reload);
        let group = ui.panel(flags, Style::row());
        ui.add_class(group, "level-weight-group");
        let label = ui.add_label(group, "Weight");
        ui.add_class(label, "level-weight-label");
        let weight = ui.text_field(group, &number(entry.weight));
        for class in ["value-input", "number-input", "level-weight"] {
            ui.add_class(weight, class);
        }
        let weight = (weight, entry.weight);
        scenes.push(SceneRow { field, arrow, path, active, required, reload, weight, remove });
    }
    let add = list.add.expect("a level takes scenes");
    ui.accept_drops(add, true);
    let stands_on = (stands_on, base.filter(|_| found_base(game, &table)));
    Some(LevelFields { stands_on, items: list.items, scenes, add })
}

/// Whether the level a level's file says it stands on is in the project.
fn found_base(game: &Game, table: &toml::Table) -> bool {
    let Some(base) = table.get("stands_on").and_then(|v| v.as_str()) else { return false };
    let db = game.content.db();
    base.parse().ok().and_then(|guid| db.get(guid)).is_some() || db.guid_of(base).is_some()
}

impl LevelFields {
    /// What was asked this frame of the level at `level`: a scene's field
    /// clicked, its arrow, or something dropped on it; Add Scene clicked or
    /// dropped on; a box ticked, or a scene taken out. The active box is
    /// ticked on another scene to move it; ticked off, it stays, as one
    /// scene is always the active one.
    fn update(&self, ui: &mut Ui, level: &str) -> Option<AssetAction> {
        let level = level.to_string();
        let edit = |edit: LevelEdit| Some(AssetAction::EditLevel(level.clone(), edit));
        let (base, base_path) = &self.stands_on;
        if let Some(source) = ui.dropped_onto(base.field) {
            return Some(AssetAction::DropStandsOn { level, source });
        }
        if ui.clicked(base.arrow) {
            return Some(AssetAction::BrowseStandsOn { level, anchor: base.field });
        }
        if let Some(path) = base_path.clone().filter(|_| ui.clicked(base.field)) {
            return Some(AssetAction::Ping(path));
        }
        if let Some(source) = ui.dropped_onto(self.add) {
            return Some(AssetAction::DropScene { level, at: None, source });
        }
        if ui.clicked(self.add) {
            return Some(AssetAction::BrowseScene { level, at: None, anchor: self.add });
        }
        if let Some((from, to)) = collection::moved(ui, self.items) {
            return edit(LevelEdit::Move { from, to });
        }
        for (at, scene) in self.scenes.iter().enumerate() {
            if let Some(source) = ui.dropped_onto(scene.field) {
                return Some(AssetAction::DropScene { level, at: Some(at), source });
            }
            // The arrow first, as a click on it is a click on the field too.
            if ui.clicked(scene.arrow) {
                return Some(AssetAction::BrowseScene { level, at: Some(at), anchor: scene.field });
            }
            if ui.clicked(scene.field) {
                return Some(AssetAction::Ping(scene.path.clone()));
            }
            if ui.changed(scene.active) {
                if ui.is_checked(scene.active) {
                    return edit(LevelEdit::Activate(at));
                }
                ui.set_checked(scene.active, true);
            }
            if ui.changed(scene.required) {
                return edit(LevelEdit::Require(at, ui.is_checked(scene.required)));
            }
            if ui.changed(scene.reload) {
                return edit(LevelEdit::Reload(at, ui.is_checked(scene.reload)));
            }
            if ui.clicked(scene.remove) {
                return edit(LevelEdit::Remove(at));
            }
            // A weight is written once typed: on Enter, or when the field is left.
            let (field, shown) = scene.weight;
            let typed = ui.text(field).trim().parse::<f32>().ok().filter(|w| w.is_finite() && *w >= 0.0);
            let done = ui.submitted(field) || ui.focused() != Some(field);
            if let Some(weight) = typed.filter(|&weight| done && weight != shown) {
                return edit(LevelEdit::Weight(at, weight));
            }
        }
        None
    }
}

/// A GUID as the path it names, or a path as it is.
fn asset_path(game: &Game, reference: &str) -> String {
    reference
        .parse()
        .ok()
        .and_then(|guid| game.content.db().path(guid))
        .map_or_else(|| reference.to_string(), |path| path.display().to_string())
}

fn kind_name(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Folder => "Folder",
        ItemKind::Script => "C# script",
        ItemKind::Asset(AssetKind::Level) => "Level",
        ItemKind::Asset(AssetKind::Scene) => "Scene",
        ItemKind::Asset(AssetKind::Dimension) => "Dimension",
        ItemKind::Asset(AssetKind::Prefab) => "Prefab",
        ItemKind::Asset(AssetKind::Model) => "Model",
        ItemKind::Asset(AssetKind::Material) => "Material",
        ItemKind::Asset(AssetKind::Texture) => "Texture",
        ItemKind::Asset(AssetKind::Ui) => "UI document",
        ItemKind::Asset(AssetKind::Sound) => "Sound",
        ItemKind::Asset(AssetKind::InputActions) => "Input actions",
        ItemKind::Asset(AssetKind::Strings) => "String table",
        ItemKind::Asset(AssetKind::Font) => "Font",
        ItemKind::Asset(AssetKind::AssetTable) => "Asset table",
        ItemKind::Asset(AssetKind::Paths) => "Sound paths",
        ItemKind::Asset(AssetKind::ReflectionProbes) => "Reflection probes",
        ItemKind::Asset(AssetKind::Lightmaps) => "Baked lighting",
        ItemKind::Asset(AssetKind::LightProfile) => "IES light profile",
        ItemKind::Asset(AssetKind::Lighting) => "Lighting settings",
        ItemKind::Asset(AssetKind::LookPack) => "Look pack",
        ItemKind::Asset(AssetKind::ShaderPack) => "Shader pack",
        ItemKind::Asset(AssetKind::TexturePack) => "Texture pack",
        ItemKind::Asset(AssetKind::Shader) => "Shader",
        ItemKind::Asset(AssetKind::VoxShade) => "VoxShade",
        ItemKind::Asset(AssetKind::MotionSet) => "Motion Set",
        ItemKind::Asset(AssetKind::AnimationGraph) => "Animation Graph",
        ItemKind::Asset(AssetKind::GunHandling) => "Gun Handling",
        ItemKind::Asset(AssetKind::Particles) => "Particle Effect",
        ItemKind::Asset(AssetKind::PromptIcons) => "Prompt Icons",
        ItemKind::Asset(AssetKind::Data) => "Data asset",
        ItemKind::Asset(AssetKind::Terrain) => "Terrain",
        ItemKind::Asset(AssetKind::WorldGen) => "World Generator",
        ItemKind::Asset(AssetKind::BlockWorld) => "Block World",
        ItemKind::Asset(AssetKind::Block) => "Block",
        ItemKind::Asset(AssetKind::Biome) => "Biome",
        ItemKind::Asset(AssetKind::Structure) => "Structure",
        ItemKind::Asset(AssetKind::Plant) => "Plant",
        ItemKind::Asset(AssetKind::VoxModel) => "Block Model",
        ItemKind::Asset(AssetKind::VoxelPrint) => "Voxel Print",
        ItemKind::Asset(AssetKind::SpriteSheet) => "Sprite Sheet",
        ItemKind::Asset(AssetKind::Tile) => "Tile",
        ItemKind::Asset(AssetKind::SpriteAtlas) => "Sprite Atlas",
    }
}

fn icon(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Folder => "folder",
        ItemKind::Script => "code",
        ItemKind::Asset(AssetKind::Level) => "level",
        ItemKind::Asset(AssetKind::Scene) => "scene",
        ItemKind::Asset(AssetKind::Dimension) => "globe",
        ItemKind::Asset(AssetKind::Prefab) => "cube",
        ItemKind::Asset(AssetKind::Model) => "box",
        ItemKind::Asset(AssetKind::Material) => "material",
        ItemKind::Asset(AssetKind::Texture) => "texture",
        ItemKind::Asset(AssetKind::Ui) => "panels",
        ItemKind::Asset(AssetKind::Sound) => "audio",
        ItemKind::Asset(AssetKind::InputActions) => "gamepad",
        ItemKind::Asset(AssetKind::Strings | AssetKind::AssetTable) => "globe",
        ItemKind::Asset(AssetKind::Paths) => "branch",
        ItemKind::Asset(AssetKind::Font) => "edit",
        ItemKind::Asset(AssetKind::ReflectionProbes) => "globe",
        ItemKind::Asset(AssetKind::Lightmaps) => "light",
        ItemKind::Asset(AssetKind::LightProfile) => "light",
        ItemKind::Asset(AssetKind::Lighting) => "light",
        ItemKind::Asset(AssetKind::LookPack) => "eye",
        ItemKind::Asset(AssetKind::ShaderPack) => "layers",
        ItemKind::Asset(AssetKind::TexturePack) => "image",
        ItemKind::Asset(AssetKind::Shader) => "shader",
        ItemKind::Asset(AssetKind::VoxShade) => "nodes",
        ItemKind::Asset(AssetKind::MotionSet) => "play",
        ItemKind::Asset(AssetKind::AnimationGraph) => "play",
        ItemKind::Asset(AssetKind::GunHandling) => "crosshair",
        ItemKind::Asset(AssetKind::Particles) => "particles",
        ItemKind::Asset(AssetKind::PromptIcons) => "gamepad",
        ItemKind::Asset(AssetKind::Data) => "file",
        ItemKind::Asset(AssetKind::Terrain) => "mountain",
        ItemKind::Asset(AssetKind::WorldGen) => "sprout",
        ItemKind::Asset(AssetKind::BlockWorld) => "blocks",
        ItemKind::Asset(AssetKind::Block) => "block",
        ItemKind::Asset(AssetKind::Biome) => "sprout",
        ItemKind::Asset(AssetKind::Structure) => "block",
        ItemKind::Asset(AssetKind::Plant) => "sprout",
        ItemKind::Asset(AssetKind::VoxModel) => "blocks",
        ItemKind::Asset(AssetKind::VoxelPrint) => "box",
        ItemKind::Asset(AssetKind::SpriteSheet) => "texture",
        ItemKind::Asset(AssetKind::Tile) => "grid",
        ItemKind::Asset(AssetKind::SpriteAtlas) => "layers",
    }
}

/// A size as file managers write it.
fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.1} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}
