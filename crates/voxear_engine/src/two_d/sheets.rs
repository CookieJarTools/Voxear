//! Sprite sheets: a `.sprites` file names a picture and the sprites cut
//! from it, each a rectangle of its pixels, with a pivot it stands on and
//! borders for slicing. A whole picture is a sprite too, picked as it is,
//! at the project's pixels per unit; a sheet says how its own are read.
//!
//! ```toml
//! picture = "5f0c…"         # the picture's GUID
//! pixels_per_unit = 16
//! filter = "point"          # point for pixel art, or smooth
//!
//! [[sprite]]
//! id = 0
//! name = "Hero Idle"
//! rect = [0, 0, 16, 24]     # x and y from the picture's top left, width, height
//! pivot = [0.5, 0.0]        # its bottom middle
//! ```
//!
//! Each sprite keeps its `id` as others are added, taken out or moved, so
//! what names it, as `"<sheet>#<id>"`, still finds it. Cutting a sheet
//! again keeps the ids of the rectangles it cuts again.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use voxear_assets::AssetGuid;

/// How a sheet's pictures are read when drawn larger or smaller.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpriteFilter {
    /// Each pixel a sharp square: pixel art.
    #[default]
    Point,
    /// Smoothed between pixels: painted art.
    Smooth,
}

impl SpriteFilter {
    pub const ALL: [Self; 2] = [Self::Point, Self::Smooth];

    pub fn label(self) -> &'static str {
        match self {
            Self::Point => "Point",
            Self::Smooth => "Smooth",
        }
    }
}

/// One sprite of a sheet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SheetSprite {
    pub id: u32,
    pub name: String,
    /// Its pixels: x and y from the picture's top left, width and height.
    pub rect: [u32; 4],
    /// Where it stands, as a share of its size from its bottom left.
    pub pivot: [f32; 2],
    /// Pixels kept unstretched at each side when it is drawn Sliced: left,
    /// bottom, right, top.
    #[serde(skip_serializing_if = "is_zero")]
    pub border: [u32; 4],
}

fn is_zero(border: &[u32; 4]) -> bool {
    *border == [0; 4]
}

impl Default for SheetSprite {
    fn default() -> Self {
        Self { id: 0, name: String::new(), rect: [0, 0, 16, 16], pivot: [0.5, 0.5], border: [0; 4] }
    }
}

/// A `.sprites` file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpriteSheet {
    pub picture: Option<AssetGuid>,
    /// A picture of the same size whose colours are the sprites' normals,
    /// for 2D lights to shade them by.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normal_map: Option<AssetGuid>,
    pub pixels_per_unit: f32,
    pub filter: SpriteFilter,
    #[serde(rename = "sprite", skip_serializing_if = "Vec::is_empty")]
    pub sprites: Vec<SheetSprite>,
    /// Set by a game's build only: the atlas its sprites were packed into,
    /// whose picture they are then drawn from, their rectangles in it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub packed: Option<AssetGuid>,
}

impl Default for SpriteSheet {
    fn default() -> Self {
        Self {
            picture: None,
            normal_map: None,
            pixels_per_unit: 16.0,
            filter: SpriteFilter::Point,
            sprites: Vec::new(),
            packed: None,
        }
    }
}

/// How a sheet is cut into a grid: each cell's size, how far in from the
/// top left the first starts, and the gap between cells, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridCut {
    pub cell: [u32; 2],
    pub offset: [u32; 2],
    pub gap: [u32; 2],
}

impl SpriteSheet {
    pub fn from_toml(text: &str) -> Result<Self> {
        toml::from_str(text).context("reading a sprite sheet")
    }

    pub fn to_toml(&self) -> Result<String> {
        toml::to_string(self).context("writing a sprite sheet")
    }

    pub fn sprite(&self, id: u32) -> Option<&SheetSprite> {
        self.sprites.iter().find(|sprite| sprite.id == id)
    }

    pub fn sprite_mut(&mut self, id: u32) -> Option<&mut SheetSprite> {
        self.sprites.iter_mut().find(|sprite| sprite.id == id)
    }

    /// The number the next sprite added is given.
    pub fn next_id(&self) -> u32 {
        self.sprites.iter().map(|sprite| sprite.id + 1).max().unwrap_or(0)
    }

    /// Sprites for `rects`, in their order, named `base` and a number: a
    /// rectangle that was a sprite before keeps its id, name, pivot and
    /// borders; those not cut again go.
    pub fn cut(&mut self, base: &str, rects: Vec<[u32; 4]>) {
        let old = std::mem::take(&mut self.sprites);
        let mut next = old.iter().map(|sprite| sprite.id + 1).max().unwrap_or(0);
        for (n, rect) in rects.into_iter().enumerate() {
            let sprite = match old.iter().find(|sprite| sprite.rect == rect) {
                Some(kept) => kept.clone(),
                None => {
                    next += 1;
                    SheetSprite { id: next - 1, name: format!("{base} {n}"), rect, ..SheetSprite::default() }
                }
            };
            self.sprites.push(sprite);
        }
    }

    /// Cuts a picture `size` pixels into a grid, row by row from the top
    /// left, leaving out cells with nothing but clear pixels when `pixels`
    /// gives the picture to look at.
    pub fn cut_grid(&mut self, base: &str, size: [u32; 2], cut: GridCut, pixels: Option<&[u8]>) {
        let [cw, ch] = cut.cell.map(|c| c.max(1));
        let mut rects = Vec::new();
        let mut y = cut.offset[1];
        while y + ch <= size[1] {
            let mut x = cut.offset[0];
            while x + cw <= size[0] {
                let rect = [x, y, cw, ch];
                if pixels.is_none_or(|pixels| !clear(pixels, size, rect)) {
                    rects.push(rect);
                }
                x += cw + cut.gap[0];
            }
            y += ch + cut.gap[1];
        }
        self.cut(base, rects);
    }

