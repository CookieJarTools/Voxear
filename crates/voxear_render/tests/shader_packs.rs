//! Shader packs' passes drawn on a real GPU, offscreen: a pass at each of
//! the five points of the frame, a pack's own targets, kept from frame to
//! frame or not, the normals and last frame's colour a pass reads, what a
//! program that does not compile says, and the built-in Evening pack over
//! a world of blocks. Each test skips itself (with a note) on machines
//! without a usable Vulkan device.

use std::sync::Arc;

use voxear_core::math::{Quat, Vec3};
use voxear_ecs::World;
use voxear_render::{
    AntiAliasing, AntiAliasingMode, Camera, Light, MaterialDesc, MeshRenderer, PostProcess, Primitive, Renderer,
    RendererSettings, Sky,
    shader_packs::{self, CompiledPack, PackFiles, PackManifest, WornShaderPack},
};
use voxear_scene::Transform;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;

fn renderer() -> Option<Renderer> {
    match Renderer::new_offscreen(WIDTH, HEIGHT, &RendererSettings::default()) {
        Ok(renderer) => Some(renderer),
        Err(error) => {
            eprintln!("skipping: no usable GPU ({error:#})");
            None
        }
    }
}

fn keep_image(name: &str, pixels: &[u8], (width, height): (u32, u32)) {
    if let Ok(dir) = std::env::var("VOXEAR_TEST_OUTPUT") {
        let file = std::fs::File::create(std::path::Path::new(&dir).join(name)).unwrap();
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header().unwrap().write_image_data(pixels).unwrap();
    }
}

fn rgb_at(pixels: &[u8], x: u32, y: u32) -> [i32; 3] {
    let i = ((y * WIDTH + x) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2]].map(i32::from)
}

/// The middle of the picture, where the cube is, and a corner, where the sky is.
const CUBE: (u32, u32) = (WIDTH / 2, HEIGHT / 2);
const SKY: (u32, u32) = (12, 12);

/// A pack of `programs` and its `manifest`, in a folder of its own, compiled.
fn pack(manifest: &str, programs: &[(&str, &str)]) -> anyhow::Result<CompiledPack> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("pack.toml"), manifest).unwrap();
    for (name, text) in programs {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    let parsed = PackManifest::parse(manifest)?;
    shader_packs::compile(&parsed, &PackFiles::Folder(dir.path().to_path_buf()))
}

/// One pass at `at` of `program`, reading `reads`.
fn one_pass(at: &str, reads: &str, program: &str) -> CompiledPack {
    let manifest = format!("[[pass]]\nname = \"Test\"\nprogram = \"test.slang\"\nat = \"{at}\"\nreads = [{reads}]\n");
    pack(&manifest, &[("test.slang", program)]).unwrap_or_else(|error| panic!("{error:#}"))
}

/// A white cube in front of the camera under a sun and a gradient sky,
/// with fixed exposure, no TAA unless `taa`, and nothing that reads the
/// screen.
fn cube_world(renderer: &mut Renderer, taa: bool, fog: bool) -> World {
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::ZERO)));
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let white = renderer.add_material(&MaterialDesc { base_color: [0.8, 0.8, 0.8, 1.0], ..MaterialDesc::default() });
    world.spawn((
        MeshRenderer::new(cube, white.unwrap()),
        Transform::new(Vec3::new(0.0, 0.0, 12.0), Quat::IDENTITY, Vec3::splat(5.0)),
    ));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.8, 0.5).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    let mode = if taa { AntiAliasingMode::Taa } else { AntiAliasingMode::Off };
    let anti_aliasing = AntiAliasing { mode, sharpness: 0.0, ..AntiAliasing::default() };
    let mut post = PostProcess { anti_aliasing, ..PostProcess::neutral() };
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    post.reflections.enabled = false;
    post.fog.enabled = fog;
    post.fog.volumetric = false;
    post.fog.density = 0.08;
    post.fog.height_falloff = 0.0001;
    world.insert_resource(post);
    world
}

fn render(renderer: &mut Renderer, world: &World, frames: u32) -> Vec<u8> {
    let mut time = 0.0;
    for _ in 0..frames {
        time += 1.0 / 60.0;
        renderer.render(world, time).expect("frame renders");
    }
    renderer.read_pixels().expect("pixels").2
}

fn wear(world: &mut World, pack: CompiledPack) -> u64 {
    let generation = pack.generation;
    world.insert_resource(WornShaderPack::new(Arc::new(pack)));
    generation
}

/// Paints what is drawn red and leaves the sky as it is.
const RED: &str = "float4 run(PassInput input)\n{\n    return isSky(input.uv) ? sceneColor(input.uv) : float4(1.5, 0.0, 0.0, 1.0);\n}\n";

#[test]
fn a_pass_after_lighting_is_fogged_and_one_after_fog_is_not() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = cube_world(&mut renderer, false, true);
    let plain = render(&mut renderer, &world, 3);
    let drawn = wear(&mut world, one_pass("after_lighting", "\"color\", \"depth\"", RED));
    let lit = render(&mut renderer, &world, 3);
    assert_eq!(renderer.shader_pack_drawn(), Some(drawn), "its pipelines made");
    wear(&mut world, one_pass("after_fog", "\"color\", \"depth\"", RED));
    let fogged = render(&mut renderer, &world, 3);
    keep_image("pack after lighting.png", &lit, (WIDTH, HEIGHT));
    keep_image("pack after fog.png", &fogged, (WIDTH, HEIGHT));
    let ([r, g, b], [fr, fg, fb]) = (rgb_at(&lit, CUBE.0, CUBE.1), rgb_at(&fogged, CUBE.0, CUBE.1));
    eprintln!("after lighting {r} {g} {b}; after fog {fr} {fg} {fb}");
    assert!(fr > fg + 120 && fr > fb + 120, "red with nothing over it after the fog: {fr} {fg} {fb}");
    assert!(r > g + 25 && r > b + 25, "the cube red under the fog: {r} {g} {b}");
    assert!(g > fg + 20 && b > fb + 20, "with the fog's colour over it: {r} {g} {b}");
    // The sky is left as it was, at both points.
    let sky = rgb_at(&plain, SKY.0, SKY.1);
    for picture in [&lit, &fogged] {
        let seen = rgb_at(picture, SKY.0, SKY.1);
        assert!((0..3).all(|c| (seen[c] - sky[c]).abs() <= 2), "the sky: {seen:?} against {sky:?}");
    }
}

#[test]
fn a_pass_after_taa_works_at_the_size_the_picture_is_shown() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = cube_world(&mut renderer, true, false);
    // The scene drawn at half the size, for TAA to upscale.
    if let Some(post) = world.resource_mut::<PostProcess>() {
        post.anti_aliasing.render_scale = 0.5;
    }
    // A checkerboard a pixel a square, which a pass before the upscale could not draw.
    let checks = "float4 run(PassInput input)\n{\n    int2 at = int2(input.pixel);\n    \
                  return ((at.x + at.y) & 1) != 0 ? float4(4.0, 4.0, 4.0, 1.0) : float4(0.0, 0.0, 0.0, 1.0);\n}\n";
    wear(&mut world, one_pass("after_taa", "", checks));
    let pixels = render(&mut renderer, &world, 3);
    keep_image("pack after taa.png", &pixels, (WIDTH, HEIGHT));
    let mut alternating = 0;
    for x in 40..80 {
        let (a, b) = (rgb_at(&pixels, x, 60)[0], rgb_at(&pixels, x + 1, 60)[0]);
        alternating += u32::from((a - b).abs() > 120);
    }
    assert!(alternating >= 38, "pixel by pixel at the shown size: {alternating} of 40");
}

#[test]
fn a_final_pass_works_on_the_finished_picture_as_shown() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = cube_world(&mut renderer, false, false);
    let plain = render(&mut renderer, &world, 3);
    let invert = "float4 run(PassInput input)\n{\n    return float4(1.0 - sceneColor(input.uv).rgb, 1.0);\n}\n";
    wear(&mut world, one_pass("final", "\"color\"", invert));
    let inverted = render(&mut renderer, &world, 3);
    keep_image("pack final.png", &inverted, (WIDTH, HEIGHT));
    // In linear colours: one minus the other, as sRGB codes.
    let linear = |code: i32| {
        let c = code as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    for (x, y) in [CUBE, SKY, (WIDTH - 20, HEIGHT - 20)] {
        let (before, after) = (rgb_at(&plain, x, y), rgb_at(&inverted, x, y));
        for c in 0..3 {
            let sum = linear(before[c]) + linear(after[c]);
            assert!((sum - 1.0).abs() < 0.03, "at {x}, {y}: {before:?} and {after:?} add up to {sum}");
        }
    }
}

