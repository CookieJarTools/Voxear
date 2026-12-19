//! The upscalers on a real GPU, rendering offscreen: AMD FSR 3.1 against
//! Voxear's own, from the scene drawn at a part of the picture's size. Each
//! test skips itself (with a note) on machines without a usable Vulkan
//! device, or, for FSR, without one that can run it.

use voxear_core::math::{Quat, Vec3};
use voxear_ecs::World;
use voxear_render::{
    AntiAliasing, AntiAliasingMode, Camera, Light, MaterialDesc, MeshRenderer, PostProcess, Primitive, Renderer,
    RendererSettings, UpscaleQuality, Upscaler,
};
use voxear_scene::Transform;

const FRAME: f32 = 1.0 / 60.0;
const SIZE: (u32, u32) = (640, 360);

fn renderer() -> Option<Renderer> {
    match Renderer::new_offscreen(SIZE.0, SIZE.1, &RendererSettings::default()) {
        Ok(renderer) => Some(renderer),
        Err(error) => {
            eprintln!("skipping: no usable GPU ({error:#})");
            None
        }
    }
}

/// Keeps a picture for looking at close up, where `VOXEAR_TEST_OUTPUT` names a folder.
fn keep(name: &str, pixels: &[u8]) {
    if let Ok(dir) = std::env::var("VOXEAR_TEST_OUTPUT") {
        let file = std::fs::File::create(std::path::Path::new(&dir).join(name)).unwrap();
        let mut encoder = png::Encoder::new(file, SIZE.0, SIZE.1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header().unwrap().write_image_data(pixels).unwrap();
    }
}

/// Three coloured cubes on a floor in the sun, after enough frames for the
/// upscaler to settle, and the frame after that.
fn cubes(renderer: &mut Renderer, upscaler: Upscaler, quality: UpscaleQuality) -> (Vec<u8>, Vec<u8>) {
    let anti_aliasing = AntiAliasing {
        mode: AntiAliasingMode::Taa,
        upscaler,
        quality: Some(quality),
        sharpness: 0.0,
        ..AntiAliasing::default()
    };
    let mut post = PostProcess { anti_aliasing, ..PostProcess::neutral() };
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    post.reflections.enabled = false;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 1.6, 0.0), Quat::from_rotation_x(0.3), Vec3::ONE)));
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let grey = renderer.add_material(&MaterialDesc::default()).unwrap();
    world.spawn((MeshRenderer::new(plane, grey), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(60.0))));
    for (x, colour) in [(-1.5, [0.9, 0.2, 0.2, 1.0]), (0.0, [0.2, 0.8, 0.3, 1.0]), (1.5, [0.2, 0.3, 0.9, 1.0])] {
        let material = renderer.add_material(&MaterialDesc { base_color: colour, ..MaterialDesc::default() }).unwrap();
        let place = Transform::new(Vec3::new(x, 0.5, 5.0), Quat::from_rotation_y(0.4), Vec3::ONE);
        world.spawn((MeshRenderer::new(cube, material), place));
    }
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -1.0, 0.5).normalize());
    world.spawn((Light::directional(Vec3::ONE, 2.5), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(post);
    let mut time = 0.0;
    for _ in 0..40 {
        time += FRAME;
        renderer.render(&world, time).expect("frame renders");
    }
    let settled = renderer.read_pixels().unwrap().2;
    renderer.render(&world, time + FRAME).expect("frame renders");
    (settled, renderer.read_pixels().unwrap().2)
}

/// The average difference per channel between two pictures.
fn apart(a: &[u8], b: &[u8]) -> f32 {
    let total: i64 = a.iter().zip(b).map(|(a, b)| (i64::from(*a) - i64::from(*b)).abs()).sum();
    total as f32 / a.len() as f32
}

#[test]
fn fsr_upscales_a_scene_drawn_at_half_size_close_to_the_full_one_and_holds_still() {
    let Some(mut renderer) = renderer() else { return };
    if !renderer.upscalers().iter().any(|(upscaler, why)| *upscaler == Upscaler::Fsr && why.is_none()) {
        return eprintln!("skipping: this GPU cannot run FSR");
    }
    let (full, _) = cubes(&mut renderer, Upscaler::Voxear, UpscaleQuality::Native);
    let (voxear, _) = cubes(&mut renderer, Upscaler::Voxear, UpscaleQuality::Performance);
    let (fsr, next) = cubes(&mut renderer, Upscaler::Fsr, UpscaleQuality::Performance);
    keep("upscale full size.png", &full);
    keep("upscale voxear half.png", &voxear);
    keep("upscale fsr half.png", &fsr);
    let (from_full, from_voxear, still) = (apart(&full, &fsr), apart(&voxear, &fsr), apart(&fsr, &next));
    eprintln!(
        "FSR from half size: {from_full:.2} from full size, {from_voxear:.2} from Voxear's, {still:.2} from the next frame"
    );
    assert!(apart(&full, &voxear) < 2.0, "Voxear's own, as its own test has it");
    assert!(from_full < 3.0, "FSR's picture is the scene's: {from_full} apart on average");
    assert!(still < 1.0, "and holds still from frame to frame: {still}");
}

#[test]
fn upscalers_say_whether_they_run_here() {
    let Some(renderer) = renderer() else { return };
    let upscalers = renderer.upscalers();
    assert_eq!(upscalers[0], (Upscaler::Voxear, None), "Voxear's own runs everywhere");
    let why = |wanted: Upscaler| upscalers.iter().find(|(upscaler, _)| *upscaler == wanted).unwrap().1.clone();
    assert!(why(Upscaler::Dlss).is_some_and(|why| why.contains("DLSS")), "{:?}", why(Upscaler::Dlss));
    assert!(why(Upscaler::Xess).is_some_and(|why| why.contains("XeSS")), "{:?}", why(Upscaler::Xess));
}

/// Sparks shooting up in front of a dark wall, after `frames` frames, the
/// scene drawn as `quality` says and upscaled by `upscaler`; or the wall
/// alone.
fn sparks(renderer: &mut Renderer, upscaler: Upscaler, quality: UpscaleQuality, sparks: bool) -> Vec<u8> {
    use voxear_render::{ParticleBlend, ParticlePlayback, ParticleSystem};
    let anti_aliasing = AntiAliasing {
        mode: AntiAliasingMode::Taa,
        upscaler,
        quality: Some(quality),
        sharpness: 0.0,
        ..AntiAliasing::default()
    };
    let mut post = PostProcess { anti_aliasing, ..PostProcess::neutral() };
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    post.reflections.enabled = false;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -6.0))));
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let grey =
        renderer.add_material(&MaterialDesc { base_color: [0.3, 0.3, 0.3, 1.0], ..MaterialDesc::default() }).unwrap();
    world.spawn((
        MeshRenderer::new(cube, grey),
        Transform::new(Vec3::new(0.0, 2.0, 3.0), Quat::IDENTITY, Vec3::new(12.0, 6.0, 0.2)),
    ));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.6, 1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 1.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    let mut time = 10.0;
    if sparks {
        let system = ParticleSystem {
            rate: 200.0,
            lifetime: [1.0, 1.5],
            speed: [3.0, 4.0],
            size: [0.08, 0.12],
            angle: 25.0,
            gravity: 1.0,
            color: [1.0, 0.6, 0.2, 1.0],
            color_end: [1.0, 0.3, 0.1, 1.0],
            intensity: 4.0,
            blend: ParticleBlend::Additive,
            lit: false,
            ..ParticleSystem::default()
        };
        world.spawn((
            system,
            ParticlePlayback { started: time - 2.0, stopped: None },
            Transform::from_position(Vec3::ZERO),
        ));
    }
    world.insert_resource(post);
    for _ in 0..12 {
        time += FRAME;
        renderer.render(&world, time).expect("frame renders");
    }
    renderer.read_pixels().unwrap().2
}

