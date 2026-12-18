//! Motion vectors for a flipbook: for each picture, which way each of its
//! pixels moves to the next. A particle playing through the pictures fades
//! each into the next; with these it also moves each picture's pixels
//! along their way while it fades, so a few pictures play as smoothly as
//! many (`particle_shared.slang`'s `particleFragment`).
//!
//! A map is laid out as its flipbook is, a picture for each of its
//! pictures, at most [`MOTION_SIDE`] pixels a side each. Red is how far
//! across a pixel moves and green how far down, as a share of its picture's
//! width and height: 128 none, 0 and 255 [`MOTION_RANGE`] each way. A map
//! of one's own is kept as these are, in linear values, not sRGB.
//!
//! [`motion_vectors`] works one out from the pictures themselves: each
//! picture made small, each of its pixels matched to the place in the next
//! that looks most like the patch round it, and the moves smoothed.

/// How far a pixel moves at most each way, as a share of its picture.
pub const MOTION_RANGE: f32 = 0.25;

/// How many pixels a side each picture of a worked-out map has, at most.
pub const MOTION_SIDE: u32 = 32;

/// How many pixels each way, at the small size, a pixel is looked for.
const SEARCH: i32 = 4;

/// How many pixels each way round a pixel its patch reaches.
const PATCH: i32 = 2;

/// Works out the motion vectors of the flipbook `rgba`, `width` by
/// `height` pixels of `tiles` pictures across and down, played left to
/// right and top to bottom: a map as the module describes, and its size.
/// The last picture has none to move to, and is still.
pub fn motion_vectors(rgba: &[u8], width: u32, height: u32, tiles: [u32; 2]) -> (Vec<u8>, u32, u32) {
    let tiles = tiles.map(|n| n.max(1));
    let frame = [width / tiles[0], height / tiles[1]];
    let side = [frame[0].clamp(1, MOTION_SIDE), frame[1].clamp(1, MOTION_SIDE)];
    let pictures = tiles[0] * tiles[1];
    let small: Vec<Vec<f32>> = (0..pictures).map(|at| shrink(rgba, width, tiles, frame, side, at)).collect();
    let (map_width, map_height) = (side[0] * tiles[0], side[1] * tiles[1]);
    let mut map = vec![0u8; (map_width * map_height * 4) as usize];
    for at in 0..pictures {
        let moves = match small.get(at as usize + 1) {
            Some(next) => smoothed(&matched(&small[at as usize], next, side), side),
            None => vec![[0.0; 2]; (side[0] * side[1]) as usize],
        };
        let (fx, fy) = (at % tiles[0] * side[0], at / tiles[0] * side[1]);
        for y in 0..side[1] {
            for x in 0..side[0] {
                let [across, down] = moves[(y * side[0] + x) as usize];
                // A share of the picture, as its texture coordinates run.
                let share = [across / side[0] as f32, down / side[1] as f32];
                let [r, g] = share.map(encode);
                let to = (((fy + y) * map_width + fx + x) * 4) as usize;
                map[to..to + 4].copy_from_slice(&[r, g, 128, 255]);
            }
        }
    }
    (map, map_width, map_height)
}

/// A move as a share of its picture, as a map keeps it.
fn encode(share: f32) -> u8 {
    (128.0 + (share / MOTION_RANGE).clamp(-1.0, 1.0) * 127.0).round() as u8
}

/// A move as a map keeps it, as a share of its picture.
pub fn decode(value: u8) -> f32 {
    (f32::from(value) - 128.0) / 127.0 * MOTION_RANGE
}

/// Picture `at` of the flipbook made `side` pixels a side, each pixel the
/// average of those it covers: how much is there, its opacity, lighter
/// for brighter, so shape and shading are both matched.
fn shrink(rgba: &[u8], width: u32, tiles: [u32; 2], frame: [u32; 2], side: [u32; 2], at: u32) -> Vec<f32> {
    let (fx, fy) = (at % tiles[0] * frame[0], at / tiles[0] * frame[1]);
    let mut out = vec![0.0; (side[0] * side[1]) as usize];
    for y in 0..side[1] {
        for x in 0..side[0] {
            let (x0, x1) = (x * frame[0] / side[0], ((x + 1) * frame[0] / side[0]).max(x * frame[0] / side[0] + 1));
            let (y0, y1) = (y * frame[1] / side[1], ((y + 1) * frame[1] / side[1]).max(y * frame[1] / side[1] + 1));
            let mut sum = 0.0;
            for py in y0..y1 {
                for px in x0..x1 {
                    let i = (((fy + py) * width + fx + px) * 4) as usize;
                    let Some(pixel) = rgba.get(i..i + 4) else { continue };
                    let light = (f32::from(pixel[0]) + f32::from(pixel[1]) + f32::from(pixel[2])) / (3.0 * 255.0);
                    sum += f32::from(pixel[3]) / 255.0 * (0.5 + 0.5 * light);
                }
            }
            out[(y * side[0] + x) as usize] = sum / ((x1 - x0) * (y1 - y0)) as f32;
        }
    }
    out
}