    /// Cuts a picture into a sprite for each island of pixels that are not
    /// clear, touching sides or corners, at least `least` pixels each way,
    /// from the top left.
    pub fn cut_islands(&mut self, base: &str, size: [u32; 2], pixels: &[u8], least: u32) {
        let [w, h] = size.map(|n| n as usize);
        let solid = |x: usize, y: usize| pixels.get((y * w + x) * 4 + 3).is_some_and(|&a| a > 0);
        let mut seen = vec![false; w * h];
        let mut rects = Vec::new();
        for start in 0..w * h {
            if seen[start] || !solid(start % w, start / w) {
                continue;
            }
            let (mut low, mut high) = ([start % w, start / w], [start % w, start / w]);
            let mut stack = vec![start];
            seen[start] = true;
            while let Some(at) = stack.pop() {
                let (x, y) = (at % w, at / w);
                low = [low[0].min(x), low[1].min(y)];
                high = [high[0].max(x), high[1].max(y)];
                for dy in -1i64..=1 {
                    for dx in -1i64..=1 {
                        let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                        if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                            continue;
                        }
                        let next = ny as usize * w + nx as usize;
                        if !seen[next] && solid(nx as usize, ny as usize) {
                            seen[next] = true;
                            stack.push(next);
                        }
                    }
                }
            }
            let rect = [low[0], low[1], high[0] - low[0] + 1, high[1] - low[1] + 1].map(|n| n as u32);
            if rect[2] >= least && rect[3] >= least {
                rects.push(rect);
            }
        }
        // Row by row, then across, as one reads the sheet.
        rects.sort_by_key(|rect| (rect[1], rect[0]));
        self.cut(base, rects);
    }
}

/// Whether every pixel of `rect` is clear.
fn clear(pixels: &[u8], size: [u32; 2], rect: [u32; 4]) -> bool {
    let [x, y, w, h] = rect;
    (y..y + h).all(|row| {
        (x..x + w).all(|column| pixels.get(((row * size[0] + column) * 4 + 3) as usize).is_none_or(|&a| a == 0))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sheet_reads_back_as_written() {
        let mut sheet = SpriteSheet {
            picture: Some("0123456789abcdef0123456789abcdef".parse().unwrap()),
            ..SpriteSheet::default()
        };
        sheet.sprites.push(SheetSprite {
            id: 4,
            name: "Hero".into(),
            rect: [16, 0, 16, 24],
            pivot: [0.5, 0.0],
            border: [0; 4],
        });
        let text = sheet.to_toml().unwrap();
        assert!(text.contains("[[sprite]]") && !text.contains("border"), "{text}");
        assert_eq!(SpriteSheet::from_toml(&text).unwrap(), sheet);
        assert_eq!(sheet.next_id(), 5);
    }

    #[test]
    fn cutting_a_grid_leaves_out_clear_cells_and_keeps_ids_cut_again() {
        // 4×2 pixels: the left 2×2 drawn, the right clear.
        let mut pixels = vec![0u8; 4 * 2 * 4];
        for (x, y) in [(0, 0), (1, 1)] {
            pixels[(y * 4 + x) * 4 + 3] = 255;
        }
        let mut sheet = SpriteSheet::default();
        let cut = GridCut { cell: [2, 2], offset: [0, 0], gap: [0, 0] };
        sheet.cut_grid("Tiles", [4, 2], cut, Some(&pixels));
        assert_eq!(sheet.sprites.len(), 1);
        sheet.sprite_mut(0).unwrap().name = "Grass".into();
        sheet.cut_grid("Tiles", [4, 2], GridCut { cell: [1, 1], ..cut }, None);
        assert_eq!(sheet.sprites.len(), 8);
        sheet.cut_grid("Tiles", [4, 2], cut, None);
        assert_eq!(sheet.sprites.len(), 2);
        assert_eq!(sheet.sprites[0].name, "Tiles 0", "a new cut");
        assert!(sheet.sprites.iter().all(|sprite| sprite.id >= 1), "new numbers: {:?}", sheet.sprites);
        let ids: Vec<u32> = sheet.sprites.iter().map(|s| s.id).collect();
        sheet.cut_grid("Tiles", [4, 2], cut, None);
        assert_eq!(sheet.sprites.iter().map(|s| s.id).collect::<Vec<_>>(), ids, "cut again, the same");
    }

    #[test]
    fn islands_become_sprites_read_from_the_top_left() {
        // 6×3: an island of 2×2 on the right, one of 1×3 on the left, touching only at corners inside each.
        let mut pixels = vec![0u8; 6 * 3 * 4];
        for (x, y) in [(4, 0), (5, 1), (0, 0), (0, 1), (0, 2)] {
            pixels[(y * 6 + x) * 4 + 3] = 255;
        }
        let mut sheet = SpriteSheet::default();
        sheet.cut_islands("Bits", [6, 3], &pixels, 1);
        let rects: Vec<[u32; 4]> = sheet.sprites.iter().map(|s| s.rect).collect();
        assert_eq!(rects, [[0, 0, 1, 3], [4, 0, 2, 2]]);
    }
}
