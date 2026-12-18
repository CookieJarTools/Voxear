//! Tiles: a `.tile` file is what a tilemap's cells hold. Three kinds:
//!
//! - **Plain**: one sprite, drawn in its cell.
//! - **Rule**: picks its sprite by its neighbours, each rule a pattern of
//!   the eight cells round it (this tile there, not this tile, or either),
//!   the first that fits winning, turned or mirrored to fit if it says so;
//!   its own sprite where none fits. For walls a cell thick, roads, square
//!   corners.
//! - **Terrain**: ground that joins others of its kind on the dual grid,
//!   whose tiles sit over the corners where four cells meet. With only its
//!   plain tile, the edges it makes with other terrains are blended by
//!   noise in whole art pixels, nothing drawn by hand. Given a set of 16
//!   edge tiles, those are drawn over the corners instead. Higher priority
//!   terrains lie over lower.
//!
//! ```toml
//! kind = "terrain"
//! sprite = "5f0c…#3"       # its plain tile
//! priority = 1
//! roughness = 0.6
//! ```

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use voxear_assets::AssetGuid;
use voxear_render::SpriteRef;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TileKind {
    #[default]
    Plain,
    Rule,
    Terrain,
}

impl TileKind {
    pub const ALL: [Self; 3] = [Self::Plain, Self::Rule, Self::Terrain];

    pub fn label(self) -> &'static str {
        match self {
            Self::Plain => "Plain",
            Self::Rule => "Rule",
            Self::Terrain => "Terrain",
        }
    }
}

/// What a rule asks of a neighbouring cell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Neighbour {
    /// Anything, or nothing.
    #[default]
    Any,
    /// This same tile.
    This,
    /// Anything but this tile, or nothing.
    Not,
}

/// How a rule may be turned to fit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleTransform {
    /// Only as drawn.
    #[default]
    Fixed,
    /// Any quarter turn, its sprite turned with it.
    Rotated,
    /// As drawn, or mirrored left to right.
    MirrorX,
    /// As drawn, or mirrored top to bottom.
    MirrorY,
}

impl RuleTransform {
    pub const ALL: [Self; 4] = [Self::Fixed, Self::Rotated, Self::MirrorX, Self::MirrorY];

    pub fn label(self) -> &'static str {
        match self {
            Self::Fixed => "Fixed",
            Self::Rotated => "Rotated",
            Self::MirrorX => "Mirror X",
            Self::MirrorY => "Mirror Y",
        }
    }
}

/// The eight neighbours a rule looks at, row by row from the top left, the
/// cell itself left out: up left, up, up right, left, right, down left,
/// down, down right.
pub const NEIGHBOURS: [[i32; 2]; 8] = [[-1, 1], [0, 1], [1, 1], [-1, 0], [1, 0], [-1, -1], [0, -1], [1, -1]];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TileRule {
    pub sprite: SpriteRef,
    pub neighbours: [Neighbour; 8],
    pub transform: RuleTransform,
}

/// How a set of 16 dual-grid tiles lies in its sheet, 4 by 4 from the top
/// left, the sheet's sprites `first` to `first + 15` row by row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DualLayout {
    /// Drawn so the sheet itself reads as one joined blob of terrain, the
    /// way most such sheets are drawn.
    #[default]
    Joined,
    /// In the order of the corners' mask: up right 1, down right 2, down
    /// left 4, up left 8, the tile with that mask at column `mask % 4`, row
    /// `mask / 4`.
    Mask,
}

impl DualLayout {
    pub const ALL: [Self; 2] = [Self::Joined, Self::Mask];