#[test]
fn a_pass_at_the_tonemap_draws_the_picture_in_the_composites_place() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = cube_world(&mut renderer, false, false);
    let plain = render(&mut renderer, &world, 3);
    // The engine's own curve, as the composite has it with nothing else on, draws the same picture.
    let same = "float4 run(PassInput input)\n{\n    float3 light = sceneColor(input.uv).rgb * frame()->exposure;\n    \
                return float4(tonemapSoft(light), 1.0);\n}\n";
    wear(&mut world, one_pass("tonemap", "\"color\"", same));
    let copied = render(&mut renderer, &world, 3);
    for (x, y) in [CUBE, SKY, (WIDTH - 20, HEIGHT - 20)] {
        let (before, after) = (rgb_at(&plain, x, y), rgb_at(&copied, x, y));
        for c in 0..3 {
            assert!((before[c] - after[c]).abs() <= 2, "at {x}, {y}: {before:?} became {after:?}");
        }
    }
    // A curve of its own, with the glow round what is bright read apart.
    let mut post = world.resource::<PostProcess>().unwrap().clone();
    post.bloom.enabled = true;
    world.insert_resource(post);
    let own = "float4 run(PassInput input)\n{\n    float3 light = sceneColor(input.uv).rgb * frame()->exposure;\n    \
               return float4(tonemapFilmic(light).bgr + sceneBloom(input.uv) * 0.0, 1.0);\n}\n";
    wear(&mut world, one_pass("tonemap", "\"color\", \"bloom\"", own));
    let swapped = render(&mut renderer, &world, 3);
    keep_image("pack tonemap.png", &swapped, (WIDTH, HEIGHT));
    let (before, after) = (rgb_at(&plain, SKY.0, SKY.1), rgb_at(&swapped, SKY.0, SKY.1));
    assert!(before[2] > before[0] + 20, "the sky is blue: {before:?}");
    assert!(after[0] > after[2] + 20, "the pack's curve swaps blue for red: {after:?}");
    // The glow read on its own and shown as the engine would is the picture blurred: as bright where it is smooth.
    let glow = "float4 run(PassInput input)\n{\n    \
                return float4(tonemapSoft(sceneBloom(input.uv) * frame()->exposure), 1.0);\n}\n";
    wear(&mut world, one_pass("tonemap", "\"bloom\"", glow));
    let glowing = render(&mut renderer, &world, 3);
    keep_image("pack tonemap bloom.png", &glowing, (WIDTH, HEIGHT));
    for (x, y) in [(WIDTH / 2, 20), (WIDTH - 20, HEIGHT - 20)] {
        let (before, after) = (rgb_at(&plain, x, y), rgb_at(&glowing, x, y));
        for c in 0..3 {
            assert!((before[c] - after[c]).abs() <= 25, "at {x}, {y}: the glow {after:?} against {before:?}");
        }
    }
    // A pack that reads the glow before the tonemap is told where it can.
    let manifest = "[[pass]]\nname = \"Early\"\nprogram = \"test.slang\"\nat = \"after_taa\"\nreads = [\"bloom\"]\n";
    let error = PackManifest::parse(manifest).expect_err("bloom before the tonemap");
    assert!(format!("{error:#}").contains("tonemap"), "{error:#}");
}

#[test]
fn a_sky_program_draws_the_sky_behind_everything_and_is_given_the_engines_by_its_parts() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = cube_world(&mut renderer, false, false);
    let plain = render(&mut renderer, &world, 3);
    // Red above the horizon, the engine's sky below it.
    let red = "float3 run(SkySurface surface, SkyLighting light)\n{\n    \
               return surface.direction.y > 0.0 ? float3(0.5 / frame()->exposure, 0.0, 0.0) : light.engine;\n}\n";
    wear(&mut world, surfaces("sky = \"sky.slang\"", &[("sky.slang", red)]));
    let reddened = render(&mut renderer, &world, 3);
    keep_image("pack sky.png", &reddened, (WIDTH, HEIGHT));
    let above = rgb_at(&reddened, SKY.0, SKY.1);
    assert!(above[0] > above[2] + 60 && above[0] > above[1] + 60, "above the horizon the sky is red: {above:?}");
    for (x, y) in [CUBE, (12, HEIGHT - 12)] {
        let (before, after) = (rgb_at(&plain, x, y), rgb_at(&reddened, x, y));
        for c in 0..3 {
            assert!((before[c] - after[c]).abs() <= 2, "at {x}, {y}: {before:?} became {after:?}");
        }
    }
    // Its parts laid as the engine lays them come to the engine's sky: the difference, made large, adds nothing to a
    // picture of where each pixel is.
    let program = |difference: &str| {
        format!(
            "float3 run(SkySurface surface, SkyLighting light)\n{{\n    \
             float3 laid = skyLayered(light.sky + light.disc + light.stars, light.clouds, light.weather, \
             surface.underClouds);\n    \
             return {difference} + float3(0.0, surface.uv.y * 0.5 / frame()->exposure, 0.0);\n}}\n"
        )
    };
    let with = program("abs(laid - light.engine) * 1000.0");
    wear(&mut world, surfaces("sky = \"sky.slang\"", &[("sky.slang", &with)]));
    let difference = render(&mut renderer, &world, 3);
    let without = program("float3(0.0)");
    wear(&mut world, surfaces("sky = \"sky.slang\"", &[("sky.slang", &without)]));
    let places = render(&mut renderer, &world, 3);
    for (x, y) in [SKY, (SKY.0, HEIGHT - 12), (WIDTH - 12, HEIGHT / 3)] {
        let (exact, laid) = (rgb_at(&places, x, y), rgb_at(&difference, x, y));
        assert!(exact.iter().zip(laid).all(|(a, b)| (a - b).abs() <= 1), "at {x}, {y}: {laid:?} against {exact:?}");
    }
    let (top, bottom) = (rgb_at(&places, SKY.0, SKY.1), rgb_at(&places, SKY.0, HEIGHT - 12));
    assert!(bottom[1] > top[1] + 60, "uv goes from 0 at the top to 1 at the bottom: {top:?}, {bottom:?}");
}

#[test]
fn a_target_written_at_half_size_is_read_by_a_later_pass() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = cube_world(&mut renderer, false, false);
    let manifest = r#"
[[pass]]
name = "Mask"
program = "mask.slang"
at = "after_lighting"
reads = ["depth"]
writes = { target = "mask", format = "r16f", scale = 0.5 }

[[pass]]
name = "Show"
program = "show.slang"
at = "final"
reads = ["mask"]
"#;
    let mask = "float4 run(PassInput input)\n{\n    return float4(isSky(input.uv) ? 1.0 : 0.0, 0.0, 0.0, 1.0);\n}\n";
    let show = "float4 run(PassInput input)\n{\n    return float4(mask.sample(input.uv).rrr, 1.0);\n}\n";
    let compiled = pack(manifest, &[("mask.slang", mask), ("show.slang", show)]).unwrap();
    wear(&mut world, compiled);
    let pixels = render(&mut renderer, &world, 3);
    keep_image("pack target.png", &pixels, (WIDTH, HEIGHT));
    assert_eq!(rgb_at(&pixels, CUBE.0, CUBE.1), [0, 0, 0], "the cube is no sky");
    assert!(rgb_at(&pixels, SKY.0, SKY.1).iter().all(|&c| c > 250), "the sky");
}

#[test]
fn a_kept_target_carries_over_from_frame_to_frame() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = cube_world(&mut renderer, false, false);
    let manifest = r#"
[[pass]]
name = "Count"
program = "count.slang"
at = "final"
reads = ["count"]
writes = { target = "count", format = "r16f", kept = true }

[[pass]]
name = "Show"
program = "show.slang"
at = "final"
reads = ["count"]
"#;
    let count = "float4 run(PassInput input)\n{\n    return float4(min(count.last(input.uv).r + 0.1, 1.0), 0.0, 0.0, 1.0);\n}\n";
    let show = "float4 run(PassInput input)\n{\n    return float4(count.sample(input.uv).rrr, 1.0);\n}\n";
    wear(&mut world, pack(manifest, &[("count.slang", count), ("show.slang", show)]).unwrap());
    let first = rgb_at(&render(&mut renderer, &world, 1), CUBE.0, CUBE.1)[0];
    let fourth = rgb_at(&render(&mut renderer, &world, 3), CUBE.0, CUBE.1)[0];
    eprintln!("after one frame {first}, after four {fourth}");
    // 0.1 and 0.4, as sRGB codes.
    assert!((first - 89).abs() <= 3, "a tenth after the first frame: {first}");
    assert!((fourth - 170).abs() <= 3, "four tenths after the fourth: {fourth}");
}

#[test]
fn a_pass_that_reads_normals_has_the_depth_passes_write_them() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = cube_world(&mut renderer, false, false);
    let normals = "float4 run(PassInput input)\n{\n    return float4(sceneNormal(input.uv) * 0.5 + 0.5, 1.0);\n}\n";
    wear(&mut world, one_pass("final", "\"normals\"", normals));
    let pixels = render(&mut renderer, &world, 3);
    keep_image("pack normals.png", &pixels, (WIDTH, HEIGHT));
    // The cube's face turned to the camera faces back along -z.
    let [r, g, b] = rgb_at(&pixels, CUBE.0, CUBE.1);
    assert!((r - 188).abs() < 6 && (g - 188).abs() < 6 && b < 6, "facing the camera: {r} {g} {b}");
}

#[test]
fn a_pass_reads_last_frames_colour_once_there_is_one() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = cube_world(&mut renderer, false, false);
    let last = "float4 run(PassInput input)\n{\n    return luminance(lastColor(input.uv).rgb) > 0.0 ? 1.0 : float4(0.0, 0.0, 0.0, 1.0);\n}\n";
    wear(&mut world, one_pass("final", "\"history\"", last));
    let first = rgb_at(&render(&mut renderer, &world, 1), CUBE.0, CUBE.1);
    let second = rgb_at(&render(&mut renderer, &world, 1), CUBE.0, CUBE.1);
    assert_eq!(first, [0, 0, 0], "no last frame for the first");
    assert_eq!(second, [255, 255, 255], "the first frame's for the second");
}

