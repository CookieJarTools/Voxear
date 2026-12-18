//! A tilemap's cells as scripts, `vox editor call` and `vox mcp` change
//! them: one command a call, in words. Its other settings, and every other
//! 2D component's, are read and written whole (see `script_components`).
//!
//! - `get X Y`: the tile in a cell, by GUID, or nothing;
//! - `set X Y TILE`: puts a tile in a cell, `-` to empty it; 1 if it changed;
//! - `fill X0 Y0 X1 Y1 TILE`: fills a box of cells; how many changed;
//! - `flood X Y TILE`: fills the cells joined to one that hold what it
//!   holds, as a paint bucket does; how many changed;
//! - `clear`: empties every cell; `count`: how many cells hold a tile;
//! - `bounds`: the lowest and highest painted cells, `X0 Y0 X1 Y1`.

use anyhow::{Context, Result, bail};
use voxear_assets::AssetGuid;
use voxear_ecs::{Entity, World};

use super::tilemaps::Tilemap;

/// Runs one command on `entity`'s Tilemap: see the module.
pub fn cells(world: &mut World, entity: Entity, command: &str) -> Result<String> {
    let map = world.get_mut::<Tilemap>(entity).context("it has no Tilemap")?;
    let words: Vec<&str> = command.split_whitespace().collect();
    let number = |at: usize| -> Result<i32> {
        let word = words.get(at).context("too few numbers")?;
        word.parse().with_context(|| format!("{word} is not a whole number"))
    };
    let tile = |at: usize| -> Result<Option<AssetGuid>> {
        match words.get(at).copied() {
            None => bail!("no tile is named"),
            Some("-") | Some("") => Ok(None),
            Some(word) => Ok(Some(word.parse().map_err(|_| anyhow::anyhow!("{word} is not a tile's GUID"))?)),
        }
    };
    Ok(match words.first().copied() {
        Some("get") => map.tile(number(1)?, number(2)?).map(|tile| tile.to_string()).unwrap_or_default(),
        Some("set") => u8::from(map.set(number(1)?, number(2)?, tile(3)?)).to_string(),
        Some("fill") => map.fill_box([number(1)?, number(2)?], [number(3)?, number(4)?], tile(5)?).to_string(),
        Some("flood") => map.flood(number(1)?, number(2)?, tile(3)?).to_string(),
        Some("clear") => {
            map.clear();
            String::new()
        }
        Some("count") => map.cells.count().to_string(),
        Some("bounds") => match map.cells.bounds() {
            Some((low, high)) => format!("{} {} {} {}", low[0], low[1], high[0], high[1]),
            None => String::new(),
        },
        Some(other) => bail!("{other} is not a tilemap command: get, set, fill, flood, clear, count or bounds"),
        None => bail!("no command"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_paint_and_read_a_tilemap() {
        let mut world = World::new();
        let entity = world.spawn((Tilemap::default(),));
        let grass = AssetGuid::new_random();
        assert_eq!(cells(&mut world, entity, &format!("fill 0 0 3 1 {grass}")).unwrap(), "8");
        assert_eq!(cells(&mut world, entity, "set 1 1 -").unwrap(), "1");
        assert_eq!(cells(&mut world, entity, "get 0 0").unwrap(), grass.to_string());
        assert_eq!(cells(&mut world, entity, "get 1 1").unwrap(), "");
        assert_eq!(cells(&mut world, entity, "count").unwrap(), "7");
        assert_eq!(cells(&mut world, entity, "bounds").unwrap(), "0 0 3 1");
        assert!(cells(&mut world, entity, "paint 0 0").is_err());
        cells(&mut world, entity, "clear").unwrap();
        assert_eq!(cells(&mut world, entity, "count").unwrap(), "0");
    }
}