/// How many pixels are much redder than in `before`.
fn redder(pixels: &[u8], before: &[u8]) -> usize {
    pixels
        .chunks_exact(4)
        .zip(before.chunks_exact(4))
        .filter(|(now, was)| i32::from(now[0]) > i32::from(was[0]) + 40)
        .count()
}

#[test]
fn fsr_keeps_moving_sparks_where_they_are_rather_than_smearing_them() {
    let Some(mut renderer) = renderer() else { return };
    if !renderer.upscalers().iter().any(|(upscaler, why)| *upscaler == Upscaler::Fsr && why.is_none()) {
        return eprintln!("skipping: this GPU cannot run FSR");
    }
    let wall = sparks(&mut renderer, Upscaler::Voxear, UpscaleQuality::Native, false);
    let native = sparks(&mut renderer, Upscaler::Voxear, UpscaleQuality::Native, true);
    let voxear = sparks(&mut renderer, Upscaler::Voxear, UpscaleQuality::Performance, true);
    let fsr = sparks(&mut renderer, Upscaler::Fsr, UpscaleQuality::Performance, true);
    keep("sparks native.png", &native);
    keep("sparks voxear half.png", &voxear);
    keep("sparks fsr half.png", &fsr);
    let (native, voxear, fsr) = (redder(&native, &wall), redder(&voxear, &wall), redder(&fsr, &wall));
    eprintln!("sparks over the wall: {native} pixels at full size, {voxear} Voxear's from half, {fsr} FSR's from half");
    assert!(native > 300, "sparks show: {native}");
    let ratio = fsr as f32 / native as f32;
    assert!(
        (0.4..2.0).contains(&ratio),
        "FSR shows the sparks as they are, neither lost nor smeared: {fsr} against {native}"
    );
}