#[test]
fn a_pack_taken_off_leaves_the_frame_as_it_was() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = cube_world(&mut renderer, false, false);
    let plain = render(&mut renderer, &world, 3);
    wear(&mut world, one_pass("after_fog", "\"color\", \"depth\"", RED));
    let red = render(&mut renderer, &world, 3);
    assert_ne!(plain, red);
    world.remove_resource::<WornShaderPack>();
    let again = render(&mut renderer, &world, 3);
    assert_eq!(renderer.shader_pack_drawn(), None, "its pipelines let go");
    // As it was but for the dither, which moves from frame to frame.
    let most = plain.iter().zip(&again).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
    assert!(most <= 2, "the frame as it was: {most} apart at most");
}

#[test]
fn a_pack_compiled_again_is_drawn_as_it_now_is_and_one_that_fails_says_where() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = cube_world(&mut renderer, false, false);
    let dir = tempfile::tempdir().unwrap();
    let manifest = "[[pass]]\nname = \"Tint\"\nprogram = \"tint.slang\"\nat = \"final\"\nreads = [\"color\"]\n";
    std::fs::write(dir.path().join("pack.toml"), manifest).unwrap();
    let parsed = PackManifest::parse(manifest).unwrap();
    let files = PackFiles::Folder(dir.path().to_path_buf());
    let tint = |color: &str| format!("float4 run(PassInput input)\n{{\n    return float4({color}, 1.0);\n}}\n");
    std::fs::write(dir.path().join("tint.slang"), tint("1.0, 0.0, 0.0")).unwrap();
    let started = std::time::Instant::now();
    let red = shader_packs::compile(&parsed, &files).unwrap();
    eprintln!("compiled in {:.2} s", started.elapsed().as_secs_f32());
    let red_generation = wear(&mut world, red);
    assert_eq!(rgb_at(&render(&mut renderer, &world, 2), CUBE.0, CUBE.1), [255, 0, 0]);
    // Saved again: compiled again and drawn from the next frame.
    std::fs::write(dir.path().join("tint.slang"), tint("0.0, 0.0, 1.0")).unwrap();
    let blue = wear(&mut world, shader_packs::compile(&parsed, &files).unwrap());
    assert_ne!(blue, red_generation);
    assert_eq!(rgb_at(&render(&mut renderer, &world, 2), CUBE.0, CUBE.1), [0, 0, 255]);
    assert_eq!(renderer.shader_pack_drawn(), Some(blue));
    // The same again compiles nothing.
    let started = std::time::Instant::now();
    shader_packs::compile(&parsed, &files).unwrap();
    assert!(started.elapsed().as_secs_f32() < 0.2, "from what was compiled before");
    // A mistake: Slang's message names the file and its line, and the pack worn stays as it was.
    std::fs::write(dir.path().join("tint.slang"), "float4 run(PassInput input)\n{\n    return nothing;\n}\n").unwrap();
    let error = format!("{:#}", shader_packs::compile(&parsed, &files).unwrap_err());
    assert!(error.contains("the pass `Tint`") && error.contains("tint.slang:3"), "{error}");
    assert_eq!(rgb_at(&render(&mut renderer, &world, 1), CUBE.0, CUBE.1), [0, 0, 255]);
    // A program that reads what its pass does not list is told so.
    std::fs::write(dir.path().join("tint.slang"), tint("sceneNormal(input.uv)")).unwrap();
    let error = format!("{:#}", shader_packs::compile(&parsed, &files).unwrap_err());
    assert!(error.contains("lists `normals` in its `reads`"), "{error}");
}

/// A field of blocks with a row of trees across it, their crowns full of
/// gaps, seen from the grass towards a low sun behind them.
fn trees_at_evening(renderer: &mut Renderer) -> World {
    // From the grass, looking along +z a little up at the crowns, the sun low behind them.
    let eye = Transform::new(Vec3::new(32.0, 6.0, 18.0), Quat::from_rotation_x(-0.22), Vec3::ONE);
    blocks_at_evening(renderer, eye, Vec3::new(0.0, 0.32, 1.0), false, trees)
}

/// A row of trees, their crowns with gaps the sun comes through.
fn trees(blocks: &mut voxear_terrain::blocks::BlockMap, log: u16, leaves: u16) {
    for trunk in (14..52).step_by(7) {
        for y in 4..11 {
            blocks.set([trunk, y, 40], log);
        }
        for y in 9..15i32 {
            for z in 37..44i32 {
                for x in trunk as i32 - 3..trunk as i32 + 4 {
                    // Leaves with gaps, a pattern of holes the sun comes through.
                    let hash =
                        (x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663) ^ z.wrapping_mul(83_492_791)) as u32;
                    if hash % 5 > 1 {
                        blocks.set([x, y, z], leaves);
                    }
                }
            }
        }
    }
}

/// Ground of blocks 64 across with what `build` puts on it, given the numbers of a log and of leaves, seen from `eye`
/// with the sun the way `towards_sun` says; lit by block light, with its light kept round the camera, where `kept`.
fn blocks_at_evening(
    renderer: &mut Renderer,
    eye: Transform,
    towards_sun: Vec3,
    kept: bool,
    build: impl FnOnce(&mut voxear_terrain::blocks::BlockMap, u16, u16),
) -> World {
    use voxear_render::{BlockLook, SurfaceLook};
    use voxear_terrain::blocks::{
        BlockWorld,
        file::{BlockFile, BlockKind},
    };
    let mut file = BlockFile::default();
    file.ground.size = [64, 64];
    file.ground.height = 4;
    let first = file.blocks.len() as u16 + 1;
    file.blocks.push(BlockKind::colored("Log", [0.36, 0.26, 0.17]));
    // Leaves that shade the sky's light under them where it is kept, as a tree's do.
    file.blocks.push(BlockKind { sways: kept, ..BlockKind::colored("Leaves", [0.22, 0.48, 0.18]) });
    let (log, leaves) = (first, first + 1);
    let mut blocks = file.make_ground(None);
    build(&mut blocks, log, leaves);
    let (looks, faces) = file.faces();
    let surfaces: Vec<SurfaceLook> = looks
        .iter()
        .map(|look| {
            let [r, g, b] = look.color;
            let material =
                renderer.add_material(&MaterialDesc { base_color: [r, g, b, 1.0], ..MaterialDesc::default() });
            SurfaceLook {
                material: material.unwrap(),
                size: 1.0,
                sharpness: 0.0,
                triplanar: true,
                tracks: 0.0,
                fills_in: 0.0,
                liquid: Default::default(),
                glitter: false,
                // The leaves' look is drawn as leaves are.
                leafy: look.color == [0.22, 0.48, 0.18],
                mixed: false,
                tint: 0,
                repeats: Default::default(),
                relief: None,
            }
        })
        .collect();
    let default = renderer.add_material(&MaterialDesc::default()).unwrap();
    let mut world = World::new();
    let look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: voxear_render::BlockLight { kept, ..Default::default() },
        ground_cover: Default::default(),
    };
    world.spawn((BlockWorld::new(blocks, &faces, 1.0), look, Transform::default()));
    world.spawn((Camera::default(), eye));
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun.normalize());
    world.spawn((Light::directional(Vec3::new(1.0, 0.9, 0.75), 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Taa, sharpness: 0.0, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    world
}

/// Each pixel's brightness, and how much redder than blue it is, averaged over a part of the picture.
fn averages(pixels: &[u8], xs: std::ops::Range<u32>, ys: std::ops::Range<u32>) -> (f32, f32) {
    let (mut light, mut warm, mut count) = (0.0, 0.0, 0.0);
    for y in ys {
        for x in xs.clone() {
            let [r, g, b] = rgb_at(pixels, x, y).map(|c| c as f32);
            light += (r + g + b) / 3.0;
            warm += r - b;
            count += 1.0;
        }
    }
    (light / count, warm / count)
}

#[test]
fn the_evening_pack_warms_a_world_of_blocks_and_lays_rays_through_its_leaves() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = trees_at_evening(&mut renderer);
    let plain = render(&mut renderer, &world, 24);
    let manifest = PackManifest::builtin("evening").unwrap();
    // From its folder in the checkout, as it is now, where there is one.
    let files = match shader_packs::builtin_folder("evening") {
        Some(folder) => PackFiles::Folder(folder),
        None => PackFiles::Embedded(shader_packs::builtin_files("evening").unwrap()),
    };
    let evening = Arc::new(shader_packs::compile(&manifest, &files).unwrap());
    let modules = evening.modules.len();
    assert_eq!(modules, 10, "its block faces', water's and sky's programs, and its shadow filter in seven more");
    world.insert_resource(WornShaderPack::new(evening.clone()));
    let worn = render(&mut renderer, &world, 24);
    // The same, without the rays.
    let mut no_rays = WornShaderPack::new(evening);
    no_rays.options[0] = 0.0;
    world.insert_resource(no_rays);
    let without_rays = render(&mut renderer, &world, 24);
    // And without the leaves' glow.
    let mut no_glow = WornShaderPack::new(world.resource::<WornShaderPack>().unwrap().pack.clone());
    no_glow.options[0] = 0.0;
    no_glow.options[4] = 0.0;
    world.insert_resource(no_glow);
    let without_glow = render(&mut renderer, &world, 24);
    keep_image("evening without glow.png", &without_glow, (WIDTH, HEIGHT));
    let crowns = |pixels: &[u8]| averages(pixels, WIDTH / 2 - 60..WIDTH / 2 + 60, 60..85).0;
    let (glowing, dull) = (crowns(&without_rays), crowns(&without_glow));
    eprintln!("the crowns against the sun: {glowing:.1} with their glow, {dull:.1} without");
    assert!(glowing > dull + 5.0, "leaves glow against the sun: {glowing} against {dull}");
    keep_image("evening plain.png", &plain, (WIDTH, HEIGHT));
    keep_image("evening worn.png", &worn, (WIDTH, HEIGHT));
    keep_image("evening without rays.png", &without_rays, (WIDTH, HEIGHT));
    let all = (0..WIDTH, 0..HEIGHT);
    let ((plain_light, plain_warm), (worn_light, worn_warm)) =
        (averages(&plain, all.0.clone(), all.1.clone()), averages(&worn, all.0, all.1));
    eprintln!("plain: light {plain_light:.1}, warm {plain_warm:.1}; worn: light {worn_light:.1}, warm {worn_warm:.1}");
    assert!(worn_warm > plain_warm + 8.0, "warmer: {worn_warm} against {plain_warm}");
    // The rays fall from the sun, behind the crowns in the middle of the picture, and brighten it there most.
    let (sun_x, edge) = (WIDTH / 2 - 30..WIDTH / 2 + 30, 0..30);
    let rays = |pixels: &[u8], xs: std::ops::Range<u32>| averages(pixels, xs, 40..HEIGHT - 40).0;
    let (middle, side) = (
        rays(&worn, sun_x.clone()) - rays(&without_rays, sun_x),
        rays(&worn, edge.clone()) - rays(&without_rays, edge),
    );
    eprintln!("the rays brighten the middle by {middle:.1}, the side by {side:.1}");
    assert!(middle > 4.0, "rays towards the sun: {middle}");
    assert!(middle > side * 2.0, "most towards the sun: {middle} against {side}");
}

/// The trees at evening as a plain picture: no TAA, fixed exposure.
fn trees_plain(renderer: &mut Renderer) -> World {
    let mut world = trees_at_evening(renderer);
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, sharpness: 0.0, ..AntiAliasing::default() };
    let mut post = PostProcess { anti_aliasing, ..PostProcess::neutral() };
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    post.reflections.enabled = false;
    world.insert_resource(post);
    world
}

