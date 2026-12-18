//! Sprite atlases: a `.spriteatlas` file lists sprite sheets whose sprites
//! a game's build packs into one picture, so a level's sprites load as one
//! picture, with none of the room their sheets leave between them.
//!
//! ```toml
//! sheets = ["5f0c…", "a91e…"]   # the sheets' GUIDs
//! padding = 2                   # pixels between sprites, filled with their edges
//! ```
//!
//! In the editor every sheet draws from its own picture. The build packs
//! each sprite of the listed sheets into the atlas's picture, shipped
//! beside the atlas as `<atlas>.packed.png`, and ships each sheet with its
//! sprites' rectangles in that picture and the atlas named, so the game
//! draws them from it.

use std::collections::HashMap;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use voxear_assets::AssetGuid;

/// The file beside an atlas its packed picture ships in.
pub fn packed_file(atlas: &str) -> String {
    format!("{atlas}.packed.png")
}

fn two() -> u32 {
    2
}

fn most() -> u32 {
    4096
}

/// A `.spriteatlas` file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpriteAtlas {
    pub sheets: Vec<AssetGuid>,
    /// Pixels between sprites, each filled with the edge pixels beside it
    /// so smoothing and rounding never read another sprite's.
    #[serde(default = "two")]
    pub padding: u32,
    /// The largest the packed picture may be each way.
    #[serde(default = "most")]
    pub max_size: u32,
}

impl Default for SpriteAtlas {
    fn default() -> Self {
        Self { sheets: Vec::new(), padding: two(), max_size: most() }
    }
}

impl SpriteAtlas {
    pub fn from_toml(text: &str) -> Result<Self> {
        toml::from_str(text).context("reading a sprite atlas")
    }

    pub fn to_toml(&self) -> Result<String> {
        toml::to_string(self).context("writing a sprite atlas")
    }
}

/// A picture to pack sprites from: its pixels, sRGB bytes with alpha, rows
/// from the top, its size, and its sprites' rectangles by a key each.
pub struct PackSource<K> {
    pub rgba: Vec<u8>,
    pub size: [u32; 2],
    pub sprites: Vec<(K, [u32; 4])>,
}

/// Sprites packed into one picture: its pixels and size, and where each
/// sprite went, by its key, as a rectangle in it.
pub struct Packed<K> {
    pub rgba: Vec<u8>,
    pub size: [u32; 2],
    pub places: HashMap<K, [u32; 4]>,
}

/// Packs sprites into the smallest picture of whole powers of two each way
/// that holds them, up to `most` each way: row by row, the tallest first,
/// each with `padding` round it filled with its edges.
pub fn pack<K: Clone + Eq + std::hash::Hash>(sources: &[PackSource<K>], padding: u32, most: u32) -> Result<Packed<K>> {
    let mut sprites: Vec<(usize, &K, [u32; 4])> = sources
        .iter()
        .enumerate()
        .flat_map(|(at, source)| source.sprites.iter().map(move |(key, rect)| (at, key, *rect)))
        .collect();
    // The tallest first, then the widest, so rows are filled evenly.
    sprites.sort_by_key(|(_, _, rect)| (std::cmp::Reverse(rect[3]), std::cmp::Reverse(rect[2])));
    let area: u64 = sprites.iter().map(|(_, _, r)| u64::from(r[2] + 2 * padding) * u64::from(r[3] + 2 * padding)).sum();
    let mut width = 64u32;
    while u64::from(width) * u64::from(width) < area && width < most {
        width *= 2;
    }
    loop {
        if let Some(places) = shelves(&sprites, width.min(most), padding) {
            let height = places.iter().map(|(_, r)| r[1] + r[3] + padding).max().unwrap_or(1).next_power_of_two();
            if height <= most {
                return Ok(draw(sources, &sprites, places, [width.min(most), height], padding));
            }
        }
        ensure!(width < most, "the sprites do not fit in {most} pixels each way");
        width *= 2;
    }
}

/// Where each sprite goes in rows across a picture `width` wide; none if
/// one is wider.
fn shelves<K>(sprites: &[(usize, &K, [u32; 4])], width: u32, padding: u32) -> Option<Vec<(usize, [u32; 4])>> {
    let (mut x, mut y, mut row) = (0, 0, 0);
    let mut places = Vec::with_capacity(sprites.len());
    for (at, (_, _, rect)) in sprites.iter().enumerate() {
        let (w, h) = (rect[2] + 2 * padding, rect[3] + 2 * padding);
        if w > width {
            return None;
        }
        if x + w > width {
            (x, y, row) = (0, y + row, 0);
        }
        places.push((at, [x + padding, y + padding, rect[2], rect[3]]));
        x += w;
        row = row.max(h);
    }
    Some(places)
}

