//! Tilemaps: a **Grid** says how large a cell is, and each **Tilemap** on
//! it, or under it, holds which tile is in each cell, painted in the Scene
//! view or set by scripts. Its tiles are drawn as quads made here, a list
//! for each chunk of cells, made again when the map or its tiles change
//! (`voxear_render::TileQuads`).
//!
//! Plain and rule tiles are drawn in their cells. Terrains are drawn on the
//! dual grid, half a cell off: each of its tiles sits over the corner where
//! four cells meet and is drawn from the terrains of those four, as a set
//! of 16 edge tiles where the terrain has one, else blended by noise from
//! the terrains' plain tiles. Collisions are always the cells'.
//!
//! A **Tilemap Collider 2D** makes the cells whose tiles collide solid, as
//! boxes merged into as few as fit, or as the outlines round them.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    hash::{Hash, Hasher},
    sync::Arc,
};

use serde::{Deserialize, Serialize};
use voxear_assets::AssetGuid;
use voxear_core::math::Vec2;
use voxear_ecs::{Component, Entity, World};
use voxear_render::{
    SpriteLook, SpriteRef, TileChunk, TileQuad, TileQuads, TileTerrain,
    sprite_frames::frame_look,
    sprites::{NO_TERRAIN, TileAnimation},
};

use super::{
    tile_cells::{CHUNK, TileCells},
    tiles::{Axes, TileAsset, TileKind},
};

fn unit() -> [f32; 2] {
    [1.0, 1.0]
}

/// How large a cell is, for the tilemaps on this Obj and under it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Grid {
    pub cell_size: [f32; 2],
}

impl Default for Grid {
    fn default() -> Self {
        Self { cell_size: unit() }
    }
}

impl Component for Grid {}

fn white() -> [f32; 4] {
    [1.0; 4]
}

fn is_white(color: &[f32; 4]) -> bool {
    *color == [1.0; 4]
}

fn yes() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

fn is_zero(value: &i32) -> bool {
    *value == 0
}

/// A layer of tiles in a Grid's cells.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tilemap {
    /// The tiles its cells hold, by their place here.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tiles: Vec<AssetGuid>,
    #[serde(skip_serializing_if = "TileCells::is_empty")]
    pub cells: TileCells,
    #[serde(skip_serializing_if = "is_white")]
    pub color: [f32; 4],
    #[serde(skip_serializing_if = "is_zero")]
    pub sorting_layer: i32,
    #[serde(skip_serializing_if = "is_zero")]
    pub order: i32,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub lit: bool,
    /// A number no other state of a tilemap has had, new each change and
    /// each time one is read, so what is made from it is made again.
    #[serde(skip, default = "fresh")]
    pub revision: u64,
}

impl Default for Tilemap {
    fn default() -> Self {
        Self {
            tiles: Vec::new(),
            cells: TileCells::default(),
            color: white(),
            sorting_layer: 0,
            order: 0,
            lit: true,
            revision: fresh(),
        }
    }
}

/// A revision no tilemap has had yet.
pub fn fresh() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl PartialEq for Tilemap {
    fn eq(&self, other: &Self) -> bool {
        (&self.tiles, &self.cells, self.color, self.sorting_layer, self.order, self.lit)
            == (&other.tiles, &other.cells, other.color, other.sorting_layer, other.order, other.lit)
    }
}

impl Component for Tilemap {}

/// The most cells a fill paints at once.
pub const MOST_FILLED: usize = 65_536;

impl Tilemap {
    /// The tile in a cell.
    pub fn tile(&self, x: i32, y: i32) -> Option<AssetGuid> {
        match self.cells.get(x, y) {
            0 => None,
            n => self.tiles.get(usize::from(n) - 1).copied(),
        }
    }