/// The grass in front of the trees, a crown's leaves, and the sky over them.
const GRASS: (u32, u32) = (WIDTH / 2, HEIGHT - 12);
const CROWN: (u32, u32) = (40, 72);
const OVER: (u32, u32) = (WIDTH / 2, 8);

/// Whether two pictures are the same but for the dither and a few pixels at
/// shadows' edges, which the sun's shadow pages draw a little differently
/// from run to run: how many differ by more than a little, and by how much
/// on average.
fn alike(a: &[u8], b: &[u8]) -> (usize, f32) {
    let pixels: Vec<u8> =
        a.chunks(4).zip(b.chunks(4)).map(|(a, b)| (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap()).collect();
    let off = pixels.iter().filter(|&&d| d > 4).count();
    (off, pixels.iter().map(|&d| f32::from(d)).sum::<f32>() / pixels.len() as f32)
}

/// A pack of `[surface]` programs alone, in a folder of its own.
fn surfaces(surface: &str, programs: &[(&str, &str)]) -> CompiledPack {
    let manifest = format!(
        "[options]\nlevel = {{ kind = \"number\", range = [0.0, 2.0], default = 1.0 }}\n[surface]\n{surface}\n"
    );
    pack(&manifest, programs).unwrap_or_else(|error| panic!("{error:#}"))
}

#[test]
fn a_blocks_program_lights_every_face_and_a_leaves_program_the_leaves() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = trees_plain(&mut renderer);
    let plain = render(&mut renderer, &world, 3);
    let red =
        "float3 run(BlockSurface surface, BlockLighting light)\n{\n    return float3(options().level, 0.0, 0.0);\n}\n";
    let blue = "float3 run(BlockSurface surface, BlockLighting light)\n{\n    return float3(0.0, 0.0, 1.0);\n}\n";
    let compiled = surfaces(
        "blocks = \"faces.slang\"\nleaves = \"leaves.slang\"",
        &[("faces.slang", red), ("leaves.slang", blue)],
    );
    assert_eq!(compiled.modules.len(), 1, "the engine's block shader, compiled with them");
    wear(&mut world, compiled);
    let worn = render(&mut renderer, &world, 3);
    assert!(renderer.pack_surfaces_drawn());
    keep_image("surfaces worn.png", &worn, (WIDTH, HEIGHT));
    let ([r, g, b], [lr, lg, lb]) = (rgb_at(&worn, GRASS.0, GRASS.1), rgb_at(&worn, CROWN.0, CROWN.1));
    assert!(r > g + 120 && g == b, "the grass lit red by its program: {r} {g} {b}");
    assert!(lb > lr + 120 && lr == lg, "the leaves blue by theirs: {lr} {lg} {lb}");
    let (sky, before) = (rgb_at(&worn, OVER.0, OVER.1), rgb_at(&plain, OVER.0, OVER.1));
    assert!((0..3).all(|c| (sky[c] - before[c]).abs() <= 2), "the sky as it was: {sky:?} against {before:?}");
    // An option the program reads, set as whoever plays sets it.
    if let Some(worn) = world.resource_mut::<WornShaderPack>() {
        worn.options[0] = 0.25;
    }
    let dim = rgb_at(&render(&mut renderer, &world, 2), GRASS.0, GRASS.1)[0];
    assert!(dim < r - 40, "a quarter as bright: {dim} against {r}");
    // Taken off, block faces are the engine's again.
    world.remove_resource::<WornShaderPack>();
    let again = render(&mut renderer, &world, 3);
    assert!(!renderer.pack_surfaces_drawn());
    let (off, mean) = alike(&plain, &again);
    assert!(off < (WIDTH * HEIGHT / 200) as usize && mean < 0.6, "as it was: {off} pixels off, {mean:.2} on average");
}

/// A shadow filter that reads the sun's shadow one way or another by its option `level`: 0 all in shade, 0.5 the
/// engine's hard edge, 1 the engine's own, 1.5 one tap of its own, 2 where something casts a shadow.
const SHADOW_FILTER: &str = "float run(ShadowSurface surface, ShadowLighting light)
{
    float level = options().level;
    SunShadowMap map = sunShadowMap(surface, 0.0);
    if (level < 0.25)
    {
        return 0.0;
    }
    if (level < 0.75)
    {
        return light.hard;
    }
    if (level < 1.25)
    {
        return light.engine;
    }
    if (level < 1.75)
    {
        return shadowLit(map, shadowDisc(0, 1, surface.turn) * 0.0) * light.clouds;
    }
    return shadowCaster(map, float2(0.0)) > 0.0 ? 0.0 : light.clouds;
}
";

fn set_level(world: &mut World, level: f32) {
    if let Some(worn) = world.resource_mut::<WornShaderPack>() {
        worn.options[0] = level;
    }
}

/// How bright the picture is on average, from 0 to 255.
fn brightness(pixels: &[u8]) -> f32 {
    pixels.chunks(4).map(|p| (f32::from(p[0]) + f32::from(p[1]) + f32::from(p[2])) / 3.0).sum::<f32>()
        / (pixels.len() / 4) as f32
}

#[test]
fn a_shadow_filter_reads_the_suns_shadow_as_the_engine_does_or_its_own_way() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = trees_plain(&mut renderer);
    let plain = render(&mut renderer, &world, 6);
    let manifest = "[options]\nlevel = { kind = \"number\", range = [0.0, 2.0], default = 1.0 }\n\
                    [shadows]\nfilter = \"shadows.slang\"\n";
    let compiled = pack(manifest, &[("shadows.slang", SHADOW_FILTER)]).unwrap_or_else(|error| panic!("{error:#}"));
    let mut modules: Vec<&str> = compiled.modules.iter().map(|(module, _)| module.as_str()).collect();
    modules.sort_unstable();
    let mut every = shader_packs::SHADOW_MODULES.to_vec();
    every.sort_unstable();
    assert_eq!(modules, every, "compiled into every module that reads the sun's shadow");
    wear(&mut world, compiled);
    // The engine's own, handed on: as it was.
    let engine = render(&mut renderer, &world, 6);
    let (off, mean) = alike(&plain, &engine);
    let close = off < (WIDTH * HEIGHT / 100) as usize && mean < 1.0;
    assert!(close, "as the engine: {off} pixels off, {mean:.2} on average");
    // Everything in shade is darker all over.
    set_level(&mut world, 0.0);
    let shaded = render(&mut renderer, &world, 4);
    keep_image("shadows all shade.png", &shaded, (WIDTH, HEIGHT));
    let (lit, dark) = (brightness(&plain), brightness(&shaded));
    assert!(dark < lit - 8.0, "in shade the world is darker: {dark:.1} against {lit:.1}");
    // Its own taps of the map and the casters found on it draw the shadows where the engine's hard edge has them.
    set_level(&mut world, 0.5);
    let hard = render(&mut renderer, &world, 6);
    keep_image("shadows hard.png", &hard, (WIDTH, HEIGHT));
    for (level, name) in [(1.5, "shadows own tap.png"), (2.0, "shadows casters.png")] {
        set_level(&mut world, level);
        let own = render(&mut renderer, &world, 6);
        keep_image(name, &own, (WIDTH, HEIGHT));
        let (off, mean) = alike(&hard, &own);
        eprintln!("{name}: {off} pixels off the hard edge, {mean:.2} on average");
        assert!(off < (WIDTH * HEIGHT / 25) as usize, "{name}: where the hard edge has them, {off} pixels off");
        let (same_as_shade, _) = alike(&shaded, &own);
        assert!(same_as_shade > off * 3, "{name}: not all in shade ({same_as_shade} off it)");
    }
}