/// A wall of small cubes, dark and light by turns, before the camera, and a
/// bright cube rising slowly before it, as a damage number does, from below
/// the middle of the view, `frames` frames after it set off; or the wall
/// alone. Drawn as `quality` says, with Voxear's TAA.
fn rising(renderer: &mut Renderer, quality: UpscaleQuality, frames: u32, riser: bool) -> Vec<u8> {
    let anti_aliasing =
        AntiAliasing { mode: AntiAliasingMode::Taa, quality: Some(quality), sharpness: 0.0, ..AntiAliasing::default() };
    let mut post = PostProcess { anti_aliasing, ..PostProcess::neutral() };
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    post.reflections.enabled = false;
    post.bloom.enabled = false;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 1.0, 0.0), Quat::IDENTITY, Vec3::ONE)));
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let dark = renderer.add_material(&MaterialDesc { base_color: [0.05, 0.04, 0.03, 1.0], ..MaterialDesc::default() });
    let light = renderer.add_material(&MaterialDesc { base_color: [0.8, 0.7, 0.55, 1.0], ..MaterialDesc::default() });
    let (dark, light) = (dark.unwrap(), light.unwrap());
    for row in 0..28 {
        for column in 0..48 {
            let place = Vec3::new(-3.0 + column as f32 * 0.125, -0.75 + row as f32 * 0.125, 8.0);
            let material = if (row + column) % 2 == 0 { dark } else { light };
            world.spawn((MeshRenderer::new(cube, material), Transform::new(place, Quat::IDENTITY, Vec3::splat(0.125))));
        }
    }
    let bright = MaterialDesc { base_color: [1.0; 4], emissive: [4.0; 3], ..MaterialDesc::default() };
    let bright = renderer.add_material(&bright).unwrap();
    let from = Vec3::new(0.0, 0.4, 6.0);
    let mover = riser.then(|| {
        world.spawn((MeshRenderer::new(cube, bright), Transform::new(from, Quat::IDENTITY, Vec3::splat(0.3))))
    });
    // A sun without shadows, so the cube leaves none of its own behind.
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.6, 1.0).normalize());
    let light = Light { shadows: false, ..Light::directional(Vec3::ONE, 2.5) };
    world.spawn((light, Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(post);
    let mut time = 0.0;
    // The wall settles first, then the cube rises a centimetre a frame.
    for frame in 0..60 + frames {
        if let Some(mover) = mover {
            let risen = frame.saturating_sub(60) as f32 * 0.01;
            world.get_mut::<Transform>(mover).unwrap().position = from + Vec3::Y * risen;
        }
        time += FRAME;
        renderer.render(&world, time).expect("frame renders");
    }
    renderer.read_pixels().unwrap().2
}

/// The average difference per channel between two pictures within `area`,
/// its left, top, right and bottom pixels.
fn apart_in(a: &[u8], b: &[u8], [left, top, right, bottom]: [usize; 4]) -> f32 {
    let mut total = 0i64;
    for y in top..bottom {
        let row = (y * SIZE.0 as usize + left) * 4..(y * SIZE.0 as usize + right) * 4;
        total += a[row.clone()].iter().zip(&b[row]).map(|(a, b)| (i64::from(*a) - i64::from(*b)).abs()).sum::<i64>();
    }
    total as f32 / ((right - left) * (bottom - top) * 4) as f32
}

#[test]
fn taa_leaves_no_ghost_where_something_moving_on_its_own_has_moved_off() {
    let Some(mut renderer) = renderer() else { return };
    for (quality, name) in [(UpscaleQuality::Native, "full size"), (UpscaleQuality::Balanced, "three fifths")] {
        let wall = rising(&mut renderer, quality, 45, false);
        let start = rising(&mut renderer, quality, 1, true);
        let risen = rising(&mut renderer, quality, 45, true);
        keep(&format!("taa rising {name} start.png"), &start);
        keep(&format!("taa rising {name} risen.png"), &risen);
        // Where the cube stood as it set off: where the first frame is brighter than the wall alone.
        let (width, height) = (SIZE.0 as usize, SIZE.1 as usize);
        let differs = |x: usize, y: usize| {
            (0..3).all(|c| i32::from(start[(y * width + x) * 4 + c]) > i32::from(wall[(y * width + x) * 4 + c]) + 60)
        };
        let marked: Vec<(usize, usize)> =
            (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).filter(|&(x, y)| differs(x, y)).collect();
        assert!(!marked.is_empty(), "the cube shows as it sets off ({name})");
        let left = marked.iter().map(|at| at.0).min().unwrap();
        let right = marked.iter().map(|at| at.0).max().unwrap() + 1;
        let top = marked.iter().map(|at| at.1).min().unwrap();
        let bottom = marked.iter().map(|at| at.1).max().unwrap() + 1;
        let (left_behind, elsewhere) =
            (apart_in(&risen, &wall, [left, top, right, bottom]), apart_in(&risen, &wall, [0, 0, width / 4, height]));
        eprintln!("{name}: where it set off {left_behind:.2} from the wall alone, elsewhere {elsewhere:.2}");
        assert!(left_behind < elsewhere + 3.0, "{name}: no ghost where it set off: {left_behind} against {elsewhere}");
    }
}

/// How sharp a picture is within `area`: the average difference between
/// each pixel and the ones right of and below it, per channel.
fn sharpness(pixels: &[u8], [left, top, right, bottom]: [usize; 4]) -> f32 {
    let width = SIZE.0 as usize;
    let at = |x: usize, y: usize, c: usize| f32::from(pixels[(y * width + x) * 4 + c]);
    let mut total = 0.0;
    for y in top..bottom {
        for x in left..right {
            for c in 0..3 {
                total += (at(x, y, c) - at(x + 1, y, c)).abs() + (at(x, y, c) - at(x, y + 1, c)).abs();
            }
        }
    }
    total / ((right - left) * (bottom - top) * 3) as f32
}

#[test]
fn voxears_own_upscale_from_three_fifths_keeps_fine_detail_nearly_as_sharp_as_full_size() {
    let Some(mut renderer) = renderer() else { return };
    let full = rising(&mut renderer, UpscaleQuality::Native, 30, false);
    let balanced = rising(&mut renderer, UpscaleQuality::Balanced, 30, false);
    keep("upscale voxear wall full size.png", &full);
    keep("upscale voxear wall three fifths.png", &balanced);
    // The wall's middle: squares five pixels across, under three as drawn at three fifths.
    let wall = [240, 130, 400, 230];
    let (full_sharp, sharp) = (sharpness(&full, wall), sharpness(&balanced, wall));
    let from_full = apart_in(&full, &balanced, wall);
    eprintln!("sharpness: {sharp:.2} at three fifths, {full_sharp:.2} full size; {from_full:.2} apart");
    assert!(sharp > 0.92 * full_sharp, "fine detail stays sharp: {sharp} against {full_sharp} at full size");
    assert!(from_full < 6.5, "and it is the wall's: {from_full} apart on average");
}
