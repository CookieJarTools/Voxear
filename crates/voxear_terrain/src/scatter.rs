//! Plants scattered over a heightmap terrain by rule: a Foliage under a
//! Terrain grows its plants where the terrain's surfaces, heights, slopes
//! and climate suit them, as one under a Block World does on its blocks
//! (`blocks::grow`), by the same rule: its tries on a grid `spacing` apart,
//! kept by their chance, in patches, a `separation` apart, each at a place
//! and size of its own.
//!
//! Its plants are worked out a tile of the terrain at a time, from nothing
//! but the tile's place, the rule and the ground, so the same terrain grows
//! the same plants every time, tiles meet with none twice and none missed,
//! and a terrain without end grows them as its tiles are made. A try stands
//! where it falls, at the ground's height there, on the surfaces it names
//! by as much of the ground as they are, so a wood thins out at its edge.

use crate::{
    TILE_QUADS, Terrain,
    blocks::grow::{GrowRule, mixed, patchy, unit},
    surfaces::ClimateSource,
};

/// A plant a rule grows on a terrain: where it stands, in metres from the
/// terrain's Obj, how far it is turned about its upright, in radians, and
/// its size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scattered {
    pub at: [f32; 3],
    pub yaw: f32,
    pub scale: f32,
}

/// What a rule asks of a terrain's ground beside its own rule: the
/// surfaces its plants stand on, by their number on the terrain (none for
/// any ground), how high the terrain's Obj stands over the sea, and where
/// its climate comes from.
pub struct Ground<'a> {
    pub surfaces: &'a [u32],
    pub above_sea: f32,
    pub climate: ClimateSource<'a>,
}

/// What tells one terrain rule's tries from a block world's with the same
/// numbers.
const SALT: u32 = 0x7E44_A1B5;

/// The plants `rule` grows on `terrain`'s tile `tile`, counted from its Obj
/// along x and z, on `ground`. A tile is [`TILE_QUADS`] spacings wide; a
/// tile the terrain's heights do not reach grows none.
pub fn tile(rule: &GrowRule, terrain: &Terrain, ground: &Ground, tile: [i32; 2]) -> Vec<Scattered> {
    let heights = &terrain.heights;
    let width = TILE_QUADS as f32 * heights.spacing();
    let low = tile.map(|t| t as f32 * width);
    let high = low.map(|v| v + width);
    // A terrain without end's heights start at its window's corner.
    let offset = terrain.offset();
    let patch = SALT ^ rule.seed.wrapping_mul(0x9E37_79B9);
    let mut grown = Vec::new();
    for site in rule.placement().tries_near(SALT, low, high, 0.0) {
        let [x, z] = site.at;
        if x < low[0] || z < low[1] || x >= high[0] || z >= high[1] {
            continue;
        }
        let (lx, lz) = (x - offset.x, z - offset.z);
        if !heights.contains(lx, lz) || heights.cut_at(lx, lz) {
            continue;
        }
        if rule.patches > 0.0 && patchy(patch, site.at, rule.patches.max(1.0)) < 0.5 {
            continue;
        }
        let height = heights.height_at(lx, lz);
        let slope = slope_at(terrain, lx, lz);
        if !rule.stands_on(ground.above_sea + height, slope) {
            continue;
        }
        if (rule.temperature.is_some() || rule.humidity.is_some()) && !rule.likes(ground.climate.at(lx, lz, height)) {
            continue;
        }
        // On its surfaces by as much of the ground as they are there.
        if !ground.surfaces.is_empty() && unit(mixed(site.seed, 3)) >= share(terrain, ground.surfaces, lx, lz) {
            continue;
        }
        let yaw = if rule.aligned {
            f32::from(site.turns) * std::f32::consts::FRAC_PI_2
        } else {
            unit(mixed(site.seed, 2)) * std::f32::consts::TAU
        };
        let scale = rule.scale[0] + (rule.scale[1] - rule.scale[0]) * unit(mixed(site.seed, 1));
        grown.push(Scattered { at: [x, height, z], yaw, scale });
    }
    grown
}

