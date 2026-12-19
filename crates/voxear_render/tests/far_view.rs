//! How worlds look far off, on a real GPU, rendering offscreen: lights too
//! far off to light anything glowing as points, the haze over far land
//! under a gradient sky, and far ground shaded past the sun's shadows, its
//! map made again over a few frames. Each test skips itself (with a note)
//! on machines without a usable Vulkan device.

use voxear_core::math::{Quat, Vec3};
use voxear_ecs::World;
use voxear_render::{
    AntiAliasing, AntiAliasingMode, Background, Camera, Light, MaterialDesc, MeshRenderer, PostProcess, Primitive,
    Renderer, RendererSettings, ScriptShadows, Sky, SunShadows, far_lights::FarLights, far_shading::FarShading,
};
use voxear_scene::Transform;

const FRAME: f32 = 1.0 / 60.0;
const SIZE: (u32, u32) = (640, 360);
/// The most a black pixel's three channels add up to once dithered.
const DITHER: u32 = 6;

fn renderer() -> Option<Renderer> {
    match Renderer::new_offscreen(SIZE.0, SIZE.1, &RendererSettings::default()) {
        Ok(renderer) => Some(renderer),
        Err(error) => {
            eprintln!("skipping: no usable GPU ({error:#})");
            None
        }
    }
}

/// What a night view shows: a camera at the origin looking along +Z at a
/// black background under a black sky, with no sun, and `scene` adding the
/// rest.
fn night_render(scene: impl FnOnce(&mut Renderer, &mut World)) -> Option<Vec<u8>> {
    let mut renderer = renderer()?;
    let mut world = World::new();
    let camera = Camera { background: Background::Color { color: [0.0; 3] }, ..Camera::default() };
    world.spawn((camera, Transform::from_position(Vec3::ZERO)));
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    world.insert_resource(Sky { zenith: Vec3::ZERO, horizon: Vec3::ZERO, ground: Vec3::ZERO, ..Sky::default() });
    scene(&mut renderer, &mut world);
    let mut time = 0.0;
    for _ in 0..4 {
        time += FRAME;
        renderer.render(&world, time).expect("frame renders");
    }
    Some(renderer.read_pixels().unwrap().2)
}

/// The brightest pixel within `reach` pixels of the middle of the view.
fn brightest_in_middle(pixels: &[u8], reach: i32) -> u32 {
    let (width, height) = (SIZE.0 as i32, SIZE.1 as i32);
    let mut brightest = 0;
    for y in height / 2 - reach..=height / 2 + reach {
        for x in width / 2 - reach..=width / 2 + reach {
            let at = ((y * width + x) * 4) as usize;
            brightest = brightest.max(pixels[at..at + 3].iter().map(|&c| u32::from(c)).sum());
        }
    }
    brightest
}

/// A warm lamp 300 m straight ahead, reaching 10 m.
fn far_lamp() -> (Light, Transform) {
    (Light::point(Vec3::new(1.0, 0.7, 0.4), 50.0, 10.0), Transform::from_position(Vec3::new(0.0, 0.0, 300.0)))
}

#[test]
fn a_lamp_far_past_its_range_glows_as_a_point_unless_its_far_glow_is_off() {
    let Some(dark) = night_render(|_, _| {}) else { return };
    let Some(glowing) = night_render(|_, world| {
        world.spawn(far_lamp());
    }) else {
        return;
    };
    let Some(off) = night_render(|_, world| {
        let (light, at) = far_lamp();
        world.spawn((Light { far_glow: false, ..light }, at));
    }) else {
        return;
    };
    let (dark, glowing, off) =
        (brightest_in_middle(&dark, 3), brightest_in_middle(&glowing, 3), brightest_in_middle(&off, 3));
    assert!(dark <= DITHER, "nothing in the dark: {dark}");
    assert!(glowing > 300, "a point where the lamp is: {glowing}");
    assert!(off <= DITHER, "none with its far glow off: {off}");
}

