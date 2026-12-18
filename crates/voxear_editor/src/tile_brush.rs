//! The Scene view's tile brush, on the selected Obj's Tilemap: Paint puts
//! the palette's tile in each cell the pointer crosses, Erase empties them,
//! Box fills the cells between where a drag starts and ends, Fill floods
//! the cells joined to the one clicked, and Pick takes the tile in a cell
//! into the palette. Shift erases with any of them. Each stroke is one step
//! to undo. The palette and the mode are rows of the Tilemap's Inspector
//! section, kept by the editor and never saved.

use voxear_assets::AssetGuid;
use voxear_core::math::{Vec2, Vec3};
use voxear_ecs::{Entity, World};
use voxear_engine::{Game, two_d::tilemaps::Tilemap};
use voxear_scene::WorldTransform;
use voxear_ui::{Color, Shape};

use crate::scene_tools::ViewCamera;

/// What the brush does, as its Inspector row picks it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TileBrushMode {
    #[default]
    Off,
    Paint,
    Erase,
    Box,
    Fill,
    Pick,
}

impl TileBrushMode {
    pub const ALL: [Self; 6] = [Self::Off, Self::Paint, Self::Erase, Self::Box, Self::Fill, Self::Pick];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Paint => "Paint",
            Self::Erase => "Erase",
            Self::Box => "Box",
            Self::Fill => "Fill",
            Self::Pick => "Pick",
        }
    }
}

/// The brush's settings: the tile it paints and what it does.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TileBrushUi {
    pub mode: TileBrushMode,
    pub tile: Option<AssetGuid>,
}

pub fn ui(world: &World) -> TileBrushUi {
    world.resource::<TileBrushUi>().copied().unwrap_or_default()
}

pub(crate) fn ui_mut(world: &mut World) -> &mut TileBrushUi {
    if world.resource::<TileBrushUi>().is_none() {
        world.insert_resource(TileBrushUi::default());
    }
    world.resource_mut::<TileBrushUi>().expect("inserted above")
}

const PAINT_COLOR: u32 = 0x4F9DFF;
const ERASE_COLOR: u32 = 0xFF6B5E;

/// A stroke under way.
struct Stroke {
    entity: Entity,
    erase: bool,
    from: [i32; 2],
    last: [i32; 2],
}

/// The Scene view's tile brush.
#[derive(Default)]
pub struct TileTools {
    /// The selected tilemap's cell under the pointer, while the brush shows.
    under: Option<(Entity, [i32; 2])>,
    stroke: Option<Stroke>,
}

/// The cell of `entity`'s Tilemap a ray through `point` meets, where it
/// crosses the tilemap's own plane.
pub fn cell_under(world: &World, camera: &ViewCamera, entity: Entity, point: [f32; 2]) -> Option<[i32; 2]> {
    world.get::<Tilemap>(entity)?;
    let matrix = world.get::<WorldTransform>(entity).map_or(voxear_core::math::Mat4::IDENTITY, |w| w.0);
    let inverse = matrix.inverse();
    let (origin, direction) = camera.ray(point);
    let (origin, direction) = (inverse.transform_point3(origin), inverse.transform_vector3(direction));
    if direction.z.abs() < 1e-6 {
        return None;
    }
    let along = -origin.z / direction.z;
    if along < 0.0 {
        return None;
    }
    let local = origin + direction * along;
    let cell = voxear_engine::two_d::tilemaps::cell_size(world, entity);
    let at = Vec2::new(local.x, local.y) / cell;
    Some([at.x.floor() as i32, at.y.floor() as i32])
}

impl TileTools {
    pub fn is_dragging(&self) -> bool {
        self.stroke.is_some()
    }

    pub fn is_hovered(&self) -> bool {
        self.under.is_some()
    }

    /// Notes the cell under the pointer, for the selected Obj when it has a
    /// Tilemap and the brush is on.
    pub fn hover(&mut self, game: &Game, camera: &ViewCamera, entity: Option<Entity>, point: Option<[f32; 2]>) {
        if self.is_dragging() {
            return;
        }
        self.under = None;
        let world = &game.engine.world;
        let (Some(entity), Some(point)) = (entity, point) else { return };
        if ui(world).mode == TileBrushMode::Off {
            return;
        }
        self.under = cell_under(world, camera, entity, point).map(|cell| (entity, cell));
    }

    /// Starts a stroke on the cell under `point`; whether it took the press.
    pub fn begin(
        &mut self,
        game: &mut Game,
        camera: &ViewCamera,
        entity: Entity,
        point: [f32; 2],
        shift: bool,
    ) -> bool {
        self.hover(game, camera, Some(entity), Some(point));
        let Some((_, cell)) = self.under else { return false };
        let world = &mut game.engine.world;
        let brush = ui(world);
        let erase = shift || brush.mode == TileBrushMode::Erase;
        match brush.mode {
            TileBrushMode::Off => return false,
            TileBrushMode::Pick => {
                let picked = world.get::<Tilemap>(entity).and_then(|map| map.tile(cell[0], cell[1]));
                ui_mut(world).tile = picked;
                return true;
            }
            TileBrushMode::Fill => {
                let tile = if erase { None } else { brush.tile };
                if let Some(map) = world.get_mut::<Tilemap>(entity) {
                    map.flood(cell[0], cell[1], tile);
                }
            }
            _ => {}
        }
        self.stroke = Some(Stroke { entity, erase, from: cell, last: cell });
        if matches!(brush.mode, TileBrushMode::Paint | TileBrushMode::Erase) {
            self.paint_line(world, cell);
        }
        true
    }

