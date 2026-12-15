//! A Voxel Print's ghost: where it would go, drawn see-through before it is
//! printed, tinted green where it fits and red where it would land in
//! something solid. `Voxels.Ghost` and `Voxels.PrintFits` in scripts,
//! `voxels.ghost` in the editor.
//!
//! A ghost is drawn at a quarter of a metre, its faces merged into as few
//! as cover it, with the game's own see-through shapes (`Draw.InGame`), so
//! it shows through what is in front of it, dimmed. Whether a print fits
//! is asked of each endless volume it reaches, at the middle of each of its
//! ghost's cells.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use voxear_core::debug_draw::{self, LineStyle};
use voxear_core::math::{EulerRot, IVec3, Quat, Vec3};
use voxear_ecs::{Entity, World};
use voxear_render::{VoxelPrint, VoxelSolids, VoxelVolume};

use crate::content::Content;

/// How many of a ghost's cells make a metre, at most: as many as its
/// print's voxels where they are larger.
const PER_METRE: u32 = 4;

/// The most cells of a ghost asked whether they land in something solid;
/// past that, every so many of them.
const MOST_CELLS: usize = 8192;

/// The most voxels a print's box is read from a volume as one box, rather
/// than one voxel a cell.
const MOST_BOX: i64 = 1 << 21;

/// A ghost that fits, and one that does not: sRGB, a third seen.
pub const FITS: [f32; 4] = [0.25, 0.9, 0.35, 0.35];
pub const DOES_NOT_FIT: [f32; 4] = [0.95, 0.2, 0.15, 0.35];

/// What a print's ghost is drawn and checked with, in metres from the
/// print's origin before it is turned.
pub struct GhostShape {
    /// Its faces, three corners each, wound to face out.
    pub triangles: Vec<[Vec3; 3]>,
    /// The middles of its solid cells.
    pub cells: Vec<Vec3>,
}

/// The ghost shapes made so far, by their prints' ids.
fn shapes() -> &'static Mutex<HashMap<u64, Arc<GhostShape>>> {
    static SHAPES: OnceLock<Mutex<HashMap<u64, Arc<GhostShape>>>> = OnceLock::new();
    SHAPES.get_or_init(Default::default)
}

/// `print`'s ghost shape, made the first time it is asked for.
pub fn shape_of(print: &Arc<VoxelPrint>) -> Arc<GhostShape> {
    if let Some(shape) = shapes().lock().unwrap().get(&print.id) {
        return shape.clone();
    }
    let shape = Arc::new(make_shape(print));
    shapes().lock().unwrap().insert(print.id, shape.clone());
    shape
}

fn make_shape(print: &Arc<VoxelPrint>) -> GhostShape {
    let mut halvings = 0;
    let mut per = print.voxels_per_metre;
    while per % 2 == 0 && per / 2 >= PER_METRE {
        per /= 2;
        halvings += 1;
    }
    let coarse = print.coarser(halvings);
    let size = coarse.size.map(|a| a as i32);
    let per = coarse.voxels_per_metre as f32;
    let solid = |c: IVec3| coarse.get(c.to_array()) != 0;
    let local = |p: Vec3| (p - coarse.origin) / per;
    let mut triangles = Vec::new();
    for axis in 0..3 {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let (across, up) = (size[u] as usize, size[v] as usize);
        for out in [1, -1] {
            let mut step = IVec3::ZERO;
            step[axis] = out;
            for slice in 0..size[axis] {
                // The faces of this slice that look out at nothing.
                let mut faces = vec![false; across * up];
                for (i, face) in faces.iter_mut().enumerate() {
                    let mut c = IVec3::ZERO;
                    (c[axis], c[u], c[v]) = (slice, (i % across) as i32, (i / across) as i32);
                    *face = solid(c) && !solid(c + step);
                }
                // Each run of them grown as far as it goes across, then up.
                for i in 0..faces.len() {
                    if !faces[i] {
                        continue;
                    }
                    let (x, y) = (i % across, i / across);
                    let wide = (x..across).take_while(|&x| faces[y * across + x]).count();
                    let tall = (y..up).take_while(|&y| (x..x + wide).all(|x| faces[y * across + x])).count();
                    for y in y..y + tall {
                        faces[y * across + x..y * across + x + wide].fill(false);
                    }
                    let mut corner = Vec3::ZERO;
                    corner[axis] = (slice + i32::from(out > 0)) as f32;
                    (corner[u], corner[v]) = (x as f32, y as f32);
                    let (mut du, mut dv) = (Vec3::ZERO, Vec3::ZERO);
                    (du[u], dv[v]) = (wide as f32, tall as f32);
                    let [a, b, c, d] = [corner, corner + du, corner + du + dv, corner + dv].map(local);
                    // Round anticlockwise as seen from the side it looks out of.
                    match out > 0 {
                        true => triangles.extend([[a, b, c], [a, c, d]]),
                        false => triangles.extend([[a, c, b], [a, d, c]]),
                    }
                }
            }
        }
    }
    let mut cells = Vec::new();
    for z in 0..size[2] {
        for y in 0..size[1] {
            for x in 0..size[0] {
                let c = IVec3::new(x, y, z);
                if solid(c) {
                    cells.push(local(c.as_vec3() + 0.5));
                }
            }
        }
    }
    if cells.len() > MOST_CELLS {
        let every = cells.len().div_ceil(MOST_CELLS);
        cells = cells.into_iter().step_by(every).collect();
    }
    GhostShape { triangles, cells }
}

