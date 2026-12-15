//! The top of an endless Voxel Volume's Inspector section: the brush's
//! tools in a strip, each with its icon, Off first; under it a picture of
//! what the picked tool does, cut through the ground from the side, with
//! its name and sizes, and a line of how it is used. The picked tool's
//! settings follow, then the rest of the volume's rows in folded sections
//! ([`section`]), each showing only what applies.
//!
//! Picking a tool is the editor's own setting, as the brush's row was: it
//! is not a step to undo, and `vox editor call field.set` with the field
//! `brush` picks one the same way.

use voxear_render::{VOXEL_PAVING_COLORS, VoxelMaterial};
use voxear_ui::{Color, NodeId, Shape, Style, Ui};

use crate::{
    props::Prop,
    voxel_brush::{self, VoxelBrushField, VoxelBrushMode, VoxelBrushUi},
    voxel_growth_props::GrowthField,
};

/// The tools in the strip, in its order.
pub const TOOLS: [VoxelBrushMode; 10] = [
    VoxelBrushMode::Off,
    VoxelBrushMode::Carve,
    VoxelBrushMode::Fill,
    VoxelBrushMode::Box,
    VoxelBrushMode::Area,
    VoxelBrushMode::Cover,
    VoxelBrushMode::Dig,
    VoxelBrushMode::Build,
    VoxelBrushMode::Cut,
    VoxelBrushMode::Print,
];

/// The icon on a tool's segment.
pub fn icon(mode: VoxelBrushMode) -> &'static str {
    match mode {
        VoxelBrushMode::Off => "select",
        VoxelBrushMode::Carve => "carve",
        VoxelBrushMode::Fill => "fill",
        VoxelBrushMode::Box => "cube",
        VoxelBrushMode::Area => "area",
        VoxelBrushMode::Cover => "cover",
        VoxelBrushMode::Dig => "spade",
        VoxelBrushMode::Build => "build",
        VoxelBrushMode::Cut => "cut",
        VoxelBrushMode::Print => "stamp",
    }
}

/// How a tool is used, in a few words.
pub fn help(mode: VoxelBrushMode) -> &'static str {
    match mode {
        VoxelBrushMode::Off => "Pick a tool",
        VoxelBrushMode::Carve => "Drag · Shift fills",
        VoxelBrushMode::Fill => "Drag · Shift carves",
        VoxelBrushMode::Box => "Drag its foot · Shift digs",
        VoxelBrushMode::Area => "Click points · first point closes · Shift digs",
        VoxelBrushMode::Cover => "Click points · first point closes",
        VoxelBrushMode::Dig => "Drag · Shift builds",
        VoxelBrushMode::Build => "Drag · Shift digs",
        VoxelBrushMode::Cut => "Drag over grass, crops and trees",
        VoxelBrushMode::Print => "Click to print",
    }
}

/// The folded section a row of the volume is in, or none for the brush's,
/// which sit under its tools.
pub fn section(prop: &Prop) -> Option<&'static str> {
    use GrowthField as G;
    Some(match prop {
        Prop::VoxelBrush(_) => return None,
        Prop::VoxelSize | Prop::VoxelsPerMetre | Prop::VoxelEndless | Prop::VoxelReach => {
            "Size and Voxels"
        }
        Prop::VoxelDistance | Prop::VoxelHorizon => "Seen Far Off",
        Prop::VoxelGenerator
        | Prop::VoxelGeneratorFloor
        | Prop::VoxelGeneratorAt
        | Prop::VoxelGround
        | Prop::VoxelGroundHeight
        | Prop::VoxelHills
        | Prop::VoxelHillSpacing
        | Prop::VoxelGrass
        | Prop::VoxelGrassHeight
        | Prop::VoxelFlowers
        | Prop::VoxelSeed
        | Prop::VoxelRegrow => "Ground",
        Prop::VoxelSea | Prop::VoxelWater => "Water and Sea",
        Prop::VoxelTreePlant(_)
        | Prop::VoxelTreesPerHectare(_)
        | Prop::VoxelTreeAdd
        | Prop::VoxelFelled
        | Prop::VoxelGrowth(G::TreeWithin(_) | G::TreeNever(_)) => "Trees",
        Prop::VoxelGrowth(
            G::CoverKind(_)
            | G::CoverOn(_)
            | G::CoverSoil(_)
            | G::CoverHeight(_)
            | G::CoverRows(_)
            | G::CoverDensity(_)
            | G::CoverWithin(_)
            | G::CoverNever(_)
            | G::CoverAdd,
        ) => "Crops and Cover",
        Prop::VoxelGrowth(
            G::FinishMaterial(_) | G::FinishRoughness(_) | G::FinishReflectivity(_) | G::FinishAdd,
        ) => "Finish",
        Prop::VoxelGrowth(_) => "Mobs",
        Prop::VoxelRocks
        | Prop::VoxelRockSpacing
        | Prop::VoxelRockHowOften
        | Prop::VoxelRockSize
        | Prop::VoxelRockHeight
        | Prop::VoxelRockDrift
        | Prop::VoxelRockTurn
        | Prop::VoxelRockEmbers
        | Prop::VoxelMostRocks
        | Prop::VoxelRockSeed => "Floating Rocks",
        Prop::VoxelAnchor
        | Prop::VoxelStrain
        | Prop::VoxelBuilt
        | Prop::VoxelMostPieces
        | Prop::VoxelPiecesInPlane
        | Prop::VoxelImpacts
        | Prop::VoxelCrushFrom
        | Prop::VoxelImpactStrength
        | Prop::VoxelDebris
        | Prop::VoxelDebrisAmount
        | Prop::VoxelMostDebris
        | Prop::VoxelDebrisLasts => "Building",
        Prop::VoxelStamps => "Stamps",
        _ => return None,
    })
}