    pub fn label(self) -> &'static str {
        match self {
            Self::Joined => "Joined",
            Self::Mask => "Mask",
        }
    }

    /// Where in the 4 by 4 the tile for `mask` is, column and row from the
    /// top left; none for no corners.
    pub fn cell(self, mask: u8) -> Option<(u32, u32)> {
        if mask == 0 {
            return None;
        }
        Some(match self {
            Self::Mask => (u32::from(mask % 4), u32::from(mask / 4)),
            // Up right 1, down right 2, down left 4, up left 8.
            Self::Joined => match mask {
                15 => (2, 1),
                2 => (1, 3),
                4 => (0, 0),
                1 => (0, 2),
                8 => (3, 3),
                3 => (1, 0),
                12 => (3, 2),
                6 => (3, 0),
                9 => (1, 2),
                7 => (1, 1),
                14 => (2, 0),
                11 => (2, 2),
                13 => (3, 1),
                5 => (2, 3),
                _ => (0, 1),
            },
        })
    }
}

/// A terrain's 16 tiles for the dual grid.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DualSet {
    pub sheet: AssetGuid,
    #[serde(default)]
    pub first: u32,
    #[serde(default)]
    pub layout: DualLayout,
}

impl DualSet {
    /// The sprite drawn over a corner whose cells of this terrain make
    /// `mask`.
    pub fn sprite(&self, mask: u8) -> Option<SpriteRef> {
        let (column, row) = self.layout.cell(mask)?;
        Some(SpriteRef::Sheet { sheet: self.sheet, id: self.first + row * 4 + column })
    }
}

fn yes() -> bool {
    true
}

/// A `.tile` file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TileAsset {
    pub kind: TileKind,
    /// A plain tile's sprite; a rule tile's where no rule fits; a terrain's
    /// plain tile.
    pub sprite: SpriteRef,
    /// Whether a Tilemap Collider 2D makes its cells solid.
    #[serde(default = "yes")]
    pub collider: bool,
    #[serde(rename = "rule", skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<TileRule>,
    /// A terrain's place among others: higher lies over lower.
    pub priority: i32,
    /// How ragged a terrain's blended edges are, 0 straight to 1.
    pub roughness: f32,
    /// How many art pixels across its edge's bumps are.
    pub noise_scale: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dual: Option<DualSet>,
    /// Plays its sprites as a flipbook: each and the sprites after it in
    /// its sheet, as grass in the wind or water.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub animation: Option<voxear_render::Flipbook>,
}

impl Default for TileAsset {
    fn default() -> Self {
        Self {
            kind: TileKind::Plain,
            sprite: SpriteRef::None,
            collider: true,
            rules: Vec::new(),
            priority: 0,
            roughness: 0.6,
            noise_scale: 4.0,
            dual: None,
            animation: None,
        }
    }
}

/// How a rule's sprite is laid in its cell: its across and up, each a
/// unit along x or y, either way.
pub type Axes = ([i32; 2], [i32; 2]);
pub const UPRIGHT: Axes = ([1, 0], [0, 1]);

impl TileAsset {
    pub fn from_toml(text: &str) -> Result<Self> {
        toml::from_str(text).context("reading a tile")
    }

    pub fn to_toml(&self) -> Result<String> {
        toml::to_string(self).context("writing a tile")
    }

    /// Every sprite it may draw.
    pub fn sprites(&self) -> Vec<SpriteRef> {
        let mut all = vec![self.sprite];
        all.extend(self.rules.iter().map(|rule| rule.sprite));
        if let Some(dual) = &self.dual {
            all.extend((1..16).filter_map(|mask| dual.sprite(mask)));
        }
        if let Some(book) = self.animation.filter(|book| !book.is_still()) {
            all = all.into_iter().flat_map(|sprite| book.sprites(sprite)).collect();
        }
        all.retain(|sprite| !sprite.is_none());
        all
    }

    /// The sprite a rule tile draws in its cell and how it is laid there,
    /// `same(dx, dy)` saying whether the cell that far off holds this tile.
    pub fn pick(&self, same: impl Fn(i32, i32) -> bool) -> (SpriteRef, Axes) {
        if self.kind != TileKind::Rule {
            return (self.sprite, UPRIGHT);
        }
        let around: [bool; 8] = NEIGHBOURS.map(|[dx, dy]| same(dx, dy));
        for rule in &self.rules {
            for axes in placings(rule.transform) {
                if fits(&rule.neighbours, axes, &around) {
                    return (rule.sprite, axes);
                }
            }
        }
        (self.sprite, UPRIGHT)
    }
}