fn draw<K: Clone + Eq + std::hash::Hash>(
    sources: &[PackSource<K>],
    sprites: &[(usize, &K, [u32; 4])],
    places: Vec<(usize, [u32; 4])>,
    size: [u32; 2],
    padding: u32,
) -> Packed<K> {
    let mut rgba = vec![0u8; (size[0] * size[1] * 4) as usize];
    let mut found = HashMap::new();
    for (at, place) in places {
        let (source, key, rect) = sprites[at];
        let source = &sources[source];
        // Each pixel of the place and its padding, from the nearest pixel of the sprite.
        let (px, py) = (place[0] as i64 - padding as i64, place[1] as i64 - padding as i64);
        for dy in 0..(rect[3] + 2 * padding) as i64 {
            for dx in 0..(rect[2] + 2 * padding) as i64 {
                let sx = (dx - padding as i64).clamp(0, rect[2] as i64 - 1) as u32 + rect[0];
                let sy = (dy - padding as i64).clamp(0, rect[3] as i64 - 1) as u32 + rect[1];
                let (tx, ty) = (px + dx, py + dy);
                if sx >= source.size[0] || sy >= source.size[1] || tx < 0 || ty < 0 {
                    continue;
                }
                let from = ((sy * source.size[0] + sx) * 4) as usize;
                let to = ((ty as u32 * size[0] + tx as u32) * 4) as usize;
                if let (Some(pixel), Some(target)) = (source.rgba.get(from..from + 4), rgba.get_mut(to..to + 4)) {
                    target.copy_from_slice(pixel);
                }
            }
        }
        found.insert(key.clone(), place);
    }
    Packed { rgba, size, places: found }
}

/// Packs an atlas's sheets for a build: the packed picture as PNG bytes,
/// and each sheet as it ships, its sprites' rectangles in the packed
/// picture and the atlas named. `sheet_of` reads a sheet's file and
/// `picture_of` a picture's pixels and size.
pub fn build(
    atlas_guid: AssetGuid,
    atlas: &SpriteAtlas,
    sheet_of: &dyn Fn(AssetGuid) -> Result<super::sheets::SpriteSheet>,
    picture_of: &dyn Fn(AssetGuid) -> Result<(Vec<u8>, [u32; 2])>,
) -> Result<(Vec<u8>, Vec<(AssetGuid, super::sheets::SpriteSheet)>)> {
    let mut sheets = Vec::new();
    let mut sources = Vec::new();
    for &guid in &atlas.sheets {
        let sheet = sheet_of(guid)?;
        let Some(picture) = sheet.picture else { continue };
        let (rgba, size) = picture_of(picture)?;
        let sprites = sheet.sprites.iter().map(|sprite| ((guid, sprite.id), sprite.rect)).collect();
        sources.push(PackSource { rgba, size, sprites });
        sheets.push((guid, sheet));
    }
    let packed = pack(&sources, atlas.padding, atlas.max_size.max(64))?;
    let picture = image::RgbaImage::from_raw(packed.size[0], packed.size[1], packed.rgba).context("a packed atlas")?;
    let mut png = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut png, image::ImageFormat::Png).context("writing a packed atlas")?;
    let png = png.into_inner();
    for (guid, sheet) in &mut sheets {
        for sprite in &mut sheet.sprites {
            if let Some(place) = packed.places.get(&(*guid, sprite.id)) {
                sprite.rect = *place;
            }
        }
        sheet.packed = Some(atlas_guid);
    }
    Ok((png, sheets))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sprites_pack_apart_padded_with_their_own_edges() {
        // Two pictures: a 4×4 red one cut into four 2×2 sprites, and a 3×5 blue one, one sprite.
        let red = PackSource {
            rgba: [255, 0, 0, 255].repeat(16),
            size: [4, 4],
            sprites: (0..4).map(|n| (n, [n % 2 * 2, n / 2 * 2, 2, 2])).collect(),
        };
        let blue = PackSource { rgba: [0, 0, 255, 255].repeat(15), size: [3, 5], sprites: vec![(9, [0, 0, 3, 5])] };
        let packed = pack(&[red, blue], 1, 1024).unwrap();
        assert_eq!(packed.size, [64, 8]);
        assert_eq!(packed.places.len(), 5);
        let places: Vec<[u32; 4]> = packed.places.values().copied().collect();
        // No two places, padding and all, overlap.
        for (i, a) in places.iter().enumerate() {
            for b in &places[i + 1..] {
                let apart = a[0] + a[2] + 1 <= b[0] - 1
                    || b[0] + b[2] + 1 <= a[0] - 1
                    || a[1] + a[3] + 1 <= b[1] - 1
                    || b[1] + b[3] + 1 <= a[1] - 1;
                assert!(apart, "{a:?} and {b:?}");
            }
        }
        // The blue sprite went first, being tallest, and its padding is blue too.
        let blue = packed.places[&9];
        assert_eq!(blue, [1, 1, 3, 5]);
        let pixel = |x: u32, y: u32| &packed.rgba[((y * packed.size[0] + x) * 4) as usize..][..4];
        assert_eq!(pixel(0, 0), [0, 0, 255, 255]);
        assert_eq!(pixel(4, 6), [0, 0, 255, 255]);
        assert!(
            pack(&[PackSource { rgba: vec![0; 4 * 100], size: [100, 1], sprites: vec![(0, [0, 0, 100, 1])] }], 0, 64)
                .is_err()
        );
    }
}