/// The sections that start folded, the first time they show: how a
/// volume's voxels shine, and what an endless one grows, hangs and holds up.
pub fn starts_folded(section: &str) -> bool {
    matches!(section, "Finish" | "Trees" | "Crops and Cover" | "Floating Rocks" | "Building" | "Mobs")
}

/// The icon beside a section's heading.
pub fn section_icon(section: &str) -> &'static str {
    match section {
        "Size and Voxels" => "cube",
        "Seen Far Off" => "eye",
        "Ground" => "mountain",
        "Water and Sea" => "drop",
        "Trees" => "leaf",
        "Crops and Cover" => "sprout",
        "Floating Rocks" => "globe",
        "Building" => "blocks",
        "Mobs" => "obj",
        "Stamps" => "stamp",
        "Finish" => "material",
        _ => "",
    }
}

/// Whether a row is drawn as a row: the brush's own is the strip.
pub fn drawn_as_row(prop: &Prop) -> bool {
    *prop != Prop::VoxelBrush(VoxelBrushField::Mode)
}

/// The brush's tools, its picture and its line of help, over its settings.
pub struct VoxelVolumePanel {
    tools: NodeId,
    /// The tool the strip was built showing.
    shown: VoxelBrushMode,
    /// The picture, the words on it, and the brush and size it last drew.
    picture: NodeId,
    words: NodeId,
    drawn: Option<(VoxelBrushUi, Option<String>, [f32; 4])>,
}

impl VoxelVolumePanel {
    pub fn new(ui: &mut Ui, rows: NodeId, world: &voxear_ecs::World) -> Self {
        let brush = voxel_brush::ui(world);
        let tools = ui.segmented(rows);
        ui.add_class(tools, "terrain-tools");
        ui.add_class(tools, "voxel-tools");
        for tool in TOOLS {
            let segment = ui.add_segment(tools, tool.name(), Some(icon(tool)));
            ui.set_tooltip(segment, tool.name(), None);
        }
        ui.set_segment(tools, TOOLS.iter().position(|&tool| tool == brush.mode).unwrap_or_default());
        let card = ui.panel(rows, Style::default());
        ui.add_class(card, "brush-card");
        ui.add_class(card, "voxel-brush-card");
        let picture = ui.panel(card, Style::default());
        ui.add_class(picture, "brush-card-picture");
        let words = ui.add_label(card, "");
        ui.add_class(words, "brush-card-words");
        ui.set_visible(card, brush.mode != VoxelBrushMode::Off);
        let help = ui.add_label(rows, help(brush.mode));
        ui.add_class(help, "voxel-brush-help");
        Self { tools, shown: brush.mode, picture, words, drawn: None }
    }

    /// Whether the tool was picked elsewhere since it was built, as by `vox editor call`.
    pub fn stale(&self, world: &voxear_ecs::World) -> bool {
        voxel_brush::ui(world).mode != self.shown
    }

