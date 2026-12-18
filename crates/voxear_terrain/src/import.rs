//! Heights from a picture or a raw file made elsewhere: grey from black,
//! the lowest, to white, the highest.

use anyhow::{Context, Result, ensure};

use crate::{file::TerrainFile, heights::Heightmap};

/// Greys, 0 to 1, `width` by `height`, row after row from the top, and
/// where they count: everywhere for a picture, only under a mesh for one
/// read from a mesh's top (`cover`, 0 to 1 a pixel, as `values` runs).
pub struct Greys {
    pub width: u32,
    pub height: u32,
    pub values: Vec<f32>,
    pub cover: Option<Vec<f32>>,
}

/// What a mesh's top made: its greys, and how large it is, in metres:
/// across x, along z and from its lowest to its highest.
pub struct MeshTop {
    pub greys: Greys,
    pub size: [f32; 3],
}

/// How many pixels a mesh's top is read at along its longer side.
pub const MESH_TOP_SIDE: u32 = 256;

impl Greys {
    /// A picture's greys, as finely as it has them: PNG at 8 or 16 bits, or
    /// JPEG.
    pub fn from_picture(bytes: &[u8]) -> Result<Self> {
        let picture = image::load_from_memory(bytes).context("reading the picture")?;
        let grey = picture.to_luma16();
        let values = grey.as_raw().iter().map(|&v| f32::from(v) / 65535.0).collect();
        Ok(Self { width: grey.width(), height: grey.height(), values, cover: None })
    }