/// How a print placed at `at` and turned `rotation` degrees about X, Y and
/// Z is turned.
pub fn turn(rotation: [f32; 3]) -> Quat {
    let [x, y, z] = rotation.map(f32::to_radians);
    Quat::from_euler(EulerRot::YXZ, y, x, z)
}

/// Whether `shape` placed at `at` in the world, turned `rotation`, lands in
/// nothing solid in the endless volumes it reaches, or in `only`'s alone.
pub fn fits(world: &World, shape: &GhostShape, at: Vec3, rotation: Quat, only: Option<Entity>) -> bool {
    let placed: Vec<Vec3> = shape.cells.iter().map(|cell| at + rotation * *cell).collect();
    let Some((low, high)) = placed.iter().fold(None, |bounds: Option<(Vec3, Vec3)>, p| {
        Some(bounds.map_or((*p, *p), |(low, high)| (low.min(*p), high.max(*p))))
    }) else {
        return true;
    };
    let volumes: Vec<(VoxelVolume, Vec3)> = world
        .query_ref::<(Entity, &VoxelVolume, &voxear_scene::Transform, Option<&voxear_scene::WorldTransform>)>()
        .without::<voxear_scene::Destroying>()
        .into_iter()
        .filter(|(entity, volume, ..)| volume.endless && only.is_none_or(|only| only == *entity))
        .map(|(_, volume, local, placed)| (volume.clone(), placed.map_or(local.position, |p| p.0.w_axis.truncate())))
        .filter(|(volume, corner)| high.y >= corner.y && low.y <= corner.y + volume.size.y)
        .collect();
    for (volume, corner) in volumes {
        let Some(solids) = VoxelSolids::of(&volume) else { continue };
        let voxel = solids.voxel();
        let at = |p: Vec3| ((p - corner) / voxel).floor().as_ivec3();
        let (least, most) = (at(low), at(high) + 1);
        let size = most - least;
        if i64::from(size.x) * i64::from(size.y) * i64::from(size.z) <= MOST_BOX {
            let mut solid = vec![false; (size.x * size.y * size.z) as usize];
            solids.fill(least.to_array(), size.to_array(), &mut solid);
            let index = |c: IVec3| (c.x + size.x * (c.y + size.y * c.z)) as usize;
            if placed.iter().any(|p| solid[index(at(*p) - least)]) {
                return false;
            }
        } else {
            let mut one = [false];
            for p in &placed {
                solids.fill(at(*p).to_array(), [1; 3], &mut one);
                if one[0] {
                    return false;
                }
            }
        }
    }
    true
}

/// Draws `shape` placed at `at`, turned `rotation`, in `color` (sRGB, its
/// alpha how much is seen) for `seconds`, or this frame alone at 0.
pub fn draw(shape: &GhostShape, at: Vec3, rotation: Quat, color: [f32; 4], seconds: f32) {
    let style = LineStyle { in_game: true, ..LineStyle::default() };
    let placed = shape.triangles.iter().map(|corners| corners.map(|corner| at + rotation * corner));
    debug_draw::solid(placed, color, seconds, style);
}

/// The prints scripts' ghosts and questions name, read once each: none for
/// a name that is not a Voxel Print. Kept for the game's run.
#[derive(Default)]
pub struct GhostPrints {
    prints: HashMap<String, Option<Arc<VoxelPrint>>>,
    /// Names asked for before they were read, read at the frame's end.
    wanted: Vec<String>,
}

impl GhostPrints {
    /// The print `reference` names, read already; `None` for one not yet
    /// read, which is read at the frame's end, and `Some(None)` for one that
    /// is not a print.
    fn get(&mut self, reference: &str) -> Option<Option<Arc<VoxelPrint>>> {
        let found = self.prints.get(reference).cloned();
        if found.is_none() && !self.wanted.iter().any(|wanted| wanted == reference) {
            self.wanted.push(reference.to_string());
        }
        found
    }