/// How steeply `terrain`'s ground rises at `(x, z)`, in metres from its
/// heights' corner, in metres a metre: over a spacing either way, or the
/// part of that on the terrain at its edges.
fn slope_at(terrain: &Terrain, x: f32, z: f32) -> f32 {
    let heights = &terrain.heights;
    let (step, [w, l]) = (heights.spacing(), heights.size());
    let rise = |from: f32, to: f32, along: &dyn Fn(f32) -> f32| (along(to) - along(from)) / (to - from).max(1e-4);
    let dx = rise((x - step).max(0.0), (x + step).min(w), &|v| heights.height_at(v, z));
    let dz = rise((z - step).max(0.0), (z + step).min(l), &|v| heights.height_at(x, v));
    (dx * dx + dz * dz).sqrt()
}

/// How much of the ground at `(x, z)`, in metres from `terrain`'s heights'
/// corner, is one of `surfaces`, from 0 to 1: a terrain of one material is
/// all its first surface.
fn share(terrain: &Terrain, surfaces: &[u32], x: f32, z: f32) -> f32 {
    let Some(weights) = &terrain.weights else {
        return if surfaces.contains(&0) { 1.0 } else { 0.0 };
    };
    let spacing = terrain.heights.spacing();
    let at = |v: f32| (v / spacing).round() as i64;
    let shares = weights.shares_at(at(x), at(z));
    let sum: u32 = shares
        .iter()
        .filter(|(surface, _)| surfaces.contains(&u32::from(*surface)))
        .map(|&(_, share)| u32::from(share))
        .sum();
    (sum as f32 / 255.0).min(1.0)
}