    /// The number cells hold for `tile`, added to its list if new.
    fn number(&mut self, tile: AssetGuid) -> u16 {
        let at = match self.tiles.iter().position(|t| *t == tile) {
            Some(at) => at,
            None => {
                self.tiles.push(tile);
                self.tiles.len() - 1
            }
        };
        (at + 1).min(usize::from(u16::MAX)) as u16
    }

    /// Puts `tile` in a cell, or empties it; whether that changed it.
    pub fn set(&mut self, x: i32, y: i32, tile: Option<AssetGuid>) -> bool {
        let number = tile.map_or(0, |tile| self.number(tile));
        let changed = self.cells.set(x, y, number);
        if changed {
            self.revision = fresh();
        }
        changed
    }

    /// Fills the cells from `low` to `high`, both kept; how many changed.
    pub fn fill_box(&mut self, low: [i32; 2], high: [i32; 2], tile: Option<AssetGuid>) -> usize {
        let (low, high) = ([low[0].min(high[0]), low[1].min(high[1])], [low[0].max(high[0]), low[1].max(high[1])]);
        let mut changed = 0;
        for y in low[1]..=high[1] {
            for x in low[0]..=high[0] {
                changed += usize::from(self.set(x, y, tile));
                if (x - low[0] + 1) as usize * (y - low[1] + 1) as usize >= MOST_FILLED {
                    return changed;
                }
            }
        }
        changed
    }

    /// Fills the cells joined to (x, y), side by side, that hold what it
    /// holds, as a paint bucket does; an empty cell's fill reaches only as
    /// far as the cells already painted round it, and stops after
    /// [`MOST_FILLED`] cells. How many changed.
    pub fn flood(&mut self, x: i32, y: i32, tile: Option<AssetGuid>) -> usize {
        let was = self.cells.get(x, y);
        if self.tile(x, y) == tile {
            return 0;
        }
        // A fill keeps within a cell of the box round what is painted, so an empty cell's cannot run off for ever;
        // one further out fills nothing.
        let (low, high) = match self.cells.bounds() {
            Some((low, high)) => ([low[0] - 1, low[1] - 1], [high[0] + 1, high[1] + 1]),
            None => ([x, y], [x, y]),
        };
        if !((low[0]..=high[0]).contains(&x) && (low[1]..=high[1]).contains(&y)) {
            return 0;
        }
        let mut stack = vec![[x, y]];
        let mut seen = HashSet::from([[x, y]]);
        let mut found = Vec::new();
        while let Some([cx, cy]) = stack.pop() {
            found.push([cx, cy]);
            if found.len() >= MOST_FILLED {
                break;
            }
            for [dx, dy] in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
                let next = [cx + dx, cy + dy];
                let inside = (low[0]..=high[0]).contains(&next[0]) && (low[1]..=high[1]).contains(&next[1]);
                if inside && self.cells.get(next[0], next[1]) == was && seen.insert(next) {
                    stack.push(next);
                }
            }
        }
        found.into_iter().filter(|&[cx, cy]| self.set(cx, cy, tile)).count()
    }

    /// Empties every cell.
    pub fn clear(&mut self) {
        if !self.cells.is_empty() {
            self.cells.clear();
            self.revision = fresh();
        }
    }

    /// Lets go of tiles no cell holds, numbering the rest again.
    pub fn tidy(&mut self) {
        let used: HashSet<u16> = self.cells.iter().map(|(_, _, tile)| tile).collect();
        let kept: Vec<usize> = (0..self.tiles.len()).filter(|&at| used.contains(&((at + 1) as u16))).collect();
        if kept.len() == self.tiles.len() {
            return;
        }
        let mut renumbered = HashMap::new();
        for (new, &old) in kept.iter().enumerate() {
            renumbered.insert((old + 1) as u16, (new + 1) as u16);
        }
        self.cells.renumber(|tile| renumbered.get(&tile).copied().unwrap_or(0));
        self.tiles = kept.iter().map(|&at| self.tiles[at]).collect();
        self.revision = fresh();
    }
}

