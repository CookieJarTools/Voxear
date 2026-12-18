//! A tilemap's cells: which of its tiles each holds, in chunks of 16 by 16
//! made as they are painted, so a map may reach any way without room for
//! what is empty.
//!
//! Saved small, as saved edits go to every player who joins: each chunk's
//! place, then its cells as runs of the same tile, in variable-length
//! numbers, the whole squeezed, as base64 in a scene file.

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Cells a chunk is across and up.
pub const CHUNK: i32 = 16;
const CHUNK_CELLS: usize = (CHUNK * CHUNK) as usize;
/// The first byte of the saved form, so a later one can be told apart.
const FORMAT: u8 = 1;
/// The most chunks a saved map may hold: 16 million cells.
const MOST_CHUNKS: usize = 65_536;

/// Which tile each cell holds: 0 for none, else one more than the tile's
/// place in its tilemap's list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TileCells {
    chunks: BTreeMap<[i32; 2], Box<[u16; CHUNK_CELLS]>>,
}

fn chunk_of(x: i32, y: i32) -> ([i32; 2], usize) {
    let chunk = [x.div_euclid(CHUNK), y.div_euclid(CHUNK)];
    let at = (y.rem_euclid(CHUNK) * CHUNK + x.rem_euclid(CHUNK)) as usize;
    (chunk, at)
}

impl TileCells {
    pub fn get(&self, x: i32, y: i32) -> u16 {
        let (chunk, at) = chunk_of(x, y);
        self.chunks.get(&chunk).map_or(0, |cells| cells[at])
    }

    /// Puts `tile` in a cell; whether that changed it. A chunk left empty
    /// is let go.
    pub fn set(&mut self, x: i32, y: i32, tile: u16) -> bool {
        let (chunk, at) = chunk_of(x, y);
        let Some(cells) = self.chunks.get_mut(&chunk) else {
            if tile == 0 {
                return false;
            }
            let mut cells = Box::new([0; CHUNK_CELLS]);
            cells[at] = tile;
            self.chunks.insert(chunk, cells);
            return true;
        };
        if cells[at] == tile {
            return false;
        }
        cells[at] = tile;
        if tile == 0 && cells.iter().all(|&cell| cell == 0) {
            self.chunks.remove(&chunk);
        }
        true
    }

    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    pub fn clear(&mut self) {
        self.chunks.clear();
    }

    /// The chunks holding anything, by their places.
    pub fn chunks(&self) -> impl Iterator<Item = [i32; 2]> + '_ {
        self.chunks.keys().copied()
    }

    /// Every cell holding a tile: its place and the tile.
    pub fn iter(&self) -> impl Iterator<Item = (i32, i32, u16)> + '_ {
        self.chunks.iter().flat_map(|(&[cx, cy], cells)| {
            cells.iter().enumerate().filter(|(_, tile)| **tile != 0).map(move |(at, &tile)| {
                let (x, y) = (at as i32 % CHUNK, at as i32 / CHUNK);
                (cx * CHUNK + x, cy * CHUNK + y, tile)
            })
        })
    }

    /// The cells of one chunk that hold a tile.
    pub fn in_chunk(&self, chunk: [i32; 2]) -> impl Iterator<Item = (i32, i32, u16)> + '_ {
        self.chunks.get(&chunk).into_iter().flat_map(move |cells| {
            cells.iter().enumerate().filter(|(_, tile)| **tile != 0).map(move |(at, &tile)| {
                let (x, y) = (at as i32 % CHUNK, at as i32 / CHUNK);
                (chunk[0] * CHUNK + x, chunk[1] * CHUNK + y, tile)
            })
        })
    }

    /// How many cells hold a tile.
    pub fn count(&self) -> usize {
        self.chunks.values().map(|cells| cells.iter().filter(|&&tile| tile != 0).count()).sum()
    }

    /// The lowest and highest cells holding a tile, or none.
    pub fn bounds(&self) -> Option<([i32; 2], [i32; 2])> {
        let mut found: Option<([i32; 2], [i32; 2])> = None;
        for (x, y, _) in self.iter() {
            let (low, high) = found.get_or_insert(([x, y], [x, y]));
            *low = [low[0].min(x), low[1].min(y)];
            *high = [high[0].max(x), high[1].max(y)];
        }
        found
    }

    /// Changes every tile number by `map`, as after the tilemap's list of
    /// tiles changed; 0 stays 0.
    pub fn renumber(&mut self, map: impl Fn(u16) -> u16) {
        for cells in self.chunks.values_mut() {
            for cell in cells.iter_mut().filter(|cell| **cell != 0) {
                *cell = map(*cell);
            }
        }
        self.chunks.retain(|_, cells| cells.iter().any(|&tile| tile != 0));
    }

    /// The cells in their smallest form: the format, then the number of
    /// chunks, then each chunk's place, zigzagged, and its cells as runs,
    /// each its length and tile, all variable-length numbers, squeezed.
    pub fn encode(&self) -> Vec<u8> {
        let mut plain = Vec::new();
        put(&mut plain, self.chunks.len() as u64);
        for (&[cx, cy], cells) in &self.chunks {
            put(&mut plain, zigzag(cx));
            put(&mut plain, zigzag(cy));
            let mut at = 0;
            while at < CHUNK_CELLS {
                let tile = cells[at];
                let run = cells[at..].iter().take_while(|&&cell| cell == tile).count();
                put(&mut plain, run as u64);
                put(&mut plain, u64::from(tile));
                at += run;
            }
        }
        let mut bytes = vec![FORMAT];
        bytes.extend((plain.len() as u32).to_le_bytes());
        bytes.extend(zstd::bulk::compress(&plain, 9).unwrap_or_default());
        bytes
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() >= 5, "too short to be a tilemap's cells");
        ensure!(bytes[0] == FORMAT, "a tilemap's cells saved in a later form ({})", bytes[0]);
        let length = u32::from_le_bytes(bytes[1..5].try_into()?) as usize;
        ensure!(length <= MOST_CHUNKS * CHUNK_CELLS * 6 + 16, "a tilemap's cells too large to be real");
        let plain = zstd::bulk::decompress(&bytes[5..], length).context("unpacking a tilemap's cells")?;
        let mut reader = &plain[..];
        let count = take(&mut reader)? as usize;
        ensure!(count <= MOST_CHUNKS, "{count} chunks of cells is more than a tilemap holds");
        let mut cells = Self::default();
        for _ in 0..count {
            let chunk = [unzigzag(take(&mut reader)?)?, unzigzag(take(&mut reader)?)?];
            let mut tiles = Box::new([0u16; CHUNK_CELLS]);
            let mut at = 0;
            while at < CHUNK_CELLS {
                let run = take(&mut reader)? as usize;
                let tile = u16::try_from(take(&mut reader)?).context("a tile number past the most there are")?;
                ensure!(run > 0 && at + run <= CHUNK_CELLS, "a run of cells past its chunk");
                tiles[at..at + run].fill(tile);
                at += run;
            }
            if tiles.iter().any(|&tile| tile != 0) {
                cells.chunks.insert(chunk, tiles);
            }
        }
        Ok(cells)
    }

    /// As a scene file writes it.
    pub fn to_text(&self) -> String {
        match self.is_empty() {
            true => String::new(),
            false => base64::encode(self.encode()),
        }
    }

    pub fn from_text(text: &str) -> Result<Self> {
        match text.trim() {
            "" => Ok(Self::default()),
            text => Self::decode(&base64::decode(text).context("a tilemap's cells are not base64")?),
        }
    }
}