    /// A raw file of 16-bit greys, low byte first, square: as terrain tools
    /// export their heights.
    pub fn from_raw16(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len().is_multiple_of(2), "a raw 16-bit file has an even number of bytes");
        let count = bytes.len() / 2;
        let side = (count as f64).sqrt().round() as u32;
        ensure!(side >= 2 && (side * side) as usize == count, "a raw file of {count} samples is not square");
        let values =
            bytes.as_chunks::<2>().0.iter().map(|&pair| f32::from(u16::from_le_bytes(pair)) / 65535.0).collect();
        Ok(Self { width: side, height: side, values, cover: None })
    }

    /// A mesh's top as greys, as it shows looked down on from above with +z
    /// ahead: black at its lowest point and white at its highest, read
    /// `side` pixels along its longer side. Pixels no triangle covers do not
    /// count (`cover`), so a stamp of it changes only the ground under it.
    /// Only sums, products and divisions, so the same mesh makes the same
    /// greys on every machine. `None` for a mesh with no area seen from
    /// above.
    pub fn from_triangles(points: &[[f32; 3]], indices: &[u32], side: u32) -> Option<MeshTop> {
        let mut low = [f32::MAX; 3];
        let mut high = [f32::MIN; 3];
        for point in points {
            for axis in 0..3 {
                low[axis] = low[axis].min(point[axis]);
                high[axis] = high[axis].max(point[axis]);
            }
        }
        let size = [high[0] - low[0], high[1] - low[1], high[2] - low[2]];
        if indices.len() < 3 || size[0] <= 0.0 || size[2] <= 0.0 {
            return None;
        }
        let longer = size[0].max(size[2]);
        let width = ((size[0] / longer * side as f32).round() as u32).max(2);
        let height = ((size[2] / longer * side as f32).round() as u32).max(2);
        let mut top = vec![f32::MIN; (width * height) as usize];
        // Each pixel's middle, in the mesh's x and z; row 0 is the far side, the largest z.
        let pixel_x = |i: u32| low[0] + (i as f32 + 0.5) / width as f32 * size[0];
        let pixel_z = |j: u32| high[2] - (j as f32 + 0.5) / height as f32 * size[2];
        for triangle in indices.chunks_exact(3) {
            let [a, b, c] = [0, 1, 2].map(|k| points.get(triangle[k] as usize).copied().unwrap_or(low));
            let area = (b[0] - a[0]) * (c[2] - a[2]) - (c[0] - a[0]) * (b[2] - a[2]);
            if area == 0.0 {
                continue;
            }
            let min_x = a[0].min(b[0]).min(c[0]);
            let max_x = a[0].max(b[0]).max(c[0]);
            let min_z = a[2].min(b[2]).min(c[2]);
            let max_z = a[2].max(b[2]).max(c[2]);
            let column = |x: f32| ((x - low[0]) / size[0] * width as f32 - 0.5).clamp(0.0, (width - 1) as f32);
            let row = |z: f32| ((high[2] - z) / size[2] * height as f32 - 0.5).clamp(0.0, (height - 1) as f32);
            let (i0, i1) = (column(min_x).floor() as u32, column(max_x).ceil() as u32);
            let (j0, j1) = (row(max_z).floor() as u32, row(min_z).ceil() as u32);
            for j in j0..=j1 {
                for i in i0..=i1 {
                    let (x, z) = (pixel_x(i), pixel_z(j));
                    // How far towards b and c the pixel's middle is, by the triangle's own area.
                    let u = ((x - a[0]) * (c[2] - a[2]) - (c[0] - a[0]) * (z - a[2])) / area;
                    let v = ((b[0] - a[0]) * (z - a[2]) - (x - a[0]) * (b[2] - a[2])) / area;
                    if u < 0.0 || v < 0.0 || u + v > 1.0 {
                        continue;
                    }
                    let y = a[1] + (b[1] - a[1]) * u + (c[1] - a[1]) * v;
                    let at = (j * width + i) as usize;
                    top[at] = top[at].max(y);
                }
            }
        }
        let tall = size[1].max(1e-6);
        let values = top.iter().map(|&y| if y == f32::MIN { 0.0 } else { (y - low[1]) / tall }).collect();
        let cover = top.iter().map(|&y| if y == f32::MIN { 0.0 } else { 1.0 }).collect();
        Some(MeshTop { greys: Greys { width, height, values, cover: Some(cover) }, size })
    }

    /// How much counts at `(u, v)`, blended as `at` blends greys: 1 for a
    /// picture, which counts everywhere.
    pub fn cover_at(&self, u: f32, v: f32) -> f32 {
        match &self.cover {
            Some(cover) => self.blend(cover, u, v),
            None => 1.0,
        }
    }

    /// The grey at `(u, v)`, 0 to 1 across from the top left, blended from
    /// the four pixels round it.
    pub fn at(&self, u: f32, v: f32) -> f32 {
        self.blend(&self.values, u, v)
    }

    fn blend(&self, values: &[f32], u: f32, v: f32) -> f32 {
        let x = (u * (self.width - 1) as f32).clamp(0.0, (self.width - 1) as f32);
        let y = (v * (self.height - 1) as f32).clamp(0.0, (self.height - 1) as f32);
        let (x0, y0) = (x.floor() as u32, y.floor() as u32);
        let (x1, y1) = ((x0 + 1).min(self.width - 1), (y0 + 1).min(self.height - 1));
        let (tx, ty) = (x - x0 as f32, y - y0 as f32);
        let get = |x: u32, y: u32| values[(y * self.width + x) as usize];
        let top = get(x0, y0) * (1.0 - tx) + get(x1, y0) * tx;
        let bottom = get(x0, y1) * (1.0 - tx) + get(x1, y1) * tx;
        top * (1.0 - ty) + bottom * ty
    }

    /// Heights as large and as fine as `file` says, white `height` metres
    /// up. The picture's top is the terrain's far edge (largest z), as it
    /// shows looked down on from above with +z ahead.
    pub fn heights(&self, file: &TerrainFile, height: f32) -> Heightmap {
        let size = file.size;
        Heightmap::from_fn(file.tiles(), file.tiles(), file.spacing(), |x, z| {
            self.at(x / size, 1.0 - z / size) * height
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sixteen_bit_picture_keeps_its_fine_steps() {
        let mut picture = image::ImageBuffer::<image::Luma<u16>, Vec<u16>>::new(4, 4);
        for (x, y, pixel) in picture.enumerate_pixels_mut() {
            *pixel = image::Luma([(x * 16384 + y) as u16]);
        }
        let mut png = Vec::new();
        picture.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).expect("a PNG");
        let greys = Greys::from_picture(&png).expect("greys");
        assert_eq!((greys.width, greys.height), (4, 4));
        // One step of 65,535 between rows: lost at 8 bits.
        assert!(greys.values[4] > greys.values[0]);
    }

    #[test]
    fn white_is_as_high_as_asked_and_the_top_of_the_picture_is_the_far_edge() {
        // White along the top row, black below.
        let mut raw = Vec::new();
        for y in 0..2u16 {
            for _ in 0..2 {
                raw.extend_from_slice(&(if y == 0 { u16::MAX } else { 0 }).to_le_bytes());
            }
        }
        let greys = Greys::from_raw16(&raw).expect("greys");
        let file = TerrainFile { size: 100.0, resolution: 257, ..TerrainFile::default() };
        let heights = greys.heights(&file, 40.0);
        assert!((heights.height_at(50.0, 100.0) - 40.0).abs() < 1e-3);
        assert!(heights.height_at(50.0, 0.0).abs() < 1e-3);
        assert!(Greys::from_raw16(&[0, 0, 0]).is_err());
    }

    #[test]
    fn a_meshs_top_is_white_at_its_peak_and_counts_only_under_it() {
        // A pyramid 10 m across and 4 m high, its peak in the middle.
        let points = [[-5.0, 0.0, -5.0], [5.0, 0.0, -5.0], [5.0, 0.0, 5.0], [-5.0, 0.0, 5.0], [0.0, 4.0, 0.0]];
        let indices = [0, 1, 4, 1, 2, 4, 2, 3, 4, 3, 0, 4];
        let top = Greys::from_triangles(&points, &indices, 64).expect("a top");
        assert_eq!(top.size, [10.0, 4.0, 10.0]);
        assert!(top.greys.at(0.5, 0.5) > 0.95, "the peak is white");
        assert!(top.greys.at(0.02, 0.5) < 0.1, "its foot black");
        assert!(top.greys.cover_at(0.5, 0.5) > 0.99);
        // A triangle covering half a square leaves the other half out.
        let half =
            Greys::from_triangles(&[[0.0, 0.0, 0.0], [4.0, 1.0, 0.0], [0.0, 1.0, 4.0]], &[0, 1, 2], 32).expect("a top");
        assert!(half.greys.cover_at(0.1, 0.9) > 0.99, "the near left corner, under it");
        assert!(half.greys.cover_at(0.9, 0.1) < 0.01, "the far right corner, past its long side");
        assert!(Greys::from_triangles(&[[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 2.0, 0.0]], &[0, 1, 2], 32).is_none());
    }
}