#[test]
fn a_far_lamp_is_hidden_behind_a_wall_and_by_the_projects_setting() {
    let Some(behind) = night_render(|renderer, world| {
        world.spawn(far_lamp());
        let cube = renderer.primitive(Primitive::Cube).unwrap();
        let dark = MaterialDesc { base_color: [0.0, 0.0, 0.0, 1.0], ..MaterialDesc::default() };
        let material = renderer.add_material(&dark).unwrap();
        let wall = Transform::new(Vec3::new(0.0, 0.0, 100.0), Quat::IDENTITY, Vec3::new(20.0, 20.0, 1.0));
        world.spawn((MeshRenderer::new(cube, material), wall));
    }) else {
        return;
    };
    let behind = brightest_in_middle(&behind, 3);
    assert!(behind <= DITHER, "hidden behind the wall: {behind}");
    let Some(turned_off) = night_render(|_, world| {
        world.spawn(far_lamp());
        world.insert_resource(FarLights { enabled: false, ..FarLights::default() });
    }) else {
        return;
    };
    let turned_off = brightest_in_middle(&turned_off, 3);
    assert!(turned_off <= DITHER, "none with far lights off: {turned_off}");
}

#[test]
fn a_far_lamp_dims_with_distance_and_stronger_settings_brighten_it() {
    let lamp_at = |distance: f32, strength: f32| {
        night_render(move |_, world| {
            let light = Light::point(Vec3::ONE, 2.0, 10.0);
            world.spawn((light, Transform::from_position(Vec3::new(0.0, 0.0, distance))));
            world.insert_resource(FarLights { strength, ..FarLights::default() });
        })
    };
    let Some(near) = lamp_at(400.0, 1.0) else { return };
    let Some(far) = lamp_at(1600.0, 1.0) else { return };
    let Some(stronger) = lamp_at(1600.0, 16.0) else { return };
    let (near, far, stronger) =
        (brightest_in_middle(&near, 3), brightest_in_middle(&far, 3), brightest_in_middle(&stronger, 3));
    assert!(near > far, "four times as far is dimmer: {near} against {far}");
    assert!(stronger > far, "sixteen times the strength brightens it again: {stronger} against {far}");
}

/// The middle pixel of a black block `distance` metres straight ahead, big
/// enough to fill the view's middle, under a gradient sky with this much
/// distance haze.
fn black_block_at(distance: f32, distance_haze: f32) -> Option<[u8; 3]> {
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::ZERO)));
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    world.insert_resource(Sky { distance_haze, ..Sky::default() });
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let black = MaterialDesc { base_color: [0.0, 0.0, 0.0, 1.0], roughness: 1.0, ..MaterialDesc::default() };
    let material = renderer.add_material(&black).unwrap();
    let size = distance * 0.2;
    let block = Transform::new(Vec3::new(0.0, 0.0, distance), Quat::IDENTITY, Vec3::splat(size));
    world.spawn((MeshRenderer::new(cube, material), block));
    let mut time = 0.0;
    for _ in 0..4 {
        time += FRAME;
        renderer.render(&world, time).expect("frame renders");
    }
    let pixels = renderer.read_pixels().unwrap().2;
    let at = (((SIZE.1 / 2) * SIZE.0 + SIZE.0 / 2) * 4) as usize;
    Some([pixels[at], pixels[at + 1], pixels[at + 2]])
}

#[test]
fn far_land_under_a_gradient_sky_fades_towards_its_horizon_and_distance_haze_sets_how_quickly() {
    let Some(near) = black_block_at(50.0, 10.0) else { return };
    let Some(far) = black_block_at(4000.0, 10.0) else { return };
    let Some(clear) = black_block_at(4000.0, 0.0) else { return };
    let sum = |c: [u8; 3]| c.iter().map(|&v| u32::from(v)).sum::<u32>();
    assert!(sum(far) > sum(near) + 150, "four kilometres off it is half hazed: {far:?} against {near:?}");
    assert!(far[2] > far[0], "towards the horizon's blue: {far:?}");
    assert!(sum(clear) < sum(near) + 30, "no distance haze, no haze: {clear:?} against {near:?}");
}

/// The middle pixel of grey ground 300 m ahead, far past the sun's cascades'
/// 80 m, under a low sun beyond a wall 60 m tall standing 400 m off, whose
/// shadow falls back towards the camera from 200 to 400 m; drawn with
/// `far` as the project's far shading, and `wall` standing or not.
fn ground_behind_a_wall(far: FarShading, wall: bool) -> Option<u32> {
    ground_behind_a_wall_from(far, wall, None, 4).map(|seen| seen[0])
}