/// How a Tilemap Collider 2D makes its cells solid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TileMerge {
    /// Boxes, each as many cells as can be merged into one.
    #[default]
    Boxes,
    /// The outlines round the solid cells: smooth to slide along.
    Outline,
}

impl TileMerge {
    pub const ALL: [Self; 2] = [Self::Boxes, Self::Outline];

    pub fn label(self) -> &'static str {
        match self {
            Self::Boxes => "Boxes",
            Self::Outline => "Outline",
        }
    }
}

fn grip() -> f32 {
    0.6
}

/// Makes a tilemap's colliding cells solid in 2D physics.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TilemapCollider2D {
    pub merge: TileMerge,
    #[serde(default = "grip")]
    pub friction: f32,
    pub bounciness: f32,
    pub trigger: bool,
}

impl Default for TilemapCollider2D {
    fn default() -> Self {
        Self { merge: TileMerge::Boxes, friction: grip(), bounciness: 0.0, trigger: false }
    }
}

impl Component for TilemapCollider2D {}

/// The size of a tilemap's cells: its Grid's, the nearest above it.
pub fn cell_size(world: &World, entity: Entity) -> Vec2 {
    let mut at = Some(entity);
    for _ in 0..64 {
        let Some(here) = at else { break };
        if let Some(grid) = world.get::<Grid>(here) {
            return Vec2::from(grid.cell_size).max(Vec2::splat(1e-3));
        }
        at = world.get::<voxear_scene::Parent>(here).map(|parent| parent.0);
    }
    Vec2::ONE
}

/// The cell a point in a tilemap's own space falls in.
pub fn cell_at(local: Vec2, cell: Vec2) -> [i32; 2] {
    let at = (local / cell).floor();
    [at.x as i32, at.y as i32]
}

/// What drawing a tilemap needs of its tiles: each one in its list, read,
/// and the sprites they draw, looked up.
pub struct TileSource<'a> {
    pub tiles: Vec<Option<Arc<TileAsset>>>,
    pub looks: &'a HashMap<SpriteRef, SpriteLook>,
}

