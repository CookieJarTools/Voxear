//! The Pixel Perfect Camera: a camera for pixel art, so every pixel of the
//! art is a whole square block of the screen's at any window size. It
//! keeps its Obj's camera orthographic and sizes it so the art, at its
//! pixels per unit, fills the screen at the largest whole scale its
//! reference size fits; and, with Upscale, draws the scene at that small
//! size and enlarges it, snapped to its pixels so nothing crawls as the
//! camera glides (the camera's own `voxear_render::CameraPixels`).

use serde::{Deserialize, Serialize};
use voxear_ecs::{Component, Entity, World};
use voxear_render::{Camera, CameraPixels, Pixels, Projection};

/// A camera kept pixel perfect for art drawn at `pixels_per_unit`, made
/// for a screen `reference` pixels across and up.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PixelPerfectCamera {
    pub pixels_per_unit: f32,
    pub reference: [u32; 2],
    /// Draws the scene at the art's own pixels and enlarges it: rotated and
    /// scaled sprites keep square pixels too.
    pub upscale: bool,
    /// Moves the camera onto the art's pixels, the rest by whole screen
    /// pixels, so the art does not crawl as it glides.
    pub snap: bool,
}

impl Default for PixelPerfectCamera {
    fn default() -> Self {
        Self { pixels_per_unit: 16.0, reference: [320, 180], upscale: true, snap: true }
    }
}

impl Component for PixelPerfectCamera {}

impl PixelPerfectCamera {
    /// How many screen pixels each art pixel is, each way, on a screen
    /// `shown` pixels: the largest whole number the reference fits, at
    /// least 1.
    pub fn scale(&self, shown: [u32; 2]) -> u32 {
        let fit = |shown: u32, reference: u32| shown / reference.max(1);
        fit(shown[0], self.reference[0]).min(fit(shown[1], self.reference[1])).max(1)
    }

    /// The camera's size, half the height it sees in metres, on a screen
    /// `shown` pixels.
    pub fn size(&self, shown: [u32; 2]) -> f32 {
        shown[1] as f32 / self.scale(shown) as f32 / (2.0 * self.pixels_per_unit.max(1e-3))
    }
}

/// Keeps every Pixel Perfect Camera's camera sized for a screen `shown`
/// pixels, and drawing in pixels as it says.
pub fn update(world: &mut World, shown: [u32; 2]) {
    let cameras: Vec<(Entity, PixelPerfectCamera)> = world
        .query_ref::<(Entity, &PixelPerfectCamera)>()
        .into_iter()
        .map(|(entity, camera)| (entity, *camera))
        .collect();
    for (entity, pixel) in cameras {
        if let Some(camera) = world.get_mut::<Camera>(entity) {
            camera.projection = Projection::Orthographic;
            camera.size = pixel.size(shown);
        }
        let pixels = Pixels { enabled: pixel.upscale, size: pixel.scale(shown), height: 0, snap: pixel.snap };
        if world.get::<CameraPixels>(entity) != Some(&CameraPixels(pixels)) {
            world.insert(entity, CameraPixels(pixels));
        }
    }
    // A camera whose Pixel Perfect Camera was taken off draws as the level says again.
    let left: Vec<Entity> = world
        .query_ref::<(Entity, &CameraPixels)>()
        .into_iter()
        .map(|(entity, _)| entity)
        .filter(|&entity| !world.has::<PixelPerfectCamera>(entity))
        .collect();
    for entity in left {
        world.remove::<CameraPixels>(entity);
    }
}

#[cfg(test)]
mod tests {
    use voxear_scene::Transform;

    use super::*;

    #[test]
    fn the_art_fills_the_screen_at_the_largest_whole_scale() {
        let camera = PixelPerfectCamera::default();
        assert_eq!(camera.scale([1920, 1080]), 6);
        assert_eq!(camera.size([1920, 1080]), 180.0 / 32.0, "180 art pixels high at 16 a metre");
        // A window a little larger shows a little more, at the same scale.
        assert_eq!(camera.scale([2000, 1100]), 6);
        assert!(camera.size([2000, 1100]) > camera.size([1920, 1080]));
        assert_eq!(camera.scale([200, 100]), 1, "never under a pixel");
    }

    #[test]
    fn a_camera_is_made_orthographic_and_drawn_in_pixels_until_taken_off() {
        let mut world = World::new();
        let entity = world.spawn((Camera::default(), PixelPerfectCamera::default(), Transform::default()));
        update(&mut world, [1280, 720]);
        let camera = world.get::<Camera>(entity).unwrap();
        assert_eq!(camera.projection, Projection::Orthographic);
        assert_eq!(camera.size, 180.0 / 32.0);
        assert_eq!(world.get::<CameraPixels>(entity).unwrap().0.size, 4);
        world.remove::<PixelPerfectCamera>(entity);
        update(&mut world, [1280, 720]);
        assert!(world.get::<CameraPixels>(entity).is_none());
    }
}