#[test]
fn leaves_let_the_sun_a_filter_lets_through_them_tinted_their_colour() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = trees_plain(&mut renderer);
    // `level` 0 the engine's shadow; 1 some of the sun through the leaves, said to come through them; 2 as much, not.
    let filter = "float run(ShadowSurface surface, ShadowLighting light)
{
    float level = options().level;
    float3 through = light.through;
    float leaves = saturate((1.0 - min(min(through.r, through.g), through.b)) * 8.0);
    float leak = (light.clouds - light.engine) * leaves * min(level, 1.0);
    if (level < 1.5)
    {
        lightThroughLeaves(leak);
    }
    return light.engine + leak;
}
";
    let manifest = "[options]\nlevel = { kind = \"number\", range = [0.0, 2.0], default = 0.0 }\n\
                    [shadows]\nfilter = \"shadows.slang\"\nleaves = true\n";
    let compiled = pack(manifest, &[("shadows.slang", filter)]).unwrap_or_else(|error| panic!("{error:#}"));
    wear(&mut world, compiled);
    let shaded = render(&mut renderer, &world, 6);
    set_level(&mut world, 1.0);
    let through = render(&mut renderer, &world, 6);
    keep_image("shadows through leaves.png", &through, (WIDTH, HEIGHT));
    set_level(&mut world, 2.0);
    let white = render(&mut renderer, &world, 6);
    // The ground in front, much of it in the crowns' shade: lighter where the leaves let the sun through, and lit in
    // their colour, which keeps green and takes away red and blue.
    let ground = |pixels: &[u8]| {
        let rows = &pixels[((HEIGHT - 40) * WIDTH * 4) as usize..];
        let mean = |c: usize| rows.chunks(4).map(|p| f32::from(p[c])).sum::<f32>() / (rows.len() / 4) as f32;
        [mean(0), mean(1), mean(2)]
    };
    let (before, after, plain) = (ground(&shaded), ground(&through), ground(&white));
    eprintln!("the ground under the crowns from {before:?} to {after:?}, and {plain:?} lit white");
    assert!(after[1] > before[1] + 4.0, "lighter where the leaves let the sun through: {before:?} to {after:?}");
    let taken = |c: usize| plain[c] - after[c];
    assert!(taken(0) > taken(1) + 2.0 && taken(2) > taken(1) + 2.0, "lit green: {after:?} against {plain:?}");
    // What the sun lit already is as it was: only the light let through takes the leaves' colour.
    let sunlit: Vec<usize> = (0..(WIDTH * HEIGHT) as usize)
        .filter(|&i| shaded[i * 4..i * 4 + 3].iter().map(|&c| u32::from(c)).sum::<u32>() > 3 * 170)
        .collect();
    let moved = |&&i: &&usize| (0..3).any(|c| shaded[i * 4 + c].abs_diff(through[i * 4 + c]) > 4);
    let changed = sunlit.iter().filter(moved).count();
    assert!(!sunlit.is_empty() && changed * 50 < sunlit.len(), "{changed} of {} sunlit pixels changed", sunlit.len());
}

#[test]
fn a_pass_reads_what_each_pixels_surface_is_a_model_a_block_face_or_leaves() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = trees_plain(&mut renderer);
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let grey = renderer.add_material(&MaterialDesc { base_color: [0.5, 0.5, 0.5, 1.0], ..MaterialDesc::default() });
    world.spawn((
        MeshRenderer::new(cube, grey.unwrap()),
        Transform::new(Vec3::new(28.0, 5.0, 26.0), Quat::IDENTITY, Vec3::splat(1.5)),
    ));
    let plain = render(&mut renderer, &world, 3);
    assert!(!renderer.surface_ids_drawn(), "nothing asks for them");
    let paint = "float4 run(PassInput input)
{
    uint id = sceneSurfaceId(input.uv);
    uint kind = surfaceKind(id);
    if (kind == SURFACE_MODEL)
    {
        return float4(1.0, 0.0, 0.0, 1.0);
    }
    if (kind == SURFACE_BLOCK)
    {
        return (surfaceBlockKind(id) & BLOCK_LEAVES) != 0 ? float4(0.0, 0.0, 1.0, 1.0) : float4(0.0, 1.0, 0.0, 1.0);
    }
    return sceneColor(input.uv);
}
";
    wear(&mut world, one_pass("after_lighting", "\"color\", \"surface_id\"", paint));
    let painted = render(&mut renderer, &world, 3);
    keep_image("surface ids.png", &painted, (WIDTH, HEIGHT));
    assert!(renderer.surface_ids_drawn(), "the depth passes write them for the pack");
    // Each colour by the channel that leads it by far, as the tonemap softens pure colours.
    let count = |lead: usize, rows: std::ops::Range<u32>| {
        let leads = |c: [i32; 3]| (0..3).all(|other| other == lead || c[lead] > c[other] + 80);
        rows.flat_map(|y| (0..WIDTH).map(move |x| (x, y))).filter(|&(x, y)| leads(rgb_at(&painted, x, y))).count()
    };
    let red = count(0, 0..HEIGHT);
    let leaves = count(2, 0..HEIGHT / 2);
    let ground = count(1, HEIGHT / 2..HEIGHT);
    eprintln!("{red} pixels of the model, {leaves} of leaves above, {ground} of other faces below");
    assert!(red > 400, "the model's: {red}");
    assert!(leaves > 2000, "the crowns' leaves: {leaves}");
    assert!(ground > 2000, "the ground's faces: {ground}");
    let (sky, before) = (rgb_at(&painted, OVER.0, OVER.1), rgb_at(&plain, OVER.0, OVER.1));
    assert!((0..3).all(|c| (sky[c] - before[c]).abs() <= 2), "the sky as it was: {sky:?} against {before:?}");
    // Taken off, the depth passes write them no more.
    world.remove_resource::<WornShaderPack>();
    render(&mut renderer, &world, 2);
    assert!(!renderer.surface_ids_drawn());
}

#[test]
fn a_models_program_lights_models_and_is_given_the_engines_light_whole_and_by_its_terms() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = cube_world(&mut renderer, false, false);
    let plain = render(&mut renderer, &world, 3);
    // `level` 1 red; 0 the engine's own; 2 how far the engine's terms are from adding up to it.
    let program = "float3 run(ModelSurface surface, ModelLighting light)
{
    float level = options().level;
    if (level < 0.5)
    {
        return light.engine;
    }
    if (level < 1.5)
    {
        return float3(level, 0.0, 0.0);
    }
    float3 terms = light.sunTerm + light.ambientTerm + light.reflectionTerm + light.lamps + light.emission;
    return abs(terms - light.engine) * 100.0;
}
";
    let manifest = "[options]\nlevel = { kind = \"number\", range = [0.0, 2.0], default = 1.0 }\n\
                    [surface]\nmodels = \"models.slang\"\n";
    let compiled = pack(manifest, &[("models.slang", program)]).unwrap_or_else(|error| panic!("{error:#}"));
    let mut modules: Vec<&str> = compiled.modules.iter().map(|(module, _)| module.as_str()).collect();
    modules.sort_unstable();
    assert_eq!(modules, ["dice", "forward", "meshlets"], "every shader that draws models");
    wear(&mut world, compiled);
    let red = render(&mut renderer, &world, 3);
    keep_image("models red.png", &red, (WIDTH, HEIGHT));
    let [r, g, b] = rgb_at(&red, CUBE.0, CUBE.1);
    assert!(r > g + 120 && g == b, "the model lit red by its program: {r} {g} {b}");
    let (sky, before) = (rgb_at(&red, SKY.0, SKY.1), rgb_at(&plain, SKY.0, SKY.1));
    assert!((0..3).all(|c| (sky[c] - before[c]).abs() <= 2), "the sky as it was: {sky:?} against {before:?}");
    set_level(&mut world, 0.0);
    let engine = render(&mut renderer, &world, 3);
    let (off, mean) = alike(&plain, &engine);
    assert!(off < (WIDTH * HEIGHT / 200) as usize && mean < 1.5, "the engine's own: {off} off, {mean:.2} on average");
    set_level(&mut world, 2.0);
    let terms = render(&mut renderer, &world, 3);
    let [r, g, b] = rgb_at(&terms, CUBE.0, CUBE.1);
    assert!(r.max(g).max(b) <= 3, "its terms add up to the engine's colour: {r} {g} {b}");
}