    /// Picks the tool clicked in the strip. Whether one was.
    pub fn update(&self, ui: &Ui, world: &mut voxear_ecs::World) -> bool {
        let picked = TOOLS[ui.segment(self.tools).min(TOOLS.len() - 1)];
        if picked == self.shown {
            return false;
        }
        let at = VoxelBrushMode::ALL.iter().position(|&mode| mode == picked).unwrap_or_default();
        let names = VoxelBrushMode::ALL.iter().map(|mode| mode.name().to_string()).collect();
        voxel_brush::set(world, VoxelBrushField::Mode, crate::props::Value::Choice(at, names))
    }

    /// Draws the brush as it is now, when it changed; `print` is the name
    /// of the Voxel Print it prints.
    pub fn show_brush(&mut self, ui: &mut Ui, world: &voxear_ecs::World, print: Option<String>) {
        let brush = voxel_brush::ui(world);
        if brush.mode == VoxelBrushMode::Off {
            return;
        }
        let rect = ui.rect(self.picture);
        if self.drawn.as_ref().is_some_and(|drawn| *drawn == (brush, print.clone(), rect)) || rect[2] <= 0.0 {
            return;
        }
        ui.set_shapes(self.picture, shapes(&brush, rect[2], rect[3]));
        ui.set_text(self.words, &words(&brush, print.as_deref()));
        self.drawn = Some((brush, print, rect));
    }
}

/// A size without trailing zeros: 8, 2.5.
fn trim(value: f32) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The tool's name and what it is set to, as the picture's words.
fn words(brush: &VoxelBrushUi, print: Option<&str>) -> String {
    let name = brush.mode.name();
    let ground = brush.ground.name();
    let (size, height, clear, turn) = (trim(brush.size), trim(brush.height), trim(brush.clear), trim(brush.turn));
    let cleared = if brush.clear > 0.0 { format!(" · {clear} m clear") } else { String::new() };
    match brush.mode {
        VoxelBrushMode::Off => String::new(),
        VoxelBrushMode::Carve => format!("{name} · {size} m"),
        VoxelBrushMode::Fill => format!("{name} · {size} m · {ground}"),
        VoxelBrushMode::Box => format!("{name} · {height} m{cleared} · {turn}°"),
        VoxelBrushMode::Area | VoxelBrushMode::Cover => format!("{name} · {height} m{cleared} · {ground}"),
        VoxelBrushMode::Dig => name.to_string(),
        VoxelBrushMode::Build => format!("{name} · {ground}"),
        VoxelBrushMode::Cut => format!("{name} · {size} m"),
        VoxelBrushMode::Print => format!("{name} · {} · {turn}°", print.unwrap_or("None")),
    }
}

/// The colour a ground, paving or water is seen as, tinted as the brush tints it.
fn material_color(material: VoxelMaterial, tint: [f32; 3], alpha: u8) -> Color {
    let base = match material {
        VoxelMaterial::Dirt => [102, 74, 50],
        VoxelMaterial::Grass => [74, 150, 48],
        VoxelMaterial::Rock => [120, 118, 114],
        VoxelMaterial::Sand => [206, 186, 132],
        VoxelMaterial::Snow => [232, 236, 242],
        VoxelMaterial::Gravel => [140, 134, 124],
        // Water takes no tint.
        VoxelMaterial::Water => return Color::rgba(46, 112, 128, alpha),
        paving => {
            let at = (paving as usize - VoxelMaterial::Cobbles as usize) * 4;
            let [r, g, b, _] = VOXEL_PAVING_COLORS[at.min(VOXEL_PAVING_COLORS.len() - 4)];
            [r, g, b]
        }
    };
    let [r, g, b] = [0, 1, 2].map(|i| (base[i] as f32 * tint[i].clamp(0.0, 1.0)).round() as u8);
    Color::rgba(r, g, b, alpha)
}

const CARVE: Color = Color::rgba(232, 120, 76, 255);
const FILL: Color = Color::rgba(90, 209, 230, 255);
const PRINT: Color = Color::rgba(242, 201, 76, 255);
const CUT: Color = Color::rgba(154, 214, 106, 255);
const BACKGROUND: Color = Color::rgba(17, 18, 21, 255);
const EARTH: Color = Color::rgba(62, 48, 36, 255);
const TURF: Color = Color::rgba(74, 150, 48, 255);
/// The largest ball, box and outline, in metres, which fill the picture's height.
const LARGEST: f32 = 8.0;