impl Serialize for TileCells {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_text())
    }
}

impl<'de> Deserialize<'de> for TileCells {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::from_text(&text).map_err(|error| serde::de::Error::custom(format!("{error:#}")))
    }
}

fn zigzag(n: i32) -> u64 {
    u64::from(((n << 1) ^ (n >> 31)) as u32)
}

fn unzigzag(n: u64) -> Result<i32> {
    let n = u32::try_from(n).context("a chunk's place past the most there are")?;
    Ok(((n >> 1) as i32) ^ -((n & 1) as i32))
}

fn put(out: &mut Vec<u8>, mut n: u64) {
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn take(reader: &mut &[u8]) -> Result<u64> {
    let mut n = 0u64;
    for shift in (0..64).step_by(7) {
        let Some((&byte, rest)) = reader.split_first() else { bail!("a tilemap's cells end too soon") };
        *reader = rest;
        n |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(n);
        }
    }
    bail!("a number too long in a tilemap's cells")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_are_kept_by_chunk_either_side_of_zero() {
        let mut cells = TileCells::default();
        assert!(cells.set(-1, -17, 3));
        assert!(!cells.set(-1, -17, 3), "already so");
        assert!(cells.set(40, 2, 1));
        assert_eq!(cells.get(-1, -17), 3);
        assert_eq!(cells.get(0, 0), 0);
        assert_eq!(cells.chunks().collect::<Vec<_>>(), [[-1, -2], [2, 0]]);
        assert_eq!(cells.bounds(), Some(([-1, -17], [40, 2])));
        assert!(cells.set(-1, -17, 0));
        assert_eq!(cells.chunks().count(), 1, "an emptied chunk is let go");
        let mut found: Vec<_> = cells.iter().collect();
        found.sort();
        assert_eq!(found, [(40, 2, 1)]);
    }

    #[test]
    fn cells_read_back_as_saved_and_a_painted_map_saves_small() {
        let mut cells = TileCells::default();
        // Ground 200 cells long and 8 deep, a cave cut into it and a few stray tiles, as a level might be.
        for x in -100..100 {
            for y in -8..0 {
                cells.set(x, y, if (x * 7 + y * 3) % 31 == 0 { 2 } else { 1 });
            }
        }
        for x in 10..20 {
            cells.set(x, -4, 0);
        }
        cells.set(5, 30, 7);
        let text = cells.to_text();
        let back = TileCells::from_text(&text).unwrap();
        assert_eq!(back, cells);
        assert!(text.len() < 400, "1,600 cells in {} characters", text.len());
        assert_eq!(TileCells::from_text("").unwrap(), TileCells::default());
    }

    #[test]
    fn damaged_cells_are_refused_not_read_wrong() {
        let mut cells = TileCells::default();
        cells.set(1, 1, 1);
        let mut bytes = cells.encode();
        bytes[0] = 9;
        assert!(TileCells::decode(&bytes).is_err());
        assert!(TileCells::decode(&[1, 0]).is_err());
        let bad = TileCells::decode(&[1, 200, 0, 0, 0, 1, 2, 3]);
        assert!(bad.is_err());
    }

    #[test]
    fn renumbering_follows_a_changed_list() {
        let mut cells = TileCells::default();
        cells.set(0, 0, 1);
        cells.set(1, 0, 2);
        cells.renumber(|tile| if tile == 1 { 0 } else { tile - 1 });
        assert_eq!((cells.get(0, 0), cells.get(1, 0)), (0, 1));
    }
}