    /// Carries the stroke on to the cell under `point`.
    pub fn drag_to(&mut self, game: &mut Game, camera: &ViewCamera, point: [f32; 2]) {
        let Some(stroke) = &self.stroke else { return };
        let world = &mut game.engine.world;
        let Some(cell) = cell_under(world, camera, stroke.entity, point) else { return };
        self.under = Some((stroke.entity, cell));
        if matches!(ui(world).mode, TileBrushMode::Paint | TileBrushMode::Erase) {
            self.paint_line(world, cell);
        }
    }

    /// Paints every cell on the way from the last cell to `cell`, so a fast
    /// stroke leaves no gaps.
    fn paint_line(&mut self, world: &mut World, cell: [i32; 2]) {
        let Some(stroke) = &mut self.stroke else { return };
        let tile = if stroke.erase { None } else { ui(world).tile };
        let Some(map) = world.get_mut::<Tilemap>(stroke.entity) else { return };
        let [dx, dy] = [cell[0] - stroke.last[0], cell[1] - stroke.last[1]];
        let steps = dx.abs().max(dy.abs()).max(1).min(4096);
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            let x = stroke.last[0] + (dx as f32 * t).round() as i32;
            let y = stroke.last[1] + (dy as f32 * t).round() as i32;
            map.set(x, y, tile);
        }
        stroke.last = cell;
    }

    /// Ends the stroke, a box filled as it ends, giving the Obj it changed
    /// for one step to undo.
    pub fn end(&mut self, game: &mut Game) -> Option<Entity> {
        let stroke = self.stroke.take()?;
        let world = &mut game.engine.world;
        let brush = ui(world);
        if brush.mode == TileBrushMode::Box {
            let to = self.under.filter(|(on, _)| *on == stroke.entity).map_or(stroke.last, |(_, cell)| cell);
            let tile = if stroke.erase { None } else { brush.tile };
            if let Some(map) = world.get_mut::<Tilemap>(stroke.entity) {
                map.fill_box(stroke.from, to, tile);
            }
        }
        Some(stroke.entity)
    }

    /// The cells the brush would change, outlined in the view's own
    /// coordinates.
    pub fn shapes(&self, game: &Game, camera: &ViewCamera, entity: Option<Entity>, shift: bool) -> Vec<Shape> {
        let Some((under, cell)) = self.under else { return Vec::new() };
        if entity != Some(under) {
            return Vec::new();
        }
        let world = &game.engine.world;
        let brush = ui(world);
        let erase = self.stroke.as_ref().map_or(shift || brush.mode == TileBrushMode::Erase, |stroke| stroke.erase);
        let color = Color::hex(if erase { ERASE_COLOR } else { PAINT_COLOR });
        let from = match (&self.stroke, brush.mode) {
            (Some(stroke), TileBrushMode::Box) => stroke.from,
            _ => cell,
        };
        let low = [from[0].min(cell[0]), from[1].min(cell[1])];
        let high = [from[0].max(cell[0]) + 1, from[1].max(cell[1]) + 1];
        let size = voxear_engine::two_d::tilemaps::cell_size(world, under);
        let matrix = world.get::<WorldTransform>(under).map_or(voxear_core::math::Mat4::IDENTITY, |w| w.0);
        let corner = |x: i32, y: i32| {
            let at = matrix.transform_point3(Vec3::new(x as f32 * size.x, y as f32 * size.y, 0.0));
            camera.project(at).map(|p| [p[0] - camera.rect[0], p[1] - camera.rect[1]])
        };
        let corners =
            [corner(low[0], low[1]), corner(high[0], low[1]), corner(high[0], high[1]), corner(low[0], high[1])];
        let mut shapes = Vec::new();
        for at in 0..4 {
            if let (Some(from), Some(to)) = (corners[at], corners[(at + 1) % 4]) {
                shapes.push(Shape::Line { from, to, width: 1.5, color });
            }
        }
        shapes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_brush_keeps_its_tile_and_mode_in_the_world() {
        let mut world = World::new();
        assert_eq!(ui(&world).mode, TileBrushMode::Off);
        let tile: AssetGuid = "0000000000000000000000000000a003".parse().unwrap();
        *ui_mut(&mut world) = TileBrushUi { mode: TileBrushMode::Box, tile: Some(tile) };
        assert_eq!(ui(&world), TileBrushUi { mode: TileBrushMode::Box, tile: Some(tile) });
    }
}