/// A tilemap's tiles made into quads, chunk by chunk.
pub fn build(map: &Tilemap, cell: Vec2, source: &TileSource<'_>) -> TileQuads {
    let tile_of = |number: u16| match number {
        0 => None,
        n => source.tiles.get(usize::from(n) - 1).and_then(Option::as_ref),
    };
    // The terrains, lowest priority first, numbered for the blended tiles' corners.
    let mut terrains: Vec<(i32, usize)> = source
        .tiles
        .iter()
        .enumerate()
        .filter_map(|(at, tile)| {
            tile.as_ref().filter(|tile| tile.kind == TileKind::Terrain).map(|tile| (tile.priority, at))
        })
        .collect();
    terrains.sort();
    terrains.truncate(usize::from(NO_TERRAIN));
    let rank: HashMap<u16, u8> =
        terrains.iter().enumerate().map(|(rank, &(_, at))| ((at + 1) as u16, rank as u8)).collect();
    let terrain_tiles: Vec<&Arc<TileAsset>> =
        terrains.iter().filter_map(|&(_, at)| source.tiles[at].as_ref()).collect();
    let corner = |x: i32, y: i32| rank.get(&map.cells.get(x, y)).copied().unwrap_or(NO_TERRAIN);
    let mut chunks: BTreeMap<[i32; 2], Vec<TileQuad>> = BTreeMap::new();
    let chunk_of = |x: i32, y: i32| [x.div_euclid(CHUNK), y.div_euclid(CHUNK)];
    let half = cell * 0.5;
    // Each animated tile's flipbook for each sprite it draws, numbered from 1.
    let mut animations: Vec<TileAnimation> = Vec::new();
    let mut animation_of: HashMap<(u16, SpriteRef), u16> = HashMap::new();
    let mut animate = |number: u16, tile: &TileAsset, sprite: SpriteRef| -> u16 {
        let Some(book) = tile.animation.filter(|book| !book.is_still()) else { return 0 };
        *animation_of.entry((number, sprite)).or_insert_with(|| {
            let uvs = (0..book.frames.min(1024))
                .map_while(|frame| {
                    frame_look(source.looks, sprite, frame, book.frames).map(|look| look.uv(false, false))
                })
                .collect();
            animations.push(TileAnimation { flipbook: book, uvs });
            animations.len().min(usize::from(u16::MAX)) as u16
        })
    };
    let quad_of = |look: &SpriteLook, center: Vec2, axes: Axes| TileQuad {
        center: center.into(),
        axis_x: (Vec2::new(axes.0[0] as f32, axes.0[1] as f32) * half).into(),
        axis_y: (Vec2::new(axes.1[0] as f32, axes.1[1] as f32) * half).into(),
        uv: look.uv(false, false),
        texture: look.texture,
        normal: look.normal,
        flags: if look.nearest { voxear_render::sprites::QUAD_NEAREST } else { 0 },
        corners: [NO_TERRAIN; 4],
        cell: [0, 0],
        animation: 0,
    };

    // Plain and rule tiles, in their cells.
    let mut display: BTreeMap<[i32; 2], ()> = BTreeMap::new();
    for (x, y, number) in map.cells.iter() {
        let Some(tile) = tile_of(number) else { continue };
        if tile.kind == TileKind::Terrain {
            for (dx, dy) in [(-1, -1), (0, -1), (-1, 0), (0, 0)] {
                display.insert([x + dx, y + dy], ());
            }
            continue;
        }
        let (sprite, axes) = tile.pick(|dx, dy| map.cells.get(x + dx, y + dy) == number);
        let Some(look) = source.looks.get(&sprite) else { continue };
        let center = (Vec2::new(x as f32, y as f32) + 0.5) * cell;
        let quad = TileQuad { animation: animate(number, tile, sprite), cell: [x, y], ..quad_of(look, center, axes) };
        chunks.entry(chunk_of(x, y)).or_default().push(quad);
    }

    // Terrains, on the dual grid: the tile at (x, y) sits over the corner where cells x and x + 1 meet those y and
    // y + 1.
    let art_terrains: Vec<bool> = terrain_tiles.iter().map(|tile| tile.dual.is_some()).collect();
    let mut terrain_looks: Vec<TileTerrain> = Vec::new();
    let mut art_pixels = 0.0f32;
    for (rank, tile) in terrain_tiles.iter().enumerate() {
        let number = (terrains[rank].1 + 1) as u16;
        let look = source.looks.get(&tile.sprite);
        if art_pixels == 0.0 {
            art_pixels = look.map_or(0.0, |look| look.rect[2]);
        }
        terrain_looks.push(TileTerrain {
            texture: look.map_or(voxear_render::TextureId(u32::MAX), |look| look.texture),
            uv: look.map_or([0.0; 4], |look| look.uv(false, false)),
            pixels: look.map_or([1.0, 1.0], |look| [look.rect[2], look.rect[3]]),
            roughness: tile.roughness,
            scale: tile.noise_scale,
            animation: animate(number, tile, tile.sprite),
        });
    }
    for &[x, y] in display.keys() {
        let corners = [corner(x, y + 1), corner(x + 1, y + 1), corner(x, y), corner(x + 1, y)];
        let present: Vec<u8> = {
            let mut present: Vec<u8> = corners.iter().copied().filter(|&c| c != NO_TERRAIN).collect();
            present.sort();
            present.dedup();
            present
        };
        let center = (Vec2::new(x as f32, y as f32) + 1.0) * cell;
        let blended = present.iter().any(|&rank| !art_terrains[usize::from(rank)]);
        let quads = chunks.entry(chunk_of(x, y)).or_default();
        if blended && present.iter().all(|&rank| terrain_looks[usize::from(rank)].texture.0 != u32::MAX) {
            let first = &terrain_looks[usize::from(present[0])];
            quads.push(TileQuad {
                center: center.into(),
                axis_x: [half.x, 0.0],
                axis_y: [0.0, half.y],
                uv: first.uv,
                texture: first.texture,
                normal: None,
                flags: voxear_render::sprites::QUAD_BLENDED,
                corners,
                cell: [x, y],
                animation: 0,
            });
        }
        // Edge tiles drawn by hand, lowest first: each over the corners of its priority or higher.
        for &rank in present.iter().filter(|&&rank| art_terrains[usize::from(rank)]) {
            let mask = corners
                .iter()
                .zip([8u8, 1, 4, 2])
                .filter(|(c, _)| **c != NO_TERRAIN && **c >= rank)
                .fold(0u8, |mask, (_, bit)| mask | bit);
            let dual = terrain_tiles[usize::from(rank)].dual.as_ref();
            let Some(look) = dual.and_then(|dual| dual.sprite(mask)).and_then(|sprite| source.looks.get(&sprite))
            else {
                continue;
            };
            quads.push(quad_of(look, center, super::tiles::UPRIGHT));
        }
    }

    let chunks = chunks
        .into_iter()
        .filter(|(_, quads)| !quads.is_empty())
        .map(|([cx, cy], quads)| {
            // The dual grid's tiles reach half a cell past the chunk's cells.
            let low = (Vec2::new(cx as f32, cy as f32) * CHUNK as f32 - 0.5) * cell;
            let high = (Vec2::new(cx as f32 + 1.0, cy as f32 + 1.0) * CHUNK as f32 + 1.5) * cell;
            TileChunk { bounds: [low.into(), high.into()], quads }
        })
        .collect();
    TileQuads {
        chunks,
        terrains: terrain_looks,
        animations,
        art_pixels: art_pixels.max(1.0),
        color: map.color,
        sorting_layer: map.sorting_layer,
        order: map.order,
        lit: map.lit,
    }
}

