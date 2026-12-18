//! Erosion by uplift, an Erosion layer's [`Wearing::Uplift`]: the ground is
//! raised a little each step, as ranges are over ages, each place by how
//! high it stood, while every river cuts down into it as fast as the ground
//! draining into it allows. Where much drains, the river cuts deep and its
//! valley floor runs gently; on ridges, where little does, the ground stays
//! steep. Valleys branch up to every ridge, as they do in old ranges.
//!
//! Each step the water's ways are found again (`rivers::flow`): every cell
//! drains to one neighbour, hollows filled as lakes fill with what rivers
//! bring. A cell then sinks towards the one it drains to, solved from the
//! way out upwards so that a step of any length stays steady. At the end the
//! ground is scaled back to the heights it spanned, so the layer carves the
//! ground rather than raising it, and slopes steeper than the slump angle
//! settle.
//!
//! [`Wearing::Uplift`]: super::Wearing::Uplift

use super::{Grid, Weather};
use crate::rivers::{self, AWAY};

/// The most cells apart a grid's sides are that uplift works on: a finer
/// grid is worked on a coarser one, and what changed stretched back over it.
pub const MOST_CELLS: u32 = 512;

/// How readily a river cuts down at full Wear, for each metre of the square
/// root of the ground draining into it, over each metre it runs.
const CUT: f32 = 1.0;

/// How many passes steep ground settles in at the end.
const SETTLE: u32 = 24;

/// `grid`'s ground worn as `weather` says by uplift, its sea at `sea_level`
/// if it has one: the heights of every cell of `grid`.
pub fn wear(grid: &Grid, weather: &Weather, sea_level: Option<f32>) -> Vec<f32> {
    let (coarse, across) = coarser(grid);
    let worked = work(&coarse, weather, sea_level);
    if across == 1 {
        return worked;
    }
    let change: Vec<f32> = worked.iter().zip(&coarse.heights).map(|(now, was)| now - was).collect();
    spread(grid, &coarse, across, &change)
}

/// `grid` with at most [`MOST_CELLS`] a side, and how many of its cells one
/// of the coarser grid's spans each way.
fn coarser(grid: &Grid) -> (Grid, u32) {
    let [cx, cz] = grid.cells;
    let across = (cx.max(cz) - 1).div_ceil(MOST_CELLS).max(1);
    if across == 1 {
        return (grid.clone(), 1);
    }
    let cells = [(cx - 1) / across + 1, (cz - 1) / across + 1];
    let mut heights = Vec::with_capacity((cells[0] * cells[1]) as usize);
    for z in 0..cells[1] {
        for x in 0..cells[0] {
            heights.push(grid.heights[(z * across * cx + x * across) as usize]);
        }
    }
    let coarse = Grid { heights, cells, spacing: grid.spacing * across as f32, stride: grid.stride * across };
    (coarse, across)
}

/// `grid`'s heights with `change`, made on `coarse`, read between its cells.
fn spread(grid: &Grid, coarse: &Grid, across: u32, change: &[f32]) -> Vec<f32> {
    let [kx, kz] = coarse.cells;
    let at = |x: u32, z: u32| change[(z.min(kz - 1) * kx + x.min(kx - 1)) as usize];
    let mut heights = grid.heights.clone();
    for z in 0..grid.cells[1] {
        for x in 0..grid.cells[0] {
            let (gx, gz) = (x as f32 / across as f32, z as f32 / across as f32);
            let (x0, z0) = (gx.floor() as u32, gz.floor() as u32);
            let (fx, fz) = (gx - x0 as f32, gz - z0 as f32);
            let top = at(x0, z0) + (at(x0 + 1, z0) - at(x0, z0)) * fx;
            let bottom = at(x0, z0 + 1) + (at(x0 + 1, z0 + 1) - at(x0, z0 + 1)) * fx;
            heights[(z * grid.cells[0] + x) as usize] += top + (bottom - top) * fz;
        }
    }
    heights
}