/// The tiles of `terrain` within `reach` metres of `from`, in metres from
/// its Obj along x and z, nearest first: those to grow plants on round a
/// camera there. A terrain of a set size has the tiles its heights cover;
/// one without end, those of its window.
pub fn tiles_near(terrain: &Terrain, from: [f32; 2], reach: f32) -> Vec<[i32; 2]> {
    let heights = &terrain.heights;
    let width = TILE_QUADS as f32 * heights.spacing();
    let first = terrain.origin.unwrap_or([0, 0]);
    let mut tiles: Vec<([i32; 2], f32)> = Vec::new();
    for tz in 0..heights.tiles_z() as i32 {
        for tx in 0..heights.tiles_x() as i32 {
            let tile = [first[0] + tx, first[1] + tz];
            let off = |axis: usize| {
                let low = tile[axis] as f32 * width;
                (low - from[axis]).max(from[axis] - (low + width)).max(0.0)
            };
            let away = (off(0) * off(0) + off(1) * off(1)).sqrt();
            if away <= reach {
                tiles.push((tile, away));
            }
        }
    }
    tiles.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    tiles.into_iter().map(|(tile, _)| tile).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Heightmap,
        composite::Dirty,
        file::TerrainFile,
        layers::Mask,
        raster::Rasters,
        surfaces::{Cover, Surface, weigh},
    };

    /// Ground rising along x from the sea to a ridge 200 m up, with grass
    /// below 100 m and rock over it, two tiles by two of 2 m spacings.
    fn hillside() -> Terrain {
        let heights = Heightmap::from_fn(2, 2, 2.0, |x, _| x * 0.2);
        let mut rock = Surface::new(None);
        rock.cover = Cover::Rules;
        rock.mask = Mask { height: Some([100.0, 1000.0]), ..Mask::default() };
        let file = TerrainFile { surfaces: vec![Surface::new(None), rock], ..TerrainFile::default() };
        let weights = weigh(&file, &heights, &Rasters::default(), ClimateSource::default(), None, &Dirty::All);
        Terrain { weights: weights.map(std::sync::Arc::new), ..Terrain::new(heights) }
    }

    #[test]
    fn a_rule_scatters_plants_on_its_surfaces_and_heights_standing_on_the_ground_the_same_every_time() {
        let terrain = hillside();
        let rule = GrowRule { spacing: 6.0, separation: 3.0, chance: 1.0, aligned: false, ..GrowRule::default() };
        let ground = Ground { surfaces: &[0], above_sea: 0.0, climate: ClimateSource::default() };
        let tiles = tiles_near(&terrain, [0.0, 0.0], 10_000.0);
        assert_eq!(tiles, vec![[0, 0], [0, 1], [1, 0], [1, 1]], "nearest first");
        let all: Vec<Scattered> = tiles.iter().flat_map(|&t| tile(&rule, &terrain, &ground, t)).collect();
        println!("{} plants", all.len());
        assert!(all.len() > 1000, "{} plants", all.len());
        for plant in &all {
            let [x, y, z] = plant.at;
            assert!((y - terrain.heights.height_at(x, z)).abs() < 1e-3, "standing on the ground");
            assert!(y < 110.0, "on the grass, below the rock: {y}");
            assert!((0.8..=1.2).contains(&plant.scale));
        }
        // On the grass alone: none where the rock is all the ground.
        assert!(all.iter().all(|plant| plant.at[0] < 560.0));
        // The same every time, and another seed grows them elsewhere.
        assert_eq!(all, tiles.iter().flat_map(|&t| tile(&rule, &terrain, &ground, t)).collect::<Vec<_>>());
        let other = GrowRule { seed: 9, ..rule.clone() };
        assert_ne!(tile(&other, &terrain, &ground, [0, 0]), tile(&rule, &terrain, &ground, [0, 0]));
        // Every surface, then only the heights the rule names: above 150 m.
        let high = GrowRule { height: Some([150.0, 400.0]), ..rule.clone() };
        let anywhere = Ground { surfaces: &[], ..ground };
        let up: Vec<Scattered> = tiles.iter().flat_map(|&t| tile(&high, &terrain, &anywhere, t)).collect();
        assert!(!up.is_empty() && up.iter().all(|plant| plant.at[1] >= 150.0));
        // Half the chance grows about half as many; a tile the heights do not reach grows none.
        let half = GrowRule { chance: 0.5, ..rule.clone() };
        let some: usize = tiles.iter().map(|&t| tile(&half, &terrain, &ground, t).len()).sum();
        assert!((some as f32 / all.len() as f32 - 0.5).abs() < 0.1, "{some} of {}", all.len());
        assert!(tile(&rule, &terrain, &ground, [5, 0]).is_empty());
    }

    #[test]
    fn steep_ground_and_a_colder_climate_than_a_rule_likes_grow_none() {
        let terrain = hillside();
        let ground = Ground { surfaces: &[], above_sea: 0.0, climate: ClimateSource::default() };
        // The hillside rises 0.2 a metre, about 11°.
        let flat_only = GrowRule { slope: 8.0, chance: 1.0, ..GrowRule::default() };
        assert!(tile(&flat_only, &terrain, &ground, [0, 0]).is_empty());
        let steep_too = GrowRule { slope: 15.0, ..flat_only };
        assert!(!tile(&steep_too, &terrain, &ground, [0, 0]).is_empty());
        // Without a generator, 15 °C at the sea, cooler higher up: none where it likes it over 20 °C.
        let warm = GrowRule { temperature: Some([20.0, 40.0]), ..steep_too.clone() };
        assert!(tile(&warm, &terrain, &ground, [0, 0]).is_empty());
        // A terrain standing 1000 m over the sea is that much higher for its rules.
        let low = GrowRule { height: Some([0.0, 500.0]), ..steep_too };
        let raised = Ground { above_sea: 1000.0, ..ground };
        assert!(tile(&low, &terrain, &raised, [0, 0]).is_empty());
    }
}