#[test]
fn the_vivid_pack_makes_a_world_of_blocks_more_colourful_and_its_sky_bluer() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = trees_plain(&mut renderer);
    let plain = render(&mut renderer, &world, 3);
    let files = match shader_packs::builtin_folder("vivid") {
        Some(folder) => PackFiles::Folder(folder),
        None => PackFiles::Embedded(shader_packs::builtin_files("vivid").unwrap()),
    };
    let manifest = PackManifest::parse(&files.read("pack.toml").unwrap()).unwrap();
    wear(&mut world, shader_packs::compile(&manifest, &files).unwrap_or_else(|error| panic!("{error:#}")));
    let vivid = render(&mut renderer, &world, 3);
    keep_image("vivid.png", &vivid, (WIDTH, HEIGHT));
    // How far from grey the colours are, on average, over a band of the picture.
    let colourful = |pixels: &[u8], rows: std::ops::Range<u32>| {
        let spread = |[r, g, b]: [i32; 3]| (r.max(g).max(b) - r.min(g).min(b)) as f32;
        let places = rows.flat_map(|y| (0..WIDTH).map(move |x| (x, y)));
        let all: Vec<f32> = places.map(|(x, y)| spread(rgb_at(pixels, x, y))).collect();
        all.iter().sum::<f32>() / all.len() as f32
    };
    let (ground, crowns) = (HEIGHT - 40..HEIGHT, 40..90);
    let (before, after) = (colourful(&plain, ground.clone()), colourful(&vivid, ground.clone()));
    eprintln!("the ground from {before:.1} to {after:.1}");
    assert!(colourful(&vivid, ground.clone()) > colourful(&plain, ground) * 1.2, "the ground more colourful");
    assert!(colourful(&vivid, crowns.clone()) > colourful(&plain, crowns) * 1.2, "the leaves more colourful");
    let ([pr, _, pb], [vr, _, vb]) = (rgb_at(&plain, OVER.0, OVER.1), rgb_at(&vivid, OVER.0, OVER.1));
    assert!(vb - vr > pb - pr, "the sky overhead bluer: {pr} {pb} to {vr} {vb}");
}

/// A hall of logs on the ground, a hole in its roof and a high sun, seen from inside towards the air under the hole.
fn hall_with_a_hole(renderer: &mut Renderer) -> World {
    let eye = Transform::new(Vec3::new(32.0, 7.0, 20.0), Quat::from_rotation_x(-0.25), Vec3::ONE);
    blocks_at_evening(renderer, eye, Vec3::new(0.1, 1.0, 0.15), true, |blocks, log, _| {
        let mut fill = |from: [i32; 3], to: [i32; 3], block: u16| {
            for x in from[0]..=to[0] {
                for y in from[1]..=to[1] {
                    for z in from[2]..=to[2] {
                        blocks.set([x, y, z], block);
                    }
                }
            }
        };
        fill([12, 4, 12], [52, 22, 60], log);
        fill([14, 4, 14], [50, 18, 58], 0);
        fill([30, 19, 36], [34, 22, 40], 0);
    })
}

#[test]
fn the_radiant_pack_warms_an_evening_and_lays_a_beam_of_sun_through_a_hole_in_a_caves_roof() {
    let Some(mut renderer) = renderer() else { return };
    let files = match shader_packs::builtin_folder("radiant") {
        Some(folder) => PackFiles::Folder(folder),
        None => PackFiles::Embedded(shader_packs::builtin_files("radiant").unwrap()),
    };
    let manifest = PackManifest::parse(&files.read("pack.toml").unwrap()).unwrap();
    let radiant = Arc::new(shader_packs::compile(&manifest, &files).unwrap_or_else(|error| panic!("{error:#}")));

    let mut world = trees_at_evening(&mut renderer);
    let plain = render(&mut renderer, &world, 24);
    world.insert_resource(WornShaderPack::new(radiant.clone()));
    let worn = render(&mut renderer, &world, 24);
    keep_image("radiant evening.png", &worn, (WIDTH, HEIGHT));
    let all = (0..WIDTH, 0..HEIGHT);
    let ((_, plain_warm), (_, worn_warm)) =
        (averages(&plain, all.0.clone(), all.1.clone()), averages(&worn, all.0, all.1));
    eprintln!("warm: plain {plain_warm:.1}, worn {worn_warm:.1}");
    assert!(worn_warm > plain_warm + 8.0, "warmer: {worn_warm} against {plain_warm}");

    // In the hall, the air under the hole glows with the sun; without the sunbeams it does not.
    let mut world = hall_with_a_hole(&mut renderer);
    world.insert_resource(WornShaderPack::new(radiant.clone()));
    let beam = render(&mut renderer, &world, 24);
    keep_image("radiant beam.png", &beam, (WIDTH, HEIGHT));
    let mut no_beams = WornShaderPack::new(radiant);
    no_beams.options[2] = 0.0;
    world.insert_resource(no_beams);
    let without = render(&mut renderer, &world, 24);
    keep_image("radiant without beams.png", &without, (WIDTH, HEIGHT));
    let under = |pixels: &[u8]| averages(pixels, WIDTH / 2 - 20..WIDTH / 2 + 20, 50..HEIGHT - 50).0;
    let side = |pixels: &[u8]| averages(pixels, 0..40, 50..HEIGHT - 50).0;
    let (lit, dark) = (under(&beam) - under(&without), side(&beam) - side(&without));
    eprintln!("the beam brightens the air under the hole by {lit:.1}, the side by {dark:.1}");
    assert!(lit > 6.0, "a beam under the hole: {lit}");
    assert!(lit > dark * 3.0, "under the hole most: {lit} against {dark}");
}

/// Paints what is drawn white where the sun reaches it and black where it does not, by the sun's shadow as a pass
/// reads it, a little way towards the sun from the surface so it does not shade itself.
const SUN_VISIBILITY: &str = "float4 run(PassInput input)\n{\n    if (isSky(input.uv))\n    {\n        return sceneColor(input.uv);\n    }\n    float3 at = scenePosition(input.uv) + frame()->sunDirection * 0.15;\n    return float4(float3(sunVisibility(at)) * 0.6, 1.0);\n}\n";

/// Of the pixels of the grass in front of the trees, how many the engine draws in the sun and a pass's sunVisibility
/// says the sun reaches, or in shade and says it does not; and how many each says are in the sun.
fn agreement(plain: &[u8], visible: &[u8]) -> (f32, f32, f32) {
    let (mut same, mut plain_lit, mut seen_lit, mut count) = (0.0, 0.0, 0.0, 0.0);
    for y in HEIGHT - 50..HEIGHT {
        for x in 0..WIDTH {
            let lit = rgb_at(plain, x, y)[1] > 90;
            let seen = rgb_at(visible, x, y)[0] > 64;
            same += f32::from(u8::from(lit == seen));
            plain_lit += f32::from(u8::from(lit));
            seen_lit += f32::from(u8::from(seen));
            count += 1.0;
        }
    }
    (same / count, plain_lit / count, seen_lit / count)
}

#[test]
fn a_pass_reads_the_suns_shadow_anywhere_from_its_pages_or_its_cascades() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = trees_plain(&mut renderer);
    let plain = render(&mut renderer, &world, 6);
    keep_image("sun visibility plain.png", &plain, (WIDTH, HEIGHT));
    for (maps, name) in [("", "pages"), ("[shadows]\nmaps = \"cascades\"\n", "cascades")] {
        let manifest = format!(
            "{maps}[[pass]]\nname = \"Sun\"\nprogram = \"sun.slang\"\nat = \"after_fog\"\nreads = [\"color\", \"depth\", \"shadow\"]\n"
        );
        let compiled = pack(&manifest, &[("sun.slang", SUN_VISIBILITY)]).unwrap_or_else(|error| panic!("{error:#}"));
        wear(&mut world, compiled);
        let visible = render(&mut renderer, &world, 6);
        keep_image(&format!("sun visibility {name}.png"), &visible, (WIDTH, HEIGHT));
        let (same, plain_lit, seen_lit) = agreement(&plain, &visible);
        eprintln!("{name}: {same:.3} of the grass alike, {plain_lit:.2} in the sun drawn, {seen_lit:.2} read");
        assert!((0.15..0.85).contains(&plain_lit), "the grass has sun and shade: {plain_lit}");
        assert!(same > 0.85, "{name}: the sun reaches what the engine draws in the sun, {same} alike");
    }
}

/// A roof of leaves two blocks thick over a clearing, with gaps the sun comes through, seen from under it towards its
/// far edge, the sun high to one side; its blocks' light kept, so the air under the leaves is shaded from the sky.
fn under_a_canopy(renderer: &mut Renderer) -> World {
    let eye = Transform::new(Vec3::new(32.0, 7.0, 16.0), Quat::from_rotation_x(-0.08), Vec3::ONE);
    blocks_at_evening(renderer, eye, Vec3::new(0.45, 1.0, 0.2), true, |blocks, _, leaves| {
        for x in 2..62 {
            for z in 12..62 {
                if x % 6 < 2 && z % 6 < 2 {
                    continue;
                }
                for y in 13..15 {
                    blocks.set([x, y, z], leaves);
                }
            }
        }
    })
}