/// What the tool does, seen from the side through the ground: the ground's
/// top a line two thirds of the way down, and on it, at the left, the
/// ball, box, outline, voxel or print, as big against the picture as it is
/// against the largest.
fn shapes(brush: &VoxelBrushUi, width: f32, height: f32) -> Vec<Shape> {
    let mut shapes = vec![Shape::Rect { rect: [0.0, 0.0, width, height], radius: 0.0, fill: BACKGROUND }];
    let top = (height * 0.62).round();
    let most = top - 8.0;
    // Metres to pixels: the square root keeps small brushes visible and large ones in the picture.
    let scale = |metres: f32| (most * (metres / LARGEST).clamp(0.0, 1.0).sqrt()).max(2.0);
    let middle = (height * 1.1).max(40.0);
    let fill = material_color(brush.ground, brush.tint, 255);
    let ground = |shapes: &mut Vec<Shape>| {
        shapes.push(Shape::Rect { rect: [0.0, top, width, height - top], radius: 0.0, fill: EARTH });
        shapes.push(Shape::Rect { rect: [0.0, top, width, 2.0], radius: 0.0, fill: TURF });
    };
    let clear_over = |shapes: &mut Vec<Shape>, left: f32, across: f32, from: f32| {
        if brush.clear > 0.0 {
            let up = scale(brush.clear).min(from - 4.0);
            shapes.push(Shape::Rect { rect: [left, from - up, across, up], radius: 2.0, fill: FILL.with_alpha(28) });
        }
    };
    match brush.mode {
        VoxelBrushMode::Off => {}
        VoxelBrushMode::Carve => {
            ground(&mut shapes);
            let radius = scale(brush.size);
            shapes.push(Shape::Circle { center: [middle, top], radius, fill: BACKGROUND, border: Some((1.5, CARVE)) });
        }
        VoxelBrushMode::Fill => {
            ground(&mut shapes);
            let radius = scale(brush.size);
            shapes.push(Shape::Circle { center: [middle, top], radius, fill, border: Some((1.5, FILL)) });
        }
        VoxelBrushMode::Box => {
            ground(&mut shapes);
            let (across, up) = (scale(2.0) * 2.0, scale(brush.height));
            let left = middle - across / 2.0;
            clear_over(&mut shapes, left, across, top - up);
            shapes.push(Shape::Rect { rect: [left, top - up, across, up], radius: 1.0, fill });
            outline(&mut shapes, [left, top - up, across, up], FILL);
        }
        VoxelBrushMode::Area => {
            // Laid flat across uneven ground, cut into it where it rises.
            shapes.push(Shape::Rect { rect: [0.0, top - 6.0, width * 0.35, height], radius: 0.0, fill: EARTH });
            shapes.push(Shape::Rect { rect: [0.0, top - 6.0, width * 0.35, 2.0], radius: 0.0, fill: TURF });
            shapes.push(Shape::Rect { rect: [width * 0.35, top + 5.0, width, height], radius: 0.0, fill: EARTH });
            shapes.push(Shape::Rect { rect: [width * 0.35, top + 5.0, width, 2.0], radius: 0.0, fill: TURF });
            let up = scale(brush.height);
            let (left, across) = (14.0, width * 0.62);
            clear_over(&mut shapes, left, across, top - up);
            shapes.push(Shape::Rect { rect: [left, top - up, across, up + 6.0], radius: 0.0, fill });
            outline(&mut shapes, [left, top - up, across, up + 6.0], FILL);
        }
        VoxelBrushMode::Cover => {
            // The ground's own top, rising and falling, laid over as deep as it says.
            let deep = scale(brush.height).min(most / 2.0);
            let steps = 24;
            let rise = |t: f32| (t * std::f32::consts::TAU * 1.3).sin() * 6.0;
            for step in 0..steps {
                let (a, b) = (step as f32 / steps as f32, (step + 1) as f32 / steps as f32);
                let (x, w) = (a * width, (b - a) * width + 1.0);
                let at = top + rise(a);
                shapes.push(Shape::Rect { rect: [x, at, w, height - at], radius: 0.0, fill: EARTH });
                if a > 0.08 && a < 0.7 {
                    shapes.push(Shape::Rect { rect: [x, at - deep, w, deep], radius: 0.0, fill });
                } else {
                    shapes.push(Shape::Rect { rect: [x, at, w, 2.0], radius: 0.0, fill: TURF });
                }
            }
        }
        VoxelBrushMode::Dig | VoxelBrushMode::Build => {
            ground(&mut shapes);
            let voxel = 10.0;
            for column in 0..4 {
                let x = middle - voxel * 2.0 + column as f32 * voxel;
                shapes.push(Shape::Rect {
                    rect: [x, top, 1.0, height - top],
                    radius: 0.0,
                    fill: BACKGROUND.with_alpha(90),
                });
            }
            if brush.mode == VoxelBrushMode::Dig {
                let rect = [middle - voxel, top, voxel, voxel];
                shapes.push(Shape::Rect { rect, radius: 0.0, fill: BACKGROUND });
                outline(&mut shapes, rect, CARVE);
            } else {
                let rect = [middle - voxel, top - voxel, voxel, voxel];
                shapes.push(Shape::Rect { rect, radius: 0.0, fill });
                outline(&mut shapes, rect, FILL);
            }
        }
        VoxelBrushMode::Cut => {
            ground(&mut shapes);
            let radius = scale(brush.size);
            let mut x = 6.0;
            while x < width * 0.7 {
                let tall = 10.0 + (x * 0.37).sin().abs() * 6.0;
                let cut = (x - middle).abs() < radius;
                let up = if cut { 3.0 } else { tall };
                shapes.push(Shape::Line { from: [x, top], to: [x + 1.5, top - up], width: 1.5, color: TURF });
                x += 4.0;
            }
            let center = [middle, top - 4.0];
            shapes.push(Shape::Circle { center, radius, fill: CUT.with_alpha(30), border: Some((1.5, CUT)) });
        }
        VoxelBrushMode::Print => {
            ground(&mut shapes);
            let (across, up) = (most * 1.4, most * 0.9);
            let rect = [middle - across / 2.0, top - up, across, up];
            if brush.fit {
                let footing = material_color(brush.footing, [1.0; 3], 255);
                shapes.push(Shape::Rect { rect: [rect[0] - 3.0, top, across + 6.0, 6.0], radius: 0.0, fill: footing });
            }
            shapes.push(Shape::Rect { rect, radius: 2.0, fill: PRINT.with_alpha(30) });
            outline(&mut shapes, rect, PRINT);
        }
    }
    shapes
}

