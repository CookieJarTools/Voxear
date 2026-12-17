//! Distortion on a real GPU, rendering offscreen: Distortions in the world,
//! particles that bend, and the screen-wide bends, each against a wall of
//! black and white stripes, where any bend shows. Each test skips itself
//! (with a note) on machines without a usable Vulkan device.
//!
//! `VOXEAR_TEST_OUTPUT=<folder>` keeps each picture as a PNG to look at.

use voxear_core::math::{Quat, Vec3};
use voxear_ecs::World;
use voxear_render::{
    AntiAliasing, AntiAliasingMode, Camera, ColourSplit, Distortion, DistortionFacing, DistortionPlayback,
    DistortionShape, GlitchShape, MaterialDesc, MeshRenderer, ParticleBlend, ParticleDistortion, ParticlePlayback,
    ParticleSystem, PostProcess, Primitive, Renderer, RendererSettings, ScreenDistortion, ScreenPulse, ScreenPulses,
    Sky,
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

fn keep_image(name: &str, pixels: &[u8]) {
    if let Ok(dir) = std::env::var("VOXEAR_TEST_OUTPUT") {
        let file = std::fs::File::create(std::path::Path::new(&dir).join(name)).unwrap();
        let mut encoder = png::Encoder::new(file, SIZE.0, SIZE.1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header().unwrap().write_image_data(pixels).unwrap();
    }
}

/// Fixed exposure and nothing over the picture that moves from frame to frame.
fn plain_post(distortion: ScreenDistortion) -> PostProcess {
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, sharpness: 0.0, ..AntiAliasing::default() };
    let mut post = PostProcess { anti_aliasing, distortion, ..PostProcess::neutral() };
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    post.reflections.enabled = false;
    post.fog.enabled = false;
    post
}

/// A camera at the origin looking at a wall of glowing upright stripes 20 m
/// off, a metre wide, with a black block 3 m in front of the camera on the
/// right half when `block` is set.
fn stripes(renderer: &mut Renderer, block: bool) -> World {
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::ZERO)));
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let glow = |renderer: &mut Renderer, light: f32| {
        let material =
            MaterialDesc { base_color: [0.0, 0.0, 0.0, 1.0], emissive: [light; 3], ..MaterialDesc::default() };
        renderer.add_material(&material).unwrap()
    };
    let (white, black) = (glow(renderer, 1.0), glow(renderer, 0.0));
    for stripe in -20..20 {
        let material = if stripe % 2 == 0 { white } else { black };
        let at = Vec3::new(stripe as f32 + 0.5, 0.0, 20.0);
        world.spawn((MeshRenderer::new(cube, material), Transform::new(at, Quat::IDENTITY, Vec3::new(1.0, 30.0, 1.0))));
    }
    if block {
        let at = Transform::new(Vec3::new(1.0, 0.0, 3.0), Quat::IDENTITY, Vec3::new(2.0, 4.0, 0.2));
        world.spawn((MeshRenderer::new(cube, black), at));
    }
    world.insert_resource(Sky { ambient: 0.0, ..Sky::default() });
    world.insert_resource(plain_post(ScreenDistortion::default()));
    world
}

fn render(renderer: &mut Renderer, world: &World, time: &mut f32) -> Vec<u8> {
    for _ in 0..4 {
        *time += FRAME;
        renderer.render(world, *time).expect("frame renders");
    }
    renderer.read_pixels().unwrap().2
}

fn at(pixels: &[u8], x: u32, y: u32) -> [i32; 3] {
    let i = ((y * SIZE.0 + x) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2]].map(i32::from)
}

/// How many pixels within the box from `from` to `to` differ by more than
/// 24 in any channel between two pictures.
fn changed(a: &[u8], b: &[u8], from: (u32, u32), to: (u32, u32)) -> usize {
    let all = (from.1..to.1).flat_map(|y| (from.0..to.0).map(move |x| (x, y)));
    all.filter(|&(x, y)| {
        let (p, q) = (at(a, x, y), at(b, x, y));
        (0..3).any(|c| (p[c] - q[c]).abs() > 24)
    })
    .count()
}