    /// Reads the prints asked for.
    fn read(&mut self, content: &mut Content) {
        for reference in std::mem::take(&mut self.wanted) {
            let print = content.voxel_print(&reference).map(|(_, print)| print);
            self.prints.insert(reference, print);
        }
    }
}

/// `Voxels.PrintFits`: 1 where `print` placed at `at`, turned `rotation`,
/// lands in nothing solid, 0 where it would, -1 where it is not read yet
/// (it is, by the frame's end) or is not a print.
pub(crate) fn fits_for_script(world: &mut World, print: &str, at: [f32; 3], rotation: [f32; 3]) -> i32 {
    let mut prints = world.remove_resource::<GhostPrints>().unwrap_or_default();
    let found = prints.get(print);
    world.insert_resource(prints);
    let Some(Some(print)) = found else { return -1 };
    let (only, _) = voxear_scripting::voxel_aim();
    i32::from(fits(world, &shape_of(&print), Vec3::from(at), turn(rotation), only))
}

/// Draws the ghosts scripts asked for this frame (`Voxels.Ghost`), and
/// reads the prints they and their questions named.
pub(crate) fn ghosts_from_scripts(content: &mut Content, world: &mut World) {
    let ghosts = voxear_scripting::take_voxel_ghosts();
    let mut prints = world.remove_resource::<GhostPrints>().unwrap_or_default();
    for ghost in &ghosts {
        prints.get(&ghost.print);
    }
    prints.read(content);
    for ghost in ghosts {
        let Some(Some(print)) = prints.get(&ghost.print) else {
            tracing::error!(target: "script", "Voxels.Ghost: {} is not a Voxel Print in the project", ghost.print);
            continue;
        };
        let shape = shape_of(&print);
        let (at, rotation) = (Vec3::from(ghost.at), turn(ghost.rotation));
        let color = ghost.tint.unwrap_or_else(|| match fits(world, &shape, at, rotation, ghost.volume) {
            true => FITS,
            false => DOES_NOT_FIT,
        });
        draw(&shape, at, rotation, color, 0.0);
    }
    world.insert_resource(prints);
}

#[cfg(test)]
mod tests {
    use super::*;
    use voxear_render::VoxelPrintSettings;

    /// A print of an L of solid voxels, 16 a metre: a block 2 m wide, 1 m
    /// tall and 1 m deep with a post 0.5 m square on its left 1 m higher,
    /// its origin at the middle of its foot.
    fn ell_solid(c: [u32; 3]) -> bool {
        c[1] < 16 || (c[0] < 8 && c[2] < 8)
    }

    fn ell() -> Arc<VoxelPrint> {
        let size = [32, 32, 16];
        let solid = ell_solid;
        let origin = Vec3::new(16.0, 0.0, 8.0);
        let settings = VoxelPrintSettings::default();
        Arc::new(VoxelPrint::from_voxels(size, 16, origin, vec![[200, 200, 200, 255]], settings, |c| {
            u8::from(solid(c))
        }))
    }

    #[test]
    fn a_ghost_is_drawn_at_a_quarter_metre_with_its_faces_merged_and_faces_out() {
        let shape = shape_of(&ell());
        // The L's outline merged: the block's six faces and the post's five, some of them split where the post
        // stands on the block's top and against its back.
        assert!((12..=40).contains(&shape.triangles.len()), "{} triangles", shape.triangles.len());
        // Every face looks out: the L is solid just behind it, and open just in front.
        let solid_at = |p: Vec3| {
            let c = ((p + Vec3::new(1.0, 0.0, 0.5)) * 16.0).floor();
            (c.cmpge(Vec3::ZERO).all() && c.cmplt(Vec3::new(32.0, 32.0, 16.0)).all())
                && ell_solid(c.as_uvec3().to_array())
        };
        for [a, b, c] in &shape.triangles {
            let normal = (*b - *a).cross(*c - *a).normalize();
            let centre = (*a + *b + *c) / 3.0;
            assert!(
                solid_at(centre - normal * 0.01) && !solid_at(centre + normal * 0.01),
                "a face looking in at {centre}"
            );
        }
        // A cell every quarter metre: the block's 8 by 4 by 4 and the post's 2 by 4 by 2.
        assert_eq!(shape.cells.len(), 8 * 4 * 4 + 2 * 4 * 2);
        let (low, high) = shape.cells.iter().fold((Vec3::MAX, Vec3::MIN), |(l, h), c| (l.min(*c), h.max(*c)));
        assert_eq!((low, high), (Vec3::new(-0.875, 0.125, -0.375), Vec3::new(0.875, 1.875, 0.375)));
    }
}