/// Uplift and rivers cutting over `grid`, step after step.
fn work(grid: &Grid, weather: &Weather, sea_level: Option<f32>) -> Vec<f32> {
    let first = &grid.heights;
    let lowest = first.iter().copied().fold(f32::INFINITY, f32::min);
    let highest = first.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    // Heights are raised from the sea, or the lowest ground without one.
    let low = sea_level.map_or(lowest, |level| level.max(lowest));
    if !(highest - low > 1e-3) {
        return first.clone();
    }
    let [cx, cz] = grid.cells;
    let steps = weather.steps.max(1);
    // The edges stay as they were: water leaves the ground there.
    let raise: Vec<f32> = (0..cx * cz)
        .map(|i| {
            let (x, z) = (i % cx, i / cx);
            let edge = x == 0 || z == 0 || x == cx - 1 || z == cz - 1;
            if edge { 0.0 } else { (first[i as usize] - low).max(0.0) * weather.uplift.max(0.0) / steps as f32 }
        })
        .collect();
    let cut = weather.wear.clamp(0.0, 1.0) * CUT;
    let valley = weather.valley.max(grid.spacing);
    let mut ground = grid.clone();
    let mut next_creep = Vec::new();
    for step in 0..steps {
        for (height, up) in ground.heights.iter_mut().zip(&raise) {
            *height += up;
        }
        let flow = wandering(&ground, sea_level, step);
        let mut next = flow.filled;
        // From the ways out upwards, so the cell each drains to is already where it ends up.
        for &i in &flow.order {
            let to = flow.down[i as usize];
            if to == AWAY {
                continue;
            }
            // Little cutting where less than a valley's worth of ground drains, as on hillsides; full in rivers.
            let wide = flow.area[i as usize].sqrt();
            let pull = cut * wide * (wide / (wide + valley)) / run(grid, i, to);
            next[i as usize] = (next[i as usize] + pull * next[to as usize]) / (1.0 + pull);
        }
        ground.heights = next;
        creep(&mut ground, &mut next_creep, sea_level);
    }
    // Back to the heights it spanned.
    let top = ground.heights.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    if top - low > 1e-3 {
        let scale = (highest - low) / (top - low);
        for height in &mut ground.heights {
            if *height > low {
                *height = low + (*height - low) * scale;
            }
        }
    }
    settle(&mut ground, weather.slump);
    ground.heights
}

/// How far apart cells `i` and `to` of `grid` are, in metres: neighbours
/// along a side, or across a corner.
fn run(grid: &Grid, i: u32, to: u32) -> f32 {
    let cx = grid.cells[0];
    let diagonal = i % cx != to % cx && i / cx != to / cx;
    if diagonal { grid.spacing * std::f32::consts::SQRT_2 } else { grid.spacing }
}

/// Where water goes over `grid`, as `rivers::flow` finds it, but each cell
/// out of a hollow draining to one of its lower neighbours picked by chance,
/// the steeper the likelier, slopes measured over how far each is: always
/// the steepest lays rivers in straight lines along the grid, where real ones
/// wander and join. The chance is a hash of the cell and `step`, so it is the
/// same every time.
fn wandering(grid: &Grid, sea_level: Option<f32>, step: u32) -> rivers::Flow {
    let mut flow = rivers::flow(grid, sea_level);
    let [cx, cz] = grid.cells;
    let filled = &flow.filled;
    let mut lower = Vec::with_capacity(8);
    for i in 0..cx * cz {
        if flow.down[i as usize] == AWAY || filled[i as usize] > grid.heights[i as usize] {
            continue;
        }
        let (x, z) = ((i % cx) as i32, (i / cx) as i32);
        lower.clear();
        let mut sum = 0.0;
        for (dx, dz) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
            let (nx, nz) = (x + dx, z + dz);
            if nx < 0 || nz < 0 || nx >= cx as i32 || nz >= cz as i32 {
                continue;
            }
            let n = nz as u32 * cx + nx as u32;
            let slope = (filled[i as usize] - filled[n as usize]) / run(grid, i, n);
            if slope > 0.0 {
                sum += slope;
                lower.push((sum, n));
            }
        }
        if lower.is_empty() {
            continue;
        }
        let mut pick = chance(i, step) * sum;
        pick = pick.min(sum * 0.999_999);
        flow.down[i as usize] = lower.iter().find(|(upto, _)| pick < *upto).map_or(lower[0].1, |&(_, n)| n);
    }
    // Lowest first, each after the one it drains to, which always lies lower.
    flow.order.sort_unstable_by(|&a, &b| filled[a as usize].total_cmp(&filled[b as usize]).then(a.cmp(&b)));
    let cell = grid.spacing * grid.spacing;
    flow.area.fill(cell);
    for &i in flow.order.iter().rev() {
        let to = flow.down[i as usize];
        if to != AWAY {
            flow.area[to as usize] += flow.area[i as usize];
        }
    }
    flow
}