/// How many pixels in the box have one colour channel far from the others:
/// colours parted at the stripes' edges.
fn coloured(pixels: &[u8], from: (u32, u32), to: (u32, u32)) -> usize {
    let all = (from.1..to.1).flat_map(|y| (from.0..to.0).map(move |x| (x, y)));
    all.filter(|&(x, y)| {
        let [r, g, b] = at(pixels, x, y);
        (r - g).abs().max((g - b).abs()).max((r - b).abs()) > 40
    })
    .count()
}

const WHOLE: ((u32, u32), (u32, u32)) = ((0, 0), SIZE);
const MIDDLE: ((u32, u32), (u32, u32)) = ((240, 100), (400, 260));
const CORNER: ((u32, u32), (u32, u32)) = ((0, 0), (80, 60));

fn distortion(shape: DistortionShape, strength: f32) -> Distortion {
    Distortion { shape, radius: 2.0, strength, split: 1.0, ..Distortion::default() }
}

#[test]
fn a_distortion_bends_the_picture_behind_it_and_only_there() {
    let Some(mut renderer) = renderer() else { return };
    let mut time = 10.0;
    let mut world = stripes(&mut renderer, false);
    let plain = render(&mut renderer, &world, &mut time);
    keep_image("distortion plain.png", &plain);
    assert!(coloured(&plain, MIDDLE.0, MIDDLE.1) == 0, "the stripes are black and white");
    for shape in DistortionShape::ALL {
        let source = world.spawn((distortion(shape, 0.4), Transform::from_position(Vec3::new(0.0, 0.0, 10.0))));
        let bent = render(&mut renderer, &world, &mut time);
        keep_image(&format!("distortion {}.png", shape.name()), &bent);
        let (middle, corner) = (changed(&bent, &plain, MIDDLE.0, MIDDLE.1), changed(&bent, &plain, CORNER.0, CORNER.1));
        let parted = coloured(&bent, MIDDLE.0, MIDDLE.1);
        eprintln!(
            "{}: {middle} pixels bent in the middle, {corner} in a corner, {parted} with colours parted",
            shape.name()
        );
        // A haze is a faint shimmer; the rest bend much more.
        let least = if shape == DistortionShape::Haze { 600 } else { 2000 };
        assert!(middle > least, "a {} bends the middle: {middle}", shape.name());
        assert_eq!(corner, 0, "a {} leaves the corners alone", shape.name());
        assert!(parted > 50, "a {} parts colours: {parted}", shape.name());
        world.despawn(source);
    }
}

#[test]
fn what_stands_in_front_of_a_distortion_is_not_bent() {
    let Some(mut renderer) = renderer() else { return };
    let mut time = 10.0;
    let mut world = stripes(&mut renderer, true);
    let plain = render(&mut renderer, &world, &mut time);
    world.spawn((distortion(DistortionShape::Disk, 0.6), Transform::from_position(Vec3::new(0.0, 0.0, 10.0))));
    let bent = render(&mut renderer, &world, &mut time);
    keep_image("distortion behind a block.png", &bent);
    // The block stands right of the middle, from about x 320 to 460 in the picture.
    let (block, open) =
        (changed(&bent, &plain, (340, 140), (440, 220)), changed(&bent, &plain, (240, 140), (300, 220)));
    eprintln!("{block} pixels bent on the block, {open} beside it");
    assert!(block < 20, "the block in front is not bent: {block}");
    assert!(open > 300, "the stripes beside it are: {open}");
}