#[test]
fn the_radiant_pack_lays_shafts_of_sun_through_the_gaps_in_a_roof_of_leaves() {
    let Some(mut renderer) = renderer() else { return };
    let files = match shader_packs::builtin_folder("radiant") {
        Some(folder) => PackFiles::Folder(folder),
        None => PackFiles::Embedded(shader_packs::builtin_files("radiant").unwrap()),
    };
    let manifest = PackManifest::parse(&files.read("pack.toml").unwrap()).unwrap();
    let radiant = Arc::new(shader_packs::compile(&manifest, &files).unwrap_or_else(|error| panic!("{error:#}")));
    let mut world = under_a_canopy(&mut renderer);
    world.insert_resource(WornShaderPack::new(radiant.clone()));
    let shafts = render(&mut renderer, &world, 32);
    // No dust in the air, the faces lit as before.
    let mut no_dust = WornShaderPack::new(radiant);
    no_dust.options[3] = 0.0;
    world.insert_resource(no_dust);
    let without = render(&mut renderer, &world, 32);
    keep_image("radiant shafts.png", &shafts, (WIDTH, HEIGHT));
    keep_image("radiant without shafts.png", &without, (WIDTH, HEIGHT));
    // Against the leaves overhead the air glows where the sun comes down through the gaps and stays dark between:
    // across the view, some columns of it much brighter than others. The walk through the blocks alone lets the sun
    // through leaves, and lit the air under them evenly. (Below, the dust dims the bright sky beyond the leaves.)
    let (xs, ys) = (20..WIDTH - 20, 10..80);
    let columns: Vec<f32> = xs
        .map(|x| {
            let lit = |pixels: &[u8]| averages(pixels, x..x + 1, ys.clone()).0;
            lit(&shafts) - lit(&without)
        })
        .collect();
    let mean = columns.iter().sum::<f32>() / columns.len() as f32;
    let spread = (columns.iter().map(|c| (c - mean).powi(2)).sum::<f32>() / columns.len() as f32).sqrt();
    eprintln!("the shafts brighten the air under the leaves by {mean:.1}, {spread:.1} more or less column to column");
    assert!(mean > 4.0, "the air under the leaves glows: {mean}");
    assert!(spread > 0.4 * mean, "in shafts, brighter where the sun comes through: {spread} round {mean}");
}

#[test]
fn a_packs_shadow_settings_set_the_suns_width_and_maps() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = trees_plain(&mut renderer);
    let settings = |text: &str| {
        let manifest = PackManifest::parse(text).unwrap_or_else(|error| panic!("{error:#}"));
        shader_packs::compile(&manifest, &PackFiles::Embedded(&[])).unwrap()
    };
    wear(&mut world, settings("[shadows]\nsoftness = 0.0\n"));
    let sharp = render(&mut renderer, &world, 8);
    keep_image("shadows sharp.png", &sharp, (WIDTH, HEIGHT));
    wear(&mut world, settings("[shadows]\nsoftness = 12.0\n"));
    let soft = render(&mut renderer, &world, 8);
    keep_image("shadows soft.png", &soft, (WIDTH, HEIGHT));
    let (off, mean) = alike(&sharp, &soft);
    eprintln!("a wide sun changes {off} pixels, {mean:.2} on average");
    assert!(off > (WIDTH * HEIGHT / 200) as usize, "a wide sun softens the shadows' edges: {off} pixels changed");
    // The cascades in place of the shadow pages draw the same shadows, near enough.
    wear(&mut world, settings("[shadows]\nsoftness = 0.0\nmaps = \"cascades\"\n"));
    let cascades = render(&mut renderer, &world, 8);
    keep_image("shadows cascades.png", &cascades, (WIDTH, HEIGHT));
    let (off, _) = alike(&sharp, &cascades);
    assert!(off < (WIDTH * HEIGHT / 10) as usize, "the cascades' shadows where the pages have them: {off} off");
    // Fewer cascades, sharing the distance: the same shadows, less finely, and the rest of the atlas drawn into not
    // at all.
    for (count, split) in [(1, 0.0), (2, 0.5)] {
        let layout = format!("[shadows]\nsoftness = 0.0\nmaps = \"cascades\"\ncascades = {count}\nsplit = {split}\n");
        wear(&mut world, settings(&layout));
        let fewer = render(&mut renderer, &world, 8);
        keep_image(&format!("shadows {count} cascades.png"), &fewer, (WIDTH, HEIGHT));
        let (off, mean) = alike(&cascades, &fewer);
        eprintln!("{count} cascades: {off} pixels off four, {mean:.2} on average");
        assert!(off < (WIDTH * HEIGHT / 10) as usize, "{count} cascades: the shadows where four have them, {off} off");
    }
}

#[test]
fn a_blocks_program_is_given_the_engines_light_whole_and_by_its_terms() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = trees_plain(&mut renderer);
    let plain = render(&mut renderer, &world, 10);
    let whole = "float3 run(BlockSurface surface, BlockLighting light)\n{\n    return light.engine;\n}\n";
    wear(&mut world, surfaces("blocks = \"faces.slang\"", &[("faces.slang", whole)]));
    let engine = render(&mut renderer, &world, 10);
    let terms = "float3 run(BlockSurface surface, BlockLighting light)\n{\n    \
                 return light.sunTerm + light.ambientTerm + light.reflectionTerm + light.lamps + light.emission;\n}\n";
    wear(&mut world, surfaces("blocks = \"faces.slang\"", &[("faces.slang", terms)]));
    let summed = render(&mut renderer, &world, 10);
    // Lit by the sun alone, as the program works it out from what the face is and the light it sees.
    let own = "float3 run(BlockSurface surface, BlockLighting light)\n{\n    \
               return surface.color * light.sunLight * light.shadow * saturate(dot(surface.normal, light.sunDirection)) / 3.14159;\n}\n";
    wear(&mut world, surfaces("blocks = \"faces.slang\"", &[("faces.slang", own)]));
    let sunlit = render(&mut renderer, &world, 3);
    keep_image("surfaces sun alone.png", &sunlit, (WIDTH, HEIGHT));
    keep_image("surfaces plain.png", &plain, (WIDTH, HEIGHT));
    keep_image("surfaces engine.png", &engine, (WIDTH, HEIGHT));
    keep_image("surfaces terms.png", &summed, (WIDTH, HEIGHT));
    for (name, picture) in [("the engine's", &engine), ("its terms added up", &summed)] {
        let (off, mean) = alike(&plain, picture);
        eprintln!("{name}: {off} pixels off, {mean:.3} on average");
        assert!(off < (WIDTH * HEIGHT / 200) as usize && mean < 0.6, "{name}: {off} pixels off, {mean:.2} on average");
    }
    // The sun's light alone: the sunlit grass between the trunks lit, though less than with the sky's light too, and
    // the grass in the crowns' shadow black.
    let (lit, plain_lit) = (rgb_at(&sunlit, WIDTH / 2, 140), rgb_at(&plain, WIDTH / 2, 140));
    let shade = rgb_at(&sunlit, GRASS.0, GRASS.1);
    eprintln!("sunlit grass {lit:?} against {plain_lit:?}; shade {shade:?}");
    assert!(lit[1] > 100 && lit[1] < plain_lit[1], "sunlit: {lit:?} against {plain_lit:?}");
    assert!(shade.iter().all(|&c| c < 8), "in shadow: {shade:?}");
}

/// A world of blocks with a pond in it, standing in the sea, seen from over its edge: the pond near, the sea round it.
fn pond_in_the_sea(renderer: &mut Renderer) -> World {
    use voxear_render::{BlockLook, Ocean, SurfaceLook};
    use voxear_terrain::blocks::{
        BlockWorld,
        file::{BlockFile, BlockKind},
    };
    let mut file = BlockFile::default();
    file.ground.size = [24, 24];
    file.ground.height = 4;
    file.blocks.push(BlockKind { water: true, ..BlockKind::colored("Water", [0.03, 0.3, 0.42]) });
    let water = file.blocks.len() as u16;
    let mut blocks = file.make_ground(None);
    for z in 8..16 {
        for x in 8..16 {
            blocks.set([x, 3, z], water);
        }
    }
    let (looks, faces) = file.faces();
    let surfaces: Vec<SurfaceLook> = looks
        .iter()
        .map(|look| {
            let [r, g, b] = look.color;
            let material =
                renderer.add_material(&MaterialDesc { base_color: [r, g, b, 1.0], ..MaterialDesc::default() });
            SurfaceLook {
                material: material.unwrap(),
                size: 1.0,
                sharpness: 0.0,
                triplanar: true,
                tracks: 0.0,
                fills_in: 0.0,
                liquid: Default::default(),
                glitter: false,
                leafy: false,
                mixed: false,
                tint: 0,
                repeats: Default::default(),
                relief: None,
            }
        })
        .collect();
    let default = renderer.add_material(&MaterialDesc::default()).unwrap();
    let look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    let mut world = World::new();
    let corner = Transform::from_position(Vec3::new(-12.0, 0.0, -12.0));
    world.spawn((BlockWorld::new(blocks, &faces, 1.0), look, corner));
    world.spawn((Ocean::default(), Transform::default()));
    let towards = (Vec3::new(0.0, 3.0, 4.0) - Vec3::new(0.0, 14.0, -18.0)).normalize();
    let rotation = Quat::from_rotation_y(towards.x.atan2(towards.z)) * Quat::from_rotation_x(-towards.y.asin());
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 14.0, -18.0), rotation, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.7, 0.6).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, sharpness: 0.0, ..AntiAliasing::default() };
    let mut post = PostProcess { anti_aliasing, ..PostProcess::neutral() };
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    post.reflections.enabled = false;
    world.insert_resource(post);
    world
}