/// A number from 0 to 1 for cell `i` at `step`, the same every time.
fn chance(i: u32, step: u32) -> f32 {
    let mut n = (u64::from(step) << 32 | u64::from(i)).wrapping_add(0x9E37_79B9_7F4A_7C15);
    n = (n ^ (n >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    n = (n ^ (n >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    n ^= n >> 31;
    (n >> 40) as f32 / (1u64 << 24) as f32
}

/// How far each step soil creeps from a cell towards the mean of its four
/// neighbours, rounding ridges and the corners where valleys meet.
const CREEP: f32 = 0.22;

/// One step of soil creeping downhill over `grid`, the edges and what is
/// under the sea at `sea_level` left as they are; `next` is kept between
/// steps so as not to be made again each time.
fn creep(grid: &mut Grid, next: &mut Vec<f32>, sea_level: Option<f32>) {
    let [cx, cz] = grid.cells;
    next.clone_from(&grid.heights);
    for z in 1..cz.saturating_sub(1) {
        for x in 1..cx.saturating_sub(1) {
            let i = (z * cx + x) as usize;
            let h = &grid.heights;
            if sea_level.is_some_and(|level| h[i] < level) {
                continue;
            }
            let around = (h[i - 1] + h[i + 1] + h[i - cx as usize] + h[i + cx as usize]) * 0.25;
            next[i] = h[i] + (around - h[i]) * CREEP;
        }
    }
    std::mem::swap(&mut grid.heights, next);
}

/// Slopes steeper than `slump` degrees on `grid` eased towards it, each
/// pair of neighbours sharing what is too much, over [`SETTLE`] passes.
fn settle(grid: &mut Grid, slump: f32) {
    let [cx, cz] = grid.cells;
    let most = slump.clamp(1.0, 89.0).to_radians().tan() * grid.spacing;
    let mut moved = vec![0.0f32; grid.heights.len()];
    for _ in 0..SETTLE {
        moved.fill(0.0);
        for z in 0..cz {
            for x in 0..cx {
                let i = (z * cx + x) as usize;
                for (nx, nz) in [(x + 1, z), (x, z + 1)] {
                    if nx >= cx || nz >= cz {
                        continue;
                    }
                    let n = (nz * cx + nx) as usize;
                    let fall = grid.heights[i] - grid.heights[n];
                    let over = fall.abs() - most;
                    if over > 0.0 {
                        let share = over * 0.25 * fall.signum();
                        moved[i] -= share;
                        moved[n] += share;
                    }
                }
            }
        }
        for (height, change) in grid.heights.iter_mut().zip(&moved) {
            *height += change;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::erosion::Wearing;

    /// Hills to a range 300 m high over `cells` a side `spacing` apart,
    /// falling to the edges: rolling noise, as a Generate or Noise layer
    /// makes, with no valleys of its own.
    fn range(cells: u32, spacing: f32) -> Grid {
        let heights = (0..cells * cells)
            .map(|i| {
                let (x, z) = ((i % cells) as f32 / (cells - 1) as f32, (i / cells) as f32 / (cells - 1) as f32);
                let middle = (1.0 - (2.0 * x - 1.0).powi(2)) * (1.0 - (2.0 * z - 1.0).powi(2));
                let hills = crate::noise::fractal(crate::noise::NoiseStyle::Fractal, x * 4.0, z * 4.0, 5, 7);
                300.0 * middle * (0.6 + 0.4 * hills)
            })
            .collect();
        Grid { heights, cells: [cells, cells], spacing, stride: 1 }
    }

    /// How rough ground is: the mean of how far each cell stands from its
    /// four neighbours' mean, in metres.
    fn roughness(grid: &Grid, heights: &[f32]) -> f32 {
        let [cx, cz] = grid.cells;
        let mut sum = 0.0;
        for z in 1..cz - 1 {
            for x in 1..cx - 1 {
                let at = |x: u32, z: u32| heights[(z * cx + x) as usize];
                let around = (at(x - 1, z) + at(x + 1, z) + at(x, z - 1) + at(x, z + 1)) / 4.0;
                sum += (at(x, z) - around).abs();
            }
        }
        sum / ((cx - 2) * (cz - 2)) as f32
    }

    #[test]
    fn uplift_cuts_branching_valleys_into_a_smooth_range_and_keeps_its_heights() {
        let ground = range(257, 8.0);
        let weather = Weather { kind: Wearing::Uplift, steps: 120, ..Weather::default() };
        let worn = wear(&ground, &weather, None);
        if let Some(folder) = std::env::var_os("VOXEAR_TEST_OUTPUT") {
            for (name, heights) in [("before", &ground.heights), ("after", &worn)] {
                let shade = shaded(&ground, heights);
                let path = std::path::Path::new(&folder).join(format!("terrain uplift {name}.png"));
                shade.save(path).unwrap();
            }
        }
        assert_eq!(worn.len(), ground.heights.len());
        assert!(worn.iter().all(|h| h.is_finite()));
        // The heights it spans stay, near enough: the range is carved, not raised.
        let top = worn.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let was = ground.heights.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!((top - was).abs() < was * 0.1, "highest {top} beside {was}");
        // Valleys: the ground is far rougher than the smooth range was.
        let (before, after) = (roughness(&ground, &ground.heights), roughness(&ground, &worn));
        println!("roughness {before:.3} m to {after:.3} m");
        assert!(after > before * 4.0, "roughness {before} to {after}");
        // Branching: many separate rivers drain the range, each with a valley of its own.
        let flow = rivers::flow(&Grid { heights: worn.clone(), ..ground.clone() }, None);
        let total = flow.area.iter().copied().fold(0.0, f32::max);
        let mouths = (0..flow.down.len())
            .filter(|&i| flow.down[i] == AWAY && flow.area[i] > total * 0.002 && flow.area[i] > 4.0 * 256.0 * 4.0)
            .count();
        println!("{mouths} rivers leave the range");
        assert!(mouths >= 12, "{mouths} rivers");
        // The same on every machine, and a flat ground stays flat.
        assert_eq!(worn, wear(&ground, &weather, None));
        let flat = Grid { heights: vec![5.0; 64 * 64], cells: [64, 64], spacing: 2.0, stride: 1 };
        assert!(wear(&flat, &weather, None).iter().all(|&h| h == 5.0));
    }

    #[test]
    fn a_fine_grid_is_worked_coarser_and_the_change_spread_back_over_it() {
        let ground = range(1025, 2.0);
        let (coarse, across) = coarser(&ground);
        assert_eq!((across, coarse.cells), (2, [513, 513]));
        assert_eq!(coarse.heights[513 * 7 + 9], ground.heights[1025 * 14 + 18]);
        let mut change = vec![0.0; coarse.heights.len()];
        change[513 * 7 + 9] = -2.0;
        let spread = spread(&ground, &coarse, across, &change);
        assert_eq!(spread[1025 * 14 + 18] - ground.heights[1025 * 14 + 18], -2.0);
        assert_eq!(spread[1025 * 14 + 19] - ground.heights[1025 * 14 + 19], -1.0);
        // A sea: what lies under it stays, and the edges water leaves by.
        let weather = Weather { kind: Wearing::Uplift, steps: 20, ..Weather::default() };
        let small = range(65, 32.0);
        let worn = wear(&small, &weather, Some(10.0));
        for i in 0..small.heights.len() {
            if small.heights[i] < 10.0 {
                assert_eq!(worn[i], small.heights[i]);
            }
        }
    }

    /// `heights` over `grid` lit from the north-west, as a grey picture.
    fn shaded(grid: &Grid, heights: &[f32]) -> image::GrayImage {
        let [cx, cz] = grid.cells;
        image::GrayImage::from_fn(cx - 1, cz - 1, |x, z| {
            let at = |x: u32, z: u32| heights[(z * cx + x) as usize];
            let (dx, dz) = (at(x + 1, z) - at(x, z), at(x, z + 1) - at(x, z));
            // The ground's normal, lit from high in the north-west, the shadowed side still seen.
            let (nx, ny, nz) = (-dx, grid.spacing, -dz);
            let length = (nx * nx + ny * ny + nz * nz).sqrt();
            let (lx, ly, lz) = (-0.5f32, 1.0f32, -0.5f32);
            let lit = (nx * lx + ny * ly + nz * lz) / (length * (lx * lx + ly * ly + lz * lz).sqrt());
            image::Luma([((0.25 + 0.75 * lit.max(0.0)) * 255.0) as u8])
        })
    }
}