/// Merges solid cells into boxes, each its lowest cell and how many cells
/// across and up: row by row, each run of cells joined to the same run in
/// the rows above.
pub fn boxes(solid: &HashSet<[i32; 2]>) -> Vec<([i32; 2], [i32; 2])> {
    let mut rows: BTreeMap<i32, Vec<i32>> = BTreeMap::new();
    for &[x, y] in solid {
        rows.entry(y).or_default().push(x);
    }
    // Each row's runs, from where to where.
    let mut open: HashMap<(i32, i32), ([i32; 2], i32)> = HashMap::new();
    let mut done = Vec::new();
    let mut last_y = None;
    for (y, mut xs) in rows {
        xs.sort();
        let mut runs = Vec::new();
        for x in xs {
            match runs.last_mut() {
                Some((_, end)) if *end + 1 == x => *end = x,
                _ => runs.push((x, x)),
            }
        }
        // Boxes not carried on into this row are done.
        let follows = last_y == Some(y - 1);
        let mut next = HashMap::new();
        for run in runs {
            match open.remove(&run).filter(|_| follows) {
                Some((low, height)) => drop(next.insert(run, (low, height + 1))),
                None => drop(next.insert(run, ([run.0, y], 1))),
            }
        }
        done.extend(open.drain().map(|((start, end), (low, height))| (low, [end - start + 1, height])));
        open = next;
        last_y = Some(y);
    }
    done.extend(open.into_iter().map(|((start, end), (low, height))| (low, [end - start + 1, height])));
    done.sort();
    done
}

