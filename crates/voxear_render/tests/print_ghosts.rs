//! Print ghosts drawn on a real GPU, offscreen: a Voxel Print shown
//! see-through where it would go, tinted and outlined, without being
//! printed. Each test skips itself (with a note) on machines without a
//! usable Vulkan device.

use std::sync::Arc;

use voxear_core::math::{Quat, Vec3};
use voxear_ecs::World;
use voxear_render::{
    AntiAliasing, AntiAliasingMode, Camera, Light, PostProcess, PrintGhost, PrintGhostLook, PrintGhosts, Renderer,
    RendererSettings, Sky, VoxelGround, VoxelPrint, VoxelPrintSettings, VoxelVolume,
};
use voxear_scene::Transform;

const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;
/// How high the camera is, looking straight down over (8, ·, 8).
const EYE: f32 = 21.0;

fn renderer() -> Option<Renderer> {
    match Renderer::new_offscreen(WIDTH, HEIGHT, &RendererSettings::default()) {
        Ok(renderer) => Some(renderer),
        Err(error) => {
            eprintln!("skipping: no usable GPU ({error:#})");
            None
        }
    }
}

/// Renders until every volume is made, then a few frames more.
fn render(renderer: &mut Renderer, world: &World) -> Vec<u8> {
    let mut time = 0.0;
    let started = std::time::Instant::now();
    loop {
        time += 1.0 / 60.0;
        renderer.render(world, time).expect("frame renders");
        if !renderer.voxel_volumes_making() {
            break;
        }
        assert!(started.elapsed().as_secs() < 60, "the volume is made within a minute");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    for _ in 0..4 {
        time += 1.0 / 60.0;
        renderer.render(world, time).expect("frame renders");
    }
    renderer.read_pixels().expect("pixels").2
}

fn keep_image(name: &str, pixels: &[u8]) {
    if let Ok(dir) = std::env::var("VOXEAR_TEST_OUTPUT") {
        let file = std::fs::File::create(std::path::Path::new(&dir).join(name)).unwrap();
        let mut encoder = png::Encoder::new(file, WIDTH, HEIGHT);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header().unwrap().write_image_data(pixels).unwrap();
    }
}

fn rgb_at(pixels: &[u8], (x, y): (u32, u32)) -> [i32; 3] {
    let i = ((y * WIDTH + x) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2]].map(i32::from)
}

/// Where on screen a point at height `y` is, seen straight down from the
/// camera: +x to the right, +z up the screen.
fn on_screen(x: f32, y: f32, z: f32) -> (u32, u32) {
    let half = (30f32).to_radians().tan() * (EYE - y);
    let u = (x - 8.0) / (half * WIDTH as f32 / HEIGHT as f32);
    let v = (z - 8.0) / half;
    (((u + 1.0) * 0.5 * WIDTH as f32) as u32, ((1.0 - v) * 0.5 * HEIGHT as f32) as u32)
}

/// A crate 2 m a side at 16 voxels a metre, brown with a pale lid, its
/// model's origin at its least corner.
fn crate_print() -> Arc<VoxelPrint> {
    let palette = vec![[150, 105, 65, 255], [215, 200, 170, 255]];
    let settings = VoxelPrintSettings::default();
    Arc::new(VoxelPrint::from_voxels([32; 3], 16, Vec3::ZERO, palette, settings, |c| if c[1] >= 30 { 2 } else { 1 }))
}

/// A volume 16 m square of flat bare ground whose top is a metre up, seen
/// straight down, the sun high.
fn field() -> World {
    let mut world = World::new();
    let ground = VoxelGround { height: 1.0, hills: 0.0, grass: 0.0, flowers: 0.0, ..VoxelGround::default() };
    let volume = VoxelVolume { size: Vec3::new(16.0, 6.0, 16.0), ground: Some(ground), ..VoxelVolume::default() };
    world.spawn((volume, Transform::default()));
    let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    world.spawn((Camera::default(), Transform::new(Vec3::new(8.0, EYE, 8.0), down, Vec3::ONE)));
    let towards_sun = Vec3::new(-0.3, 1.0, 0.2).normalize();
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    world
}

/// The ground's top, from the field's volume.
const GROUND: f32 = 1.0;