#[test]
fn a_flat_ring_grows_and_fades_as_it_plays_then_is_gone() {
    let Some(mut renderer) = renderer() else { return };
    let mut time = 10.0;
    let mut world = stripes(&mut renderer, false);
    let plain = render(&mut renderer, &world, &mut time);
    let ring = Distortion {
        shape: DistortionShape::Ring,
        facing: DistortionFacing::Flat,
        radius: 4.0,
        strength: 0.6,
        duration: 1.0,
        ..Distortion::default()
    };
    // Standing up, facing the camera, its plane across X and Z turned to X and Y.
    let upright = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    let entity = world.spawn((ring, Transform::new(Vec3::new(0.0, 0.0, 10.0), upright, Vec3::ONE)));
    let mut sizes = Vec::new();
    for share in [0.1, 0.5, 1.2] {
        world.insert(entity, DistortionPlayback { started: time + 4.0 * FRAME - share });
        let bent = render(&mut renderer, &world, &mut time);
        keep_image(&format!("distortion ring {share}.png"), &bent);
        sizes.push(changed(&bent, &plain, WHOLE.0, WHOLE.1));
    }
    eprintln!("pixels bent as the ring plays: {sizes:?}");
    assert!(sizes[0] > 100 && sizes[1] > sizes[0], "it grows: {sizes:?}");
    assert_eq!(sizes[2], 0, "and is gone once played");
}

#[test]
fn particles_with_the_distortion_blend_bend_and_draw_no_colour() {
    let Some(mut renderer) = renderer() else { return };
    let mut time = 10.0;
    let mut world = stripes(&mut renderer, false);
    let plain = render(&mut renderer, &world, &mut time);
    let system = ParticleSystem {
        rate: 40.0,
        lifetime: [2.0, 2.0],
        speed: [0.2, 0.4],
        size: [1.2, 1.6],
        gravity: 0.0,
        blend: ParticleBlend::Distortion,
        distortion: ParticleDistortion { shape: DistortionShape::Disk, strength: 0.5, split: 1.0, width: 0.3 },
        ..ParticleSystem::default()
    };
    let playback = ParticlePlayback { started: time - 2.0, stopped: None };
    world.spawn((system, playback, Transform::from_position(Vec3::new(0.0, 0.0, 8.0))));
    let bent = render(&mut renderer, &world, &mut time);
    keep_image("distortion particles.png", &bent);
    let middle = changed(&bent, &plain, MIDDLE.0, MIDDLE.1);
    // Bending moves stripes: about as much of the picture turns white as black.
    let lighter = |pixels: &[u8]| (0..SIZE.0).map(|x| at(pixels, x, SIZE.1 / 2)[1]).sum::<i32>();
    let (before, after) = (lighter(&plain), lighter(&bent));
    eprintln!("{middle} pixels bent; the middle row's light {after} against {before}");
    assert!(middle > 1000, "the particles bend the picture: {middle}");
    assert!((after - before).abs() < before / 10, "and add no light of their own: {after} against {before}");
}

#[test]
fn the_screen_wide_bends_each_change_the_picture() {
    let Some(mut renderer) = renderer() else { return };
    let mut time = 10.0;
    let mut world = stripes(&mut renderer, false);
    let plain = render(&mut renderer, &world, &mut time);
    let kinds = [
        ("lens", ScreenDistortion { lens: 0.4, ..ScreenDistortion::default() }),
        ("fringe", ScreenDistortion { fringe: 2.0, ..ScreenDistortion::default() }),
        ("spectrum", ScreenDistortion { fringe: 2.0, colours: ColourSplit::Spectrum, ..ScreenDistortion::default() }),
        ("glitch", ScreenDistortion { glitch: 1.0, ..ScreenDistortion::default() }),
        (
            "glitch blocks",
            ScreenDistortion { glitch: 1.0, glitch_shape: GlitchShape::Blocks, ..ScreenDistortion::default() },
        ),
        ("pulse", ScreenDistortion { pulse: 0.5, ..ScreenDistortion::default() }),
        ("blocks", ScreenDistortion { lens: 0.4, blocks: 24, ..ScreenDistortion::default() }),
        ("tint", ScreenDistortion { lens: 0.4, tint_amount: 1.0, ..ScreenDistortion::default() }),
    ];
    for (name, screen) in kinds {
        world.insert_resource(plain_post(screen));
        let bent = render(&mut renderer, &world, &mut time);
        keep_image(&format!("distortion screen {name}.png"), &bent);
        let all = changed(&bent, &plain, WHOLE.0, WHOLE.1);
        eprintln!("{name}: {all} pixels changed, {} with colours parted", coloured(&bent, WHOLE.0, WHOLE.1));
        assert!(all > 2000, "{name} changes the picture: {all}");
    }
    // A fringe parts colours along the stripes' edges; a lens alone, without colour split, does not.
    world.insert_resource(plain_post(ScreenDistortion { fringe: 2.0, ..ScreenDistortion::default() }));
    let fringe = coloured(&render(&mut renderer, &world, &mut time), WHOLE.0, WHOLE.1);
    world.insert_resource(plain_post(ScreenDistortion { lens: 0.4, split: 0.0, ..ScreenDistortion::default() }));
    let lens = coloured(&render(&mut renderer, &world, &mut time), WHOLE.0, WHOLE.1);
    assert!(fringe > 2000 && lens < 50, "a fringe parts colours ({fringe}), a lens without split does not ({lens})");
}