/// The ways a rule may be laid: as drawn first.
fn placings(transform: RuleTransform) -> Vec<Axes> {
    match transform {
        RuleTransform::Fixed => vec![UPRIGHT],
        // A quarter turn anticlockwise each.
        RuleTransform::Rotated => vec![UPRIGHT, ([0, 1], [-1, 0]), ([-1, 0], [0, -1]), ([0, -1], [1, 0])],
        RuleTransform::MirrorX => vec![UPRIGHT, ([-1, 0], [0, 1])],
        RuleTransform::MirrorY => vec![UPRIGHT, ([1, 0], [0, -1])],
    }
}

/// Whether a rule's pattern, laid by `axes`, fits what is round the cell:
/// the neighbour the pattern has at (dx, dy) is the cell at dx along its
/// across and dy along its up.
fn fits(pattern: &[Neighbour; 8], (across, up): Axes, around: &[bool; 8]) -> bool {
    NEIGHBOURS.iter().zip(pattern).all(|(&[dx, dy], want)| {
        let at = [across[0] * dx + up[0] * dy, across[1] * dx + up[1] * dy];
        let index = NEIGHBOURS.iter().position(|n| *n == at).unwrap_or(0);
        match want {
            Neighbour::Any => true,
            Neighbour::This => around[index],
            Neighbour::Not => !around[index],
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guid(n: u8) -> AssetGuid {
        format!("{n:032x}").parse().unwrap()
    }

    #[test]
    fn a_tile_reads_back_as_written() {
        let tile = TileAsset {
            kind: TileKind::Terrain,
            sprite: SpriteRef::Sheet { sheet: guid(1), id: 3 },
            dual: Some(DualSet { sheet: guid(2), first: 16, layout: DualLayout::Mask }),
            ..TileAsset::default()
        };
        let text = tile.to_toml().unwrap();
        assert_eq!(TileAsset::from_toml(&text).unwrap(), tile, "{text}");
        assert_eq!(tile.sprites().len(), 16, "its plain tile and 15 edge tiles");
    }

    #[test]
    fn the_joined_layout_finds_a_tile_for_every_corner_mask_once() {
        let mut cells: Vec<(u32, u32)> = (1..16).filter_map(|mask| DualLayout::Joined.cell(mask)).collect();
        cells.sort();
        cells.dedup();
        assert_eq!(cells.len(), 15);
        assert!(!cells.contains(&(0, 3)), "the empty one is left over");
        assert_eq!(DualLayout::Mask.cell(6), Some((2, 1)));
        assert_eq!(DualLayout::Joined.cell(0), None);
    }

    #[test]
    fn a_rule_tile_picks_the_first_rule_that_fits_turned_if_need_be() {
        use Neighbour::{Any, Not, This};
        // An end cap: this tile to the right, not to the left.
        let cap = TileRule {
            sprite: SpriteRef::Sheet { sheet: guid(1), id: 1 },
            neighbours: [Any, Any, Any, Not, This, Any, Any, Any],
            transform: RuleTransform::Rotated,
        };
        let tile = TileAsset {
            kind: TileKind::Rule,
            sprite: SpriteRef::Picture(guid(9)),
            rules: vec![cap],
            ..TileAsset::default()
        };
        let (sprite, axes) = tile.pick(|dx, dy| (dx, dy) == (1, 0));
        assert_eq!((sprite, axes), (SpriteRef::Sheet { sheet: guid(1), id: 1 }, UPRIGHT));
        // The same cap turned to stand up: this tile above, nothing below.
        let (sprite, axes) = tile.pick(|dx, dy| (dx, dy) == (0, 1));
        assert_eq!(sprite, SpriteRef::Sheet { sheet: guid(1), id: 1 });
        assert_eq!(axes, ([0, 1], [-1, 0]), "a quarter turn anticlockwise");
        // Alone, no rule fits: its own sprite.
        assert_eq!(tile.pick(|_, _| false).0, SpriteRef::Picture(guid(9)));
    }
}