/// As [`ground_behind_a_wall`], over `frames` frames, the camera first
/// `away` metres along x for four frames where it is given, and the middle
/// pixel after each frame from where it ends up.
fn ground_behind_a_wall_from(far: FarShading, wall: bool, away: Option<f32>, frames: usize) -> Option<Vec<u32>> {
    let mut renderer = renderer()?;
    let mut world = World::new();
    let ahead = Vec3::new(0.0, -10.0, 300.0).normalize();
    let looking = Quat::from_rotation_arc(Vec3::Z, ahead);
    let start = Vec3::X * away.unwrap_or(0.0);
    let camera = world.spawn((Camera::default(), Transform::new(start, looking, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -0.3, -1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    world.insert_resource(Sky { distance_haze: 0.0, ..Sky::default() });
    world.insert_resource(ScriptShadows { sun: Some(SunShadows::Cascades), ..ScriptShadows::default() });
    world.insert_resource(far);
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let grey = MaterialDesc { base_color: [0.5, 0.5, 0.5, 1.0], roughness: 1.0, ..MaterialDesc::default() };
    let material = renderer.add_material(&grey).unwrap();
    let ground = Transform::new(Vec3::new(0.0, -11.0, 800.0), Quat::IDENTITY, Vec3::new(2000.0, 2.0, 2000.0));
    world.spawn((MeshRenderer::new(cube, material), ground));
    if wall {
        let wall = Transform::new(Vec3::new(0.0, 20.0, 400.0), Quat::IDENTITY, Vec3::new(400.0, 60.0, 20.0));
        world.spawn((MeshRenderer::new(cube, material), wall));
    }
    let mut time = 0.0;
    if away.is_some() {
        for _ in 0..4 {
            time += FRAME;
            renderer.render(&world, time).expect("frame renders");
        }
        *world.get_mut::<Transform>(camera).unwrap() = Transform::new(Vec3::ZERO, looking, Vec3::ONE);
    }
    let mut seen = Vec::with_capacity(frames);
    for _ in 0..frames {
        time += FRAME;
        renderer.render(&world, time).expect("frame renders");
        let pixels = renderer.read_pixels().unwrap().2;
        let at = (((SIZE.1 / 2) * SIZE.0 + SIZE.0 / 2) * 4) as usize;
        seen.push(pixels[at..at + 3].iter().map(|&c| u32::from(c)).sum());
    }
    Some(seen)
}

#[test]
fn far_ground_past_the_suns_shadows_lies_in_a_far_walls_shadow_unless_far_shading_is_off() {
    let on = FarShading::default();
    let off = FarShading { enabled: false, ..FarShading::default() };
    let Some(open) = ground_behind_a_wall(on, false) else { return };
    let Some(shaded) = ground_behind_a_wall(on, true) else { return };
    let Some(unshaded) = ground_behind_a_wall(off, true) else { return };
    // The sky's light still reaches the shadow, so it is darker by the sun's
    // share, not black.
    assert!(shaded * 4 < open * 3, "in the wall's shadow, past the cascades: {shaded} against {open} in the open");
    assert!(unshaded * 10 > open * 9, "lit as the open ground with far shading off: {unshaded} against {open}");
}

#[test]
fn a_new_far_map_is_made_over_a_few_frames_while_the_old_one_stays_shown() {
    use voxear_render::far_shading::{HEIGHT_STRIPS, MAP_STRIPS};
    let on = FarShading::default();
    let Some(open) = ground_behind_a_wall(on, false) else { return };
    let Some(shaded) = ground_behind_a_wall(on, true) else { return };
    // The camera first 9 km off, where the map round it holds neither the wall nor the ground, then back: the map
    // round the wall is made a strip a frame, the one from 9 km off shown until it is done.
    let made = (HEIGHT_STRIPS + MAP_STRIPS) as usize;
    let Some(seen) = ground_behind_a_wall_from(on, true, Some(9000.0), made + 2) else { return };
    let lit = |pixel: u32| pixel * 10 > open * 9;
    assert!(
        seen[..made - 1].iter().all(|&pixel| lit(pixel)),
        "the old map, without the wall, until the new is done: {seen:?} against {open} in the open"
    );
    let last = *seen.last().unwrap();
    assert!(last * 4 < open * 3, "then in the wall's shadow: {seen:?} against {open} in the open");
    assert!(last.abs_diff(shaded) * 50 <= shaded, "as dark as the map drawn whole: {last} against {shaded}");
}