#[test]
fn a_print_ghost_is_drawn_tinted_and_outlined_without_being_printed() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = field();
    let before = render(&mut renderer, &world);
    keep_image("print_ghosts_none.png", &before);

    // One that fits, standing on the ground in the west; one that doesn't, half sunk in the ground in the east; and
    // one wholly under the ground in the north, turned, which shows only faintly through it.
    let print = crate_print();
    let ghost = |at: Vec3, rotation: Quat, fits: bool| PrintGhost {
        print: print.clone(),
        at,
        rotation,
        look: PrintGhostLook::placing(fits),
    };
    world.insert_resource(PrintGhosts(vec![
        ghost(Vec3::new(3.0, GROUND, 4.0), Quat::IDENTITY, true),
        ghost(Vec3::new(11.0, GROUND - 1.0, 4.0), Quat::IDENTITY, false),
        ghost(Vec3::new(8.0, GROUND - 2.5, 11.0), Quat::from_rotation_y(0.5), true),
    ]));
    let shown = render(&mut renderer, &world);
    keep_image("print_ghosts.png", &shown);

    let tinted = |at: (u32, u32)| {
        let (was, now) = (rgb_at(&before, at), rgb_at(&shown, at));
        [now[0] - was[0], now[1] - was[1], now[2] - was[2]]
    };
    // The one that fits: brighter than the ground was, and green.
    let at = on_screen(4.0, GROUND + 2.0, 5.0);
    let [r, g, b] = rgb_at(&shown, at);
    let [dr, dg, db] = tinted(at);
    assert!(g > r + 40 && g > b + 40 && dr + dg + db > 30, "the fitting ghost's lid is green: {r} {g} {b}");
    // The one that doesn't: redder than green, where the ground was green.
    let at = on_screen(12.0, GROUND + 1.0, 5.0);
    let [r, g, b] = rgb_at(&shown, at);
    let [dr, ..] = tinted(at);
    assert!(r > g && r > b + 40 && dr > 50, "the blocked ghost's lid is tinted red: {r} {g} {b}");
    // Its outline, two pixels wide just outside its lid's east edge, its outermost seen from the camera west of it,
    // and nothing a little further out.
    let edge = on_screen(13.0, GROUND + 1.0, 5.0);
    for step in [0, 1] {
        let [r, g, b] = rgb_at(&shown, (edge.0 + step, edge.1));
        assert!(r > g + 60 && r > b + 60, "the blocked ghost's outline, {step} pixels out, is red: {r} {g} {b}");
    }
    let further = tinted((edge.0 + 12, edge.1));
    assert!(further.iter().all(|d| d.abs() <= 3), "the ground beside the outline is as it was: {further:?}");
    // The one under the ground shows, fainter than the one in the open.
    // Its middle, turned with it: a metre along each of its own sides from its corner.
    let middle = Vec3::new(8.0, GROUND - 0.5, 11.0) + Quat::from_rotation_y(0.5) * Vec3::new(1.0, 0.0, 1.0);
    let change = |at: (u32, u32)| tinted(at).iter().map(|d| d.abs()).sum::<i32>();
    let (under, open) = (change(on_screen(middle.x, middle.y, middle.z)), change(on_screen(4.0, GROUND + 2.0, 5.0)));
    assert!(under > 15, "the buried ghost shows through the ground: {under}");
    assert!(under * 3 < open * 2, "fainter than the one in the open: {under} against {open}");

    // Nothing was printed: with the ghosts cleared, the picture is as before.
    world.insert_resource(PrintGhosts::default());
    let after = render(&mut renderer, &world);
    keep_image("print_ghosts_cleared.png", &after);
    let changed =
        before.chunks(4).zip(after.chunks(4)).filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) > 3)).count();
    assert_eq!(changed, 0, "nothing is left of the ghosts once cleared");
}

#[test]
fn a_ghost_looks_as_it_is_given() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = field();
    let before = render(&mut renderer, &world);
    // Solid blue, hiding the ground under it, with no outline.
    let look = PrintGhostLook {
        tint: [0.1, 0.2, 1.0],
        tint_amount: 1.0,
        opacity: 1.0,
        outline_width: 0.0,
        ..PrintGhostLook::placing(true)
    };
    let print = crate_print();
    world.insert_resource(PrintGhosts(vec![PrintGhost {
        print,
        at: Vec3::new(7.0, GROUND, 7.0),
        rotation: Quat::IDENTITY,
        look,
    }]));
    let shown = render(&mut renderer, &world);
    keep_image("print_ghosts_blue.png", &shown);
    let [r, g, b] = rgb_at(&shown, on_screen(8.0, GROUND + 2.0, 8.0));
    assert!(b > 120 && b > r * 3 && b > g * 2, "solid blue: {r} {g} {b}");
    let edge = on_screen(7.0, GROUND + 2.0, 8.0);
    let beside = rgb_at(&shown, (edge.0 - 2, edge.1));
    let was = rgb_at(&before, (edge.0 - 2, edge.1));
    assert!((0..3).all(|i| (beside[i] - was[i]).abs() <= 3), "no outline: {beside:?} against {was:?}");
}