/// The outlines round solid cells, each a loop of cell corners turning
/// anticlockwise round what is solid (clockwise round a hole), with no
/// corner along a straight side.
pub fn outlines(solid: &HashSet<[i32; 2]>) -> Vec<Vec<[i32; 2]>> {
    // Every side of a solid cell with nothing beyond it, from corner to corner, the solid on its left.
    let mut next: HashMap<[i32; 2], Vec<[i32; 2]>> = HashMap::new();
    for &[x, y] in solid {
        let open = |dx: i32, dy: i32| !solid.contains(&[x + dx, y + dy]);
        let mut side = |from: [i32; 2], to: [i32; 2]| next.entry(from).or_default().push(to);
        if open(0, -1) {
            side([x, y], [x + 1, y]);
        }
        if open(1, 0) {
            side([x + 1, y], [x + 1, y + 1]);
        }
        if open(0, 1) {
            side([x + 1, y + 1], [x, y + 1]);
        }
        if open(-1, 0) {
            side([x, y + 1], [x, y]);
        }
    }
    let mut starts: Vec<[i32; 2]> = next.keys().copied().collect();
    starts.sort();
    let mut loops = Vec::new();
    for start in starts {
        while next.get(&start).is_some_and(|out| !out.is_empty()) {
            let mut corners = vec![start];
            let mut at = start;
            let mut heading: Option<[i32; 2]> = None;
            loop {
                let outs = next.get_mut(&at).expect("a side goes on from every corner it reaches");
                // Where two outlines touch at a corner, turn left first, keeping each loop apart.
                let pick = match heading {
                    Some(h) if outs.len() > 1 => {
                        let left = [-h[1], h[0]];
                        outs.iter().position(|o| [o[0] - at[0], o[1] - at[1]] == left).unwrap_or(0)
                    }
                    _ => 0,
                };
                let to = outs.swap_remove(pick);
                heading = Some([to[0] - at[0], to[1] - at[1]]);
                at = to;
                if at == start {
                    break;
                }
                corners.push(at);
            }
            loops.push(straightened(corners));
        }
    }
    loops
}

/// A loop with the corners along straight sides left out.
fn straightened(corners: Vec<[i32; 2]>) -> Vec<[i32; 2]> {
    let n = corners.len();
    (0..n)
        .filter(|&i| {
            let (a, b, c) = (corners[(i + n - 1) % n], corners[i], corners[(i + 1) % n]);
            (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]) != 0
        })
        .map(|i| corners[i])
        .collect()
}

/// A tilemap's cells that collide, by their tiles.
pub fn solid_cells(map: &Tilemap, tiles: &[Option<Arc<TileAsset>>]) -> HashSet<[i32; 2]> {
    let collides: Vec<bool> = tiles.iter().map(|tile| tile.as_ref().is_some_and(|tile| tile.collider)).collect();
    map.cells
        .iter()
        .filter(|&(_, _, n)| collides.get(usize::from(n) - 1).copied().unwrap_or(false))
        .map(|(x, y, _)| [x, y])
        .collect()
}