/// How many pixels are mostly red, and how many red and blue alike, over green.
fn red_and_magenta(pixels: &[u8]) -> (usize, usize) {
    let (mut red, mut magenta) = (0, 0);
    for pixel in pixels.chunks(4) {
        let [r, g, b] = [pixel[0], pixel[1], pixel[2]].map(i32::from);
        red += usize::from(r > g + 80 && b < g + 20);
        magenta += usize::from(r > g + 80 && b > g + 80);
    }
    (red, magenta)
}

#[test]
fn a_water_program_lights_the_sea_and_a_worlds_water_and_is_given_the_engines_light() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = pond_in_the_sea(&mut renderer);
    let plain = render(&mut renderer, &world, 6);
    keep_image("water plain.png", &plain, (WIDTH, HEIGHT));
    let kinds = "float3 run(WaterSurface surface, WaterLighting light)\n{\n    float level = options().level;\n    \
                 if ((surface.kind & WATER_IS_BLOCKS) != 0)\n    {\n        return float3(level, 0.0, 0.0);\n    }\n    \
                 return (surface.kind & WATER_IS_SEA) != 0 ? float3(level, 0.0, level) : light.engine;\n}\n";
    let compiled = surfaces("water = \"water.slang\"", &[("water.slang", kinds)]);
    assert_eq!(compiled.modules.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["water"]);
    wear(&mut world, compiled);
    let painted = render(&mut renderer, &world, 6);
    keep_image("water painted.png", &painted, (WIDTH, HEIGHT));
    assert!(renderer.pack_surfaces_drawn());
    let (pond, sea) = red_and_magenta(&painted);
    eprintln!("{pond} pixels of the pond red, {sea} of the sea magenta");
    assert!(pond > 1500 && sea > 4000, "{pond} of the pond, {sea} of the sea");
    assert_eq!(red_and_magenta(&plain), (0, 0));
    // Given the engine's colour back, as it was; and its colour without foam laid back over the foam, near enough.
    let whole = "float3 run(WaterSurface surface, WaterLighting light)\n{\n    return light.engine;\n}\n";
    wear(&mut world, surfaces("water = \"water.slang\"", &[("water.slang", whole)]));
    let engine = render(&mut renderer, &world, 6);
    keep_image("water engine.png", &engine, (WIDTH, HEIGHT));
    let (off, mean) = alike(&plain, &engine);
    eprintln!("the engine's: {off} pixels off, {mean:.3} on average");
    assert!(
        off < (WIDTH * HEIGHT / 100) as usize && mean < 1.0,
        "the engine's: {off} pixels off, {mean:.2} on average"
    );
    world.remove_resource::<WornShaderPack>();
    render(&mut renderer, &world, 2);
    assert!(!renderer.pack_surfaces_drawn());
}

/// Box-model plants on dark ground, a tuft of grass at each place and a rock in the middle, seen from low down towards
/// a low sun behind them.
fn plants_against_the_sun(renderer: &mut Renderer) -> World {
    use voxear_render::StarterPlant;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 0.7, 0.0), Quat::from_rotation_x(0.12), Vec3::ONE)));
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let ground = renderer.add_material(&MaterialDesc { base_color: [0.1, 0.08, 0.06, 1.0], ..MaterialDesc::default() });
    world.spawn((
        MeshRenderer::new(cube, ground.unwrap()),
        Transform::new(Vec3::new(0.0, -0.5, 20.0), Quat::IDENTITY, Vec3::new(40.0, 1.0, 40.0)),
    ));
    let mut upload = |plant: StarterPlant| {
        let text = plant.model().to_text();
        let model = voxear_render::prepare_model("Plant.boxmodel", &mut |file| match file {
            "Plant.boxmodel" => Ok(text.clone().into_bytes()),
            other => anyhow::bail!("no {other}"),
        })
        .unwrap();
        let imported = renderer.upload_model(&model).unwrap();
        (imported.nodes[0].mesh, imported.nodes[0].material)
    };
    let (tuft, rock) = (upload(StarterPlant::Tuft), upload(StarterPlant::Rock));
    for (x, z) in [(-1.2, 3.0), (-0.4, 3.4), (0.4, 3.4), (1.2, 3.0), (-0.8, 4.4), (0.8, 4.4)] {
        world.spawn((MeshRenderer::new(tuft.0, tuft.1), Transform::from_position(Vec3::new(x, 0.0, z))));
    }
    world.spawn((MeshRenderer::new(rock.0, rock.1), Transform::from_position(Vec3::new(0.0, 0.0, 4.0))));
    let sun = Quat::from_rotation_arc(Vec3::Z, -Vec3::new(0.15, 0.2, 1.0).normalize());
    world.spawn((Light::directional(Vec3::new(1.0, 0.9, 0.75), 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    let mut post = PostProcess::neutral();
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    post.reflections.enabled = false;
    world.insert_resource(post);
    world
}

#[test]
fn a_models_program_tells_a_wind_bent_plant_and_radiant_lights_box_grass_through_against_the_sun() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = plants_against_the_sun(&mut renderer);
    // Plants red, how far they bend in green, and what does not bend blue.
    let program = "float3 run(ModelSurface surface, ModelLighting light)
{
    return (surface.kind & MODEL_PLANT) != 0 ? float3(1.0, surface.bend * 0.25, 0.0) : float3(0.0, 0.0, 1.0);
}
";
    let manifest = "[surface]\nmodels = \"models.slang\"\n";
    wear(&mut world, pack(manifest, &[("models.slang", program)]).unwrap_or_else(|error| panic!("{error:#}")));
    let told = render(&mut renderer, &world, 3);
    keep_image("plants told.png", &told, (WIDTH, HEIGHT));
    let count = |pixels: &[u8], test: &dyn Fn([i32; 3]) -> bool| {
        (0..HEIGHT).flat_map(|y| (0..WIDTH).map(move |x| (x, y))).filter(|&(x, y)| test(rgb_at(pixels, x, y))).count()
    };
    // A tuft bends 2, so half as green as red, before the tonemap.
    let grass = count(&told, &|[r, g, b]| r > 150 && g > b + 40 && g < r - 20 && b < 100);
    let still = count(&told, &|[r, g, b]| b > r + 80 && b > g + 80);
    eprintln!("{grass} pixels of plants, {still} of what does not bend");
    assert!(grass > 400, "the tufts told as plants: {grass}");
    assert!(still > 400, "the ground and the rock told from them: {still}");

    let files = match shader_packs::builtin_folder("radiant") {
        Some(folder) => PackFiles::Folder(folder),
        None => PackFiles::Embedded(shader_packs::builtin_files("radiant").unwrap()),
    };
    let manifest = PackManifest::parse(&files.read("pack.toml").unwrap()).unwrap();
    let radiant = Arc::new(shader_packs::compile(&manifest, &files).unwrap_or_else(|error| panic!("{error:#}")));
    let glow = manifest.options.iter().position(|option| option.key == "foliage_glow").unwrap();
    world.insert_resource(WornShaderPack::new(radiant.clone()));
    let glowing = render(&mut renderer, &world, 24);
    keep_image("radiant grass.png", &glowing, (WIDTH, HEIGHT));
    let mut dull = WornShaderPack::new(radiant);
    dull.options[glow] = 0.0;
    world.insert_resource(dull);
    let without = render(&mut renderer, &world, 24);
    keep_image("radiant grass without glow.png", &without, (WIDTH, HEIGHT));
    // Where the plants were told, how much brighter and greener the glow makes them.
    let places: Vec<(u32, u32)> = (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let [r, g, b] = rgb_at(&told, x, y);
            r > 150 && g > b + 40 && g < r - 20 && b < 100
        })
        .collect();
    let mean = |pixels: &[u8], places: &[(u32, u32)]| {
        let all: Vec<[i32; 3]> = places.iter().map(|&(x, y)| rgb_at(pixels, x, y)).collect();
        let n = all.len().max(1) as f32;
        [0, 1, 2].map(|c| all.iter().map(|p| p[c] as f32).sum::<f32>() / n)
    };
    let (lit, dark) = (mean(&glowing, &places), mean(&without, &places));
    let rock: Vec<(u32, u32)> = (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            y < HEIGHT * 3 / 5 && {
                let [r, g, b] = rgb_at(&told, x, y);
                b > r + 80 && b > g + 80
            }
        })
        .collect();
    let (rock_lit, rock_dark) = (mean(&glowing, &rock), mean(&without, &rock));
    eprintln!("the grass {dark:?} without the glow, {lit:?} with; the rest {rock_dark:?} and {rock_lit:?}");
    assert!(lit[1] > dark[1] + 10.0, "the grass greener-bright with the sun through it: {lit:?} against {dark:?}");
    let rest = (0..3).map(|c| (rock_lit[c] - rock_dark[c]).abs()).fold(0.0, f32::max);
    assert!(rest < 2.0, "what does not bend as it was: {rock_lit:?} against {rock_dark:?}");
}