/// A rectangle's edges, a pixel and a half wide.
fn outline(shapes: &mut Vec<Shape>, [x, y, w, h]: [f32; 4], color: Color) {
    let corners = [[x, y], [x + w, y], [x + w, y + h], [x, y + h], [x, y]];
    for pair in corners.windows(2) {
        shapes.push(Shape::Line { from: pair[0], to: pair[1], width: 1.5, color });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_an_icon_and_its_row_is_the_strip() {
        for tool in TOOLS {
            assert!(voxear_ui::ICONS.contains(&icon(tool)), "{tool:?}'s icon {}", icon(tool));
        }
        assert!(VoxelBrushMode::ALL.iter().all(|mode| TOOLS.contains(mode)));
        assert!(!drawn_as_row(&Prop::VoxelBrush(VoxelBrushField::Mode)));
        assert_eq!(section(&Prop::VoxelBrush(VoxelBrushField::Size)), None);
        assert_eq!(section(&Prop::VoxelRockSeed), Some("Floating Rocks"));
        assert_eq!(section(&Prop::VoxelGrowth(GrowthField::MobAdd)), Some("Mobs"));
    }

    #[test]
    fn each_tool_draws_its_picture_and_names_what_it_is_set_to() {
        for mode in TOOLS {
            let brush = VoxelBrushUi { mode, clear: 1.0, ..VoxelBrushUi::default() };
            let drawn = shapes(&brush, 300.0, 72.0);
            assert!(mode == VoxelBrushMode::Off || drawn.len() > 2, "{mode:?}");
        }
        let brush = VoxelBrushUi { mode: VoxelBrushMode::Box, height: 2.5, turn: 30.0, ..VoxelBrushUi::default() };
        assert_eq!(words(&brush, None), "Box · 2.5 m · 30°");
        let brush = VoxelBrushUi { mode: VoxelBrushMode::Print, ..VoxelBrushUi::default() };
        assert_eq!(words(&brush, Some("Pyramid")), "Print · Pyramid · 0°");
    }
}