/// A number that changes whenever what a tilemap is drawn from does.
pub fn key(map: &Tilemap, cell: Vec2, extra: u64) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (map.revision, &map.tiles, map.sorting_layer, map.order, map.lit, extra).hash(&mut hasher);
    (cell.x.to_bits(), cell.y.to_bits(), map.color.map(f32::to_bits)).hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use voxear_render::TextureId;

    use super::*;
    use crate::two_d::tiles::DualSet;

    fn guid(n: u8) -> AssetGuid {
        format!("{n:032x}").parse().unwrap()
    }

    fn look(texture: u32) -> SpriteLook {
        SpriteLook {
            texture: TextureId(texture),
            normal: None,
            rect: [0.0, 0.0, 8.0, 8.0],
            picture: [8.0, 8.0],
            pixels_per_unit: 8.0,
            pivot: [0.5, 0.5],
            border: [0.0; 4],
            nearest: true,
        }
    }

    #[test]
    fn painting_fills_and_flooding_keep_to_what_they_should() {
        let mut map = Tilemap::default();
        assert!(map.set(0, 0, Some(guid(1))));
        assert_eq!(map.tile(0, 0), Some(guid(1)));
        assert_eq!(map.fill_box([0, 0], [3, 2], Some(guid(2))), 12);
        assert_eq!(map.tiles, [guid(1), guid(2)]);
        // A hole in the middle, flooded with what was round it, stays within the painted box's ring.
        map.set(1, 1, None);
        assert_eq!(map.flood(0, 0, Some(guid(1))), 11);
        assert_eq!(map.tile(1, 1), None);
        assert_eq!(map.flood(1, 1, Some(guid(3))), 1, "the hole only: walled in");
        assert_eq!(map.flood(-5, -5, Some(guid(3))), 0, "far outside, nothing");
        map.fill_box([0, 0], [3, 2], Some(guid(3)));
        map.tidy();
        assert_eq!(map.tiles, [guid(3)]);
        assert_eq!(map.cells.get(2, 2), 1);
    }

    #[test]
    fn boxes_merge_runs_into_the_rows_above() {
        // An L: a floor of 4 and a wall of 3 standing on its left end.
        let solid: HashSet<[i32; 2]> = [[0, 0], [1, 0], [2, 0], [3, 0], [0, 1], [0, 2], [0, 3]].into();
        let found = boxes(&solid);
        assert_eq!(found, [([0, 0], [4, 1]), ([0, 1], [1, 3])]);
        let square: HashSet<[i32; 2]> = (0..3).flat_map(|x| (0..3).map(move |y| [x, y])).collect();
        assert_eq!(boxes(&square), [([0, 0], [3, 3])]);
    }

    #[test]
    fn outlines_go_round_the_solid_and_round_holes_the_other_way() {
        let ring: HashSet<[i32; 2]> =
            (0..3).flat_map(|x| (0..3).map(move |y| [x, y])).filter(|c| *c != [1, 1]).collect();
        let loops = outlines(&ring);
        assert_eq!(loops.len(), 2);
        let area = |l: &Vec<[i32; 2]>| {
            (0..l.len())
                .map(|i| {
                    let (a, b) = (l[i], l[(i + 1) % l.len()]);
                    (a[0] * b[1] - b[0] * a[1]) as f32 * 0.5
                })
                .sum::<f32>()
        };
        let mut areas: Vec<f32> = loops.iter().map(area).collect();
        areas.sort_by(f32::total_cmp);
        assert_eq!(areas, [-1.0, 9.0], "the hole clockwise, the outside anticlockwise");
        assert!(loops.iter().all(|l| l.len() == 4), "straight sides have no corners along them: {loops:?}");
    }

    #[test]
    fn terrains_sit_on_the_dual_grid_blended_or_drawn_by_their_edge_tiles() {
        let mut map = Tilemap::default();
        // Grass (blended) at the left, stone (with edge tiles) on the right of it.
        map.set(0, 0, Some(guid(1)));
        map.set(1, 0, Some(guid(2)));
        let grass = TileAsset { kind: TileKind::Terrain, sprite: SpriteRef::Picture(guid(10)), ..TileAsset::default() };
        let dual = DualSet { sheet: guid(20), first: 0, layout: crate::two_d::tiles::DualLayout::Mask };
        let stone = TileAsset { sprite: SpriteRef::Picture(guid(11)), priority: 1, dual: Some(dual), ..grass.clone() };
        let mut looks = HashMap::new();
        looks.insert(SpriteRef::Picture(guid(10)), look(10));
        looks.insert(SpriteRef::Picture(guid(11)), look(11));
        for id in 0..16 {
            looks.insert(SpriteRef::Sheet { sheet: guid(20), id }, look(100 + id));
        }
        let source = TileSource { tiles: vec![Some(Arc::new(grass)), Some(Arc::new(stone))], looks: &looks };
        let quads = build(&map, Vec2::ONE, &source);
        let all: Vec<&TileQuad> = quads.chunks.iter().flat_map(|chunk| &chunk.quads).collect();
        assert_eq!(quads.terrains.len(), 2);
        assert_eq!(quads.art_pixels, 8.0);
        // Two cells make three display tiles across and two up.
        let blended: Vec<&&TileQuad> =
            all.iter().filter(|q| q.flags & voxear_render::sprites::QUAD_BLENDED != 0).collect();
        assert_eq!(blended.len(), 4, "where grass is at a corner");
        let middle = blended.iter().find(|q| q.cell == [0, 0]).unwrap();
        assert_eq!(middle.center, [1.0, 1.0], "over the corner where the cells meet");
        assert_eq!(middle.corners, [NO_TERRAIN, NO_TERRAIN, 0, 1], "grass below left, stone below right");
        // Stone's edge tile over that corner: only the bottom right of its corners, mask 2.
        assert!(all.iter().any(|q| q.center == [1.0, 1.0] && q.texture == TextureId(102)));
    }

    #[test]
    fn rule_and_plain_tiles_sit_in_their_cells() {
        let mut map = Tilemap::default();
        map.set(2, -1, Some(guid(1)));
        let plain = TileAsset { sprite: SpriteRef::Picture(guid(10)), ..TileAsset::default() };
        let looks = HashMap::from([(SpriteRef::Picture(guid(10)), look(10))]);
        let source = TileSource { tiles: vec![Some(Arc::new(plain))], looks: &looks };
        let quads = build(&map, Vec2::new(2.0, 1.0), &source);
        let quad = quads.chunks[0].quads[0];
        assert_eq!((quad.center, quad.axis_x, quad.axis_y), ([5.0, -0.5], [1.0, 0.0], [0.0, 0.5]));
    }

    #[test]
    fn an_animated_tile_carries_each_frame_of_its_sprites_and_a_still_one_none() {
        let mut map = Tilemap::default();
        map.set(0, 0, Some(guid(1)));
        map.set(1, 0, Some(guid(1)));
        map.set(3, 0, Some(guid(2)));
        let book = voxear_render::Flipbook { frames: 3, ..voxear_render::Flipbook::default() };
        let first = SpriteRef::Sheet { sheet: guid(20), id: 4 };
        let swaying = TileAsset { sprite: first, animation: Some(book), ..TileAsset::default() };
        let still = TileAsset { sprite: SpriteRef::Sheet { sheet: guid(20), id: 0 }, ..TileAsset::default() };
        assert_eq!(swaying.sprites().len(), 3, "its frames are loaded with it");
        let mut looks = HashMap::new();
        for id in 0..8 {
            let mut frame = look(1);
            frame.picture = [64.0, 8.0];
            frame.rect = [id as f32 * 8.0, 0.0, 8.0, 8.0];
            looks.insert(SpriteRef::Sheet { sheet: guid(20), id }, frame);
        }
        let source = TileSource { tiles: vec![Some(Arc::new(swaying)), Some(Arc::new(still))], looks: &looks };
        let quads = build(&map, Vec2::ONE, &source);
        assert_eq!(quads.animations.len(), 1, "the two swaying cells share their flipbook");
        let uvs: Vec<f32> = quads.animations[0].uvs.iter().map(|uv| uv[0]).collect();
        assert_eq!(uvs, [0.5, 0.625, 0.75], "sprites 4, 5 and 6 of the sheet");
        let all: Vec<&TileQuad> = quads.chunks.iter().flat_map(|chunk| &chunk.quads).collect();
        let animated: Vec<[i32; 2]> = all.iter().filter(|q| q.animation == 1).map(|q| q.cell).collect();
        assert_eq!(animated, [[0, 0], [1, 0]], "each knows its cell, for its own start");
        assert!(all.iter().any(|q| q.animation == 0 && q.cell == [3, 0]));
    }
}