#[test]
fn a_screen_pulse_plays_and_is_gone() {
    let Some(mut renderer) = renderer() else { return };
    let mut time = 10.0;
    let mut world = stripes(&mut renderer, false);
    let plain = render(&mut renderer, &world, &mut time);
    for pulse in [ScreenPulse::Hit, ScreenPulse::Damage, ScreenPulse::Shockwave, ScreenPulse::Glitch] {
        let mut pulses = ScreenPulses::default();
        pulses.playing.push((pulse, time + 2.0 * FRAME, 1.0));
        world.insert_resource(pulses);
        let bent = render(&mut renderer, &world, &mut time);
        keep_image(&format!("distortion pulse {pulse:?}.png"), &bent);
        let during = changed(&bent, &plain, WHOLE.0, WHOLE.1);
        time += 2.0;
        let after = changed(&render(&mut renderer, &world, &mut time), &plain, WHOLE.0, WHOLE.1);
        eprintln!("{pulse:?}: {during} pixels changed while it plays, {after} after");
        assert!(during > 1000, "{pulse:?} changes the picture: {during}");
        assert_eq!(after, 0, "{pulse:?} is gone once played");
    }
}

/// The time the Distortion pass and the composite take on the GPU with a
/// shockwave in the world and a screen-wide lens and fringe, the least of
/// 60 frames, at 1280×720.
#[test]
fn what_distortion_costs() {
    let Ok(mut renderer) = Renderer::new_offscreen(1280, 720, &RendererSettings::default()) else { return };
    let mut world = stripes(&mut renderer, false);
    let mut time = 10.0;
    let mut least = |renderer: &mut Renderer, world: &World, time: &mut f32| {
        let mut least: Vec<(String, f32)> = Vec::new();
        for _ in 0..64 {
            *time += FRAME;
            renderer.render(world, *time).expect("frame renders");
            for (name, ms) in renderer.timings() {
                match least.iter_mut().find(|(n, _)| n == name) {
                    Some(entry) => entry.1 = entry.1.min(*ms),
                    None => least.push((name.clone(), *ms)),
                }
            }
        }
        let pass = |name: &str| least.iter().find(|(n, _)| n == name).map_or(0.0, |(_, ms)| *ms);
        (pass("Distortion"), pass("Composite"))
    };
    let (_, plain) = least(&mut renderer, &world, &mut time);
    for x in [-4.0, 0.0, 4.0] {
        world.spawn((distortion(DistortionShape::Ring, 0.4), Transform::from_position(Vec3::new(x, 0.0, 10.0))));
    }
    world.insert_resource(plain_post(ScreenDistortion { lens: 0.2, fringe: 1.0, ..ScreenDistortion::default() }));
    let (pass, composite) = least(&mut renderer, &world, &mut time);
    world.insert_resource(plain_post(ScreenDistortion {
        lens: 0.2,
        fringe: 1.0,
        colours: ColourSplit::Spectrum,
        ..ScreenDistortion::default()
    }));
    let (_, spectrum) = least(&mut renderer, &world, &mut time);
    eprintln!(
        "at 1280×720, least of 64 frames: Distortion pass {pass:.3} ms; composite {plain:.3} ms plain, {composite:.3} ms bent, {spectrum:.3} ms with a spectrum"
    );
    assert!(pass < 1.0 && composite < 1.0, "cheap: {pass} and {composite}");
}