/// For each pixel of `from`, how far across and down the patch round it
/// moved in `to`: the place within [`SEARCH`] most like it, and a share of
/// a pixel either side of that as the nearby matches lean. A patch with
/// nothing in it stays where it is.
fn matched(from: &[f32], to: &[f32], side: [u32; 2]) -> Vec<[f32; 2]> {
    let (w, h) = (side[0] as i32, side[1] as i32);
    let at = |picture: &[f32], x: i32, y: i32| picture[(y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize];
    let cost = |x: i32, y: i32, dx: i32, dy: i32| {
        let mut sum = 0.0;
        for py in -PATCH..=PATCH {
            for px in -PATCH..=PATCH {
                sum += (at(from, x + px, y + py) - at(to, x + px + dx, y + py + dy)).abs();
            }
        }
        sum
    };
    let mut moves = vec![[0.0; 2]; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let mut there = 0.0;
            for py in -PATCH..=PATCH {
                for px in -PATCH..=PATCH {
                    there += at(from, x + px, y + py);
                }
            }
            if there < 0.05 {
                continue;
            }
            // Staying put wins a tie, so a still patch stays still.
            let mut best = (cost(x, y, 0, 0) * 0.999, 0, 0);
            for dy in -SEARCH..=SEARCH {
                for dx in -SEARCH..=SEARCH {
                    let here = cost(x, y, dx, dy);
                    if here < best.0 {
                        best = (here, dx, dy);
                    }
                }
            }
            let (_, dx, dy) = best;
            // The bottom of a parabola through the best and its two neighbours, each way.
            let lean = |less: f32, most: f32, more: f32| {
                let bend = less - 2.0 * most + more;
                if bend > 1e-6 { (0.5 * (less - more) / bend).clamp(-0.5, 0.5) } else { 0.0 }
            };
            let middle = cost(x, y, dx, dy);
            let across = dx as f32 + lean(cost(x, y, dx - 1, dy), middle, cost(x, y, dx + 1, dy));
            let down = dy as f32 + lean(cost(x, y, dx, dy - 1), middle, cost(x, y, dx, dy + 1));
            moves[(y * w + x) as usize] = [across, down];
        }
    }
    moves
}

/// The moves each averaged with those round them, twice: a single patch
/// matched wrongly is outweighed by its neighbours.
fn smoothed(moves: &[[f32; 2]], side: [u32; 2]) -> Vec<[f32; 2]> {
    let (w, h) = (side[0] as i32, side[1] as i32);
    let mut now = moves.to_vec();
    for _ in 0..2 {
        let before = now.clone();
        for y in 0..h {
            for x in 0..w {
                let mut sum = [0.0; 2];
                for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (0, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                    let [a, b] = before[((y + dy).clamp(0, h - 1) * w + (x + dx).clamp(0, w - 1)) as usize];
                    sum = [sum[0] + a, sum[1] + b];
                }
                now[(y * w + x) as usize] = sum.map(|n| n / 9.0);
            }
        }
    }
    now
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flipbook of `tiles` pictures `side` pixels a side, each a round
    /// blob `radius` pixels across at the place `place` gives picture `at`.
    fn blobs(side: u32, tiles: [u32; 2], radius: f32, place: impl Fn(u32) -> [f32; 2]) -> Vec<u8> {
        let (width, height) = (side * tiles[0], side * tiles[1]);
        let mut rgba = vec![0u8; (width * height * 4) as usize];
        for at in 0..tiles[0] * tiles[1] {
            let [cx, cy] = place(at);
            for y in 0..side {
                for x in 0..side {
                    let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
                    let alpha = (1.0 - d / radius).clamp(0.0, 1.0);
                    let i = (((at / tiles[0] * side + y) * width + at % tiles[0] * side + x) * 4) as usize;
                    rgba[i..i + 4].copy_from_slice(&[255, 255, 255, (alpha * 255.0) as u8]);
                }
            }
        }
        rgba
    }

    #[test]
    fn a_blob_moving_right_moves_right_and_a_still_one_stays() {
        // Eight pixels right each picture, of 64: an eighth of the picture.
        let rgba = blobs(64, [3, 1], 12.0, |at| [20.0 + 8.0 * at as f32, 32.0]);
        let (map, width, height) = motion_vectors(&rgba, 64 * 3, 64, [3, 1]);
        assert_eq!((width, height), (96, 32));
        // The middle of the first picture's blob, at the small size: ten pixels in, sixteen down.
        let at = |x: u32, y: u32| {
            let i = ((y * width + x) * 4) as usize;
            [decode(map[i]), decode(map[i + 1])]
        };
        let [across, down] = at(10, 16);
        assert!((across - 0.125).abs() < 0.03, "an eighth of the picture across: {across}");
        assert!(down.abs() < 0.02, "and not down: {down}");
        // The last picture has none after it.
        assert_eq!(at(32 * 2 + 16, 16), [0.0, 0.0]);
        // A blob that stays put.
        let still = blobs(64, [2, 1], 12.0, |_| [32.0, 32.0]);
        let (map, width, _) = motion_vectors(&still, 128, 64, [2, 1]);
        let i = ((16 * width + 16) * 4) as usize;
        assert!(decode(map[i]).abs() < 0.01 && decode(map[i + 1]).abs() < 0.01, "a still blob stays still");
    }

    #[test]
    #[ignore = "a timing: run alone with --ignored --nocapture"]
    fn working_out_eight_by_eight_pictures_timing() {
        let rgba = blobs(64, [8, 8], 20.0, |at| [20.0 + 0.4 * at as f32, 32.0]);
        let mut least = f64::MAX;
        for _ in 0..5 {
            let start = std::time::Instant::now();
            std::hint::black_box(motion_vectors(&rgba, 512, 512, [8, 8]));
            least = least.min(start.elapsed().as_secs_f64() * 1000.0);
        }
        println!("8 by 8 pictures of 64 pixels: {least:.1} ms");
    }

    #[test]
    fn moving_down_the_picture_is_moving_down() {
        let rgba = blobs(64, [2, 1], 12.0, |at| [32.0, 20.0 + 8.0 * at as f32]);
        let (map, width, _) = motion_vectors(&rgba, 128, 64, [2, 1]);
        let i = ((10 * width + 16) * 4) as usize;
        assert!((decode(map[i + 1]) - 0.125).abs() < 0.03, "an eighth down: {}", decode(map[i + 1]));
    }
}
