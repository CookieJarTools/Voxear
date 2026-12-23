//! Worlds of blocks drawn on a real GPU, offscreen. Each test skips itself
//! (with a note) on machines without a usable Vulkan device.

use std::sync::Arc;

use voxear_core::math::{Quat, Vec3};
use voxear_ecs::World;
use voxear_render::{
    AntiAliasing, AntiAliasingMode, BlockLook, Camera, Light, MaterialDesc, PostProcess, Renderer, RendererSettings,
    Sky, SurfaceLook, ViewOptions,
};
use voxear_scene::Transform;
use voxear_terrain::blocks::{BlockWorld, file::BlockFile};

const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;

std::thread_local! {
    /// Whether this test's renderers light block faces one by one as they
    /// are drawn (see [`both_ways_lit`]).
    static FACE_BY_FACE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// What `draw` draws with each pixel of its blocks lit once, and with its
/// faces lit one by one as they are drawn.
fn both_ways_lit<T>(draw: impl Fn() -> Option<T>) -> Option<(T, T)> {
    let once = draw()?;
    FACE_BY_FACE.set(true);
    let as_drawn = draw();
    FACE_BY_FACE.set(false);
    Some((once, as_drawn?))
}

fn renderer() -> Option<Renderer> {
    match Renderer::new_offscreen(WIDTH, HEIGHT, &RendererSettings::default()) {
        Ok(mut renderer) => {
            let block_faces_once = !FACE_BY_FACE.get();
            renderer.set_view_options(ViewOptions { block_faces_once, ..ViewOptions::default() });
            Some(renderer)
        }
        Err(error) => {
            eprintln!("skipping: no usable GPU ({error:#})");
            None
        }
    }
}

fn render(renderer: &mut Renderer, world: &World, frames: u32) -> Vec<u8> {
    let mut time = 0.0;
    for _ in 0..frames {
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

fn rgb_at(pixels: &[u8], x: u32, y: u32) -> [i32; 3] {
    let i = ((y * WIDTH + x) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2]].map(i32::from)
}

/// Where on screen a point is, seen straight down from `height` metres
/// above `(32, ·, 32)`: +x to the right, +z up the screen.
fn from_above(height: f32, x: f32, z: f32) -> (u32, u32) {
    let half = (30f32).to_radians().tan() * height;
    let u = (x - 32.0) / (half * WIDTH as f32 / HEIGHT as f32);
    let v = (z - 32.0) / half;
    (((u + 1.0) * 0.5 * WIDTH as f32) as u32, ((1.0 - v) * 0.5 * HEIGHT as f32) as u32)
}

#[test]
fn a_field_of_blocks_is_drawn_in_its_blocks_colours_shaded_at_a_pillars_foot_and_shadowed_by_it() {
    let Some(mut renderer) = renderer() else { return };
    // Grass over dirt over stone, 64 blocks a side and 4 up, and a stone pillar 8 blocks up in its middle.
    let mut file = BlockFile::default();
    file.ground.size = [64, 64];
    file.ground.height = 4;
    let mut blocks = file.make_ground(None);
    for y in 4..12 {
        for (x, z) in [(32, 32), (33, 32), (32, 33), (33, 33)] {
            blocks.set([x, y, z], 3);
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
    let mut world = World::new();
    let look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    world.spawn((BlockWorld::new(blocks, &faces, 1.0), look, Transform::default()));
    // Straight down onto its middle from 40 m over the grass, +z up the screen.
    let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    world.spawn((Camera::default(), Transform::new(Vec3::new(32.0, 44.0, 32.0), down, Vec3::ONE)));
    // The sun low in the west (-x), shining east.
    let towards_sun = Vec3::new(-40f32.to_radians().cos(), 40f32.to_radians().sin(), 0.0);
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    let pixels = render(&mut renderer, &world, 4);
    keep_image("blocks field.png", &pixels);
    let at = |x: f32, z: f32| {
        let (px, py) = from_above(40.0, x, z);
        rgb_at(&pixels, px, py)
    };
    // Open grass, lit: green.
    let [r, g, b] = at(12.0, 50.0);
    assert!(g > r && g > b && g > 60, "grass: {r} {g} {b}");
    // The pillar's top, nearer the camera: stone, grey.
    let [r, g, b] = at(33.0, 33.0);
    assert!((r - g).abs() < 20 && (g - b).abs() < 20 && r > 40, "the pillar's top: {r} {g} {b}");
    // East of the pillar, in its shadow; and at its foot on the west, in the sun but closed in.
    let brightness = |x: f32, z: f32| at(x, z).iter().sum::<i32>();
    let (open, shadowed) = (brightness(20.0, 33.0), brightness(38.0, 33.0));
    assert!(shadowed * 3 < open * 2, "east of the pillar in its shadow: {shadowed} against {open}");
    let foot = brightness(31.6, 33.0);
    assert!(foot < open, "darker at the pillar's foot: {foot} against {open}");
}

/// A field of blocks at night, 64 a side and 4 up, with stone pillars two
/// blocks square where `pillars` says, `high` blocks up from the grass, and
/// a torch at each of `torches`, seen straight down from 40 m over its
/// middle. Returns the world and its world of blocks.
fn torchlit_field(
    renderer: &mut Renderer,
    pillars: &[[i32; 2]],
    high: i32,
    torches: &[Vec3],
) -> (World, voxear_ecs::Entity) {
    let mut file = BlockFile::default();
    file.ground.size = [64, 64];
    file.ground.height = 4;
    let mut blocks = file.make_ground(None);
    for &[x, z] in pillars {
        for y in 4..4 + high {
            for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                blocks.set([x + dx, y, z + dz], 3);
            }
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
    let mut world = World::new();
    let look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    let field = world.spawn((BlockWorld::new(blocks, &faces, 1.0), look, Transform::default()));
    let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    world.spawn((Camera::default(), Transform::new(Vec3::new(32.0, 44.0, 32.0), down, Vec3::ONE)));
    for &at in torches {
        world.spawn((Light::point(Vec3::new(1.0, 0.85, 0.6), 80.0, 14.0), Transform::from_position(at)));
    }
    world.insert_resource(Sky { ambient: 0.0, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    let mut post = PostProcess { anti_aliasing, ..PostProcess::neutral() };
    post.ambient_occlusion.enabled = false;
    world.insert_resource(post);
    (world, field)
}

fn renderer_caching(caching: bool) -> Option<Renderer> {
    let mut renderer = renderer()?;
    renderer.set_view_options(voxear_render::ViewOptions { local_shadow_cache: caching, ..Default::default() });
    Some(renderer)
}

#[test]
fn a_torch_shadows_the_blocks_round_it_and_the_shadow_follows_a_block_edit() {
    let torch = Vec3::new(28.0, 7.0, 33.0);
    let Some(mut renderer) = renderer_caching(true) else { return };
    let (mut world, field) = torchlit_field(&mut renderer, &[[32, 32]], 8, &[torch]);
    let before = render(&mut renderer, &world, 24);
    keep_image("torch and pillar.png", &before);
    let brightness = |pixels: &[u8], x: f32, z: f32| {
        let (px, py) = from_above(40.0, x, z);
        rgb_at(pixels, px, py).iter().sum::<i32>()
    };
    // As far from the torch to its west as the pillar's shadow is to its east, where nothing is in the way.
    let (shadowed, open) = (brightness(&before, 35.5, 33.0), brightness(&before, 20.5, 33.0));
    assert!(open > 40, "the torch lights the grass: {open}");
    assert!(shadowed * 3 < open, "the pillar shadows the grass behind it from the torch: {shadowed} against {open}");

    // The pillar dug away: its shadow goes the frame its chunk's faces come.
    let dug: Vec<([i32; 3], u16)> =
        (4..12).flat_map(|y| [(32, 32), (33, 32), (32, 33), (33, 33)].map(|(x, z)| ([x, y, z], 0))).collect();
    world.get_mut::<BlockWorld>(field).unwrap().set_blocks(dug);
    let after = render(&mut renderer, &world, 3);
    keep_image("torch, the pillar dug away.png", &after);
    let lit = brightness(&after, 35.5, 33.0);
    assert!(lit * 4 > open * 3, "lit where the pillar's shadow was: {lit} against {open}");
    // Drawn whole, with no pillar ever there.
    let Some(mut whole) = renderer_caching(false) else { return };
    let (never, _) = torchlit_field(&mut whole, &[], 8, &[torch]);
    let expected = render(&mut whole, &never, 3);
    let apart = after.iter().zip(&expected).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
    assert!(apart <= 3, "as with no pillar, but for the dither: {apart} apart");
}

/// The local shadow passes' GPU time over a field of 64 pillars lit by
/// eight torches, each pass's least over 60 frames, summed. Not run with the
/// rest: `cargo test -p voxear_render --test blocks -- --ignored --nocapture torch_shadow_timings`.
fn torch_shadow_time(caching: bool) -> Option<(f32, Vec<(String, f32)>)> {
    let mut renderer = renderer_caching(caching)?;
    let pillars: Vec<[i32; 2]> = (0..8).flat_map(|i| (0..8).map(move |j| [4 + i * 7, 4 + j * 7])).collect();
    let torches: Vec<Vec3> =
        (0..8).map(|t| Vec3::new(8.5 + (t % 4) as f32 * 14.0, 7.0, 15.5 + (t / 4) as f32 * 28.0)).collect();
    let (world, _) = torchlit_field(&mut renderer, &pillars, 6, &torches);
    let mut time = 0.0;
    let mut least: Vec<(String, f32)> = Vec::new();
    for frame in 0..100 {
        time += 1.0 / 60.0;
        renderer.render(&world, time).expect("frame renders");
        if frame < 40 {
            continue;
        }
        for (name, ms) in renderer.timings() {
            match least.iter_mut().find(|(known, _)| known == name) {
                Some((_, kept)) => *kept = kept.min(*ms),
                None => least.push((name.clone(), *ms)),
            }
        }
    }
    let local: Vec<(String, f32)> = least.into_iter().filter(|(name, _)| name.contains("ocal shadow")).collect();
    Some((local.iter().map(|(_, ms)| ms).sum(), local))
}

#[test]
#[ignore]
fn torch_shadow_timings() {
    let (Some((whole, whole_passes)), Some((kept, kept_passes))) = (torch_shadow_time(false), torch_shadow_time(true))
    else {
        return;
    };
    println!("drawn whole every frame: {whole:.3} ms {whole_passes:?}");
    println!("what stands still kept:  {kept:.3} ms {kept_passes:?}");
}

#[test]
fn a_world_too_large_to_upload_in_a_frame_comes_over_several_the_old_one_drawn_till_it_is_whole() {
    use voxear_terrain::blocks::BlockMap;
    let Some(mut renderer) = renderer() else { return };
    // A field 64 m a side, seen from above.
    let mut file = BlockFile::default();
    file.ground.size = [64, 64];
    file.ground.height = 4;
    let (_, faces) = file.faces();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    let look = BlockLook {
        material,
        surfaces: Arc::from([]),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    let mut world = World::new();
    let field = world.spawn((BlockWorld::new(file.make_ground(None), &faces, 1.0), look, Transform::default()));
    let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    world.spawn((Camera::default(), Transform::new(Vec3::new(32.0, 80.0, 32.0), down, Vec3::ONE)));
    render(&mut renderer, &world, 2);
    // What is drawn, leaving out how many draws it takes, which far chunks go late and which the GPU found hidden:
    // those change from frame to frame as it finds which far chunks it sees.
    let drawn = |renderer: &Renderer| voxear_render::BlockCounts {
        draws: 0,
        late_triangles: 0,
        hidden_draws: 0,
        hidden_triangles: 0,
        ..renderer.stats().blocks
    };
    let old = drawn(&renderer);
    // Made again of blocks half the size, every other one: about 38 MB of faces, more than a frame uploads.
    let mut checks = BlockMap::default();
    for x in 0..128 {
        for y in 0..96 {
            for z in (0..128).filter(|z| (x + y + z) % 2 == 0) {
                checks.set([x, y, z], 3);
            }
        }
    }
    world.insert(field, BlockWorld::new(checks, &faces, 0.5));
    let counts: Vec<_> = (0..8)
        .map(|_| {
            render(&mut renderer, &world, 1);
            drawn(&renderer)
        })
        .collect();
    // The field drawn while the new world comes, then the new world whole, the same each frame after.
    let arrived = counts.iter().position(|counts| *counts != old).expect("the new world drawn");
    assert!(arrived >= 2, "came in {} frames: {counts:?}", arrived + 1);
    assert!(counts[arrived..].windows(2).all(|two| two[0] == two[1]), "whole once drawn: {counts:?}");
    assert!(counts[arrived].triangles > old.triangles * 10, "{:?} against {old:?}", counts[arrived]);
}

#[test]
fn a_chunk_dug_out_to_air_stops_being_drawn_while_far_chunks_still_stream_in() {
    use std::collections::HashMap;
    use voxear_terrain::blocks::{BlockMap, mesh::mesh_chunk};
    use voxear_terrain::{WorldBudget, WorldQuality};
    let Some(mut renderer) = renderer() else { return };
    // A stone floor over one chunk, and a slab of grass over it in the chunk above, alone in that chunk.
    let file = BlockFile::default();
    let (looks, faces) = file.faces();
    let mut blocks = BlockMap::default();
    for z in 0..32 {
        for x in 0..32 {
            blocks.set([x, 0, z], 3);
        }
    }
    let slab: Vec<[i32; 3]> = (8..24).flat_map(|x| (8..24).map(move |z| [x, 40, z])).collect();
    for &at in &slab {
        blocks.set(at, 1);
    }
    // Far chunks of every other block, each nearly a megabyte of faces, off to the side out of sight.
    let mut checks = BlockMap::default();
    for x in 0..32 {
        for y in 0..32 {
            for z in (0..32).filter(|z| (x + y + z) % 2 == 0) {
                checks.set([x, y, z], 3);
            }
        }
    }
    let far = mesh_chunk(&checks, [0, 0, 0], &faces);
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
    let mut world = World::new();
    let look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    let field = world.spawn((BlockWorld::new(blocks, &faces, 1.0), look, Transform::default()));
    // A megabyte of chunks a frame.
    world.insert_resource(WorldBudget { quality: WorldQuality::Custom, upload: 1, ..WorldBudget::default() });
    // Straight down from 90 m over the slab's middle.
    let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    world.spawn((Camera::default(), Transform::new(Vec3::new(16.0, 91.0, 16.0), down, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 1.0, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    let green = |[r, g, b]: [i32; 3]| g > r + 10 && g > b + 10;
    let middle = |pixels: &[u8]| rgb_at(pixels, WIDTH / 2, HEIGHT / 2);
    let before = render(&mut renderer, &world, 2);
    assert!(green(middle(&before)), "the slab's grass first: {:?}", middle(&before));
    // The slab dug out, its chunk left with no faces, while more far chunks than a frame takes come every frame,
    // as they do while a world without end is still making its far view.
    world.get_mut::<BlockWorld>(field).unwrap().set_blocks(slab.iter().map(|&at| (at, 0)));
    assert!(!world.get::<BlockWorld>(field).unwrap().meshes.contains_key(&[0, 1, 0]), "the slab's chunk has no faces");
    let mut pixels = Vec::new();
    for _ in 0..6 {
        let streaming: HashMap<[i32; 4], Arc<_>> =
            (0..4).map(|i| ([1, 4 + i, 0, 4], Arc::new(far.clone()))).collect();
        world.get_mut::<BlockWorld>(field).unwrap().far = Arc::new(streaming);
        pixels = render(&mut renderer, &world, 1);
    }
    keep_image("blocks dug out while streaming.png", &pixels);
    assert!(!green(middle(&pixels)), "the stone floor under where the slab was: {:?}", middle(&pixels));
}

#[test]
fn a_coarser_chunk_of_a_world_without_end_is_drawn_twice_as_large() {
    use std::collections::HashMap;
    use voxear_terrain::blocks::{BlockMap, mesh::mesh_chunk};
    let Some(mut renderer) = renderer() else { return };
    // A floor a block thick over one chunk, its own at (0, 0, 0), and the same as a level-1 chunk at (1, 0, 0):
    // 32 m of floor from 0, and 64 m of coarser floor from 64 m, its chunks being twice as large.
    let file = BlockFile::default();
    let (looks, faces) = file.faces();
    let mut floor = BlockMap::default();
    for z in 0..32 {
        for x in 0..32 {
            floor.set([x, 0, z], 3);
        }
    }
    let mut world_blocks = BlockWorld::new(floor.clone(), &faces, 1.0);
    let mut moved = BlockMap::default();
    for z in 0..32 {
        for x in 0..32 {
            moved.set([32 + x, 0, z], 1);
        }
    }
    let coarse = mesh_chunk(&moved, [1, 0, 0], &faces);
    world_blocks.far = Arc::new(HashMap::from([([1, 1, 0, 0], Arc::new(coarse))]));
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
    let mut world = World::new();
    let look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    world.spawn((world_blocks, look, Transform::default()));
    // Straight down from 90 m over (64, ·, 16): +x to the right.
    let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    world.spawn((Camera::default(), Transform::new(Vec3::new(64.0, 91.0, 16.0), down, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 1.0, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    let pixels = render(&mut renderer, &world, 3);
    keep_image("blocks coarse.png", &pixels);
    // Seen from 90 m, the view is about 52 m half across: x from 12 to 116.
    let half = (30f32).to_radians().tan() * 90.0 * WIDTH as f32 / HEIGHT as f32;
    let column = |x: f32| ((x - 64.0) / half * 0.5 + 0.5) * WIDTH as f32;
    let at = |x: f32| rgb_at(&pixels, column(x) as u32, HEIGHT / 2);
    let green = |[r, g, b]: [i32; 3]| g > r + 10 && g > b + 10;
    assert!(!green(at(20.0)), "its own chunk: stone");
    assert!(!green(at(50.0)), "nothing between");
    assert!(
        green(at(70.0)) && green(at(110.0)),
        "the coarser chunk's grass, 64 m wide: {:?} {:?}",
        at(70.0),
        at(110.0)
    );
}

#[test]
fn a_world_drawn_smooth_is_a_round_hill_its_top_and_sides_blended_with_no_gaps_between_chunks() {
    use voxear_terrain::blocks::{
        BlockMap,
        chunk::{AIR, fill_of},
        file::BlockKind,
    };
    let Some(mut renderer) = renderer() else { return };
    // One kind of block, its top one surface and its sides another.
    let mut file = BlockFile { smooth: true, ..BlockFile::default() };
    file.blocks = vec![BlockKind { top: Some("Top".into()), material: Some("Sides".into()), ..BlockKind::default() }];
    // Ground 4 blocks up, 64 a side, and a round hill 20 higher in its middle, steepest 11.5 m out, at 57 degrees.
    let height = |x: f32, z: f32| {
        let away = ((x - 32.0).powi(2) + (z - 32.0).powi(2)) / (20.0f32 * 20.0);
        4.0 + 20.0 * (1.0 - away).max(0.0).powi(2)
    };
    let mut blocks = BlockMap::default();
    for z in 0..64 {
        for x in 0..64 {
            let surface = height(x as f32 + 0.5, z as f32 + 0.5);
            for y in 0..(surface.ceil() as i32 + 1) {
                let depth = surface - (y as f32 + 0.5);
                let block = if depth > 0.0 { 1 } else { AIR };
                blocks.set_cell([x, y, z], block, fill_of(depth, depth > 0.0));
            }
        }
    }
    let (looks, faces) = file.faces();
    assert_eq!((faces[1].top, faces[1].sides, faces[1].bottom), (0, 1, 1));
    let surfaces: Vec<SurfaceLook> = looks
        .iter()
        .map(|look| {
            // Its top green, its sides brown.
            let color = if look.material.as_deref() == Some("Top") { [0.2, 0.6, 0.15] } else { [0.5, 0.3, 0.15] };
            let [r, g, b] = color;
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
    let mut world = World::new();
    let look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    world.spawn((BlockWorld::made(blocks, &faces, 1.0, true), look, Transform::default()));
    let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    world.spawn((Camera::default(), Transform::new(Vec3::new(32.0, 44.0, 32.0), down, Vec3::ONE)));
    // The sun in the west (-x), shining east.
    let towards_sun = Vec3::new(-40f32.to_radians().cos(), 40f32.to_radians().sin(), 0.0);
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    let pixels = render(&mut renderer, &world, 4);
    keep_image("blocks smooth hill.png", &pixels);
    // Seen from 44 m: a point on the ground below, as far below the camera as the ground there.
    let at = |x: f32, z: f32| {
        let (px, py) = from_above(44.0 - height(x, z), x, z);
        rgb_at(&pixels, px, py)
    };
    let green = |[r, g, b]: [i32; 3]| g > r + 10 && g > b;
    let brown = |[r, g, b]: [i32; 3]| r > g + 10 && g > b;
    assert!(green(at(32.0, 32.0)), "the hill's flat top: {:?}", at(32.0, 32.0));
    assert!(green(at(4.0, 50.0)), "the flat ground: {:?}", at(4.0, 50.0));
    // Its steepest side facing the sun: its sides' surface.
    assert!(brown(at(20.5, 32.0)), "the hill's steep side: {:?}", at(20.5, 32.0));
    // Lit on the side facing the sun, darker away from it.
    let brightness = |x: f32, z: f32| at(x, z).iter().sum::<i32>();
    assert!(brightness(22.0, 32.0) > brightness(42.0, 32.0), "lit from the west");
    // Across where its chunks meet (x 32 and z 32, down the middle of the view), ground everywhere, never the sky.
    let sky = |[r, g, b]: [i32; 3]| b > r + 15 && b > g + 5;
    for y in HEIGHT / 8..HEIGHT * 7 / 8 {
        for x in [WIDTH / 2 - 1, WIDTH / 2] {
            assert!(!sky(rgb_at(&pixels, x, y)), "a gap at ({x}, {y}): {:?}", rgb_at(&pixels, x, y));
        }
    }
    for x in WIDTH / 8..WIDTH * 7 / 8 {
        for y in [HEIGHT / 2 - 1, HEIGHT / 2] {
            assert!(!sky(rgb_at(&pixels, x, y)), "a gap at ({x}, {y}): {:?}", rgb_at(&pixels, x, y));
        }
    }
}

/// A hollow ball of smooth ground round the corner eight chunks share, its
/// shell five blocks thick, under a bright sun and sky, seen from inside;
/// with `gi`, its bounced light traced against the chunks' meshes for rays.
/// None where the GPU cannot trace rays.
fn hollow_ball_render(gi: bool) -> Option<Vec<u8>> {
    use voxear_render::GlobalIllumination;
    use voxear_terrain::blocks::{
        BlockMap,
        file::BlockKind,
        smooth::{Ball, ball},
    };
    let mut renderer = renderer()?;
    if !renderer.gpu().ray_tracing {
        eprintln!("skipping: this GPU has no ray tracing");
        return None;
    }
    let mut file = BlockFile { smooth: true, ..BlockFile::default() };
    file.blocks = vec![BlockKind::default()];
    let (looks, faces) = file.faces();
    let mut blocks = BlockMap::default();
    for (radius, does) in [(14.0, Ball::Add(1)), (9.0, Ball::Take)] {
        for (at, block, fill) in ball(&blocks, [32.0; 3], radius, does, &faces) {
            blocks.set_cell(at, block, fill);
        }
    }
    let pale = renderer.add_material(&MaterialDesc { base_color: [0.8, 0.8, 0.8, 1.0], ..MaterialDesc::default() });
    let pale = pale.unwrap();
    let surfaces: Vec<SurfaceLook> = looks
        .iter()
        .map(|_| SurfaceLook {
            material: pale,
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
        })
        .collect();
    let mut world = World::new();
    let look = BlockLook {
        material: pale,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    world.spawn((BlockWorld::made(blocks, &faces, 1.0, true), look, Transform::default()));
    world.spawn((Camera::default(), Transform::new(Vec3::new(32.0, 30.0, 32.0), Quat::IDENTITY, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.8, 0.5).normalize());
    world.spawn((Light::directional(Vec3::ONE, 8.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky::default());
    let mut post = PostProcess::neutral();
    post.anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, sharpness: 0.0, ..AntiAliasing::default() };
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    post.global_illumination = GlobalIllumination { enabled: gi, probe_spacing: 0.5, ..GlobalIllumination::default() };
    world.insert_resource(post);
    Some(render(&mut renderer, &world, 30))
}

#[test]
fn no_bounced_light_leaks_into_a_hollow_ball_of_smooth_ground_between_its_chunks() {
    let (Some(open_sky), Some(traced)) = (hollow_ball_render(false), hollow_ball_render(true)) else { return };
    keep_image("blocks hollow ball plain sky.png", &open_sky);
    keep_image("blocks hollow ball gi.png", &traced);
    let mean = |pixels: &[u8]| {
        pixels.chunks(4).map(|p| f32::from(p[0]) + f32::from(p[1]) + f32::from(p[2])).sum::<f32>()
            / (pixels.len() / 4 * 3) as f32
    };
    let (lit, dark) = (mean(&open_sky), mean(&traced));
    assert!(lit > 20.0, "without GI, the plain sky light reaches inside: {lit:.1}");
    assert!(dark < 1.0, "with GI, nothing does: {dark:.2}");
}

/// A floor of blocks 48 a side, its faces `floor`'s colour, with a white
/// wall of blocks 16 long and 6 high standing on it across its middle, seen
/// from 7 m in front of the wall, with GI. The sun, from +x, lights the
/// floor and the wall's ends alone: the wall's side towards the camera is
/// lit by the sky and by what the floor bounces onto it. None where the GPU
/// cannot trace rays.
fn bounce_off_floor_render(floor: [f32; 3]) -> Option<Vec<u8>> {
    use voxear_render::GlobalIllumination;
    use voxear_terrain::blocks::{BlockFaces, BlockMap};
    let mut renderer = renderer()?;
    if !renderer.gpu().ray_tracing {
        eprintln!("skipping: this GPU has no ray tracing");
        return None;
    }
    let mut blocks = BlockMap::default();
    for z in 0..48 {
        for x in 0..48 {
            blocks.set([x, 0, z], 1);
        }
    }
    for y in 1..7 {
        for x in 16..32 {
            blocks.set([x, y, 24], 2);
        }
    }
    // The floor's faces drawn with surface 0, the wall's with surface 1.
    let faces = [BlockFaces::default(), BlockFaces::new(0, 0, 0), BlockFaces::new(1, 1, 1)];
    let mut surface = |[r, g, b]: [f32; 3]| SurfaceLook {
        material: renderer
            .add_material(&MaterialDesc { base_color: [r, g, b, 1.0], ..MaterialDesc::default() })
            .unwrap(),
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
    };
    let surfaces = [surface(floor), surface([0.9; 3])];
    // Where a face has no surface of its own: grey, as every face bounced before its surface's colour did.
    let plain = renderer.add_material(&MaterialDesc { base_color: [0.5, 0.5, 0.5, 1.0], ..MaterialDesc::default() });
    let look = BlockLook {
        material: plain.unwrap(),
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    let mut world = World::new();
    world.spawn((BlockWorld::new(blocks, &faces, 1.0), look, Transform::default()));
    world.spawn((Camera::default(), Transform::new(Vec3::new(24.0, 3.0, 17.0), Quat::IDENTITY, Vec3::ONE)));
    let towards_sun = Vec3::new(1.0, 1.2, 0.0).normalize();
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky::default());
    let mut post = PostProcess::neutral();
    post.anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, sharpness: 0.0, ..AntiAliasing::default() };
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    post.global_illumination =
        GlobalIllumination { enabled: true, probe_spacing: 0.5, ..GlobalIllumination::default() };
    world.insert_resource(post);
    Some(render(&mut renderer, &world, 34))
}

#[test]
fn bounced_light_off_a_floor_of_blocks_tints_a_white_wall_its_colour() {
    let (Some(green), Some(grey)) = (bounce_off_floor_render([0.1, 0.6, 0.1]), bounce_off_floor_render([0.4; 3]))
    else {
        return;
    };
    keep_image("blocks bounce off a green floor.png", &green);
    keep_image("blocks bounce off a grey floor.png", &grey);
    // How much greener than red and blue the wall's side is low down, nearest the floor, and how bright.
    let wall = |pixels: &[u8]| {
        let patch: Vec<[i32; 3]> = (195..235).flat_map(|y| (220..420).map(move |x| rgb_at(pixels, x, y))).collect();
        let greener = patch.iter().map(|[r, g, b]| g - (r + b) / 2).sum::<i32>() / patch.len() as i32;
        let bright = patch.iter().map(|rgb| rgb.iter().sum::<i32>()).sum::<i32>() / patch.len() as i32;
        (greener, bright)
    };
    let ((green_tint, green_bright), (grey_tint, grey_bright)) = (wall(&green), wall(&grey));
    eprintln!("wall over green: {green_tint} greener, {green_bright} bright; over grey: {grey_tint}, {grey_bright}");
    assert!(grey_bright > 30, "the wall's side is lit, by the sky and the floor: {grey_bright}");
    assert!(green_tint > grey_tint + 8, "a green floor bounces green: {green_tint} against {grey_tint}");
    assert!(grey_tint.abs() <= 4, "a grey floor bounces no colour: {grey_tint}");
}

/// A white floor of blocks seen from head height looking along +z and a little down, with a red wall of blocks
/// behind the camera, out of view, lit by a low sun ahead, under a dim sky so bounced light shows; with GI. The wall
/// is drawn with a picture cut out where its alpha, all `alpha` over, is under a half, where there is one. None where
/// the GPU cannot trace rays.
fn bounce_off_a_wall_behind(alpha: Option<u8>) -> Option<Vec<u8>> {
    use voxear_render::GlobalIllumination;
    use voxear_terrain::blocks::{BlockFaces, BlockMap};
    let mut renderer = renderer()?;
    if !renderer.gpu().ray_tracing {
        eprintln!("skipping: this GPU has no ray tracing");
        return None;
    }
    let mut blocks = BlockMap::default();
    for z in 0..48 {
        for x in 0..48 {
            blocks.set([x, 0, z], 1);
        }
    }
    for y in 1..7 {
        for x in 16..32 {
            blocks.set([x, y, 12], 2);
        }
    }
    let faces = [
        BlockFaces::default(),
        BlockFaces::new(0, 0, 0),
        BlockFaces { see_through: alpha.is_some(), ..BlockFaces::new(1, 1, 1) },
    ];
    let picture = alpha.map(|alpha| {
        let rgba: Vec<u8> = (0..16).flat_map(|_| [255, 255, 255, alpha]).collect();
        let source = voxear_render::TextureSource { name: "holes", width: 4, height: 4, rgba: &rgba, srgb: true };
        renderer.add_texture(&source).unwrap()
    });
    let mut surface = |desc: MaterialDesc| SurfaceLook {
        material: renderer.add_material(&desc).unwrap(),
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
    };
    let white = surface(MaterialDesc { base_color: [0.9, 0.9, 0.9, 1.0], ..MaterialDesc::default() });
    let red = surface(MaterialDesc {
        base_color: [0.9, 0.05, 0.05, 1.0],
        base_color_texture: picture,
        alpha_cutoff: alpha.map(|_| 0.5),
        ..MaterialDesc::default()
    });
    let plain = renderer.add_material(&MaterialDesc { base_color: [0.5, 0.5, 0.5, 1.0], ..MaterialDesc::default() });
    let look = BlockLook {
        material: plain.unwrap(),
        surfaces: Arc::from([white, red]),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    let mut world = World::new();
    world.spawn((BlockWorld::new(blocks, &faces, 1.0), look, Transform::default()));
    let eye = Transform::new(Vec3::new(24.0, 2.5, 13.5), Quat::from_rotation_x(0.6), Vec3::ONE);
    world.spawn((Camera::default(), eye));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -0.25, -1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.2, ..Sky::default() });
    let mut post = PostProcess::neutral();
    post.anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, sharpness: 0.0, ..AntiAliasing::default() };
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    post.global_illumination =
        GlobalIllumination { enabled: true, probe_spacing: 0.5, ..GlobalIllumination::default() };
    world.insert_resource(post);
    Some(render(&mut renderer, &world, 34))
}

#[test]
fn bounced_light_passes_through_the_holes_of_blocks_seen_through() {
    let Some(solid) = bounce_off_a_wall_behind(None) else { return };
    let clear = bounce_off_a_wall_behind(Some(0)).unwrap();
    let filled = bounce_off_a_wall_behind(Some(255)).unwrap();
    keep_image("blocks bounce wall solid.png", &solid);
    keep_image("blocks bounce wall clear.png", &clear);
    keep_image("blocks bounce wall cut out filled.png", &filled);
    // How much redder than green and blue the floor in view is.
    let red = |pixels: &[u8]| {
        let patch: Vec<[i32; 3]> =
            (HEIGHT / 3..HEIGHT).flat_map(|y| (WIDTH / 4..WIDTH * 3 / 4).map(move |x| rgb_at(pixels, x, y))).collect();
        patch.iter().map(|[r, g, b]| r - (g + b) / 2).sum::<i32>() as f32 / patch.len() as f32
    };
    let (solid, clear, filled) = (red(&solid), red(&clear), red(&filled));
    eprintln!("floor redder by {solid:.1} with a solid wall, {clear:.1} with one clear all over, {filled:.1} cut out but filled");
    // A wall of blocks bounces red onto the floor; one whose picture is clear all over lets the rays through, and
    // bounces none; one cut out whose picture is solid bounces as a plain one does.
    assert!(solid > 3.0, "a red wall behind bounces red: {solid:.1}");
    assert!(clear < solid * 0.3, "rays pass through a clear wall: {clear:.1} against {solid:.1}");
    assert!((filled - solid).abs() < solid * 0.3, "a cut-out wall with no holes is a wall: {filled:.1} against {solid:.1}");
}

#[test]
fn water_blocks_are_drawn_over_the_ground_under_them_which_shows_through_tinted() {
    use voxear_terrain::blocks::{
        BlockMap,
        chunk::{AIR, BlockId},
        file::BlockKind,
    };
    let Some(mut renderer) = renderer() else { return };
    // Grass 4 blocks up, 64 a side, and a pit 24 blocks a side and 3 deep in its middle, its floor stone in the west
    // and grass in the east; then the same pit full of water.
    let mut file = BlockFile::default();
    file.ground.size = [64, 64];
    file.ground.height = 4;
    file.blocks.push(BlockKind { water: true, ..BlockKind::colored("Water", [0.04, 0.46, 0.33]) });
    let water = file.blocks.len() as BlockId;
    let mut dug = file.make_ground(None);
    for z in 20..44 {
        for x in 20..44 {
            for y in 1..4 {
                dug.set([x, y, z], AIR);
            }
            dug.set([x, 0, z], if x < 32 { 3 } else { 1 });
        }
    }
    let mut flooded = dug.clone();
    for z in 20..44 {
        for x in 20..44 {
            for y in 1..4 {
                flooded.set([x, y, z], water);
            }
        }
    }
    let (looks, faces) = file.faces();
    assert!(faces[usize::from(water)].water);
    let surfaces: Vec<SurfaceLook> = looks
        .iter()
        .map(|look| {
            // Linear, as the engine makes a colour's material.
            let linear = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
            let [r, g, b] = look.color.map(linear);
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
    let mut draw = |blocks: BlockMap, name: &str| {
        let mut world = World::new();
        world.spawn((BlockWorld::new(blocks, &faces, 1.0), look.clone(), Transform::default()));
        // Straight down onto its middle from 40 m over the grass, the sun high in the west.
        let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        world.spawn((Camera::default(), Transform::new(Vec3::new(32.0, 44.0, 32.0), down, Vec3::ONE)));
        let towards_sun = Vec3::new(-60f32.to_radians().cos(), 60f32.to_radians().sin(), 0.2).normalize();
        let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
        world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
        world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
        let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
        world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
        let pixels = render(&mut renderer, &world, 4);
        keep_image(name, &pixels);
        move |x: f32, z: f32| {
            let (px, py) = from_above(40.0, x, z);
            rgb_at(&pixels, px, py)
        }
    };
    let dry = draw(dug, "blocks pit.png");
    let wet = draw(flooded, "blocks water.png");
    let apart = |a: [i32; 3], b: [i32; 3]| (0..3).map(|i| (a[i] - b[i]).abs()).sum::<i32>();
    // The grass round the pit as it was.
    for (x, z) in [(10.0, 40.0), (54.0, 24.0)] {
        assert!(apart(dry(x, z), wet(x, z)) < 24, "the grass at ({x}, {z}): {:?} and {:?}", dry(x, z), wet(x, z));
    }
    // Over the pit's floor, the water drawn over it, bluer.
    let blue = |[r, _, b]: [i32; 3]| b - r;
    for (x, z) in [(25.0, 32.0), (39.0, 30.0)] {
        let (before, after) = (dry(x, z), wet(x, z));
        assert!(apart(before, after) > 20, "water over ({x}, {z}): {before:?} and {after:?}");
        assert!(blue(after) > blue(before) + 8, "bluer under water: {before:?} and {after:?}");
    }
    // And the floor under it seen through it: its stone and its grass still apart.
    let (stone, grass) = (wet(25.0, 32.0), wet(39.0, 30.0));
    assert!(apart(stone, grass) > 20, "the floor through the water: {stone:?} and {grass:?}");
    assert!(grass[1] - grass[0] > stone[1] - stone[0], "greener over the grass: {grass:?} and {stone:?}");
}

#[test]
fn flowing_water_is_drawn_as_high_as_it_stands_lower_the_further_it_runs() {
    use voxear_terrain::blocks::{BlockMap, file::BlockKind};
    let Some(mut renderer) = renderer() else { return };
    // A ledge of stone a block wide along x, a source on it near one end, run out along it and spilling off its sides.
    let mut file = BlockFile { blocks: vec![BlockKind::colored("Stone", [0.5; 3])], ..BlockFile::default() };
    file.blocks.push(BlockKind { water: true, ..BlockKind::colored("Water", [0.04, 0.46, 0.33]) });
    let (looks, faces) = file.faces();
    let mut ledge = BlockMap::default();
    for x in 0..24 {
        ledge.set([x, 0, 1], 1);
    }
    let mut blocks = BlockWorld::new(ledge, &faces, 1.0);
    blocks.set_blocks([([2, 1, 1], 2)]);
    for _ in 0..60 {
        blocks.flow();
    }
    assert!(blocks.flowing.is_empty(), "settled");
    let linear = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    let surfaces: Vec<SurfaceLook> = looks
        .iter()
        .map(|look| {
            let [r, g, b] = look.color.map(linear);
            let material = MaterialDesc { base_color: [r, g, b, 1.0], ..MaterialDesc::default() };
            SurfaceLook {
                material: renderer.add_material(&material).unwrap(),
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
    let mut world = World::new();
    let look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    world.spawn((blocks, look, Transform::default()));
    // From in front, level with the water, looking along +z: +x to the right.
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(6.0, 1.5, -6.0))));
    let towards_sun = Vec3::new(-0.3, 0.8, -0.5).normalize();
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    let pixels = render(&mut renderer, &world, 4);
    keep_image("blocks flowing.png", &pixels);
    // Where a point on the plane z = 0, the front of the water spilt off the ledge, lands on screen.
    let at = |x: f32, y: f32| {
        let (half, aspect) = ((30f32).to_radians().tan() * 6.0, WIDTH as f32 / HEIGHT as f32);
        let (u, v) = ((x - 6.0) / (half * aspect), (y - 1.5) / half);
        rgb_at(&pixels, ((u + 1.0) * 0.5 * WIDTH as f32) as u32, ((1.0 - v) * 0.5 * HEIGHT as f32) as u32)
    };
    let apart = |a: [i32; 3], b: [i32; 3]| (0..3).map(|i| (a[i] - b[i]).abs()).sum::<i32>();
    // Beside the source it stands seven eighths of a block up; six blocks on, an eighth, the sky above it.
    let (near, far, far_low) = (at(2.5, 1.6), at(8.5, 1.6), at(8.5, 1.06));
    // The sky at the same height, past where the water reaches.
    let sky = at(11.5, 1.6);
    assert!(apart(far, sky) < 16, "nothing over the far water at 1.6: {far:?} against the sky's {sky:?}");
    assert!(apart(near, sky) > 30, "water near the source at 1.6: {near:?} against the sky's {sky:?}");
    assert!(apart(far_low, sky) > 30, "the far water low down: {far_low:?} against the sky's {sky:?}");
}

/// Grass 4 blocks up, 64 a side, with a pit 24 blocks a side and 3 deep in its middle, its floor sand, full of
/// water to the grass's top, but for a pillar of stone as high as the water in each of the columns `pillars`; and the
/// look it is drawn with, the sun high in the west.
fn pond(renderer: &mut Renderer, pillars: &[[i32; 2]]) -> World {
    use voxear_terrain::blocks::{chunk::BlockId, file::BlockKind};
    let mut file = BlockFile::default();
    file.ground.size = [64, 64];
    file.ground.height = 4;
    file.blocks.push(BlockKind::colored("Sand", [0.86, 0.78, 0.55]));
    let sand = file.blocks.len() as BlockId;
    file.blocks.push(BlockKind { water: true, ..BlockKind::colored("Water", [0.04, 0.46, 0.33]) });
    let water = file.blocks.len() as BlockId;
    let mut blocks = file.make_ground(None);
    for z in 20..44 {
        for x in 20..44 {
            blocks.set([x, 0, z], sand);
            for y in 1..4 {
                blocks.set([x, y, z], if pillars.contains(&[x, z]) { 3 } else { water });
            }
        }
    }
    let (looks, faces) = file.faces();
    let surfaces: Vec<SurfaceLook> = looks
        .iter()
        .map(|look| {
            // Linear, as the engine makes a colour's material.
            let linear = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
            let [r, g, b] = look.color.map(linear);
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
    world.spawn((BlockWorld::new(blocks, &faces, 1.0), look, Transform::default()));
    let towards_sun = Vec3::new(-60f32.to_radians().cos(), 60f32.to_radians().sin(), 0.2).normalize();
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    world
}

#[test]
fn the_bed_under_water_blocks_is_lit_the_same_with_the_camera_near_the_water_as_far_from_it() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = pond(&mut renderer, &[]);
    // Straight down onto the pond's middle: from 2.6 m over the water, then from 1.5 m, where the camera is near
    // enough for the water round it to be a body for the view under it.
    let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    let camera = world.spawn((Camera::default(), Transform::default()));
    let mut seen = |world: &mut World, over: f32, name: &str| {
        world.insert(camera, Transform::new(Vec3::new(32.0, 4.0 + over, 32.0), down, Vec3::ONE));
        let pixels = render(&mut renderer, world, 8);
        keep_image(name, &pixels);
        // The bed under the middle of the picture, and a little to each side of it.
        [(0, 0), (-40, 10), (50, -30)]
            .map(|(dx, dy)| rgb_at(&pixels, (WIDTH as i32 / 2 + dx) as u32, (HEIGHT as i32 / 2 + dy) as u32))
    };
    let far = seen(&mut world, 2.6, "blocks pond from far.png");
    let near = seen(&mut world, 1.5, "blocks pond from near.png");
    let apart = |a: [i32; 3], b: [i32; 3]| (0..3).map(|i| (a[i] - b[i]).abs()).sum::<i32>();
    for (far, near) in far.into_iter().zip(near) {
        assert!(apart(far, near) < 24, "the bed from far {far:?} and from near {near:?}");
    }
}

#[test]
fn water_blocks_look_the_same_inside_the_stretch_of_them_round_the_camera_as_outside_it() {
    let Some(mut renderer) = renderer() else { return };
    // Down across the pond from 1.6 m over it. A pillar to the water's top six blocks on ends the stretch of water
    // round the camera there, so the water past the pillar lies outside it; and with a pillar under the camera too,
    // out of sight, there is no such stretch at all.
    let across = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2) * Quat::from_rotation_x(30f32.to_radians());
    let mut seen = |pillars: &[[i32; 2]], name: &str| {
        let mut world = pond(&mut renderer, pillars);
        world.spawn((Camera::default(), Transform::new(Vec3::new(26.5, 5.6, 32.5), across, Vec3::ONE)));
        let pixels = render(&mut renderer, &world, 12);
        keep_image(name, &pixels);
        pixels
    };
    let with = seen(&[[32, 32]], "blocks stretch round the camera.png");
    let without = seen(&[[32, 32], [26, 32]], "blocks no stretch round the camera.png");
    // The two pictures alike all over, but for a pixel here and there of the sun's glints.
    let apart = |a: [i32; 3], b: [i32; 3]| (0..3).map(|i| (a[i] - b[i]).abs()).sum::<i32>();
    let (mut total, mut off, mut count) = (0, 0, 0);
    for y in (8..HEIGHT - 8).step_by(4) {
        for x in (8..WIDTH - 8).step_by(4) {
            let d = apart(rgb_at(&with, x, y), rgb_at(&without, x, y));
            total += d;
            off += usize::from(d > 40);
            count += 1;
        }
    }
    let mean = total as f32 / count as f32;
    assert!(mean < 6.0 && off * 200 < count, "apart by {mean:.1} a pixel, {off} of {count} by more than 40");
}

/// Grass 3 blocks up, 64 a side, a cliff of stone 10 blocks higher along its far side, a channel of water in the
/// cliff's top, three blocks wide, falling down its face into a pool a block deep at its foot, or half a block where
/// `shallow` says, drawn smooth where `smooth` says; and the look it is drawn with, the sun high in the west.
fn waterfall(renderer: &mut Renderer, shallow: bool, smooth: bool) -> World {
    use voxear_terrain::blocks::{chunk::BlockId, file::BlockKind, flow::Water};
    let mut file = BlockFile { smooth, ..BlockFile::default() };
    file.ground.size = [64, 64];
    file.ground.height = 3;
    file.blocks.push(BlockKind { water: true, ..BlockKind::colored("Water", [0.04, 0.46, 0.33]) });
    let water = file.blocks.len() as BlockId;
    let mut blocks = file.make_ground(None);
    for z in 30..44 {
        for x in 20..44 {
            for y in 3..13 {
                blocks.set([x, y, z], 3);
            }
        }
    }
    for x in 31..34 {
        // The channel in the cliff's top, the fall down its face, and under it the pool.
        for z in 30..36 {
            blocks.set([x, 12, z], water);
        }
        for y in 3..13 {
            blocks.set_cell([x, y, 29], water, Water::Falling.fill());
        }
    }
    for z in 22..30 {
        for x in 26..39 {
            match shallow {
                true => blocks.set_cell([x, 2, z], water, Water::Flowing { level: 4, up: 2 }.fill()),
                false => blocks.set([x, 2, z], water),
            }
        }
    }
    let (looks, faces) = file.faces();
    let surfaces: Vec<SurfaceLook> = looks
        .iter()
        .map(|look| {
            // Linear, as the engine makes a colour's material.
            let linear = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
            let [r, g, b] = look.color.map(linear);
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
    world.spawn((BlockWorld::made(blocks, &faces, 1.0, smooth), look, Transform::default()));
    let towards_sun = Vec3::new(-60f32.to_radians().cos(), 60f32.to_radians().sin(), -0.5).normalize();
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    world
}

#[test]
fn falling_water_runs_down_its_side_whiter_lower_down_with_foam_on_the_pool_at_its_foot() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = waterfall(&mut renderer, false, false);
    // From in front of the fall, a little above the pool, looking level at it.
    let eye = Vec3::new(32.5, 7.5, 13.0);
    world.spawn((Camera::default(), Transform::new(eye, Quat::IDENTITY, Vec3::ONE)));
    // Where a point of the world is in the picture.
    let seen = |at: Vec3| {
        let half = 30f32.to_radians().tan();
        let (x, y) = ((at.x - eye.x) / (at.z - eye.z) / half, (at.y - eye.y) / (at.z - eye.z) / half);
        ((x * HEIGHT as f32 / WIDTH as f32 + 1.0) * 0.5 * WIDTH as f32, (1.0 - y) * 0.5 * HEIGHT as f32)
    };
    // How white the picture is round a point, a few pixels each way: its least colour, as water's own is no white.
    let white = |pixels: &[u8], at: Vec3, reach: (i32, i32)| {
        let (x, y) = seen(at);
        let mut total = 0;
        let mut count = 0;
        for dy in -reach.1..=reach.1 {
            for dx in -reach.0..=reach.0 {
                let [r, g, b] = rgb_at(pixels, (x as i32 + dx) as u32, (y as i32 + dy) as u32);
                total += r.min(g).min(b);
                count += 1;
            }
        }
        total as f32 / count as f32
    };
    let mut time = 0.0;
    let mut frame = |renderer: &mut Renderer, frames: u32, name: &str| {
        for _ in 0..frames {
            time += 1.0 / 60.0;
            renderer.render(&world, time).expect("frame renders");
        }
        let pixels = renderer.read_pixels().expect("pixels").2;
        keep_image(name, &pixels);
        pixels
    };
    let first = frame(&mut renderer, 30, "blocks waterfall a.png");
    let later = frame(&mut renderer, 6, "blocks waterfall b.png");
    // The fall's face, a block under its top and a block over its foot; the cliff beside it; the pool by its foot
    // and four blocks out from it.
    let (top, low) = (Vec3::new(32.5, 11.0, 29.0), Vec3::new(32.5, 4.5, 29.0));
    let cliff = Vec3::new(26.0, 8.0, 30.0);
    let (by_foot, out) = (Vec3::new(32.5, 3.0, 28.8), Vec3::new(32.5, 3.0, 24.5));
    // Whiter a block over its foot than a block under its top, where it is still a sheet.
    let (sheet, broken) = (white(&first, top, (20, 12)), white(&first, low, (20, 12)));
    assert!(broken > sheet + 30.0, "whiter lower down: {sheet:.0} at its top, {broken:.0} over its foot");
    // Foam on the pool by its foot, and none four blocks out.
    let (churned, calm) = (white(&first, by_foot, (18, 1)), white(&first, out, (18, 3)));
    assert!(churned > calm + 40.0, "foam by its foot: {churned:.0} there, {calm:.0} out on the pool");
    // Its streaks run: a tenth of a second on its face has changed all down it, and the cliff beside it has not.
    let moved = |at: Vec3| {
        let (x, y) = seen(at);
        let mut total = 0;
        for dy in -12..=12 {
            for dx in -20..=20 {
                let (px, py) = ((x as i32 + dx) as u32, (y as i32 + dy) as u32);
                let (a, b) = (rgb_at(&first, px, py), rgb_at(&later, px, py));
                total += (0..3).map(|i| (a[i] - b[i]).abs()).sum::<i32>();
            }
        }
        total as f32 / (25.0 * 41.0)
    };
    let (high, foot, still) = (moved(top), moved(low), moved(cliff));
    assert!(high > 4.0 && foot > 8.0, "the fall's face changes as it runs: {high:.1} at its top, {foot:.1} lower");
    assert!(still < 4.0 && foot > still * 3.0, "the cliff stands still: {still:.1}");
}

#[test]
fn a_fall_in_a_smooth_world_runs_whiter_lower_down_with_foam_where_it_lands() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = waterfall(&mut renderer, false, true);
    let eye = Vec3::new(32.5, 7.5, 13.0);
    world.spawn((Camera::default(), Transform::new(eye, Quat::IDENTITY, Vec3::ONE)));
    let mut time = 0.0;
    for _ in 0..30 {
        time += 1.0 / 60.0;
        renderer.render(&world, time).expect("frame renders");
    }
    let pixels = renderer.read_pixels().expect("pixels").2;
    keep_image("blocks waterfall smooth.png", &pixels);
    // How white the picture is round a point, a few pixels each way: its least colour, as water's own is no white.
    let white = |at: Vec3, reach: (i32, i32)| {
        let half = 30f32.to_radians().tan();
        let (x, y) = ((at.x - eye.x) / (at.z - eye.z) / half, (at.y - eye.y) / (at.z - eye.z) / half);
        let (x, y) = ((x * HEIGHT as f32 / WIDTH as f32 + 1.0) * 0.5 * WIDTH as f32, (1.0 - y) * 0.5 * HEIGHT as f32);
        let mut total = 0;
        for dy in -reach.1..=reach.1 {
            for dx in -reach.0..=reach.0 {
                total += rgb_at(&pixels, (x as i32 + dx) as u32, (y as i32 + dy) as u32).into_iter().min().unwrap();
            }
        }
        total as f32 / ((2 * reach.0 + 1) * (2 * reach.1 + 1)) as f32
    };
    let (sheet, broken) = (white(Vec3::new(32.5, 11.0, 29.0), (16, 10)), white(Vec3::new(32.5, 4.5, 29.0), (16, 10)));
    assert!(broken > sheet + 25.0, "whiter lower down: {sheet:.0} at its top, {broken:.0} over its foot");
    let (churned, calm) = (white(Vec3::new(32.5, 3.0, 28.3), (16, 1)), white(Vec3::new(32.5, 3.0, 24.5), (16, 3)));
    assert!(churned > calm + 25.0, "foam by its foot: {churned:.0} there, {calm:.0} out on the pool");
}

#[test]
fn a_fall_landing_in_water_lower_than_its_block_churns_it_by_its_foot() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = waterfall(&mut renderer, true, false);
    // From in front of the fall, a little above the shallow pool, looking a little down at its foot.
    let eye = Vec3::new(32.5, 5.0, 20.0);
    let towards = (Vec3::new(32.5, 2.5, 28.0) - eye).normalize();
    let facing = Quat::from_rotation_y(towards.x.atan2(towards.z)) * Quat::from_rotation_x(-towards.y.asin());
    world.spawn((Camera::default(), Transform::new(eye, facing, Vec3::ONE)));
    let mut time = 0.0;
    for _ in 0..30 {
        time += 1.0 / 60.0;
        renderer.render(&world, time).expect("frame renders");
    }
    let pixels = renderer.read_pixels().expect("pixels").2;
    keep_image("blocks waterfall shallow.png", &pixels);
    // How white a row of the picture is across the middle third: its least colour, as water's own is no white.
    let white = |y: u32| {
        let xs = WIDTH / 3..WIDTH * 2 / 3;
        let total: i32 = xs.clone().map(|x| rgb_at(&pixels, x, y).into_iter().min().unwrap()).sum();
        total as f32 / xs.len() as f32
    };
    // Where a point of the world is, up and down the picture.
    let row = |at: Vec3| {
        let view = facing.inverse() * (at - eye);
        let half = 30f32.to_radians().tan();
        ((1.0 - view.y / view.z / half) * 0.5 * HEIGHT as f32) as u32
    };
    // The pool's top by the foot, half a block out from the fall, and four blocks out.
    let (by_foot, out) = (row(Vec3::new(32.5, 2.5, 28.5)), row(Vec3::new(32.5, 2.5, 24.5)));
    let (churned, calm) = (white(by_foot + 2), white(out));
    assert!(churned > calm + 30.0, "foam by its foot: {churned:.0} there, {calm:.0} out on the pool");
}

#[test]
fn a_camera_just_under_water_blocks_sees_air_over_one_level_waterline_and_water_under_it() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = pond(&mut renderer, &[]);
    // In the pond, 3 cm under its top, looking level along it: the near plane's top is out of the water.
    world.spawn((Camera::default(), Transform::new(Vec3::new(32.0, 3.97, 23.0), Quat::IDENTITY, Vec3::ONE)));
    // Where the near plane, 0.1 m off and 60 degrees tall, crosses the water's top: this far down the picture.
    let half = 0.1 * 30f32.to_radians().tan();
    let line = ((1.0 - 0.03 / half) * 0.5 * HEIGHT as f32) as i32;
    // Water is its own green, far from the sky's grey and blue.
    let watery = |[r, g, b]: [i32; 3]| g - r > 30 && g > b;
    let mut time = 0.0;
    for (frames, name) in
        [(20, "blocks half under a.png"), (37, "blocks half under b.png"), (53, "blocks half under c.png")]
    {
        for _ in 0..frames {
            time += 1.0 / 60.0;
            renderer.render(&world, time).expect("frame renders");
        }
        let pixels = renderer.read_pixels().expect("pixels").2;
        keep_image(name, &pixels);
        for x in [60, 200, 320, 470, 600] {
            // Air down to the waterline, a few rows off it, and water from there to the picture's foot.
            for y in (4..line - 8).step_by(6) {
                let above = rgb_at(&pixels, x, y as u32);
                assert!(!watery(above), "air over the waterline at ({x}, {y}) after {time:.2} s: {above:?}");
            }
            for y in (line + 8..HEIGHT as i32 - 4).step_by(6) {
                let under = rgb_at(&pixels, x, y as u32);
                assert!(watery(under), "water under the waterline at ({x}, {y}) after {time:.2} s: {under:?}");
            }
        }
    }
}

#[test]
fn a_smooth_world_without_end_runs_to_the_horizon_with_no_gaps_where_its_rings_meet() {
    use voxear_terrain::{
        blocks::{
            BlockMap,
            edits::BlockEdits,
            generate::BlockGenerate,
            stream::{BlockMaking, BlockStreamer},
        },
        generate::Preset,
    };
    let Some(mut renderer) = renderer() else { return };
    // Rolling hills without end, in blocks 1 m a side, near chunks out to 64 m and coarser rings to 1500 m.
    let generate = BlockGenerate { caves: 0.0, ..BlockGenerate::default() };
    let file = BlockFile { generate: Some(generate.clone()), smooth: true, ..BlockFile::default() };
    let (looks, faces) = file.faces();
    let hills = Arc::new(Preset::RollingHills.world());
    let making = BlockMaking { file, generate, world: hills.clone(), faces: faces.clone().into(), far_folder: None, far_built: Vec::new() };
    let mut blocks = BlockWorld::made(BlockMap::default(), &faces, 1.0, true);
    let (mut base, mut pending) = (Arc::new(BlockMap::default()), Arc::new(BlockEdits::default()));
    let mut streamer = BlockStreamer::default();
    let start = std::time::Instant::now();
    loop {
        streamer.update(&mut blocks, &mut base, &mut pending, making.clone(), (64.0, 1500.0), [0.0, 0.0]);
        if streamer.settled() {
            break;
        }
        assert!(start.elapsed().as_secs() < 240, "never settled");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(!blocks.far.is_empty() && blocks.far.keys().any(|key| key[0] >= 3), "rings out to the third at least");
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
    let mut world = World::new();
    let look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    world.spawn((blocks, look, Transform::default()));
    // From 40 m over the ground at the middle, looking along +x and a little down, the sun low from one side so
    // any groove or wall across the ground shows.
    let ground = hills.height_at(0.0, 0.0);
    let look = Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2) * Quat::from_rotation_x(-0.2);
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, ground + 40.0, 0.0), look, Vec3::ONE)));
    let towards_sun = Vec3::new(0.3, 0.35, 1.0).normalize();
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    // No distance haze: far ground hazed towards the sky's blue would read as sky through a gap.
    world.insert_resource(Sky { ambient: 0.3, distance_haze: 0.0, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    let pixels = render(&mut renderer, &world, 6);
    keep_image("blocks rings.png", &pixels);
    // Below the horizon, ground everywhere: no sky through a gap between rings.
    let sky = |[r, g, b]: [i32; 3]| b > r + 15 && b > g + 5;
    let mut gaps = 0;
    for y in HEIGHT * 3 / 4..HEIGHT {
        for x in 0..WIDTH {
            gaps += u32::from(sky(rgb_at(&pixels, x, y)));
        }
    }
    assert_eq!(gaps, 0, "pixels of sky through the ground");
}

#[test]
fn mountains_stand_on_the_horizon_sixteen_kilometres_off_with_no_gaps_where_the_far_views_levels_meet() {
    use voxear_terrain::{
        blocks::{
            BlockMap,
            edits::BlockEdits,
            generate::BlockGenerate,
            stream::{BlockMaking, BlockStreamer},
        },
        generate::Preset,
    };
    let Some(mut renderer) = renderer() else { return };
    // Mountains without end, in blocks 1 m a side, near chunks out to 128 m and the far view to 16 km.
    let generate = BlockGenerate { caves: 0.0, position: [2000.0, 3000.0], bottom: -600, ..BlockGenerate::default() };
    let file = BlockFile { generate: Some(generate.clone()), ..BlockFile::default() };
    let (looks, faces) = file.faces();
    let alps = Arc::new(Preset::Alpine.world());
    let making = BlockMaking { file, generate, world: alps.clone(), faces: faces.clone().into(), far_folder: None, far_built: Vec::new() };
    let mut blocks = BlockWorld::made(BlockMap::default(), &faces, 1.0, false);
    let (mut base, mut pending) = (Arc::new(BlockMap::default()), Arc::new(BlockEdits::default()));
    let mut streamer = BlockStreamer::default();
    let start = std::time::Instant::now();
    loop {
        streamer.update(&mut blocks, &mut base, &mut pending, making.clone(), (128.0, 16_000.0), [0.0, 0.0]);
        if streamer.settled() {
            break;
        }
        assert!(start.elapsed().as_secs() < 240, "never settled");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let levels: std::collections::BTreeSet<i32> = blocks.far.keys().map(|key| key[0]).collect();
    assert_eq!(levels.last(), Some(&7), "out to the eighth level, 4 km columns: {levels:?}");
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
    let mut world = World::new();
    let look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    world.spawn((blocks, look, Transform::default()));
    // From 150 m over the ground at the middle, looking along +x at the horizon, the sun low from one side.
    let ground = alps.height_at(2000.0, 3000.0);
    let look = Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2) * Quat::from_rotation_x(-0.06);
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, ground + 150.0, 0.0), look, Vec3::ONE)));
    let towards_sun = Vec3::new(0.3, 0.35, 1.0).normalize();
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    // No distance haze: far ground hazed towards the sky's blue would read as sky through a gap.
    world.insert_resource(Sky { ambient: 0.3, distance_haze: 0.0, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    let pixels = render(&mut renderer, &world, 6);
    keep_image("blocks far view.png", &pixels);
    // The sky's own light blue: dark faces in shadow are blueish too, but far darker.
    let sky = |[r, g, b]: [i32; 3]| b > r + 15 && b > g + 5 && b > 120;
    // Under the highest ground in each column of pixels, ground all the way down: no sky through a join.
    let mut tops = Vec::new();
    let mut gaps = 0;
    for x in 0..WIDTH {
        let Some(top) = (0..HEIGHT).find(|&y| !sky(rgb_at(&pixels, x, y))) else { continue };
        tops.push(top);
        gaps += (top..HEIGHT).filter(|&y| sky(rgb_at(&pixels, x, y))).count();
    }
    // A few on the peaks' edges, and a few where a ring fades into the next: cut halfway through its band without
    // TAA, a coarser ring's ground standing higher there shows the sky through the side it has no faces on.
    assert!(gaps <= 12, "{gaps} pixels of sky through the ground, past a few on the peaks' edges and the rings' fades");
    // The horizon is mountains: it rises and falls across the picture.
    let (high, low) = (tops.iter().min().copied().unwrap_or(0), tops.iter().max().copied().unwrap_or(0));
    assert!(tops.len() == WIDTH as usize && low - high > 10, "a horizon of peaks, from row {high} to {low}");
}

#[test]
fn a_generated_worlds_biomes_show_as_different_country_snow_forest_grass_desert_rock_and_shore() {
    use voxear_terrain::{
        blocks::{
            file::{BlockKind, Ground},
            generate::BlockGenerate,
        },
        generate::{BiomeBlocks, BiomeDef, Biomes, Preset, WorldBiomes},
    };
    let Some(mut renderer) = renderer() else { return };
    // Mountains 2 km across in blocks 8 m a side, their climate changing over 700 m so several biomes lie in view,
    // and tall enough to be cold on top.
    let mut land = Preset::Alpine.landmass();
    land.climate.size = 700.0;
    land.climate.temperature = 14.0;
    land.climate.temperature_range = 16.0;
    land.climate.humidity_range = 0.45;
    land.height = 320.0;
    let world = voxear_terrain::generate::WorldGen::from(land);
    // Where the generator has land with a coast: the first stretch found, looked for a kilometre at a time, that
    // is mostly over the sea with some of it under.
    let over_sea = |corner: [f32; 2]| {
        let high = |i: usize| world.height_at(corner[0] + (i % 5) as f32 * 500.0, corner[1] + (i / 5) as f32 * 500.0);
        (0..25).filter(|&i| high(i) > world.sea_level() + 10.0).count()
    };
    let position = (0..1600)
        .map(|i| [(i % 40) as f32 * 1000.0 - 20_000.0, (i / 40) as f32 * 1000.0 - 20_000.0])
        .find(|&corner| (17..24).contains(&over_sea(corner)))
        .expect("land with a coast somewhere within 20 km");
    let generate = BlockGenerate { caves: 0.0, bottom: -48, position, ..BlockGenerate::default() };
    let mut file = BlockFile {
        block_size: 8.0,
        ground: Ground { size: [256, 256], ..Ground::default() },
        generate: Some(generate),
        ..BlockFile::default()
    };
    // A sea to its generator's sea level.
    file.blocks.push(BlockKind { water: true, ..BlockKind::colored("Water", [0.05, 0.3, 0.45]) });
    file.generate.as_mut().unwrap().sea = file.blocks.len() as u16;
    // The world's own three blocks, then each biome's.
    let colours: [(&str, [f32; 3]); 8] = [
        ("Snow", [0.93, 0.95, 0.97]),
        ("Tundra", [0.52, 0.55, 0.42]),
        ("Needles", [0.13, 0.3, 0.17]),
        ("Grass", [0.36, 0.6, 0.22]),
        ("Sand", [0.9, 0.82, 0.55]),
        ("Dry Grass", [0.72, 0.66, 0.3]),
        ("Rock", [0.42, 0.4, 0.4]),
        ("Jungle", [0.1, 0.42, 0.12]),
    ];
    let first = file.blocks.len() as u16 + 1;
    for (name, colour) in colours {
        file.blocks.push(BlockKind::colored(name, colour));
    }
    let [snow, tundra, needles, grass, sand, dry, rock, jungle] = std::array::from_fn(|i| first + i as u16);
    let biome = |temperature: [f32; 2], humidity: [f32; 2]| BiomeDef { temperature, humidity, ..BiomeDef::default() };
    let of = |top: u16| BiomeBlocks {
        top,
        steep: rock,
        steep_slope: 0.9,
        shore: sand,
        shore_height: 6.0,
        ..BiomeBlocks::default()
    };
    let list = vec![
        (biome([-60.0, -2.0], [0.0, 1.0]), BiomeBlocks { shore: 0, ..of(snow) }),
        (biome([-2.0, 5.0], [0.0, 1.0]), of(tundra)),
        (biome([5.0, 12.0], [0.45, 1.0]), of(needles)),
        (biome([5.0, 22.0], [0.0, 0.55]), of(grass)),
        (biome([22.0, 60.0], [0.0, 0.3]), of(sand)),
        (biome([22.0, 60.0], [0.3, 0.6]), of(dry)),
        (biome([12.0, 60.0], [0.6, 1.0]), of(jungle)),
    ];
    let (defs, blocks): (Vec<_>, Vec<_>) = list.into_iter().unzip();
    let placed =
        WorldBiomes { painted: None, regions: None, biomes: Biomes::new(defs, 16.0, 0.45, world.seed()), blocks };
    file.generate.as_mut().unwrap().placed = Some(Arc::new(placed));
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
    let mut scene = World::new();
    let look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    let made = BlockWorld::made(file.make_ground(Some(&world)), &faces, 8.0, false);
    assert!(made.meshes.len() > 40, "{} chunks drawn", made.meshes.len());
    scene.spawn((made, look, Transform::default()));
    // From high over one corner, looking across it and down.
    let turn = Quat::from_rotation_y(0.785) * Quat::from_rotation_x(0.62);
    scene.spawn((Camera::default(), Transform::new(Vec3::new(150.0, 950.0, 150.0), turn, Vec3::ONE)));
    let towards_sun = Vec3::new(0.4, 0.8, 0.3).normalize();
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    scene.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    scene.insert_resource(Sky { ambient: 0.35, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    scene.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    // A world this large comes to the GPU over many frames.
    let pixels = render(&mut renderer, &scene, 120);
    keep_image("blocks biomes.png", &pixels);
    // Country of at least four kinds in view: pixels nearest each biome's colour, by which channel leads.
    let (mut white, mut green, mut sandy, mut grey) = (0, 0, 0, 0);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let [r, g, b] = rgb_at(&pixels, x, y);
            white += u32::from(r > 170 && g > 170 && b > 170);
            green += u32::from(g > r + 20 && g > b + 20);
            sandy += u32::from(r > b + 40 && g > b + 25 && r >= g);
            grey += u32::from((r - g).abs() < 12 && (g - b).abs() < 12 && r > 50 && r < 150);
        }
    }
    let kinds = [white, green, sandy, grey].iter().filter(|&&count| count > 300).count();
    assert!(kinds >= 3, "snow {white}, green {green}, sand {sandy}, rock {grey}");
}

#[test]
fn a_generated_world_builds_a_wood_of_grown_trees_and_huts_standing_level_on_its_hills() {
    use voxear_terrain::{
        blocks::{
            file::{BlockKind, Ground},
            generate::BlockGenerate,
            plant::{PlantDef, PlantKind},
            structure::{GroundFit, PlacedStructure, StructureBlocks, WorldStructures},
        },
        generate::{Preset, structures::Placement},
    };
    let Some(mut renderer) = renderer() else { return };
    let world = Preset::RollingHills.world();
    let mut file = BlockFile {
        block_size: 1.0,
        ground: Ground { size: [128, 128], ..Ground::default() },
        generate: Some(BlockGenerate { caves: 0.0, bottom: -12, ..BlockGenerate::default() }),
        ..BlockFile::default()
    };
    let first = file.blocks.len() as u16 + 1;
    for (name, colour) in [
        ("Oak Log", [0.36, 0.26, 0.17]),
        ("Oak Leaves", [0.22, 0.48, 0.18]),
        ("Pine Log", [0.3, 0.2, 0.14]),
        ("Pine Needles", [0.1, 0.3, 0.17]),
        ("Planks", [0.72, 0.55, 0.34]),
        ("Roof", [0.55, 0.2, 0.15]),
    ] {
        file.blocks.push(BlockKind::colored(name, colour));
    }
    let [oak_log, oak_leaves, pine_log, pine_needles, planks, roof] = std::array::from_fn(|i| first + i as u16);
    // A hut 7 by 7: a floor and walls of planks with a door, under a roof that steps in.
    let (sx, sy, sz) = (7usize, 7usize, 7usize);
    let mut hut = vec![0u16; sx * sy * sz];
    for y in 0..sy {
        for z in 0..sz {
            for x in 0..sx {
                let edge = x == 0 || z == 0 || x == sx - 1 || z == sz - 1;
                let door = z == 0 && x == 3 && (1..3).contains(&y);
                let inset = y.saturating_sub(4);
                let in_roof = y >= 4 && x >= inset && z >= inset && x < sx - inset && z < sz - inset;
                hut[(y * sz + z) * sx + x] = match () {
                    _ if y == 0 => planks,
                    _ if in_roof
                        && (y == sy - 1 || x == inset || z == inset || x == sx - 1 - inset || z == sz - 1 - inset) =>
                    {
                        roof
                    }
                    _ if y < 4 && edge && !door => planks,
                    _ => 0,
                };
            }
        }
    }
    let land = |spacing: f32, separation: f32, chance: f32, slope: f32, salt: u32| Placement {
        spacing,
        separation,
        chance,
        slope,
        salt,
        height: Some([1.0, 1000.0]),
        ..Placement::default()
    };
    let pine = PlantDef {
        kind: PlantKind::Conifer,
        height: [12.0, 17.0],
        crown_width: [6.0, 8.0],
        crown_height: [9.0, 12.0],
        bend: 0.05,
        ..PlantDef::default()
    };
    let list = vec![
        PlacedStructure {
            placement: land(48.0, 20.0, 1.0, 18.0, 5),
            ground: GroundFit::Flatten,
            sink: 0,
            blocks: StructureBlocks::Model { size: [7, 7, 7], blocks: hut },
            biomes: Vec::new(),
        },
        PlacedStructure {
            placement: land(13.0, 6.0, 0.7, 35.0, 1),
            ground: GroundFit::Leave,
            sink: 0,
            blocks: StructureBlocks::Plant { plant: PlantDef::default(), wood: oak_log, leaves: oak_leaves, vine: 0, logs: Vec::new() },
            biomes: Vec::new(),
        },
        PlacedStructure {
            placement: land(17.0, 7.0, 0.6, 40.0, 2),
            ground: GroundFit::Leave,
            sink: 0,
            blocks: StructureBlocks::Plant { plant: pine, wood: pine_log, leaves: pine_needles, vine: 0, logs: Vec::new() },
            biomes: Vec::new(),
        },
    ];
    file.generate.as_mut().unwrap().built = Some(Arc::new(WorldStructures { list, ..WorldStructures::default() }));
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
    let mut scene = World::new();
    let made = BlockWorld::made(file.make_ground(Some(&world)), &faces, 1.0, false);
    let count = |block: u16| -> usize {
        let mut n = 0;
        for z in 0..128 {
            for x in 0..128 {
                for y in -12..160 {
                    n += usize::from(made.blocks.get([x, y, z]) == block);
                }
            }
        }
        n
    };
    let (huts, oaks, pines) = (count(roof), count(oak_log), count(pine_log));
    assert!(huts > 50 && oaks > 100 && pines > 100, "roof {huts}, oak {oaks}, pine {pines}");
    let ground_at = |x: f32, z: f32| world.height_at(x, z);
    let look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    scene.spawn((made, look, Transform::default()));
    // From over one corner of the hills, 30 m up, looking across them and a little down.
    // Cameras look along +z; turned to look back towards the world's corner.
    let turn = Quat::from_rotation_y(3.927) * Quat::from_rotation_x(0.32);
    let eye = Vec3::new(134.0, ground_at(134.0, 134.0).max(ground_at(110.0, 110.0)) + 30.0, 134.0);
    scene.spawn((Camera::default(), Transform::new(eye, turn, Vec3::ONE)));
    let towards_sun = Vec3::new(-0.5, 0.6, -0.3).normalize();
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    scene.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    scene.insert_resource(Sky { ambient: 0.35, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    scene.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    let pixels = render(&mut renderer, &scene, 120);
    keep_image("blocks structures.png", &pixels);
    // Leaves of both kinds in view.
    let mut green = 0;
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let [r, g, b] = rgb_at(&pixels, x, y);
            green += u32::from(g > r + 15 && g > b + 10);
        }
    }
    assert!(green > 4000, "{green} pixels of leaves");
}

#[test]
fn a_generated_world_builds_a_village_of_houses_round_a_well_with_paths_from_their_doors() {
    use voxear_terrain::{
        blocks::{
            file::{BlockKind, Ground},
            generate::BlockGenerate,
            plant::PlantDef,
            structure::{GroundFit, PlacedStructure, StructureBlocks, Town, TownHouseKind, TownPiece, WorldStructures},
        },
        generate::{Preset, structures::Placement},
    };
    let Some(mut renderer) = renderer() else { return };
    let world = Preset::RollingHills.world();
    let mut file = BlockFile {
        block_size: 1.0,
        ground: Ground { size: [160, 160], ..Ground::default() },
        generate: Some(BlockGenerate { caves: 0.0, bottom: -12, ..BlockGenerate::default() }),
        ..BlockFile::default()
    };
    let first = file.blocks.len() as u16 + 1;
    for (name, colour) in [
        ("Stone", [0.5, 0.5, 0.52]),
        ("Planks", [0.74, 0.56, 0.35]),
        ("Roof", [0.62, 0.22, 0.16]),
        ("Gravel", [0.62, 0.58, 0.5]),
        ("Water", [0.15, 0.35, 0.6]),
        ("Log", [0.36, 0.26, 0.17]),
        ("Leaves", [0.22, 0.48, 0.18]),
    ] {
        file.blocks.push(BlockKind::colored(name, colour));
    }
    let [stone, planks, roof, gravel, water, log, leaves] = std::array::from_fn(|i| first + i as u16);
    // A house: a stone footing, plank walls with a door in the middle of its -z side and windows, a roof that
    // steps in to a ridge.
    let house = |[sx, wall, sz]: [usize; 3]| {
        let sy = wall + 1 + sx.div_ceil(2);
        let mut blocks = vec![0u16; sx * sy * sz];
        for y in 0..sy {
            for z in 0..sz {
                for x in 0..sx {
                    let edge = x == 0 || z == 0 || x == sx - 1 || z == sz - 1;
                    let door = z == 0 && x == sx / 2 && (1..3).contains(&y);
                    let window = y == 2 && edge && !door && (x + z) % 3 == 1 && !(x == 0 && z == 0);
                    let up = y.saturating_sub(wall + 1);
                    let roofed = y > wall && x >= up && x < sx - up;
                    let ridge = roofed && (x == up || x == sx - 1 - up || y == sy - 1 || z == 0 || z == sz - 1);
                    blocks[(y * sz + z) * sx + x] = match () {
                        _ if y == 0 => stone,
                        _ if y <= wall && edge && !door && !window => planks,
                        _ if y > wall && ridge => roof,
                        _ => 0,
                    };
                }
            }
        }
        TownPiece { size: [sx as u32, sy as u32, sz as u32], blocks, ground: GroundFit::Flatten, sink: 0 }
    };
    // A well: a ring of stone round water, under a small roof on posts.
    let mut well = vec![0u16; 5 * 5 * 5];
    for y in 0..5 {
        for z in 0..5 {
            for x in 0..5 {
                let edge = x == 0 || z == 0 || x == 4 || z == 4;
                let post = (x == 0 || x == 4) && (z == 0 || z == 4);
                well[(y * 5 + z) * 5 + x] = match y {
                    0 => {
                        if edge {
                            stone
                        } else {
                            water
                        }
                    }
                    1 => {
                        if edge {
                            stone
                        } else {
                            0
                        }
                    }
                    2 | 3 => {
                        if post {
                            log
                        } else {
                            0
                        }
                    }
                    _ => roof,
                };
            }
        }
    }
    let village = Town {
        middle: Some(TownPiece { size: [5, 5, 5], blocks: well, ground: GroundFit::Flatten, sink: 0 }),
        houses: vec![
            TownHouseKind::anywhere(house([7, 4, 9]), 2.0),
            TownHouseKind::anywhere(house([5, 3, 7]), 2.0),
            TownHouseKind::anywhere(house([9, 4, 7]), 1.0),
        ],
        count: [12, 18],
        radius: [34.0, 60.0],
        path: gravel,
        path_width: 3,
        wander: 0.5,
        branching: 0.6,
        roads: false,
        road: 0,
        road_width: 3,
        bridge: 0,
        link: 0.0,
    };
    let land = |spacing: f32, separation: f32, chance: f32, slope: f32, salt: u32| Placement {
        spacing,
        separation,
        chance,
        slope,
        salt,
        height: Some([1.0, 1000.0]),
        ..Placement::default()
    };
    let list = vec![
        PlacedStructure {
            placement: land(400.0, 200.0, 1.0, 12.0, 9),
            ground: GroundFit::Leave,
            sink: 0,
            blocks: StructureBlocks::Town(village),
            biomes: Vec::new(),
        },
        PlacedStructure {
            placement: land(15.0, 7.0, 0.5, 35.0, 1),
            ground: GroundFit::Leave,
            sink: 0,
            blocks: StructureBlocks::Plant { plant: PlantDef::default(), wood: log, leaves, vine: 0, logs: Vec::new() },
            biomes: Vec::new(),
        },
    ];
    // Where the village stands: the first site its placement keeps whose ground fits, within 2 km.
    let site = list[0]
        .placement
        .tries_near(world.seed(), [-2000.0; 2], [2000.0; 2], 0.0)
        .into_iter()
        .find(|site| {
            let height = world.height_at(site.at[0], site.at[1]);
            let east = world.height_at(site.at[0] + 1.0, site.at[1]);
            let north = world.height_at(site.at[0], site.at[1] + 1.0);
            let slope = ((east - height).powi(2) + (north - height).powi(2)).sqrt();
            height > world.sea_level() + 1.0 && slope < 0.2
        })
        .expect("a village site within 2 km");
    let position = [site.at[0] - 80.0, site.at[1] - 80.0];
    file.generate.as_mut().unwrap().position = position;
    file.generate.as_mut().unwrap().built = Some(Arc::new(WorldStructures { list, ..WorldStructures::default() }));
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
    let made = BlockWorld::made(file.make_ground(Some(&world)), &faces, 1.0, false);
    let count = |block: u16| -> usize {
        let mut n = 0;
        for z in 0..160 {
            for x in 0..160 {
                for y in -12..200 {
                    n += usize::from(made.blocks.get([x, y, z]) == block);
                }
            }
        }
        n
    };
    let (roofs, paths) = (count(roof), count(gravel));
    assert!(roofs > 300 && paths > 150, "roof {roofs}, paths {paths}");
    let middle_height = world.height_at(site.at[0], site.at[1]);
    let mut scene = World::new();
    let look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    scene.spawn((made, look, Transform::default()));
    // From 70 m over the village's south-west, looking at its middle; cameras look along +z.
    let turn = Quat::from_rotation_y(0.785) * Quat::from_rotation_x(0.75);
    let eye = Vec3::new(30.0, middle_height + 70.0, 30.0);
    scene.spawn((Camera::default(), Transform::new(eye, turn, Vec3::ONE)));
    let towards_sun = Vec3::new(-0.4, 0.75, -0.5).normalize();
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    scene.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    scene.insert_resource(Sky { ambient: 0.4, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    scene.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    let pixels = render(&mut renderer, &scene, 120);
    keep_image("blocks village.png", &pixels);
    let mut red = 0;
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let [r, g, b] = rgb_at(&pixels, x, y);
            red += u32::from(r > g + 40 && r > b + 40);
        }
    }
    assert!(red > 1500, "{red} pixels of roof");
}

#[test]
fn towns_are_joined_by_roads_that_follow_the_ground_and_cross_water_on_bridges() {
    use voxear_terrain::{
        blocks::{
            file::{BlockKind, Ground},
            generate::BlockGenerate,
            structure::{GroundFit, PlacedStructure, StructureBlocks, Town, TownHouseKind, TownPiece, WorldStructures},
        },
        generate::{Preset, structures::Placement},
    };
    let Some(mut renderer) = renderer() else { return };
    let world = Preset::RollingHills.world();
    let mut file = BlockFile {
        block_size: 2.0,
        ground: Ground { size: [400, 400], ..Ground::default() },
        generate: Some(BlockGenerate { caves: 0.0, bottom: -20, ..BlockGenerate::default() }),
        ..BlockFile::default()
    };
    let first = file.blocks.len() as u16 + 1;
    for (name, colour) in [
        ("Planks", [0.74, 0.56, 0.35]),
        ("Roof", [0.62, 0.22, 0.16]),
        ("Gravel", [0.66, 0.62, 0.54]),
        ("Road", [0.45, 0.36, 0.26]),
        ("Water", [0.12, 0.32, 0.55]),
    ] {
        file.blocks.push(BlockKind { water: name == "Water", ..BlockKind::colored(name, colour) });
    }
    let [planks, roof, gravel, road, water] = std::array::from_fn(|i| first + i as u16);
    file.generate.as_mut().unwrap().sea = water;
    // Small houses of planks under a roof, 4 by 4 blocks of 2 m.
    let mut house = vec![0u16; 4 * 4 * 4];
    for y in 0..4 {
        for z in 0..4 {
            for x in 0..4 {
                let edge = x == 0 || z == 0 || x == 3 || z == 3;
                house[(y * 4 + z) * 4 + x] = match y {
                    0 => planks,
                    1 | 2 if edge && !(z == 0 && x == 2 && y == 1) => planks,
                    3 => roof,
                    _ => 0,
                };
            }
        }
    }
    let piece = TownPiece { size: [4, 4, 4], blocks: house, ground: GroundFit::Flatten, sink: 0 };
    let town = Town {
        middle: Some(TownPiece { size: [3, 1, 3], blocks: vec![gravel; 9], ground: GroundFit::Flatten, sink: 0 }),
        houses: vec![TownHouseKind::anywhere(piece, 1.0)],
        count: [6, 10],
        radius: [14.0, 24.0],
        path: gravel,
        path_width: 2,
        wander: 0.5,
        branching: 0.5,
        roads: true,
        road,
        road_width: 2,
        bridge: planks,
        link: 1.0,
    };
    let placement = Placement {
        spacing: 300.0,
        separation: 120.0,
        chance: 1.0,
        slope: 25.0,
        height: Some([2.0, 400.0]),
        ..Placement::default()
    };
    // An 800 m square with at least four towns' sites on land in it, looked for a kilometre at a time.
    let on_land = |corner: [f32; 2]| {
        placement
            .tries_near(world.seed(), [corner[0] + 60.0, corner[1] + 60.0], [corner[0] + 740.0, corner[1] + 740.0], 0.0)
            .iter()
            .filter(|site| world.height_at(site.at[0], site.at[1]) > world.sea_level() + 2.0)
            .count()
    };
    let corner = (0..400)
        .map(|i| [(i % 20) as f32 * 1000.0 - 10_000.0, (i / 20) as f32 * 1000.0 - 10_000.0])
        .find(|&corner| on_land(corner) >= 4)
        .expect("four towns' sites on land within 10 km");
    file.generate.as_mut().unwrap().position = corner;
    let list = vec![PlacedStructure {
        placement,
        ground: GroundFit::Leave,
        sink: 0,
        blocks: StructureBlocks::Town(town),
        biomes: Vec::new(),
    }];
    file.generate.as_mut().unwrap().built = Some(Arc::new(WorldStructures { list, ..WorldStructures::default() }));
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
    let made = BlockWorld::made(file.make_ground(Some(&world)), &faces, 2.0, false);
    let mut roads = 0;
    for z in 0..400 {
        for x in 0..400 {
            for y in -20..200 {
                roads += usize::from(made.blocks.get([x, y, z]) == road);
            }
        }
    }
    assert!(roads > 300, "{roads} blocks of road");
    let mut scene = World::new();
    let look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    scene.spawn((made, look, Transform::default()));
    // From high over the middle of the 800 m square, looking down at it; cameras look along +z.
    let turn = Quat::from_rotation_y(0.0) * Quat::from_rotation_x(1.2);
    scene.spawn((Camera::default(), Transform::new(Vec3::new(400.0, 520.0, 160.0), turn, Vec3::ONE)));
    let towards_sun = Vec3::new(-0.4, 0.8, -0.4).normalize();
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    scene.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    scene.insert_resource(Sky { ambient: 0.4, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    scene.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    let pixels = render(&mut renderer, &scene, 200);
    keep_image("blocks roads.png", &pixels);
}

/// A world of blocks `size` a side, `side` blocks across, made from
/// `world` with its corner at `position`, with `biomes` (each a biome and
/// its top block's name and colour) after the world's own three blocks,
/// seen from `eye` metres up over its corner, turned `yaw` round and tipped
/// `pitch` down, and kept as `name`. Gives the pixels and how many chunks
/// were drawn.
fn generated_view(
    renderer: &mut Renderer,
    world: &voxear_terrain::generate::WorldGen,
    (size, side, position): (f32, u32, [f32; 2]),
    biomes: &[(voxear_terrain::generate::BiomeDef, &str, [f32; 3])],
    view: (Vec3, f32, f32),
    name: &str,
) -> (Vec<u8>, usize) {
    generated_view_with(renderer, world, (size, side, position), biomes, view, name, (false, false, 0.0, None))
}

/// [`generated_view`], its ground's top laid in half blocks where `slabs`
/// says: each biome's top block with its slab; and where `tinted` says, every
/// biome's top the first's block, of grass taking each biome's grass tint,
/// with the world's tints over the whole of it; its own caves as `caves`
/// says (see `BlockGenerate::caves`); and where `cut` says, every block
/// south of that row taken away, so its ground is seen cut open.
fn generated_view_with(
    renderer: &mut Renderer,
    world: &voxear_terrain::generate::WorldGen,
    (size, side, position): (f32, u32, [f32; 2]),
    biomes: &[(voxear_terrain::generate::BiomeDef, &str, [f32; 3])],
    (eye, yaw, pitch): (Vec3, f32, f32),
    name: &str,
    (slabs, tinted, caves, cut): (bool, bool, f32, Option<i32>),
) -> (Vec<u8>, usize) {
    use voxear_terrain::{
        blocks::{
            file::{BlockKind, Ground},
            generate::BlockGenerate,
        },
        generate::{BiomeBlocks, Biomes, WorldBiomes},
    };
    let generate = BlockGenerate { caves, bottom: -200, position, ..BlockGenerate::default() };
    let mut file = BlockFile {
        block_size: size,
        ground: Ground { size: [side, side], ..Ground::default() },
        generate: Some(generate),
        ..BlockFile::default()
    };
    file.blocks.push(BlockKind { water: true, ..BlockKind::colored("Water", [0.05, 0.3, 0.45]) });
    file.generate.as_mut().unwrap().sea = file.blocks.len() as u16;
    let mut defs = Vec::new();
    let mut blocks = Vec::new();
    for (biome, block, colour) in biomes {
        if !tinted || blocks.is_empty() {
            let tint = if tinted { voxear_terrain::blocks::block::BlockTint::Grass } else { Default::default() };
            file.blocks.push(BlockKind { tint, ..BlockKind::colored(block, *colour) });
        }
        defs.push(biome.clone());
        blocks.push(BiomeBlocks { top: file.blocks.len() as u16, ..BiomeBlocks::default() });
    }
    if slabs {
        let mut halves = vec![0; file.blocks.len() + 1];
        for top in blocks.iter().map(|blocks| blocks.top) {
            file.blocks.push(BlockKind::slab_of(file.kind(top).unwrap()));
            halves[usize::from(top)] = file.blocks.len() as u16;
        }
        let generate = file.generate.as_mut().unwrap();
        (generate.slabs, generate.halves) = (true, Some(Arc::new(halves)));
    }
    if !defs.is_empty() {
        let placed =
            WorldBiomes { painted: None, regions: None, biomes: Biomes::new(defs, 15.0, 0.3, world.seed()), blocks };
        file.generate.as_mut().unwrap().placed = Some(Arc::new(placed));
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
                tint: look.tint,
                repeats: Default::default(),
                relief: None,
            }
        })
        .collect();
    let default = renderer.add_material(&MaterialDesc::default()).unwrap();
    let mut scene = World::new();
    let look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    let mut ground = file.make_ground(Some(world));
    if let Some(cut) = cut {
        let mut gone = Vec::new();
        for (key, chunk) in ground.chunks() {
            for (x, y, z) in (0..32).flat_map(|z| (0..32).flat_map(move |y| (0..32).map(move |x| (x, y, z)))) {
                let at = [key[0] * 32 + x as i32, key[1] * 32 + y as i32, key[2] * 32 + z as i32];
                if at[2] < cut && chunk.get(x, y, z) != 0 {
                    gone.push(at);
                }
            }
        }
        gone.into_iter().for_each(|at| ground.set(at, 0));
    }
    let made = BlockWorld::made(ground, &faces, size, false);
    let chunks = made.meshes.len();
    let spawned = scene.spawn((made, look, Transform::default()));
    let mut late = None;
    if tinted {
        // Its tints over the whole of it, its tiles put together as the engine does.
        use voxear_terrain::blocks::generate::tints::{TINT_STEP, TINT_TILE, tint_tile};
        let (tiles, first) = (side as i32 / (TINT_STEP * TINT_TILE), 0);
        let (each, wide) = (TINT_TILE as usize, (tiles * TINT_TILE) as usize);
        let mut points = vec![0u32; wide * wide * 2];
        for (tz, tx) in (0..tiles).flat_map(|tz| (0..tiles).map(move |tx| (tz, tx))) {
            let tile =
                tint_tile(file.generate.as_ref().unwrap(), world, size, [tx + first, tz + first], &[]).expect("tints");
            for z in 0..each {
                let row = (tz as usize * each + z) * wide + tx as usize * each;
                points[row * 2..(row + each) * 2].copy_from_slice(&tile[z * each * 2..(z + 1) * each * 2]);
            }
        }
        let corner = [first * TINT_TILE; 2];
        let tints = voxear_render::BlockTints {
            corner,
            size: wide as u32,
            points: points.into(),
            far_corner: [0; 2],
            far_points: std::sync::Arc::from([]),
            cover: [0.0; 2],
            covered: [0; 8],
        };
        late = Some((spawned, tints));
    }
    let turn = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(pitch);
    scene.spawn((Camera::default(), Transform::new(eye, turn, Vec3::ONE)));
    let towards_sun = Vec3::new(0.45, 0.7, 0.25).normalize();
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    scene.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    scene.insert_resource(Sky { ambient: 0.4, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    scene.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    // Given its tints once it is drawn, as a world's come a few tiles at a time.
    if let Some((spawned, tints)) = late {
        render(renderer, &scene, 2);
        scene.insert(spawned, tints);
    }
    let pixels = render(renderer, &scene, 150);
    keep_image(name, &pixels);
    (pixels, chunks)
}

/// How many pixels are sky: brighter blue than anything on the ground.
fn sky_pixels(pixels: &[u8]) -> usize {
    (0..WIDTH * HEIGHT)
        .filter(|at| {
            let [r, _, b] = rgb_at(pixels, at % WIDTH, at / WIDTH);
            b > r + 15 && b > 120
        })
        .count()
}

#[test]
fn fantasy_presets_stand_towers_blades_and_great_peaks_and_cut_rifts_down_to_floors_of_their_own() {
    use voxear_terrain::generate::{BiomeDef, starters};
    let Some(mut renderer) = renderer() else { return };
    let preset = |name: &str| starters().into_iter().find(|starter| starter.name == name).unwrap().world(1, 1.0);
    let land = BiomeDef { temperature: [-60.0, 60.0], humidity: [0.0, 1.0], ..BiomeDef::default() };
    let grass = (land.clone(), "Grass", [0.36, 0.6, 0.22]);
    // An eye `over` metres over the ground at `at` in a world whose corner is at `corner`, in the world's own metres.
    let eye = |world: &voxear_terrain::generate::WorldGen, corner: [f32; 2], at: [f32; 2], over: f32| {
        Vec3::new(at[0], world.height_at(corner[0] + at[0], corner[1] + at[1]) + over, at[1])
    };
    // Towers of karst over a green plain, from a little over the plain at one corner.
    let karst = preset("Karst");
    let (pixels, chunks) = generated_view(
        &mut renderer,
        &karst,
        (2.0, 400, [0.0, 0.0]),
        std::slice::from_ref(&grass),
        (eye(&karst, [0.0, 0.0], [20.0, 20.0], 40.0), 0.785, 0.08),
        "blocks karst.png",
    );
    assert!(chunks > 100, "{chunks} chunks of karst");
    assert!(sky_pixels(&pixels) < (WIDTH * HEIGHT) as usize * 3 / 4, "towers stand into the sky");
    // Blades of rock across green valleys.
    let shattered = preset("Shattered");
    let (_, chunks) = generated_view(
        &mut renderer,
        &shattered,
        (2.0, 400, [0.0, 0.0]),
        std::slice::from_ref(&grass),
        (eye(&shattered, [0.0, 0.0], [20.0, 20.0], 30.0), 0.785, 0.1),
        "blocks shattered.png",
    );
    assert!(chunks > 100, "{chunks} chunks of blades");
    // Great peaks from the level land between their ranges, in blocks 8 m a side: the tallest summit within
    // 8 km two thirds of the way across, looked at from the near corner.
    let peaks = preset("Great Peaks");
    let summit = (0..1600)
        .map(|at| [(at % 40) as f32 * 400.0 - 8000.0, (at / 40) as f32 * 400.0 - 8000.0])
        .max_by(|a, b| peaks.height_at(a[0], a[1]).total_cmp(&peaks.height_at(b[0], b[1])))
        .unwrap();
    let corner = [summit[0] - 2800.0, summit[1] - 2800.0];
    let snow = (BiomeDef { height: Some([900.0, 9000.0]), ..land.clone() }, "Snow", [0.93, 0.95, 0.97]);
    let (_, chunks) = generated_view(
        &mut renderer,
        &peaks,
        (8.0, 512, corner),
        &[grass.clone(), snow],
        (eye(&peaks, corner, [60.0, 60.0], 150.0), 0.785, -0.12),
        "blocks great peaks.png",
    );
    assert!(chunks > 100, "{chunks} chunks of peaks");
    // Rifts from over their rim, looking down into the deepest within 4 km: fern on the floors, grass on the land.
    let rifts = preset("Rifts");
    let (xs, zs): (Vec<f32>, Vec<f32>) =
        (0..6400).map(|at| ((at % 80) as f32 * 50.0 - 2000.0, (at / 80) as f32 * 50.0 - 2000.0)).unzip();
    let mut heights = vec![0.0; xs.len()];
    rifts.heights(&xs, &zs, &mut heights);
    let sunk = rifts.sunk(&xs, &zs, &heights).expect("the rifts' Sunk");
    // The deepest place open to the sky, with no roof standing over it.
    let roofed = rifts.volume().expect("the rifts' Volume").standing(&xs, &zs, &heights);
    let open = (0..xs.len()).filter(|&at| roofed[at].is_empty());
    let deepest = open.max_by(|&a, &b| sunk[a].total_cmp(&sunk[b])).unwrap();
    let corner = [xs[deepest] - 600.0, zs[deepest] - 600.0];
    let fern = (BiomeDef { sunk: Some([40.0, 5000.0]), ..land.clone() }, "Fern", [0.1, 0.5, 0.45]);
    let fern_again = fern.clone();
    let (_, chunks) = generated_view(
        &mut renderer,
        &rifts,
        (2.0, 512, corner),
        &[grass, fern_again],
        (eye(&rifts, corner, [520.0, 520.0], 80.0), 0.785, 0.85),
        "blocks rifts.png",
    );
    assert!(chunks > 100, "{chunks} chunks of rifts");
    // Straight down into it from over its deepest open place: fern on its floor.
    let (pixels, _) = generated_view(
        &mut renderer,
        &rifts,
        (2.0, 512, corner),
        &[(land.clone(), "Grass", [0.36, 0.6, 0.22]), fern],
        (eye(&rifts, corner, [600.0, 600.0], sunk[deepest] + 60.0), 0.0, std::f32::consts::FRAC_PI_2),
        "blocks rift floor.png",
    );
    let teal = (0..WIDTH * HEIGHT)
        .filter(|at| {
            let [r, g, b] = rgb_at(&pixels, at % WIDTH, at / WIDTH);
            g > r + 30 && b > r + 20
        })
        .count();
    assert!(teal > 500, "{teal} pixels of fern on the rift's floor");
}

#[test]
fn a_generated_river_runs_between_its_banks_and_pours_over_a_waterfall_into_a_pool() {
    use voxear_terrain::generate::{BiomeDef, starters};
    let Some(mut renderer) = renderer() else { return };
    let preset = |name: &str| starters().into_iter().find(|starter| starter.name == name).unwrap().world(7, 1.0);
    let land = BiomeDef { temperature: [-60.0, 60.0], humidity: [0.0, 1.0], ..BiomeDef::default() };
    let grass = (land, "Grass", [0.36, 0.6, 0.22]);
    // Water's own colour, darker than the sky: lake green, blue over the ground under it.
    let water = |pixels: &[u8]| {
        (0..WIDTH * HEIGHT)
            .filter(|at| {
                let [r, g, b] = rgb_at(pixels, at % WIDTH, at / WIDTH);
                g > r + 15 && b > r + 15 && b < 150
            })
            .count()
    };
    // A river through rolling hills, from over its bank 30 m off, looking down at it: 14 m over its water, or higher
    // where its valley's side stands higher, so the eye is never in the ground.
    let hills = preset("Rolling Hills");
    let (xs, zs): (Vec<f32>, Vec<f32>) = (0..200 * 200).map(|at| ((at % 200) as f32 * 8.0, (at / 200) as f32 * 8.0)).unzip();
    let (level, _) = hills.water(&xs, &zs).unwrap();
    let flowing = |at: usize| hills.current(xs[at], zs[at]).is_some_and(|[x, z]| x * x + z * z > 0.1);
    let river = (0..xs.len()).find(|&at| level[at] > 2.0 && flowing(at)).expect("a river");
    let corner = [xs[river] - 128.0, zs[river] - 128.0];
    let ground = hills.height_at(corner[0] + 107.0, corner[1] + 107.0);
    let eye = Vec3::new(107.0, (level[river] + 14.0).max(ground + 6.0), 107.0);
    let down = (eye.y - level[river]).atan2(21.0 * std::f32::consts::SQRT_2);
    let (pixels, _) = generated_view(
        &mut renderer,
        &hills,
        (1.0, 256, corner),
        std::slice::from_ref(&grass),
        (eye, 0.785, down),
        "blocks river.png",
    );
    assert!(water(&pixels) > 2000, "{} pixels of the river", water(&pixels));
    // A waterfall down a mountainside, from 30 m off at its pool's height and a little over.
    let alpine = preset("Alpine");
    let (xs, zs): (Vec<f32>, Vec<f32>) =
        (0..400 * 400).map(|at| ((at % 400) as f32 * 6.0 - 1200.0, (at / 400) as f32 * 6.0 - 1200.0)).unzip();
    let (level, _) = alpine.water(&xs, &zs).unwrap();
    let wet = |at: usize| level[at] > -1000.0;
    let fall = (0..xs.len())
        .filter(|&at| wet(at) && at % 400 + 1 < 400 && wet(at + 1))
        .find_map(|at| {
            let line: (Vec<f32>, Vec<f32>) = (0..=12).map(|k| (xs[at] + k as f32 * 0.5, zs[at])).unzip();
            let (top, falls) = alpine.water(&line.0, &line.1).unwrap();
            (0..line.0.len()).find(|&k| falls[k] > 4.0).map(|k| (line.0[k], line.1[k], top[k], falls[k]))
        })
        .expect("a waterfall");
    let (fx, fz, top, height) = fall;
    let corner = [fx - 128.0, fz - 128.0];
    let eye = Vec3::new(100.0, top - height + 6.0, 128.0);
    let (pixels, _) = generated_view(
        &mut renderer,
        &alpine,
        (1.0, 256, corner),
        std::slice::from_ref(&grass),
        (eye, std::f32::consts::FRAC_PI_2, 0.0),
        "blocks waterfall.png",
    );
    assert!(water(&pixels) > 500, "{} pixels of the waterfall and its pool", water(&pixels));
}

#[test]
fn generated_hills_laid_in_half_blocks_rise_in_slabs_where_whole_blocks_step_a_block_at_a_time() {
    use voxear_terrain::generate::{BiomeDef, starters};
    let Some(mut renderer) = renderer() else { return };
    let hills = starters().into_iter().find(|starter| starter.name == "Rolling Hills").unwrap().world(7, 1.0);
    let land = BiomeDef { temperature: [-60.0, 60.0], humidity: [0.0, 1.0], ..BiomeDef::default() };
    let grass = (land, "Grass", [0.36, 0.6, 0.22]);
    // A gentle hillside, low over it from 30 m off, the same with whole blocks and with slabs.
    let (xs, zs): (Vec<f32>, Vec<f32>) =
        (0..100 * 100).map(|at| ((at % 100) as f32 * 8.0, (at / 100) as f32 * 8.0)).unzip();
    let rise = |at: usize| (hills.height_at(xs[at] + 4.0, zs[at]) - hills.height_at(xs[at] - 4.0, zs[at])) / 8.0;
    let slope = (0..xs.len()).find(|&at| (0.15..0.3).contains(&rise(at))).expect("a gentle slope");
    let corner = [xs[slope] - 128.0, zs[slope] - 128.0];
    let ground = hills.height_at(xs[slope], zs[slope]);
    let eye = Vec3::new(128.0 - 22.0, ground + 4.0, 128.0 - 22.0);
    let view = (eye, std::f32::consts::FRAC_PI_4, 0.12);
    let make = |renderer: &mut Renderer, slabs: bool, name: &str| {
        generated_view_with(
            renderer,
            &hills,
            (1.0, 256, corner),
            std::slice::from_ref(&grass),
            view,
            name,
            (slabs, false, 0.0, None),
        )
    };
    let (whole, _) = make(&mut renderer, false, "blocks hills whole.png");
    let (halved, _) = make(&mut renderer, true, "blocks hills slabs.png");
    // The same hillside, the ground in much the same places, but its steps another.
    let land = |pixels: &[u8]| {
        (0..WIDTH * HEIGHT)
            .filter(|at| {
                let [r, g, b] = rgb_at(pixels, at % WIDTH, at / WIDTH);
                g > r && g > b
            })
            .count()
    };
    let (seen, seen_halved) = (land(&whole), land(&halved));
    let all = (WIDTH * HEIGHT) as usize;
    assert!(seen > all / 4 && seen_halved.abs_diff(seen) < seen / 10, "{seen} and {seen_halved} of grass");
    let differ = whole.chunks_exact(4).zip(halved.chunks_exact(4)).filter(|(a, b)| a != b).count();
    assert!(differ > all / 20, "{differ} pixels differ");
}

#[test]
fn grass_takes_each_biomes_tint_and_fades_from_one_to_the_other_where_they_meet() {
    use voxear_terrain::generate::{BiomeDef, BiomeTints, starters};
    let Some(mut renderer) = renderer() else { return };
    let hills = starters().into_iter().find(|starter| starter.name == "Rolling Hills").unwrap().world(7, 1.0);
    // Land well over the sea, and two biomes parted at how warm its middle is: the cooler's grass blue-green, the
    // warmer's yellow, both one block of grass.
    let land = (0..400)
        .map(|i| [i as f32 * 64.0, 0.0])
        .find(|&[x, z]| hills.height_at(x + 128.0, z + 128.0) > hills.sea_level() + 8.0)
        .expect("land");
    let middle = [land[0] + 128.0, land[1] + 128.0];
    let split = hills.climate(middle[0], middle[1], hills.height_at(middle[0], middle[1])).0;
    let biome = |temperature: [f32; 2], grass: [f32; 3]| BiomeDef {
        temperature,
        humidity: [0.0, 1.0],
        tints: BiomeTints { grass: Some(grass), foliage: None },
        ..BiomeDef::default()
    };
    let cool = (biome([-60.0, split], [0.5, 1.0, 1.6]), "Grass", [0.4, 0.55, 0.3]);
    let warm = (biome([split, 60.0], [1.9, 1.3, 0.4]), "Grass", [0.4, 0.55, 0.3]);
    // From high over its middle, looking down.
    let ground = hills.height_at(middle[0], middle[1]);
    let view = (Vec3::new(128.0, ground + 160.0, 128.0), 0.0, 1.5);
    let (pixels, _) = generated_view_with(
        &mut renderer,
        &hills,
        (1.0, 256, land),
        &[cool, warm],
        view,
        "blocks tinted grass.png",
        (false, true, 0.0, None),
    );
    // Yellow somewhere and blue-green somewhere, and between them every shade of the way: along each row, from
    // one pixel to the next, the balance of red and blue, as a share of how bright the pixel is, changes only a
    // little, never at once from one to the other. The dark lines along the hills' steps are left out, and where
    // one face meets another, as a step's side, lit from below by the sunlit ground, meets the grass, the light
    // jumps by more than a sixth: the two grasses differ by a twentieth, so a seam between them would still count.
    let bright = |x: u32, y: u32| rgb_at(&pixels, x, y).iter().sum::<i32>();
    let balance = |x: u32, y: u32| {
        let [r, g, b] = rgb_at(&pixels, x, y);
        (r + g + b > 150).then(|| (r - b) * 255 / (r + g + b))
    };
    let all: Vec<i32> =
        (0..HEIGHT).flat_map(|y| (0..WIDTH).map(move |x| (x, y))).filter_map(|(x, y)| balance(x, y)).collect();
    let (most, least) = (all.iter().copied().max().unwrap(), all.iter().copied().min().unwrap());
    assert!(most > 40 && least < -20, "yellow to {most}, blue-green to {least}");
    let mut steps = Vec::new();
    for y in (0..HEIGHT).step_by(8) {
        for x in 1..WIDTH {
            let (lit, was) = (bright(x, y), bright(x - 1, y));
            if (lit - was).abs() * 6 > lit.max(was) {
                continue;
            }
            if let (Some(here), Some(before)) = (balance(x, y), balance(x - 1, y)) {
                steps.push((here - before).abs());
            }
        }
    }
    steps.sort_unstable();
    let near_most = steps[steps.len() * 999 / 1000];
    assert!(near_most < (most - least) / 3, "a step of {near_most} from one pixel to the next, of {}", most - least);
}

#[test]
fn a_river_opens_into_the_sea_at_its_mouth_and_rises_from_a_spring() {
    use voxear_terrain::generate::{BiomeDef, starters};
    let Some(mut renderer) = renderer() else { return };
    let land = BiomeDef { temperature: [-60.0, 60.0], humidity: [0.0, 1.0], ..BiomeDef::default() };
    let grass = (land, "Grass", [0.36, 0.6, 0.22]);
    let world = |name: &str| starters().into_iter().find(|starter| starter.name == name).unwrap().world(7, 1.0);
    // A river's mouth on the islands: its water at the sea, the sea a little way off.
    let islands = world("Archipelago");
    let sea = islands.sea_level();
    let (xs, zs): (Vec<f32>, Vec<f32>) =
        (0..400 * 400).map(|at| ((at % 400) as f32 * 8.0 - 1600.0, (at / 400) as f32 * 8.0 - 1600.0)).unzip();
    let (water, _) = islands.water(&xs, &zs).unwrap();
    let mut heights = vec![0.0; xs.len()];
    islands.heights(&xs, &zs, &mut heights);
    let at_sea = |at: usize| {
        (-4..=4).any(|dz: i32| {
            (-4..=4).any(|dx: i32| {
                let (x, z) = ((at % 400) as i32 + dx, (at / 400) as i32 + dz);
                (0..400).contains(&x) && (0..400).contains(&z) && heights[(z * 400 + x) as usize] < sea - 1.5
            })
        })
    };
    let mouth = (0..xs.len())
        .find(|&at| water[at] > sea - 0.5 && water[at] < sea + 1.0 && water[at] > heights[at] && at_sea(at))
        .expect("a river's mouth");
    let corner = [xs[mouth] - 128.0, zs[mouth] - 128.0];
    // Straight down from over it, north at the top.
    let above = (Vec3::new(128.0, sea + 120.0, 128.0), 0.0, 1.5);
    generated_view(
        &mut renderer,
        &islands,
        (1.0, 256, corner),
        std::slice::from_ref(&grass),
        above,
        "river mouth above.png",
    );
    // From out over the sea towards the shore, low.
    let towards = |from: [f32; 2]| (128.0 - from[0]).atan2(128.0 - from[1]);
    let out = (0..16)
        .map(|k| k as f32 * std::f32::consts::TAU / 16.0)
        .map(|turn| [128.0 + 70.0 * turn.sin(), 128.0 + 70.0 * turn.cos()])
        .find(|&[x, z]| islands.height_at(corner[0] + x, corner[1] + z) < sea - 2.0)
        .expect("the sea off the mouth");
    let side = (Vec3::new(out[0], sea + 14.0, out[1]), towards(out), 0.22);
    generated_view(
        &mut renderer,
        &islands,
        (1.0, 256, corner),
        std::slice::from_ref(&grass),
        side,
        "river mouth side.png",
    );
    // A river's head in the hills: river water, well inside the ground looked over, with none higher within 200 m
    // and little water round it, so no lake.
    let hills = world("Rolling Hills");
    let sea = hills.sea_level();
    let (water, _) = hills.water(&xs, &zs).unwrap();
    let wet = |at: usize| water[at] > sea + 3.0;
    let around = |at: usize, reach: i32, keep: &dyn Fn(usize) -> bool| {
        let (x, z) = ((at % 400) as i32, (at / 400) as i32);
        (-reach..=reach).all(|dz| (-reach..=reach).all(|dx| keep(((z + dz) * 400 + x + dx) as usize)))
    };
    let count = |at: usize, reach: i32| {
        let (x, z) = ((at % 400) as i32, (at / 400) as i32);
        (-reach..=reach)
            .flat_map(|dz| (-reach..=reach).map(move |dx| ((z + dz) * 400 + x + dx) as usize))
            .filter(|&k| wet(k))
            .count()
    };
    let inside = |at: usize| (40..360).contains(&(at % 400)) && (40..360).contains(&(at / 400));
    let head = (0..xs.len())
        .filter(|&at| inside(at) && wet(at) && count(at, 3) < 20)
        .find(|&at| around(at, 25, &|there| !wet(there) || water[there] <= water[at] + 0.01))
        .expect("a river's head");
    let corner = [xs[head] - 128.0, zs[head] - 128.0];
    let ground = hills.height_at(xs[head], zs[head]);
    println!("head at ({}, {}): water {} ground {ground}", xs[head], zs[head], water[head]);
    let above = (Vec3::new(128.0, water[head] + 110.0, 128.0), 0.0, 1.5);
    generated_view(
        &mut renderer,
        &hills,
        (1.0, 256, corner),
        std::slice::from_ref(&grass),
        above,
        "river source above.png",
    );
    // And from down its river, looking back up at it.
    // Its river runs off where the water round it lies.
    let (hx, hz) = ((head % 400) as i32, (head / 400) as i32);
    let mut down = [0.0f32; 2];
    for (dx, dz) in (-10..=10).flat_map(|dz| (-10..=10).map(move |dx| (dx, dz))) {
        if wet(((hz + dz) * 400 + hx + dx) as usize) {
            (down[0], down[1]) = (down[0] + dx as f32, down[1] + dz as f32);
        }
    }
    let long = (down[0] * down[0] + down[1] * down[1]).sqrt().max(1e-3);
    let eye = [128.0 + 30.0 * down[0] / long, 128.0 + 30.0 * down[1] / long];
    let back = (Vec3::new(eye[0], water[head] + 14.0, eye[1]), towards(eye), 0.42);
    let (pixels, _) = generated_view(
        &mut renderer,
        &hills,
        (1.0, 256, corner),
        std::slice::from_ref(&grass),
        back,
        "river source.png",
    );
    // Water below the horizon, its pool's and its river's: bluer than the grass, and no sky.
    let watery = |pixels: &[u8]| {
        (0..WIDTH * HEIGHT)
            .filter(|at| at / WIDTH > HEIGHT * 2 / 5)
            .filter(|at| {
                let [r, g, b] = rgb_at(pixels, at % WIDTH, at / WIDTH);
                b > g + 12 && r + g + b < 450
            })
            .count()
    };
    assert!(watery(&pixels) > 1000, "{} pixels of its pool and river", watery(&pixels));
}

#[test]
fn a_worlds_own_caves_are_a_few_big_ones_cut_open_at_its_edge_and_seen_from_inside() {
    use voxear_terrain::{
        blocks::{file::Ground, generate::BlockGenerate},
        generate::{BiomeDef, starters},
    };
    let Some(mut renderer) = renderer() else { return };
    let hills = starters().into_iter().find(|starter| starter.name == "Rolling Hills").unwrap().world(7, 1.0);
    let land = BiomeDef { temperature: [-60.0, 60.0], humidity: [0.0, 1.0], ..BiomeDef::default() };
    let grass = (land, "Grass", [0.36, 0.6, 0.22]);
    let corner = [2000.0, 900.0];
    // Inside one: the cave block whose air is the most round it, well under the ground.
    let file = BlockFile {
        ground: Ground { size: [256, 256], ..Ground::default() },
        generate: Some(BlockGenerate { caves: 0.3, bottom: -200, position: corner, ..BlockGenerate::default() }),
        ..BlockFile::default()
    };
    let map = file.make_ground(Some(&hills));
    let mut best = (0, [128, 0, 128]);
    for z in (16..240).step_by(8) {
        for x in (16..240).step_by(8) {
            let top = (-200..300).rev().find(|&y| map.get([x, y, z]) != 0).unwrap_or(0);
            for y in (top - 60..top - 12).step_by(4) {
                if map.get([x, y, z]) != 0 {
                    continue;
                }
                let open = (-6..=6).flat_map(|d| [[x + d, y, z], [x, y, z + d], [x, y + d / 2, z]]);
                let air = open.filter(|&at| map.get(at) == 0).count();
                if air > best.0 {
                    best = (air, [x, y, z]);
                }
            }
        }
    }
    let [x, y, z] = best.1;
    let inside = (Vec3::new(x as f32 + 0.5, y as f32 + 1.0, z as f32 + 0.5), 0.6, 0.15);
    generated_view_with(
        &mut renderer,
        &hills,
        (1.0, 256, corner),
        std::slice::from_ref(&grass),
        inside,
        "caves inside.png",
        (false, false, 0.3, None),
    );
    // Cut open: the same ground with everything south of that cave taken away, from the emptied ground at the
    // cave's height, looking north at the cut rock.
    let cut = (Vec3::new(x as f32 + 0.5, y as f32 + 6.0, (z as f32 - 70.0).max(2.0)), 0.0, 0.05);
    let (pixels, _) = generated_view_with(
        &mut renderer,
        &hills,
        (1.0, 256, corner),
        std::slice::from_ref(&grass),
        cut,
        "caves cut open.png",
        (false, false, 0.3, Some(z)),
    );
    // Cut open, the rock shows a few large holes, not a web of small ones: in that row, of the hollows under the
    // ground, most of their air is in hollows of a hundred blocks or more.
    let _ = pixels;
    let under = |x: i32, y: i32| {
        let top = (-200..300).rev().find(|&t| map.get([x, t, z]) != 0).unwrap_or(-200);
        y < top - 2 && y > -190 && map.get([x, y, z]) == 0
    };
    let mut seen = std::collections::HashSet::new();
    let mut sizes = Vec::new();
    for x in 0..256 {
        for y in -190..300 {
            if seen.contains(&(x, y)) || !under(x, y) {
                continue;
            }
            let (mut size, mut todo) = (0, vec![(x, y)]);
            seen.insert((x, y));
            while let Some((px, py)) = todo.pop() {
                size += 1;
                for (nx, ny) in [(px + 1, py), (px - 1, py), (px, py + 1), (px, py - 1)] {
                    if (0..256).contains(&nx) && !seen.contains(&(nx, ny)) && under(nx, ny) {
                        seen.insert((nx, ny));
                        todo.push((nx, ny));
                    }
                }
            }
            sizes.push(size);
        }
    }
    let all: usize = sizes.iter().sum();
    let big: usize = sizes.iter().filter(|&&size| size >= 100).sum();
    println!("hollows cut open: {sizes:?}");
    assert!(all > 0 && big * 4 >= all * 3, "{big} of {all} blocks of air in hollows of a hundred or more");
}

#[test]
fn a_great_cave_mouth_opens_in_the_hillside_into_a_hall() {
    use voxear_terrain::generate::{BiomeDef, starters};
    let Some(mut renderer) = renderer() else { return };
    let caves = starters().into_iter().find(|starter| starter.name == "Highlands").unwrap().world(1, 1.0);
    let land = BiomeDef { temperature: [-60.0, 60.0], humidity: [0.0, 1.0], ..BiomeDef::default() };
    let grass = (land, "Grass", [0.36, 0.6, 0.22]);
    let rooms = caves.caves().expect("its caves").rooms_near([0.0, 200.0, 0.0], 2000.0);
    let mouth = rooms.iter().find(|room| room.mouth).expect("a mouth");
    let out = mouth.out.expect("where its passage comes out");
    let corner = [out[0] - 128.0, out[2] - 128.0];
    // From 45 m out down the hillside and a little over it, looking back at its mouth.
    let (dx, dz) = (out[0] - mouth.at[0], out[2] - mouth.at[2]);
    let long = (dx * dx + dz * dz).sqrt().max(0.01);
    let (ax, az) = (dx / long, dz / long);
    let eye = Vec3::new(128.0 + ax * 45.0, out[1] + 12.0, 128.0 + az * 45.0);
    let yaw = (-ax).atan2(-az);
    let (pixels, _) = generated_view(
        &mut renderer,
        &caves,
        (1.0, 256, corner),
        std::slice::from_ref(&grass),
        (eye, yaw, 0.2),
        "blocks cave mouth.png",
    );
    assert!(sky_pixels(&pixels) > 0);
    // From the hall's floor, looking out through its passage.
    let eye = Vec3::new(mouth.floor[0] - corner[0], mouth.floor[1] + 4.0, mouth.floor[2] - corner[1]);
    let (inside, _) = generated_view(
        &mut renderer,
        &caves,
        (1.0, 256, corner),
        std::slice::from_ref(&grass),
        (eye, (ax).atan2(az), 0.0),
        "blocks cave mouth inside.png",
    );
    assert!(sky_pixels(&inside) > 100, "sky through the mouth: {}", sky_pixels(&inside));
}

/// A picture of bricks, 16 pixels a side: three courses with dark mortar between, each brick a shade of its own.
fn bricks(renderer: &mut Renderer) -> voxear_render::TextureId {
    let size = 16u32;
    let rgba: Vec<u8> = (0..size * size)
        .flat_map(|i| {
            let (x, y) = (i % size, i / size);
            let course = y / 5;
            let along = (x + course * 4) % 8;
            let mortar = y % 5 == 4 || along == 7;
            let shade = 150 + ((course * 3 + (x + course * 4) / 8) % 3) * 22;
            let [r, g, b] = if mortar { [58, 54, 52] } else { [shade, shade * 3 / 5, shade / 2] };
            [r as u8, g as u8, b as u8, 255]
        })
        .collect();
    let source = voxear_render::TextureSource { name: "bricks", width: size, height: size, rgba: &rgba, srgb: true };
    renderer.add_texture(&source).unwrap()
}

/// A field of grass with a wall of bricks across it, its faces cut into `voxels`, seen from `eye` looking along
/// `towards`; and how long the frame's GPU work took at its least over a few frames, in milliseconds.
fn small_cubes_render(voxels: voxear_render::BlockVoxels, eye: Vec3, towards: Vec3) -> Option<(Vec<u8>, f32)> {
    // The sun from behind the camera's left shoulder, high enough to light the ground and the wall.
    small_cubes_scene(voxels, None, eye, towards, Vec3::new(-0.5, 0.7, -0.5), false)
}

/// As [`small_cubes_render`], the wall of stone slabs, each standing against its side nearer the camera, where
/// `slabs` says.
fn small_cubes_wall(voxels: voxear_render::BlockVoxels, eye: Vec3, towards: Vec3, slabs: bool) -> Option<(Vec<u8>, f32)> {
    small_cubes_scene(voxels, None, eye, towards, Vec3::new(-0.5, 0.7, -0.5), slabs)
}

/// The field and wall of [`small_cubes_render`], the wall's bricks sinking `own` small cubes deep in place of the
/// world's relief where it says, the sun from `towards_sun`, and the wall of slabs where `slabs` says.
fn small_cubes_scene(
    voxels: voxear_render::BlockVoxels,
    own: Option<f32>,
    eye: Vec3,
    towards: Vec3,
    towards_sun: Vec3,
    slabs: bool,
) -> Option<(Vec<u8>, f32)> {
    use voxear_terrain::blocks::{
        file::BlockKind,
        shape::{BlockFacing, BlockState},
    };
    let mut renderer = renderer()?;
    let mut file = BlockFile::default();
    file.ground.size = [32, 32];
    file.ground.height = 4;
    let standing = BlockState { facing: BlockFacing::North, ..BlockState::default() };
    file.blocks.push(BlockKind::slab_placed(&file.blocks[2].clone(), standing.to_byte()));
    let mut blocks = file.make_ground(None);
    for x in 8..24 {
        for y in 4..9 {
            blocks.set([x, y, 18], if slabs { 4 } else { 3 });
        }
    }
    let picture = bricks(&mut renderer);
    let (looks, faces) = file.faces();
    let surfaces: Vec<SurfaceLook> = looks
        .iter()
        .map(|look| {
            let [r, g, b] = look.color;
            // Stone is the wall's: bricks. Grass and dirt have no picture, only their colours.
            let stone = (r - g).abs() < 0.05;
            let desc = match stone {
                true => MaterialDesc { base_color_texture: Some(picture), roughness: 1.0, ..MaterialDesc::default() },
                false => MaterialDesc { base_color: [r, g, b, 1.0], roughness: 1.0, ..MaterialDesc::default() },
            };
            SurfaceLook {
                material: renderer.add_material(&desc).unwrap(),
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
                relief: if stone { own } else { None },
            }
        })
        .collect();
    let default = renderer.add_material(&MaterialDesc::default()).unwrap();
    let mut world = World::new();
    let look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels,
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    world.spawn((BlockWorld::new(blocks, &faces, 1.0), look, Transform::default()));
    let towards = towards.normalize();
    let facing = Quat::from_rotation_y(towards.x.atan2(towards.z)) * Quat::from_rotation_x(-towards.y.asin());
    world.spawn((Camera::default(), Transform::new(eye, facing, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun.normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.4, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    let mut time = 0.0;
    let mut least = f32::INFINITY;
    for _ in 0..40 {
        time += 1.0 / 60.0;
        renderer.render(&world, time).expect("frame renders");
        let spent: f32 = renderer.timings().iter().map(|(_, ms)| *ms).sum();
        if spent > 0.0 {
            least = least.min(spent);
        }
    }
    Some((renderer.read_pixels().expect("pixels").2, least))
}

#[test]
fn a_worlds_faces_are_cut_into_small_cubes_near_the_camera_and_plain_far_off() {
    use voxear_render::BlockVoxels;
    // Standing on the grass, looking a little down at the wall six metres off.
    let (eye, towards) = (Vec3::new(16.0, 5.7, 11.5), Vec3::new(0.15, -0.2, 1.0));
    let near = |voxels: BlockVoxels| small_cubes_render(voxels, eye, towards);
    let Some((plain, plain_ms)) = near(BlockVoxels::default()) else { return };
    let (cubes, cubes_ms) = near(BlockVoxels::of(8)).unwrap();
    let (flat, _) = near(BlockVoxels { count: 8, relief: 0.0 }).unwrap();
    let (fine, _) = near(BlockVoxels::of(16)).unwrap();
    keep_image("blocks plain faces.png", &plain);
    keep_image("blocks small cubes 8.png", &cubes);
    keep_image("blocks small cubes 8 flat.png", &flat);
    keep_image("blocks small cubes 16.png", &fine);
    eprintln!("a frame's passes: {plain_ms:.2} ms plain, {cubes_ms:.2} ms with small cubes");
    let unlike = |a: &[u8], b: &[u8]| {
        let pairs = a.chunks_exact(4).zip(b.chunks_exact(4));
        pairs.filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 6)).count() as f32 / (WIDTH * HEIGHT) as f32
    };
    assert!(unlike(&cubes, &plain) > 0.2, "small cubes show over the faces: {}", unlike(&cubes, &plain));
    assert!(unlike(&cubes, &flat) > 0.05, "sunk into them, not only squares: {}", unlike(&cubes, &flat));
    assert!(unlike(&fine, &cubes) > 0.1, "twice as many are finer: {}", unlike(&fine, &cubes));
    // The faces keep their colours: grass still green and about as bright all told.
    let mean = |pixels: &[u8]| {
        let sum = |c: usize| pixels.chunks_exact(4).map(|p| u64::from(p[c])).sum::<u64>() / u64::from(WIDTH * HEIGHT);
        [sum(0), sum(1), sum(2)]
    };
    let (was, now) = (mean(&plain), mean(&cubes));
    assert!((0..3).all(|c| now[c] * 100 > was[c] * 75 && now[c] <= was[c] + 6), "{now:?} against {was:?}");
    // The same picture twice.
    assert!(near(BlockVoxels::of(8)).unwrap().0 == cubes, "the same small cubes each time");

    // From high above, the small cubes are too small to tell apart, and the faces are as they are without.
    let (above, down) = (Vec3::new(16.0, 70.0, 16.0), Vec3::new(0.0, -1.0, 0.02));
    let (far_plain, _) = small_cubes_render(BlockVoxels::default(), above, down).unwrap();
    let (far_cubes, _) = small_cubes_render(BlockVoxels::of(8), above, down).unwrap();
    keep_image("blocks small cubes far.png", &far_cubes);
    assert!(unlike(&far_cubes, &far_plain) < 0.01, "plain far off: {}", unlike(&far_cubes, &far_plain));
}

#[test]
fn a_wall_of_slabs_is_cut_into_small_cubes_as_a_wall_of_cubes_is() {
    use voxear_render::BlockVoxels;
    let (eye, towards) = (Vec3::new(16.0, 5.7, 11.5), Vec3::new(0.15, -0.2, 1.0));
    let Some((plain, _)) = small_cubes_wall(BlockVoxels::default(), eye, towards, true) else { return };
    let (cubes, _) = small_cubes_wall(BlockVoxels::of(8), eye, towards, true).unwrap();
    keep_image("blocks slabs plain.png", &plain);
    keep_image("blocks slabs small cubes 8.png", &cubes);
    // The middle of the view, the wall's face alone.
    let (xs, ys) = (WIDTH * 2 / 5..WIDTH * 3 / 5, HEIGHT * 3 / 10..HEIGHT / 2);
    let mut unlike = 0;
    for y in ys.clone() {
        for x in xs.clone() {
            let (a, b) = (rgb_at(&plain, x, y), rgb_at(&cubes, x, y));
            unlike += usize::from((0..3).any(|c| a[c].abs_diff(b[c]) > 6));
        }
    }
    let share = unlike as f32 / (xs.len() * ys.len()) as f32;
    assert!(share > 0.2, "small cubes show over the slabs' faces: {share}");
}

#[test]
fn a_blocks_own_relief_its_small_cubes_shadows_and_its_outline_cut_where_its_edge_meets_the_air() {
    use voxear_render::BlockVoxels;
    let (eye, towards) = (Vec3::new(16.0, 5.7, 11.5), Vec3::new(0.15, -0.2, 1.0));
    let sun = Vec3::new(-0.5, 0.7, -0.5);
    let wall = |voxels: BlockVoxels, own: Option<f32>| small_cubes_scene(voxels, own, eye, towards, sun, false);
    let Some((flat, _)) = wall(BlockVoxels { count: 8, relief: 0.0 }, None) else { return };
    let (deep, _) = wall(BlockVoxels { count: 8, relief: 3.0 }, None).unwrap();
    let (own, _) = wall(BlockVoxels { count: 8, relief: 0.0 }, Some(3.0)).unwrap();
    keep_image("blocks own relief.png", &own);
    let unlike = |a: &[u8], b: &[u8]| {
        let pairs = a.chunks_exact(4).zip(b.chunks_exact(4));
        pairs.filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 6)).count() as f32 / (WIDTH * HEIGHT) as f32
    };
    // The wall's bricks sink as deep as their own relief says, the grass as flat as the world's: unlike the flat
    // world, and unlike the deep one only on the grass.
    assert!(unlike(&own, &flat) > 0.03, "the wall's own relief shows: {}", unlike(&own, &flat));
    assert!(unlike(&own, &deep) > 0.01, "the grass keeps the world's: {}", unlike(&own, &deep));
    let (all_own, _) = wall(BlockVoxels { count: 8, relief: 3.0 }, Some(3.0)).unwrap();
    assert!(all_own == deep, "its own relief the same as the world's draws the same");

    // From below the wall's top, looking up at it against the sky: the sun low across its face, its small cubes
    // shading those sunk below them, and those sunk at its top edge cutting into its outline.
    let (low, up) = (Vec3::new(16.0, 6.0, 12.0), Vec3::new(0.0, 0.45, 1.0));
    let across = Vec3::new(1.0, 0.25, -0.15);
    let (flat, _) = small_cubes_scene(BlockVoxels { count: 8, relief: 0.0 }, None, low, up, across, false).unwrap();
    let (cut, _) = small_cubes_scene(BlockVoxels { count: 8, relief: 4.0 }, None, low, up, across, false).unwrap();
    keep_image("blocks outline flat.png", &flat);
    keep_image("blocks outline cut.png", &cut);
    // Each column's sky over the wall in the flat picture, and the wall's top there; in the cut one, how many
    // pixels within a few of that top are the sky again.
    let pixel = |pixels: &[u8], x: u32, y: u32| {
        let at = ((y * WIDTH + x) * 4) as usize;
        [pixels[at], pixels[at + 1], pixels[at + 2]]
    };
    let near = |a: [u8; 3], b: [u8; 3]| (0..3).all(|c| a[c].abs_diff(b[c]) <= 10);
    let mut opened = 0;
    let mut edge = 0;
    for x in 0..WIDTH {
        let sky = pixel(&flat, x, 0);
        let Some(top) = (0..HEIGHT).find(|&y| !near(pixel(&flat, x, y), sky)) else { continue };
        if top == 0 || top + 8 >= HEIGHT {
            continue;
        }
        edge += 1;
        opened += (top..top + 6).filter(|&y| near(pixel(&cut, x, y), pixel(&flat, x, top - 1))).count();
    }
    eprintln!("{opened} pixels of the wall's top edge open to the sky over {edge} columns");
    assert!(edge > 100, "the wall's top seen against the sky: {edge} columns");
    assert!(opened > edge / 4, "small cubes sunk at its top cut into its outline: {opened} over {edge} columns");
    // The flat face's outline is whole: nothing is cut into it with no relief.
    let (none, _) = small_cubes_scene(BlockVoxels { count: 8, relief: 0.0 }, None, low, up, across, false).unwrap();
    assert!(none == flat);
}

#[test]
fn a_smooth_worlds_flat_ground_and_cliffs_are_drawn_as_small_cubes_near_and_plain_on_slopes() {
    use voxear_render::BlockVoxels;
    use voxear_terrain::blocks::{BlockMap, chunk::{AIR, fill_of}};
    // Flat ground 4 blocks up, a terrace 4 higher over its far half with a sheer cliff, and a ramp at 45 degrees.
    let height = |x: f32, z: f32| match z {
        _ if z < 20.0 => 4.0,
        _ if x < 20.0 => 8.0,
        _ => 4.0 + (z - 20.0).min(4.0),
    };
    let drawn = |voxels: BlockVoxels| {
        let mut renderer = renderer()?;
        let mut blocks = BlockMap::default();
        for z in 0..40 {
            for x in 0..40 {
                let surface = height(x as f32 + 0.5, z as f32 + 0.5);
                for y in 0..(surface.ceil() as i32 + 1) {
                    let depth = surface - (y as f32 + 0.5);
                    blocks.set_cell([x, y, z], if depth > 0.0 { 1 } else { AIR }, fill_of(depth, depth > 0.0));
                }
            }
        }
        let file = BlockFile { smooth: true, ..BlockFile::default() };
        let (looks, faces) = file.faces();
        let picture = bricks(&mut renderer);
        let surfaces: Vec<SurfaceLook> = looks
            .iter()
            .map(|_| SurfaceLook {
                material: renderer
                    .add_material(&MaterialDesc { base_color_texture: Some(picture), ..MaterialDesc::default() })
                    .unwrap(),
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
            })
            .collect();
        let default = renderer.add_material(&MaterialDesc::default()).unwrap();
        let mut world = World::new();
        let look = BlockLook {
            material: default,
            surfaces: Arc::from(surfaces),
            voxels,
            motions: Arc::from([]),
            light: Default::default(),
            ground_cover: Default::default(),
        };
        world.spawn((BlockWorld::made(blocks, &faces, 1.0, true), look, Transform::default()));
        let towards = Vec3::new(0.0, -0.45, 1.0).normalize();
        let facing = Quat::from_rotation_x(-towards.y.asin());
        world.spawn((Camera::default(), Transform::new(Vec3::new(20.0, 7.5, 12.0), facing, Vec3::ONE)));
        let sun = Quat::from_rotation_arc(Vec3::Z, -Vec3::new(-0.5, 0.7, -0.5).normalize());
        world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
        world.insert_resource(Sky { ambient: 0.4, ..Sky::default() });
        let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
        world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
        Some(render(&mut renderer, &world, 30))
    };
    let Some(plain) = drawn(BlockVoxels::default()) else { return };
    let cubes = drawn(BlockVoxels::of(8)).unwrap();
    keep_image("blocks smooth plain.png", &plain);
    keep_image("blocks smooth small cubes.png", &cubes);
    let unlike = |a: &[u8], b: &[u8]| {
        let pairs = a.chunks_exact(4).zip(b.chunks_exact(4));
        pairs.filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 6)).count() as f32 / (WIDTH * HEIGHT) as f32
    };
    assert!(unlike(&cubes, &plain) > 0.2, "small cubes over its flat ground: {}", unlike(&cubes, &plain));
}

/// A flat field of grass 160 blocks a side, its faces cut into `voxels`, seen from 1.7 m over one edge
/// looking along it, its plants (none drawn) `amount` of the most a point keeps, yellow, gone from 3.5 m: the
/// small cubes show only a few metres off at this size of picture.
fn meadow_render(renderer: &mut Renderer, amount: f32, voxels: voxear_render::BlockVoxels) -> Vec<u8> {
    meadow_render_with(renderer, amount, voxels, false)
}

/// The meadow, and with `steps` the ground beyond 30 m rising a block every two in steps of its top block, up past
/// the camera, so that from it only the steps' sides show.
fn meadow_render_with(
    renderer: &mut Renderer,
    amount: f32,
    voxels: voxear_render::BlockVoxels,
    steps: bool,
) -> Vec<u8> {
    use voxear_terrain::blocks::generate::tints::{TINT_STEP, cover_of};
    let mut file = BlockFile::default();
    file.ground.size = [160, 160];
    file.ground.height = 4;
    let mut blocks = file.make_ground(None);
    if steps {
        for z in 30..160u32 {
            for y in 4..(4 + (z - 30) / 2).min(60) {
                for x in 0..160u32 {
                    blocks.set([x as i32, y as i32, z as i32], file.ground.top);
                }
            }
        }
    }
    let (looks, faces) = file.faces();
    let mut covered = [0u32; 8];
    let surfaces: Vec<SurfaceLook> = looks
        .iter()
        .enumerate()
        .map(|(index, look)| {
            let [r, g, b] = look.color;
            if g > r + 0.1 {
                covered[index >> 5] |= 1 << (index & 31);
            }
            let desc = MaterialDesc { base_color: [r, g, b, 1.0], roughness: 1.0, ..MaterialDesc::default() };
            SurfaceLook {
                material: renderer.add_material(&desc).unwrap(),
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
        voxels,
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    let mut world = World::new();
    let spawned = world.spawn((BlockWorld::new(blocks, &faces, 1.0), look, Transform::default()));
    let side = (160 / TINT_STEP + 1) as usize;
    let [grass, foliage] = cover_of([0.7, 0.6, 0.03], amount * voxear_terrain::blocks::generate::tints::MOST_COVER);
    let points: Vec<u32> = (0..side * side).flat_map(|_| [grass << 24, foliage << 24]).collect();
    let tints = voxear_render::BlockTints {
        corner: [0, 0],
        size: side as u32,
        points: points.into(),
        far_corner: [0; 2],
        far_points: Arc::from([]),
        cover: [3.0, 0.5],
        covered,
    };
    world.insert(spawned, tints);
    let facing = Quat::from_rotation_x(0.12);
    world.spawn((Camera::default(), Transform::new(Vec3::new(80.0, 5.7, 2.0), facing, Vec3::ONE)));
    let towards_sun = Vec3::new(-0.5, 0.7, -0.5).normalize();
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.4, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    render(renderer, &world, 30)
}

#[test]
fn ground_under_plants_is_shaded_and_far_grass_stands_in_its_small_cubes() {
    use voxear_render::BlockVoxels;
    let Some(mut renderer) = renderer() else { return };
    let bare = meadow_render(&mut renderer, 0.0, BlockVoxels::of(8));
    let grown = meadow_render(&mut renderer, 1.0, BlockVoxels::of(8));
    let plain = meadow_render(&mut renderer, 1.0, BlockVoxels::default());
    keep_image("meadow bare.png", &bare);
    keep_image("meadow grown.png", &grown);
    keep_image("meadow grown plain.png", &plain);
    // At the camera's feet, under three metres off, where the plants are drawn: the ground under them is in their
    // shade, a third darker before the picture's sRGB.
    let light = |pixels: &[u8]| {
        let points: Vec<[i32; 3]> =
            (340..360).flat_map(|y| (270..370).map(move |x| (x, y))).map(|(x, y)| rgb_at(pixels, x, y)).collect();
        points.iter().map(|[r, g, b]| r + g + b).sum::<i32>() as f32 / points.len() as f32
    };
    let (open, shaded) = (light(&bare), light(&grown));
    assert!(shaded < open * 0.92 && shaded > open * 0.7, "shaded under its plants: {shaded:.0} against {open:.0}");
    // Past where they fade, four to five metres off, the small cubes of the plants stand in their colour among those
    // sunk round them, where the bare field is all grass. Seen at a slant the standing cubes hide most of the sunk
    // ones, as grass hides the ground, so the field is mostly their colour, its grain in their lit tops and shaded
    // sides, with the ground showing between them here and there.
    let band = |pixels: &[u8]| -> Vec<[i32; 3]> {
        (240..285).flat_map(|y| (0..WIDTH).map(move |x| (x, y))).map(|(x, y)| rgb_at(pixels, x, y)).collect()
    };
    let yellow = |pixels: &[u8]| {
        let points = band(pixels);
        points.iter().filter(|[r, g, b]| *r > b + 70 && *g > b + 70).count() as f32 / points.len() as f32
    };
    let (was, now) = (yellow(&bare), yellow(&grown));
    assert!(was < 0.02, "the bare field is not yellow: {was:.2}");
    assert!(now > 0.5, "the far grass stands in its colour: {now:.2} of the pixels");
    let points = band(&grown);
    let gaps = points.iter().filter(|[r, g, _]| *g > r + 10).count() as f32 / points.len() as f32;
    assert!(gaps > 0.005 && gaps < 0.4, "the ground between the blades: {gaps:.3} of the pixels");
    let lights: Vec<f32> =
        points.iter().filter(|[r, g, b]| *r > b + 70 && *g > b + 70).map(|[r, g, b]| (r + g + b) as f32).collect();
    let mean = lights.iter().sum::<f32>() / lights.len() as f32;
    let spread = (lights.iter().map(|l| (l - mean).powi(2)).sum::<f32>() / lights.len() as f32).sqrt();
    assert!(spread > 15.0, "the blades' tops and sides: a spread of {spread:.1}");
    // A world whose faces are not cut into small cubes has cells of grass as small, in its colour alone.
    let cells = yellow(&plain);
    assert!(cells > 0.15 && cells < 0.85, "cells of grass: {cells:.2}");
}

/// Steps of grass rising past the camera, far past where the plants on them are drawn: only their sides show, and
/// the foot of each, where the plants on the step in front would stand in front of it, takes their colour, so the
/// slope is not striped with bare sides.
#[test]
fn the_foot_of_each_step_past_the_grass_takes_its_colour() {
    use voxear_render::BlockVoxels;
    let Some(mut renderer) = renderer() else { return };
    let bare = meadow_render_with(&mut renderer, 0.0, BlockVoxels::default(), true);
    let grown = meadow_render_with(&mut renderer, 1.0, BlockVoxels::default(), true);
    keep_image("steps bare.png", &bare);
    keep_image("steps grown.png", &grown);
    // Near the top of the picture, where the steps stand over the camera: yellow where the plants' colour is laid
    // over the green sides, as much red as green.
    let yellow = |pixels: &[u8]| {
        let points: Vec<[i32; 3]> =
            (20..60).flat_map(|y| (0..WIDTH).map(move |x| (x, y))).map(|(x, y)| rgb_at(pixels, x, y)).collect();
        let yellow = points.iter().filter(|[r, g, b]| *r > b + 40 && *g > b + 40 && *r > g - 15);
        yellow.count() as f32 / points.len() as f32
    };
    let (was, now) = (yellow(&bare), yellow(&grown));
    assert!(was < 0.02, "bare steps are not yellow: {was:.2}");
    assert!(now > 0.1 && now < 0.9, "the feet of the steps take the plants' colour, not the whole sides: {now:.2}");
}

/// A tree of blocks on a field of grass, a trunk with a crown of leaves over it, seen from in front: its leaves
/// swaying or not, in a Wind Zone of `wind` or none, as it is after one second and after a second and a half.
fn leaves_render(sways: bool, wind: Option<f32>) -> Option<[Vec<u8>; 2]> {
    use voxear_render::WindZone;
    use voxear_terrain::blocks::file::BlockKind;
    let mut renderer = renderer()?;
    let mut file = BlockFile::default();
    file.ground.size = [32, 32];
    file.ground.height = 4;
    file.blocks.push(BlockKind { sways, ..BlockKind::colored("Leaves", [0.16, 0.42, 0.12]) });
    let leaves = file.blocks.len() as u16;
    let mut blocks = file.make_ground(None);
    for y in 7..11 {
        for z in 14..19 {
            for x in 14..19 {
                blocks.set([x, y, z], leaves);
            }
        }
    }
    for y in 4..9 {
        blocks.set([16, y, 16], 3);
    }
    let (looks, faces) = file.faces();
    let surfaces: Vec<SurfaceLook> = looks
        .iter()
        .map(|look| {
            let [r, g, b] = look.color;
            let desc = MaterialDesc { base_color: [r, g, b, 1.0], roughness: 1.0, ..MaterialDesc::default() };
            SurfaceLook {
                material: renderer.add_material(&desc).unwrap(),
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
    let mut world = World::new();
    let look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    world.spawn((BlockWorld::new(blocks, &faces, 1.0), look, Transform::default()));
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(16.5, 7.5, 4.0))));
    let towards_sun = Vec3::new(-0.5, 0.7, -0.5).normalize();
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    if let Some(strength) = wind {
        world.spawn((WindZone { strength, ..WindZone::default() }, Transform::default()));
    }
    world.insert_resource(Sky { ambient: 0.4, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    let mut time = 0.0;
    let mut after = |frames: u32| {
        for _ in 0..frames {
            time += 1.0 / 60.0;
            renderer.render(&world, time).expect("frame renders");
        }
        renderer.read_pixels().expect("pixels").2
    };
    Some([after(60), after(30)])
}

#[test]
fn leaves_that_sway_stir_in_the_wind_fixed_to_their_wood_and_nothing_else_moves() {
    let Some([calm, calm_later]) = leaves_render(true, None) else { return };
    let [windy, windy_later] = leaves_render(true, Some(2.0)).unwrap();
    let [stiff, stiff_later] = leaves_render(false, Some(2.0)).unwrap();
    keep_image("leaves calm.png", &calm);
    keep_image("leaves in the wind.png", &windy);
    keep_image("leaves in the wind later.png", &windy_later);
    let unlike = |a: &[u8], b: &[u8], rows: std::ops::Range<u32>| {
        let differs = |x: u32, y: u32| (0..3).any(|c| rgb_at(a, x, y)[c].abs_diff(rgb_at(b, x, y)[c]) > 6);
        let count = rows.clone().flat_map(|y| (0..WIDTH).map(move |x| (x, y))).filter(|&(x, y)| differs(x, y)).count();
        count as f32 / (rows.len() as u32 * WIDTH) as f32
    };
    let all = 0..HEIGHT;
    assert!(unlike(&calm, &calm_later, all.clone()) < 0.001, "with no wind nothing moves");
    assert!(unlike(&stiff, &stiff_later, all.clone()) < 0.001, "nor do leaves that do not sway");
    assert!(unlike(&stiff, &calm, all.clone()) < 0.001, "which are as leaves in no wind");
    let moved = unlike(&windy, &windy_later, all.clone());
    assert!(moved > 0.004, "leaves that sway stir from moment to moment: {moved}");
    // Their edges stand apart from where they are in a calm. Their faces are lit as in a calm: a swaying block reads
    // the sun's shadow where it stands, so its shadow on itself moves with it.
    let apart = unlike(&windy, &calm, all.clone());
    assert!(apart > 0.001, "and stand apart from where they are in a calm: {apart}");
    // The grass at the camera's feet is as still as ever, past the crown's shadow.
    let ground = HEIGHT * 5 / 6..HEIGHT;
    assert!(unlike(&windy, &windy_later, ground.clone()) < 0.001, "the ground does not move");
    assert!(unlike(&windy, &calm, ground) < 0.001, "nor did the wind change it");
    // The trunk stands where it stood: its dark column is in the same place.
    let trunk = |pixels: &[u8]| {
        let dark: Vec<u32> = (0..WIDTH).filter(|&x| rgb_at(pixels, x, 225).iter().sum::<i32>() < 200).collect();
        (dark.first().copied(), dark.last().copied())
    };
    let (stood, stands) = (trunk(&calm), trunk(&windy));
    assert!(stood.0.is_some() && stands == stood, "{stands:?} against {stood:?}");
}

/// A low bush of swaying leaf blocks on a field of grass, and a crown of them high over it, seen from in front with
/// no wind, as it is after forty frames with someone standing in the bush at `pusher` or no one, and plants moving as
/// `motion` says.
fn pushed_leaves_render(pusher: Option<Vec3>, motion: Option<voxear_render::FoliageMotion>) -> Option<Vec<u8>> {
    use voxear_render::{FoliageInteraction, Walkers};
    use voxear_terrain::blocks::file::BlockKind;
    let mut renderer = renderer()?;
    let mut file = BlockFile::default();
    file.ground.size = [32, 32];
    file.ground.height = 4;
    file.blocks.push(BlockKind { sways: true, ..BlockKind::colored("Leaves", [0.16, 0.42, 0.12]) });
    let leaves = file.blocks.len() as u16;
    let mut blocks = file.make_ground(None);
    for z in 10..14 {
        for x in 14..19 {
            for y in [4, 5, 10, 11, 12] {
                blocks.set([x, y, z], leaves);
            }
        }
    }
    let (looks, faces) = file.faces();
    let surfaces: Vec<SurfaceLook> = looks
        .iter()
        .map(|look| {
            let [r, g, b] = look.color;
            let desc = MaterialDesc { base_color: [r, g, b, 1.0], roughness: 1.0, ..MaterialDesc::default() };
            SurfaceLook {
                material: renderer.add_material(&desc).unwrap(),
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
    let mut world = World::new();
    let look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    world.spawn((BlockWorld::new(blocks, &faces, 1.0), look, Transform::default()));
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(16.5, 7.5, 2.0))));
    let towards_sun = Vec3::new(-0.5, 0.7, -0.5).normalize();
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    if let Some(at) = pusher {
        world.insert_resource(Walkers(vec![(at, FoliageInteraction { radius: 2.0, strength: 1.0 })]));
    }
    if let Some(motion) = motion {
        world.insert_resource(motion);
    }
    world.insert_resource(Sky { ambient: 0.4, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    for frame in 1..=40 {
        renderer.render(&world, frame as f32 / 60.0).expect("frame renders");
    }
    Some(renderer.read_pixels().expect("pixels").2)
}

#[test]
fn leaf_blocks_part_round_someone_standing_in_them_but_not_a_crown_high_over_them() {
    use voxear_render::FoliageMotion;
    // Someone in the bush's front left corner, as wide round as two blocks.
    let inside = Some(Vec3::new(14.5, 5.0, 10.5));
    let Some(alone) = pushed_leaves_render(None, None) else { return };
    let pushed = pushed_leaves_render(inside, None).unwrap();
    let off =
        pushed_leaves_render(inside, Some(FoliageMotion { interaction: false, wind: 0.0, ..FoliageMotion::default() }));
    keep_image("leaves alone.png", &alone);
    keep_image("leaves pushed.png", &pushed);
    let unlike = |a: &[u8], b: &[u8], rows: std::ops::Range<u32>| {
        let differs = |x: u32, y: u32| (0..3).any(|c| rgb_at(a, x, y)[c].abs_diff(rgb_at(b, x, y)[c]) > 6);
        let count = rows.clone().flat_map(|y| (0..WIDTH).map(move |x| (x, y))).filter(|&(x, y)| differs(x, y)).count();
        count as f32 / (rows.len() as u32 * WIDTH) as f32
    };
    let (crown, bush) = (0..HEIGHT * 2 / 5, HEIGHT / 2..HEIGHT);
    let parted = unlike(&alone, &pushed, bush.clone());
    assert!(parted > 0.004, "the bush parts round who stands in it: {parted}");
    let crowned = unlike(&alone, &pushed, crown);
    assert!(crowned < 0.001, "the crown high over them stands as it stood: {crowned}");
    let ignored = unlike(&alone, &off.unwrap(), 0..HEIGHT);
    assert!(ignored < 0.001, "nothing parts with interaction off: {ignored}");
}

/// A picture of leaves, 16 pixels a side: leaves in three greens with clear gaps between them.
fn leaf_picture(renderer: &mut Renderer) -> voxear_render::TextureId {
    let size = 16u32;
    let rgba: Vec<u8> = (0..size * size)
        .flat_map(|i| {
            let (x, y) = (i % size, i / size);
            let mixed = (x * 7 + y * 13 + (x / 2) * (y / 2) * 5) % 11;
            let clear = mixed < 3;
            let [r, g, b] = [[52, 120, 30], [70, 150, 38], [96, 178, 48]][(mixed % 3) as usize];
            [r, g, b, if clear { 0 } else { 255 }]
        })
        .collect();
    let source = voxear_render::TextureSource { name: "leaves", width: size, height: size, rgba: &rgba, srgb: true };
    renderer.add_texture(&source).unwrap()
}

/// How a tree's leaves and the vines on it are drawn in [`tree_render`].
#[derive(Clone, Copy, PartialEq)]
struct TreeLook {
    /// Whether its leaves are bushy.
    bushy: bool,
    /// Whether its leaves have a cut-out picture rather than a colour alone.
    pictured: bool,
    /// Whether vines hang from its crown and climb its trunk.
    vines: bool,
    wind: Option<f32>,
    /// Whether the tree grows vines of its own, as a `.voxplant` with `vines` does.
    grown_vines: bool,
    /// Whether its world is drawn smooth.
    smooth: bool,
    /// Whether its leaves' material is a foliage one, lit as leaves are.
    foliage: bool,
}

/// A birch of blocks on a field of grass, grown from a seed, seen from `eye` looking `towards`, after one second
/// and after a second and a half; with how many loose quads its chunks hold.
fn tree_render(look: TreeLook, eye: Vec3, towards: Vec3) -> Option<([Vec<u8>; 2], u32)> {
    use voxear_render::WindZone;
    use voxear_terrain::blocks::{
        block::BlockShape,
        file::BlockKind,
        plant::{PlantDef, PlantPart},
    };
    let mut renderer = renderer()?;
    let mut file = BlockFile::default();
    file.ground.size = [48, 48];
    file.ground.height = 4;
    file.blocks.push(BlockKind::colored("Birch Log", [0.86, 0.85, 0.8]));
    let wood = file.blocks.len() as u16;
    let shape = if look.bushy { BlockShape::Bushy } else { BlockShape::Cube };
    let leaf = BlockKind { sways: true, shape, cutout: look.pictured, ..BlockKind::colored("Birch Leaves", [0.3, 0.62, 0.16]) };
    file.blocks.push(BlockKind { material: look.pictured.then(|| "leaves".to_string()), ..leaf });
    let leaves = file.blocks.len() as u16;
    file.blocks.push(BlockKind { sways: true, shape: BlockShape::Vine, ..BlockKind::colored("Vine", [0.2, 0.46, 0.14]) });
    let vine = file.blocks.len() as u16;
    let mut blocks = file.make_ground(None);
    let birch = PlantDef {
        height: [8.0, 8.0],
        trunk: 1.0,
        taper: 0.0,
        bend: 0.0,
        crown_width: [7.0, 7.0],
        crown_height: [6.0, 6.0],
        leaf_size: 3.4,
        leaf_density: 0.9,
        roots: 0,
        vines: if look.grown_vines { 1.0 } else { 0.0 },
        ..PlantDef::default()
    };
    for (at, part) in birch.grow(5).parts() {
        let block = match part {
            PlantPart::Leaf => leaves,
            PlantPart::Vine => vine,
            _ => wood,
        };
        blocks.set([24 + at[0], 4 + at[1], 24 + at[2]], block);
    }
    if look.vines {
        // Up the trunk's side towards the camera, and hanging from under the crown here and there.
        for y in 4..9 {
            blocks.set([24, y, 23], vine);
        }
        for (x, z, long) in [(21, 22, 4), (27, 21, 3), (22, 26, 5), (26, 27, 2), (20, 24, 3)] {
            let Some(under) = (5..16).find(|&y| blocks.get([x, y, z]) == leaves && blocks.get([x, y - 1, z]) == 0) else {
                continue;
            };
            for y in under - long..under {
                blocks.set([x, y, z], vine);
            }
        }
    }
    let picture = look.pictured.then(|| leaf_picture(&mut renderer));
    let (looks, faces) = file.faces();
    let surfaces: Vec<SurfaceLook> = looks
        .iter()
        .map(|face| {
            // A block's colour is sRGB; a material's is linear.
            let [r, g, b] = face.color.map(|c| c.powf(2.2));
            let pictured = face.material.is_some();
            let desc = MaterialDesc {
                base_color: if pictured { [1.0; 4] } else { [r, g, b, 1.0] },
                base_color_texture: picture.filter(|_| pictured),
                alpha_cutoff: pictured.then_some(0.5),
                roughness: 1.0,
                // The leaves alone, picked out by their colour.
                foliage: look.foliage && face.color == [0.3, 0.62, 0.16],
                ..MaterialDesc::default()
            };
            SurfaceLook {
                material: renderer.add_material(&desc).unwrap(),
                size: 1.0,
                sharpness: 0.0,
                triplanar: true,
                tracks: 0.0,
                fills_in: 0.0,
                liquid: Default::default(),
                glitter: false,
                leafy: face.leafy,
                mixed: face.mixed,
                tint: 0,
                repeats: Default::default(),
                relief: None,
            }
        })
        .collect();
    let default = renderer.add_material(&MaterialDesc::default()).unwrap();
    let mut world = World::new();
    let block_look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    let made = BlockWorld::made(blocks, &faces, 1.0, look.smooth);
    let loose = made.meshes.values().map(|mesh| mesh.loose().1).sum();
    world.spawn((made, block_look, Transform::default()));
    let towards = towards.normalize();
    let turned = Quat::from_rotation_y(towards.x.atan2(towards.z)) * Quat::from_rotation_x(-towards.y.asin());
    world.spawn((Camera::default(), Transform::new(eye, turned, Vec3::ONE)));
    let towards_sun = Vec3::new(-0.5, 0.7, -0.5).normalize();
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    if let Some(strength) = look.wind {
        world.spawn((WindZone { strength, ..WindZone::default() }, Transform::default()));
    }
    world.insert_resource(Sky { ambient: 0.4, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    let mut time = 0.0;
    let mut after = |frames: u32| {
        for _ in 0..frames {
            time += 1.0 / 60.0;
            renderer.render(&world, time).expect("frame renders");
        }
        renderer.read_pixels().expect("pixels").2
    };
    Some(([after(60), after(30)], loose))
}

#[test]
fn bushy_leaves_reach_out_past_their_blocks_in_tufts_with_a_picture_or_none_and_sway() {
    let (eye, towards) = (Vec3::new(21.0, 10.5, 14.5), Vec3::new(0.3, 0.0, 1.0));
    let plain = TreeLook {
        bushy: false,
        pictured: false,
        vines: false,
        grown_vines: false,
        wind: None,
        smooth: false,
        foliage: false,
    };
    let Some(([cubes, _], none)) = tree_render(plain, eye, towards) else { return };
    let ([bushy, bushy_later], loose) = tree_render(TreeLook { bushy: true, ..plain }, eye, towards).unwrap();
    let ([pictured, _], _) = tree_render(TreeLook { bushy: true, pictured: true, ..plain }, eye, towards).unwrap();
    let ([flat, _], _) = tree_render(TreeLook { pictured: true, ..plain }, eye, towards).unwrap();
    let ([windy, windy_later], _) = tree_render(TreeLook { bushy: true, wind: Some(2.0), ..plain }, eye, towards).unwrap();
    keep_image("leaves cubes.png", &cubes);
    keep_image("leaves bushy.png", &bushy);
    keep_image("leaves bushy pictured.png", &pictured);
    keep_image("leaves bushy later.png", &bushy_later);
    keep_image("leaves cubes pictured.png", &flat);
    keep_image("leaves bushy in the wind.png", &windy);
    assert_eq!(none, 0, "a tree of cubes has no sheets");
    assert!(loose > 100 && loose % 3 == 0, "three sheets to each block of the crown's outside: {loose}");
    // How much of the picture is leaves: green well over red and blue.
    let leafy = |pixels: &[u8]| {
        let green = |p: &[u8]| i32::from(p[1]) > i32::from(p[0]) + 6 && i32::from(p[1]) > i32::from(p[2]) + 6;
        let upper = &pixels[..(WIDTH * HEIGHT / 2 * 4) as usize];
        upper.chunks_exact(4).filter(|p| green(p)).count() as f32 / (WIDTH * HEIGHT / 2) as f32
    };
    eprintln!("leaves: {} cubes, {} bushy, {} pictured cubes, {} pictured bushy", leafy(&cubes), leafy(&bushy), leafy(&flat), leafy(&pictured));
    // The crown of tufts is wider and taller than the crown of cubes: leaves stand where the sky was.
    assert!(leafy(&bushy) > leafy(&cubes) * 1.04, "{} against {}", leafy(&bushy), leafy(&cubes));
    assert!(leafy(&pictured) > leafy(&flat) * 1.1, "{} against {}", leafy(&pictured), leafy(&flat));
    // Its outline is ragged: along the crown's edge, sky and leaf change places far more often than a cube's does.
    let edges = |pixels: &[u8]| {
        let green = |x: u32, y: u32| {
            let [r, g, b] = rgb_at(pixels, x, y);
            g > r + 6 && g > b + 6
        };
        (0..HEIGHT / 2).map(|y| (1..WIDTH).filter(|&x| green(x, y) != green(x - 1, y)).count()).sum::<usize>()
    };
    eprintln!("edges: {} cubes, {} bushy", edges(&cubes), edges(&bushy));
    assert!(edges(&bushy) > edges(&cubes) * 2, "{} against {}", edges(&bushy), edges(&cubes));
    // Still with no wind, stirring in it.
    let unlike = |a: &[u8], b: &[u8]| {
        let pairs = a.chunks_exact(4).zip(b.chunks_exact(4));
        pairs.filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 6)).count() as f32 / (WIDTH * HEIGHT) as f32
    };
    // A still crown is the same but for a few pixels along its fine edges and shadows.
    let (still, stirred) = (unlike(&bushy, &bushy_later), unlike(&windy, &windy_later));
    eprintln!("moved: {still} with no wind, {stirred} in it");
    assert!(still < 0.01, "with no wind nothing moves: {still}");
    assert!(stirred > 0.03 && stirred > still * 4.0, "tufts stir in the wind: {stirred} against {still}");
}

#[test]
fn a_crown_of_cut_out_leaves_in_a_smooth_world_is_seen_through_as_in_a_world_of_cubes() {
    let (eye, towards) = (Vec3::new(21.0, 10.5, 14.5), Vec3::new(0.3, 0.0, 1.0));
    let cubes = TreeLook {
        bushy: false,
        pictured: true,
        vines: false,
        grown_vines: false,
        wind: None,
        smooth: false,
        foliage: false,
    };
    let Some(([flat, _], _)) = tree_render(cubes, eye, towards) else { return };
    let ([smooth, _], _) = tree_render(TreeLook { smooth: true, ..cubes }, eye, towards).unwrap();
    let ([solid, _], _) = tree_render(TreeLook { smooth: true, pictured: false, ..cubes }, eye, towards).unwrap();
    keep_image("leaves smooth pictured.png", &smooth);
    keep_image("leaves smooth plain.png", &solid);
    // Of the picture's upper half, the crown and the sky: how much is leaves, and how much sky shows through it.
    let leafy = |pixels: &[u8]| {
        let green = |p: &[u8]| i32::from(p[1]) > i32::from(p[0]) + 6 && i32::from(p[1]) > i32::from(p[2]) + 6;
        let upper = &pixels[..(WIDTH * HEIGHT / 2 * 4) as usize];
        upper.chunks_exact(4).filter(|p| green(p)).count() as f32 / (WIDTH * HEIGHT / 2) as f32
    };
    let (cut, seen, whole) = (leafy(&flat), leafy(&smooth), leafy(&solid));
    eprintln!("leaves: {cut} cubes cut out, {seen} smooth cut out, {whole} smooth plain");
    // Smooth, the crown's blocks are cubes as they are among cubes, and cut out as they are: about as much of it.
    // (With no picture, the same crown is smoothed into a rounder one, through which nothing is seen.)
    assert!(cut > 0.05 && (seen - cut).abs() < cut * 0.15, "{seen} against {cut}");
    // Where the sky is seen through the crown of cubes, and not through the plain smooth one, it is through the
    // smooth world's cut-out crown too, mostly.
    let sky = |pixels: &[u8], x: u32, y: u32| {
        let [r, g, b] = rgb_at(pixels, x, y);
        b > r + 20 && b >= g
    };
    let (mut both, mut cubes_only) = (0, 0);
    for y in 0..HEIGHT / 2 {
        for x in WIDTH / 4..WIDTH * 3 / 4 {
            let through = sky(&flat, x, y) && !sky(&solid, x, y);
            if through {
                if sky(&smooth, x, y) { both += 1 } else { cubes_only += 1 }
            }
        }
    }
    assert!(
        both > 200 && both > cubes_only * 4,
        "sky through both crowns at {both} pixels, through the cubes alone at {cubes_only}"
    );
}

#[test]
fn a_crown_of_leaf_blocks_with_a_foliage_material_glows_with_the_sun_behind_it() {
    // Under the crown on its far side from the sun, looking up through it towards the sun.
    let (eye, towards) = (Vec3::new(31.0, 6.0, 31.0), Vec3::new(-1.0, 0.9, -1.0));
    let plain = TreeLook {
        bushy: false,
        pictured: true,
        vines: false,
        grown_vines: false,
        wind: None,
        smooth: false,
        foliage: false,
    };
    // How bright its leaves are, where the crown without foliage lighting shows them, against that crown.
    let glow = |look: TreeLook, name: &str| {
        let ([dark, _], _) = tree_render(look, eye, towards)?;
        let ([lit, _], _) = tree_render(TreeLook { foliage: true, ..look }, eye, towards).unwrap();
        keep_image(&format!("leaves from behind {name}.png"), &dark);
        keep_image(&format!("leaves from behind {name} foliage.png"), &lit);
        let leaves: Vec<(u32, u32)> = (0..HEIGHT)
            .flat_map(|y| (0..WIDTH).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let [r, g, b] = rgb_at(&dark, x, y);
                g > r + 6 && g > b + 6
            })
            .collect();
        assert!(leaves.len() > 2000, "the crown is in view: {} pixels", leaves.len());
        let bright = |pixels: &[u8]| {
            let sum: i32 = leaves.iter().map(|&(x, y)| rgb_at(pixels, x, y).iter().sum::<i32>()).sum();
            sum as f32 / leaves.len() as f32
        };
        Some((bright(&dark), bright(&lit)))
    };
    let Some((dark, lit)) = glow(plain, "cubes") else { return };
    let (smooth_dark, smooth_lit) = glow(TreeLook { smooth: true, ..plain }, "smooth").unwrap();
    eprintln!("leaves from behind: {dark:.1} to {lit:.1} among cubes, {smooth_dark:.1} to {smooth_lit:.1} smooth");
    // The sun comes through a leaf's face turned from it, in the leaf's own colour, in either kind of world.
    assert!(lit > dark * 1.25, "{lit:.1} against {dark:.1}");
    assert!(smooth_lit > smooth_dark * 1.25, "smooth: {smooth_lit:.1} against {smooth_dark:.1}");
}

#[test]
fn vines_cling_to_the_trunk_and_hang_from_the_crown_swaying_where_they_hang_free() {
    let (eye, towards) = (Vec3::new(21.0, 8.5, 15.5), Vec3::new(0.3, 0.0, 1.0));
    let bare = TreeLook {
        bushy: true,
        pictured: false,
        vines: false,
        grown_vines: false,
        wind: None,
        smooth: false,
        foliage: false,
    };
    let Some(([without, _], tufts)) = tree_render(bare, eye, towards) else { return };
    let ([with, later], loose) = tree_render(TreeLook { vines: true, ..bare }, eye, towards).unwrap();
    let ([windy, windy_later], _) = tree_render(TreeLook { vines: true, wind: Some(2.0), ..bare }, eye, towards).unwrap();
    keep_image("vines none.png", &without);
    keep_image("vines.png", &with);
    keep_image("vines in the wind.png", &windy);
    assert!(loose > tufts + 10, "the vines' sheets beside the leaves': {loose} against {tufts}");
    let unlike = |a: &[u8], b: &[u8], columns: std::ops::Range<u32>, rows: std::ops::Range<u32>| {
        let differs = |x: u32, y: u32| (0..3).any(|c| rgb_at(a, x, y)[c].abs_diff(rgb_at(b, x, y)[c]) > 6);
        let all = rows.clone().flat_map(|y| columns.clone().map(move |x| (x, y)));
        all.filter(|&(x, y)| differs(x, y)).count() as f32 / (rows.len() * columns.len()) as f32
    };
    // Vines show under the crown and on the trunk, where there were none.
    let under = HEIGHT / 2..HEIGHT * 5 / 6;
    let shown = unlike(&with, &without, 0..WIDTH, under.clone());
    assert!(shown > 0.01, "vines under the crown: {shown}");
    // The one on the trunk stands still in the wind; those hanging free sway.
    let (still, swayed) = (unlike(&with, &later, 0..WIDTH, under.clone()), unlike(&windy, &windy_later, 0..WIDTH, under));
    eprintln!("vines: {shown} shown, {still} moved with no wind, {swayed} in it");
    assert!(still < 0.01 && swayed > still * 3.0 + 0.004, "{swayed} against {still}");
}

#[test]
fn a_trees_own_vines_hang_from_its_leaves_seen_from_below_and_from_the_side() {
    let look = TreeLook {
        bushy: true,
        pictured: true,
        vines: false,
        grown_vines: true,
        wind: None,
        smooth: false,
        foliage: false,
    };
    // From under the crown's edge looking up into it, and from the side at the crown's foot, near and further off.
    let views = [
        ("below", Vec3::new(21.5, 6.0, 19.0), Vec3::new(0.35, 0.9, 0.6)),
        ("side", Vec3::new(24.5, 10.0, 15.0), Vec3::new(0.0, 0.05, 1.0)),
        ("side far", Vec3::new(24.5, 11.0, 2.0), Vec3::new(0.0, 0.02, 1.0)),
    ];
    for (name, eye, towards) in views {
        let Some(([with, _], _)) = tree_render(look, eye, towards) else { return };
        let ([without, _], _) = tree_render(TreeLook { grown_vines: false, ..look }, eye, towards).unwrap();
        keep_image(&format!("tree vines {name}.png"), &with);
        keep_image(&format!("tree vines {name} none.png"), &without);
    }
}

#[test]
fn a_look_pack_colours_the_water_of_blocks_and_leaves_the_ground_as_it_was() {
    use voxear_render::{WaterLook, WornLook};
    let Some(mut renderer) = renderer() else { return };
    let mut world = pond(&mut renderer, &[]);
    // Straight down on the pond from above its middle: water in the middle of the picture, grass round it.
    let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    world.spawn((Camera::default(), Transform::new(Vec3::new(32.0, 44.0, 32.0), down, Vec3::ONE)));
    let own = render(&mut renderer, &world, 8);
    // The level's own lighting, with a pack's water over it: as red as wine.
    let worn = WornLook {
        sky: *world.resource::<Sky>().unwrap(),
        sun: None,
        post: *world.resource::<PostProcess>().unwrap(),
        voxels: None,
        water: WaterLook { deep: Some([0.7, 0.05, 0.1]), ..WaterLook::default() },
        shader: None,
    };
    world.insert_resource(worn);
    let wine = render(&mut renderer, &world, 8);
    keep_image("block water own.png", &own);
    keep_image("block water of a pack.png", &wine);
    let (middle, corner) = ((WIDTH / 2, HEIGHT / 2), (20, 20));
    let (was, now) = (rgb_at(&own, middle.0, middle.1), rgb_at(&wine, middle.0, middle.1));
    assert!(was[1] > was[0] + 10, "the pond is its block's green to begin with: {was:?}");
    assert!(now[0] > now[1] + 20 && now[0] > was[0] + 20, "and the pack's red under it: {now:?} against {was:?}");
    let (grass, still) = (rgb_at(&own, corner.0, corner.1), rgb_at(&wine, corner.0, corner.1));
    assert!((0..3).all(|c| (grass[c] - still[c]).abs() <= 2), "the grass is as it was: {still:?} against {grass:?}");
    // A pack that sets no water leaves each block's own.
    world.insert_resource(WornLook { water: WaterLook::default(), ..worn });
    let back = render(&mut renderer, &world, 8);
    let again = rgb_at(&back, middle.0, middle.1);
    assert!((0..3).all(|c| (again[c] - was[c]).abs() <= 3), "its own again: {again:?} against {was:?}");
}

/// An oak of blocks on a field of grass, its wood logs that thin (`logs`) or whole cubes, grown from a seed and seen
/// from `eye` looking `towards`; and how many of its blocks are thin logs. `fallen` turns it about its foot, come
/// loose from the field as a world of its own.
fn oak_render(logs: bool, eye: Vec3, towards: Vec3, fallen: Option<Quat>) -> Option<(Vec<u8>, usize)> {
    let oak = voxear_terrain::blocks::plant::PlantDef {
        height: [11.0, 11.0],
        trunk: 1.2,
        taper: 0.75,
        bend: 0.2,
        crown_width: [9.0, 9.0],
        crown_height: [6.0, 6.0],
        leaf_size: 2.6,
        leaf_density: 0.6,
        roots: 3,
        ..Default::default()
    };
    plant_render(&oak, (logs, true), eye, towards, fallen)
}

/// `plant` grown from a seed on a field of grass, as [`oak_render`] draws an oak, its leaves left out unless
/// `leaves` says.
fn plant_render(
    plant: &voxear_terrain::blocks::plant::PlantDef,
    (logs, leafy): (bool, bool),
    eye: Vec3,
    towards: Vec3,
    fallen: Option<Quat>,
) -> Option<(Vec<u8>, usize)> {
    use voxear_terrain::blocks::{
        block::BlockShape,
        file::BlockKind,
        plant::{PlantDef, PlantPart},
        shape::{BlockFacing, BlockState, LOG_SIZES},
        structure::log_number,
    };
    let mut renderer = renderer()?;
    let mut file = BlockFile::default();
    file.ground.size = [48, 48];
    file.ground.height = 4;
    // The log, in every way it stands, each entry of the same block so they join; whole and upright first.
    let log = |state: BlockState| BlockKind {
        block: Some("Blocks/Oak Log.block".into()),
        shape: if logs { BlockShape::Log } else { BlockShape::Cube },
        state: state.to_byte(),
        ..BlockKind::colored("Oak Log", [0.62, 0.3, 0.12])
    };
    file.blocks.push(log(BlockState::default_for(BlockShape::Log)));
    let wood = file.blocks.len() as u16;
    let mut numbers = Vec::new();
    for facing in [BlockFacing::Up, BlockFacing::East, BlockFacing::North] {
        for size in std::iter::once(0).chain(LOG_SIZES).filter(|&size| logs && (size != 0 || facing != BlockFacing::Up)) {
            let state = BlockState { facing, size, ..BlockState::default() };
            file.blocks.push(log(state));
            numbers.push((state.to_byte(), file.blocks.len() as u16));
        }
    }
    let leaf = BlockKind { sways: true, shape: BlockShape::Bushy, ..BlockKind::colored("Oak Leaves", [0.25, 0.5, 0.16]) };
    file.blocks.push(leaf);
    let leaves = file.blocks.len() as u16;
    let mut blocks = file.make_ground(None);
    let grown = plant.grow(9);
    let thin = grown.blocks.iter().filter(|(_, part, state)| part.is_wood() && state.size != 0).count();
    let mut tree = Vec::new();
    for (at, part, state) in grown.blocks {
        if !part.is_wood() && !leafy {
            continue;
        }
        let block = if part == PlantPart::Leaf { leaves } else { log_number(wood, &numbers, state) };
        // Its roots stay in the ground.
        match fallen.is_some() && at[1] >= 0 {
            true => tree.push(([24 + at[0], 4 + at[1], 24 + at[2]], block)),
            false => blocks.set([24 + at[0], 4 + at[1], 24 + at[2]], block),
        }
    }
    let (looks, faces) = file.faces();
    let surfaces: Vec<SurfaceLook> = looks
        .iter()
        .map(|face| {
            let [r, g, b] = face.color.map(|c| c.powf(2.2));
            let desc = MaterialDesc { base_color: [r, g, b, 1.0], roughness: 1.0, ..MaterialDesc::default() };
            SurfaceLook {
                material: renderer.add_material(&desc).unwrap(),
                size: 1.0,
                sharpness: 0.0,
                triplanar: true,
                tracks: 0.0,
                fills_in: 0.0,
                liquid: Default::default(),
                glitter: false,
                leafy: face.leafy,
                mixed: face.mixed,
                tint: 0,
                repeats: Default::default(),
                relief: None,
            }
        })
        .collect();
    let default = renderer.add_material(&MaterialDesc::default()).unwrap();
    let mut world = World::new();
    let block_look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    if let Some(turn) = fallen {
        use voxear_terrain::blocks::fell::{LooseBlocks, loose_map};
        // Turned about the middle of its foot, the corner of its world back at the field's.
        let loose = BlockWorld::new(loose_map(&tree), &faces, 1.0);
        let at = Transform::new(Vec3::new(24.5, 4.0, 24.5), turn, Vec3::ONE);
        let field = world.spawn((BlockWorld::new(blocks, &faces, 1.0), block_look.clone(), Transform::default()));
        world.spawn((LooseBlocks { world: loose, offset: [-24.5, -4.0, -24.5], from: Some(field) }, block_look, at));
    } else {
        world.spawn((BlockWorld::new(blocks, &faces, 1.0), block_look, Transform::default()));
    }
    let towards = towards.normalize();
    let turned = Quat::from_rotation_y(towards.x.atan2(towards.z)) * Quat::from_rotation_x(-towards.y.asin());
    world.spawn((Camera::default(), Transform::new(eye, turned, Vec3::ONE)));
    let towards_sun = Vec3::new(-0.5, 0.7, -0.5).normalize();
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.4, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    Some((render(&mut renderer, &world, 30), thin))
}

#[test]
fn a_tree_of_logs_thins_as_its_trunk_rises_and_its_branches_are_thin_logs() {
    let (eye, towards) = (Vec3::new(24.5, 11.0, 4.0), Vec3::new(0.0, 0.05, 1.0));
    let Some((logs, thin)) = oak_render(true, eye, towards, None) else { return };
    let (cubes, none) = oak_render(false, eye, towards, None).unwrap();
    // Close under its crown, looking up into its branches.
    let (close, _) = oak_render(true, Vec3::new(26.5, 8.0, 19.0), Vec3::new(-0.2, 0.5, 1.0), None).unwrap();
    keep_image("tree of logs under its crown.png", &close);
    keep_image("tree of logs.png", &logs);
    keep_image("tree of whole logs.png", &cubes);
    assert!(thin > 20 && none > 20, "the same tree, grown with thin logs: {thin}");
    // How much of the picture is wood: red well over green and blue.
    let wood = |pixels: &[u8]| {
        pixels.chunks_exact(4).filter(|p| i32::from(p[0]) > i32::from(p[1]) + 30 && p[0] > p[2]).count()
    };
    let (thin_wood, whole_wood) = (wood(&logs), wood(&cubes));
    eprintln!("wood: {thin_wood} pixels of logs, {whole_wood} of cubes");
    assert!(thin_wood > 800, "the trunk and branches show: {thin_wood}");
    assert!((thin_wood as f32) < whole_wood as f32 * 0.85, "{thin_wood} against {whole_wood}");
    // The trunk under the crown: whole at its foot and thinner higher up, in the picture's middle columns.
    let across = |y: u32| {
        (WIDTH / 3..WIDTH * 2 / 3).filter(|&x| {
            let [r, g, b] = rgb_at(&logs, x, y);
            r > g + 30 && r > b
        })
        .count()
    };
    let rows: Vec<usize> = (HEIGHT / 2..HEIGHT).step_by(12).map(across).collect();
    eprintln!("trunk across, from halfway down: {rows:?}");
}

#[test]
fn a_pixel_of_blocks_lit_once_looks_as_it_does_lit_face_by_face() {
    // Its share of pixels that differ by more than a little, which small faces' edges may.
    let unlike = |name: &str, (once, as_drawn): &(Vec<u8>, Vec<u8>)| {
        keep_image(&format!("{name} lit once.png"), once);
        keep_image(&format!("{name} lit face by face.png"), as_drawn);
        let pairs = once.chunks_exact(4).zip(as_drawn.chunks_exact(4));
        let differ = pairs.filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 8)).count();
        let share = differ as f32 / (WIDTH * HEIGHT) as f32;
        eprintln!("{name}: {:.3}% of the pixels differ", share * 100.0);
        share
    };
    // A wall of bricks and grass, its small cubes sunk and cutting into its outline.
    let voxels = voxear_render::BlockVoxels { count: 8, relief: 4.0 };
    let sun = Vec3::new(1.0, 0.25, -0.15);
    let wall = |slabs: bool| {
        let (eye, towards) = (Vec3::new(16.0, 6.0, 12.0), Vec3::new(0.0, 0.1, 1.0));
        Some(small_cubes_scene(voxels, None, eye, towards, sun, slabs)?.0)
    };
    let Some(cubes) = both_ways_lit(|| wall(false)) else { return };
    assert!(unlike("a wall of cubes", &cubes) < 0.002);
    assert!(unlike("a wall of slabs", &both_ways_lit(|| wall(true)).unwrap()) < 0.002);
    // A tree swaying in the wind: faces of leaves, sheets of them with a cut-out picture, and vines.
    let tree = |bushy: bool, pictured: bool| {
        let (eye, towards) = (Vec3::new(21.0, 10.5, 14.5), Vec3::new(0.3, 0.0, 1.0));
        let wind = Some(2.0);
        let look = TreeLook { bushy, pictured, vines: true, grown_vines: false, wind, smooth: false, foliage: true };
        Some(tree_render(look, eye, towards)?.0[1].clone())
    };
    assert!(unlike("a swaying tree", &both_ways_lit(|| tree(false, false)).unwrap()) < 0.004);
    assert!(unlike("a swaying tree of sheets", &both_ways_lit(|| tree(true, true)).unwrap()) < 0.004);
    // A tree falling: a world drawn turned.
    let falling = || {
        let (eye, towards) = (Vec3::new(24.5, 11.0, 4.0), Vec3::new(0.0, 0.05, 1.0));
        Some(oak_render(true, eye, towards, Some(Quat::from_rotation_z(-0.5)))?.0)
    };
    assert!(unlike("a falling tree", &both_ways_lit(falling).unwrap()) < 0.004);
}

#[test]
fn blocks_come_loose_are_drawn_turned_about_their_obj_as_they_stood_and_cast_their_shadow() {
    let (eye, towards) = (Vec3::new(24.5, 11.0, 4.0), Vec3::new(0.0, 0.05, 1.0));
    let Some((standing, _)) = oak_render(true, eye, towards, Some(Quat::IDENTITY)) else { return };
    let (upright, _) = oak_render(true, eye, towards, None).unwrap();
    // Toppling to the east, a third of the way down, and then lying on the ground.
    let (toppling, _) = oak_render(true, eye, towards, Some(Quat::from_rotation_z(-0.5))).unwrap();
    let (fallen, _) = oak_render(true, eye, towards, Some(Quat::from_rotation_z(-1.5))).unwrap();
    keep_image("loose tree standing.png", &standing);
    keep_image("loose tree toppling.png", &toppling);
    keep_image("loose tree fallen.png", &fallen);
    // Come loose but unturned, it is drawn as it stood, but for its roots, left in the ground and hidden.
    let differ = |a: &[u8], b: &[u8]| {
        a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 8)).count()
    };
    let unlike = differ(&standing, &upright);
    assert!(unlike < 400, "{unlike} pixels differ come loose");
    // Where its leaves are: their middle moves east, to the right of the picture, and down as it falls.
    let leaves = |pixels: &[u8]| {
        let (mut sum, mut count) = ((0.0f64, 0.0f64), 0.0f64);
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let [r, g, b] = rgb_at(pixels, x, y);
                // Leaves, not the field's grass: brighter green, above the horizon or in the tree's own place.
                if g > r + 20 && g > b + 20 && y < HEIGHT * 2 / 3 {
                    sum = (sum.0 + f64::from(x), sum.1 + f64::from(y));
                    count += 1.0;
                }
            }
        }
        (sum.0 / count.max(1.0), sum.1 / count.max(1.0), count)
    };
    let (stood, half, down) = (leaves(&standing), leaves(&toppling), leaves(&fallen));
    eprintln!("leaves: standing {stood:?}, toppling {half:?}, fallen {down:?}");
    assert!(half.0 > stood.0 + 30.0 && half.1 > stood.1 + 10.0, "toppling: {half:?} from {stood:?}");
    assert!(down.0 > half.0 + 20.0 && down.1 > half.1, "fallen: {down:?} from {half:?}");
}

#[test]
fn a_sapling_stands_crossed_on_the_ground_and_grows_into_its_tree_stage_by_stage() {
    use voxear_terrain::blocks::{
        block::BlockShape,
        file::BlockKind,
        plant::{PlantDef, PlantPart},
        sapling::stage_model,
    };
    let Some(mut renderer) = renderer() else { return };
    let mut file = BlockFile::default();
    file.ground.size = [48, 48];
    file.ground.height = 4;
    file.blocks.push(BlockKind::colored("Oak Log", [0.62, 0.3, 0.12]));
    let wood = file.blocks.len() as u16;
    let leaf = BlockKind { sways: true, shape: BlockShape::Bushy, ..BlockKind::colored("Oak Leaves", [0.25, 0.5, 0.16]) };
    file.blocks.push(leaf);
    let leaves = file.blocks.len() as u16;
    let sapling = BlockKind { sways: true, shape: BlockShape::Sapling, ..BlockKind::colored("Oak Sapling", [0.3, 0.75, 0.15]) };
    file.blocks.push(sapling);
    let sapling = file.blocks.len() as u16;
    let mut blocks = file.make_ground(None);
    let oak = PlantDef { height: [8.0, 8.0], crown_width: [6.0, 6.0], crown_height: [5.0, 5.0], leaf_size: 2.6, ..PlantDef::default() };
    // A sapling, then the same oak at each of its three stages, along a row.
    blocks.set([12, 4, 24], sapling);
    for (stage, x) in [(1u8, 18), (2, 26), (3, 36)] {
        let at = [x, 4, 24];
        for (p, part, _) in stage_model(&oak, [12, 4, 24], stage).blocks {
            let block = if part == PlantPart::Leaf { leaves } else { wood };
            blocks.set([at[0] + p[0], at[1] + p[1], at[2] + p[2]], block);
        }
    }
    let (looks, faces) = file.faces();
    let surfaces: Vec<SurfaceLook> = looks
        .iter()
        .map(|face| {
            let [r, g, b] = face.color.map(|c| c.powf(2.2));
            let desc = MaterialDesc { base_color: [r, g, b, 1.0], roughness: 1.0, ..MaterialDesc::default() };
            SurfaceLook {
                material: renderer.add_material(&desc).unwrap(),
                size: 1.0,
                sharpness: 0.0,
                triplanar: true,
                tracks: 0.0,
                fills_in: 0.0,
                liquid: Default::default(),
                glitter: false,
                leafy: face.leafy,
                mixed: face.mixed,
                tint: 0,
                repeats: Default::default(),
                relief: None,
            }
        })
        .collect();
    let default = renderer.add_material(&MaterialDesc::default()).unwrap();
    let mut world = World::new();
    let block_look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    let made = BlockWorld::new(blocks, &faces, 1.0);
    // The sapling's chunk has its crossed sheets.
    let sheets: u32 = made.meshes.values().map(|mesh| mesh.loose().1).sum();
    assert!(sheets > 2, "{sheets}");
    world.spawn((made, block_look, Transform::default()));
    let (eye, towards) = (Vec3::new(24.0, 9.0, 4.0), Vec3::new(0.0, -0.12, 1.0).normalize());
    let turned = Quat::from_rotation_y(towards.x.atan2(towards.z)) * Quat::from_rotation_x(-towards.y.asin());
    world.spawn((Camera::default(), Transform::new(eye, turned, Vec3::ONE)));
    let towards_sun = Vec3::new(-0.5, 0.7, -0.5).normalize();
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, Quat::from_rotation_arc(Vec3::Z, -towards_sun), Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.4, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    let pixels = render(&mut renderer, &world, 30);
    keep_image("sapling and its stages.png", &pixels);
    // From left to right, each taller: the highest leaf pixel in each quarter of the picture is higher up.
    let tops: Vec<u32> = (0..4)
        .map(|quarter| {
            let columns = quarter * WIDTH / 4..(quarter + 1) * WIDTH / 4;
            (0..HEIGHT)
                .find(|&y| {
                    columns.clone().any(|x| {
                        let [r, g, b] = rgb_at(&pixels, x, y);
                        g > r + 20 && g > b + 20 && y < HEIGHT * 3 / 4
                    })
                })
                .unwrap_or(HEIGHT)
        })
        .collect();
    eprintln!("highest leaves by quarter: {tops:?}");
    // Further along x, further right, and taller.
    assert!(tops.windows(2).all(|pair| pair[1] <= pair[0]), "{tops:?}");
    assert!(tops[0] > tops[3] + 30, "{tops:?}");
    // Every stage has leaves: green over the first stage's trunk, the second quarter of the picture.
    let leafy = (WIDTH / 4..WIDTH / 2)
        .flat_map(|x| (0..HEIGHT / 2).map(move |y| (x, y)))
        .filter(|&(x, y)| {
            let [r, g, b] = rgb_at(&pixels, x, y);
            g > r + 20 && g > b + 20
        })
        .count();
    assert!(leafy > 100, "{leafy} pixels of the first stage's leaves");
}

#[test]
fn a_pines_branches_leave_its_trunk_at_many_heights_rising_and_forking_joined_log_to_log() {
    use voxear_terrain::blocks::plant::{PlantDef, PlantKind};
    let pine = PlantDef {
        kind: PlantKind::Conifer,
        height: [16.0, 16.0],
        trunk: 1.2,
        taper: 0.7,
        branch: 0.25,
        bend: 0.0,
        crown_width: [7.0, 7.0],
        crown_height: [11.0, 11.0],
        leaf_size: 2.4,
        ..PlantDef::default()
    };
    let (eye, towards) = (Vec3::new(17.0, 16.0, 13.0), Vec3::new(0.55, -0.15, 1.0));
    let Some((wood, _)) = plant_render(&pine, (true, false), eye, towards, None) else { return };
    let (whole, _) = plant_render(&pine, (true, true), eye, towards, None).unwrap();
    let (above, _) = plant_render(&pine, (true, false), Vec3::new(21.0, 30.0, 18.0), Vec3::new(0.5, -1.0, 0.9), None).unwrap();
    keep_image("pine wood.png", &wood);
    keep_image("pine wood from above.png", &above);
    keep_image("pine.png", &whole);
    // Its wood shows, and its crown hides most of it.
    let woody = |pixels: &[u8]| pixels.chunks_exact(4).filter(|p| i32::from(p[0]) > i32::from(p[1]) + 30 && p[0] > p[2]).count();
    assert!(woody(&wood) > 600 && woody(&whole) < woody(&wood) / 2, "{} of wood alone, {} under its needles", woody(&wood), woody(&whole));
}

#[test]
fn a_biomes_own_land_rises_in_mountains_pillars_and_tablelands() {
    use voxear_terrain::generate::{BiomeDef, BiomeLand, Landform, land::add_land, starters};
    let Some(mut renderer) = renderer() else { return };
    let hills = starters().into_iter().find(|starter| starter.name == "Rolling Hills").unwrap().world(7, 1.0);
    // A kilometre and a bit of ground in blocks of 2 m.
    let (side, size) = (640u32, 2.0f32);
    let across = side as f32 * size;
    let forms = [
        (Landform::Mountains, "land mountains.png", [0.36, 0.5, 0.26]),
        (Landform::Pillars, "land pillars.png", [0.42, 0.56, 0.24]),
        (Landform::Tablelands, "land tablelands.png", [0.72, 0.5, 0.34]),
        (Landform::Rim, "land rim.png", [0.42, 0.56, 0.24]),
    ];
    for (form, name, colour) in forms {
        let biome =
            BiomeDef { temperature: [-60.0, 60.0], humidity: [0.0, 1.0], land: BiomeLand::of(form), ..BiomeDef::default() };
        let mut graph = hills.graph().clone();
        add_land(&mut graph, std::slice::from_ref(&biome), hills.sea_level(), None, None, None);
        let landed = hills.with_graph(graph);
        // The highest of its land over a few kilometres, looked at from a corner of the ground round it.
        let (xs, zs): (Vec<f32>, Vec<f32>) =
            (0..40 * 40).map(|at| ((at % 40) as f32 * 150.0 - 3000.0, (at / 40) as f32 * 150.0 - 3000.0)).unzip();
        let mut heights = vec![0.0; xs.len()];
        landed.heights(&xs, &zs, &mut heights);
        let top = (0..xs.len()).max_by(|&a, &b| heights[a].total_cmp(&heights[b])).unwrap();
        let middle = [xs[top], zs[top]];
        let corner = [middle[0] - across * 0.5, middle[1] - across * 0.5];
        let near = landed.height_at(corner[0] + 30.0, corner[1] + 30.0);
        let eye = Vec3::new(30.0, near.max(heights[top] * 0.6) + 40.0, 30.0);
        let away = (across * 0.5 - 30.0) * std::f32::consts::SQRT_2;
        let pitch = ((eye.y - heights[top] * 0.7) / away).atan().max(0.05);
        let view = (eye, std::f32::consts::FRAC_PI_4, pitch);
        let ground = (biome, "Grass", colour);
        let (pixels, _) = generated_view_with(
            &mut renderer,
            &hills,
            (size, side, corner),
            std::slice::from_ref(&ground),
            view,
            name,
            (false, false, 0.0, None),
        );
        let sky = sky_pixels(&pixels);
        assert!(sky < (WIDTH * HEIGHT) as usize * 3 / 4, "{name}: {sky} pixels of sky");
        println!("{name}: highest {:.0} m over {:.0} m round it", heights[top], near);
    }
}

/// A room 15 blocks a side and 5 high sealed in stone under a field of
/// grass, seen from inside it, its faces lit by the light kept for its
/// blocks where `kept` says, else as the scene is; with a block giving
/// light on its floor where `lamp` says, and GI where `gi` says. None where
/// `gi` asks for rays the GPU cannot trace.
fn sealed_room_render(kept: bool, lamp: bool, gi: bool) -> Option<Vec<u8>> {
    use voxear_render::{BlockLight, GlobalIllumination};
    use voxear_terrain::blocks::file::BlockKind;
    let mut renderer = renderer()?;
    if gi && !renderer.gpu().ray_tracing {
        eprintln!("skipping: this GPU has no ray tracing");
        return None;
    }
    let mut file = BlockFile::default();
    file.ground.size = [64, 64];
    file.ground.height = 24;
    file.blocks.push(BlockKind { light: 15, ..BlockKind::colored("Lamp", [1.0, 0.85, 0.55]) });
    let mut blocks = file.make_ground(None);
    for y in 6..11 {
        for z in 24..39 {
            for x in 24..39 {
                blocks.set([x, y, z], 0);
            }
        }
    }
    if lamp {
        blocks.set([34, 6, 34], 4);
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
    let light = BlockLight { kept, ..BlockLight::default() };
    let look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light,
        ground_cover: Default::default(),
    };
    let mut world = World::new();
    world.spawn((BlockWorld::made(blocks, &faces, 1.0, false), look, Transform::default()));
    // From a corner of the room towards the lamp, a little down.
    let view = Quat::from_rotation_y(45f32.to_radians()) * Quat::from_rotation_x(0.25);
    world.spawn((Camera::default(), Transform::new(Vec3::new(25.5, 9.0, 25.5), view, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.8, 0.5).normalize());
    world.spawn((Light::directional(Vec3::ONE, 4.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 1.0, ..Sky::default() });
    let mut post = PostProcess::neutral();
    post.anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, sharpness: 0.0, ..AntiAliasing::default() };
    post.global_illumination = GlobalIllumination { enabled: gi, ..GlobalIllumination::default() };
    world.insert_resource(post);
    Some(render(&mut renderer, &world, 40))
}

fn mean_brightness(pixels: &[u8]) -> f32 {
    pixels.chunks(4).map(|p| f32::from(p[0]) + f32::from(p[1]) + f32::from(p[2])).sum::<f32>()
        / (pixels.len() / 4 * 3) as f32
}

#[test]
fn a_sealed_room_lit_by_block_light_is_dark_but_round_a_lamp_and_lit_as_the_scene_it_takes_the_skys_light() {
    let (Some(dark), Some(lamp), Some(scene)) = (
        sealed_room_render(true, false, false),
        sealed_room_render(true, true, false),
        sealed_room_render(false, false, false),
    ) else {
        return;
    };
    keep_image("blocks sealed room block light.png", &dark);
    keep_image("blocks sealed room lamp.png", &lamp);
    keep_image("blocks sealed room scene light.png", &scene);
    let (unlit, lit, scene_lit) = (mean_brightness(&dark), mean_brightness(&lamp), mean_brightness(&scene));
    assert!(unlit < 3.0, "no light gets into it: {unlit:.2}");
    assert!(lit > unlit + 15.0, "the lamp lights it: {lit:.1} against {unlit:.2}");
    assert!(scene_lit > unlit + 15.0, "the sky's light from all round reaches it, lit as the scene is: {scene_lit:.1}");
    // Warm round the lamp: more red than blue, all over what it lights.
    let warm = lamp.chunks(4).filter(|p| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]) > 60);
    let (red, blue) = warm.fold((0u64, 0u64), |(r, b), p| (r + u64::from(p[0]), b + u64::from(p[2])));
    assert!(red > blue * 3 / 2, "the lamp's light is warm: red {red} against blue {blue}");
}

#[test]
fn a_world_lit_by_block_light_looks_the_same_with_gi_on_as_off() {
    let (Some(off), Some(on)) = (sealed_room_render(true, true, false), sealed_room_render(true, true, true)) else {
        return;
    };
    keep_image("blocks block light gi off.png", &off);
    keep_image("blocks block light gi on.png", &on);
    let most = off.chunks(4).zip(on.chunks(4)).map(|(a, b)| (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap()).max();
    let (a, b) = (mean_brightness(&off), mean_brightness(&on));
    assert!((a - b).abs() < 1.0, "as bright with GI as without: {a:.2} against {b:.2}, most apart {most:?}");
}

/// A field of blocks `side` across, each column one to six high by a hash of
/// where it is, so its chunks' meshes for rays keep many faces each.
fn bumpy_field(side: i32) -> voxear_terrain::blocks::BlockMap {
    let mut blocks = voxear_terrain::blocks::BlockMap::default();
    for x in 0..side {
        for z in 0..side {
            let hash = (x as u32).wrapping_mul(0x9E37_79B1) ^ (z as u32).wrapping_mul(0x85EB_CA77);
            for y in 0..=(hash >> 13) % 6 {
                blocks.set([x, y as i32, z], 3);
            }
        }
    }
    blocks
}

/// A renderer whose shared mesh space is 400,000 vertices and 4 million
/// indices beside what it holds already, and a bumpy world of blocks 256 across
/// seen from over its corner, its lighting made till it stops growing.
fn filled_world() -> Option<(Renderer, World)> {
    let mut renderer = renderer()?;
    let start = renderer.mesh_pool();
    let used = [start.vertex_capacity - start.free_vertices, start.index_capacity - start.free_indices];
    renderer.limit_mesh_pool(used[0] + 400_000, used[1] + 4_000_000);
    let (_, faces) = BlockFile::default().faces();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    let look = BlockLook {
        material,
        surfaces: Arc::from([]),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    let mut world = World::new();
    // Wide enough that its meshes for rays, coarser far off, want more than lighting's share.
    world.spawn((BlockWorld::new(bumpy_field(512), &faces, 1.0), look, Transform::default()));
    let down = Quat::from_rotation_x(0.6);
    world.spawn((Camera::default(), Transform::new(Vec3::new(8.0, 30.0, 8.0), down, Vec3::ONE)));
    let mut last = None;
    for _ in 0..40 {
        render(&mut renderer, &world, 2);
        let now = renderer.mesh_pool().lighting_meshes;
        if last == Some(now) {
            break;
        }
        last = Some(now);
    }
    Some((renderer, world))
}

#[test]
fn a_world_of_blocks_lighting_leaves_its_share_free_for_models_and_gives_back_its_farthest_chunks_as_they_arrive() {
    use voxear_render::MeshData;
    let Some((mut renderer, world)) = filled_world() else { return };
    let filled = renderer.mesh_pool();
    eprintln!("filled: {}", filled.describe());
    // The world's 256 chunks want more than lighting's share: it stops short, a quarter of the space left free.
    let kept = filled.vertex_capacity / 4;
    assert!(filled.lighting_meshes > 8 && filled.lighting_meshes < 256, "{filled:?}");
    assert!(filled.free_vertices >= kept, "the room kept for models is free: {filled:?}");
    assert!(filled.lighting_vertices + filled.model_vertices <= filled.vertex_capacity * 3 / 4, "{filled:?}");

    // Models spawned a few frames apart, each into the room kept free: none waits for the GPU.
    let ball = MeshData::sphere(100, 100);
    let frame_ms = |renderer: &mut Renderer| {
        let began = std::time::Instant::now();
        render(renderer, &world, 1);
        began.elapsed().as_secs_f32() * 1000.0
    };
    let steady: Vec<f32> = (0..10).map(|_| frame_ms(&mut renderer)).collect();
    let (mut spaced_ms, mut giving_ms) = (Vec::new(), Vec::new());
    for _ in 0..6 {
        let began = std::time::Instant::now();
        renderer.add_mesh(&ball).expect("a model spawned later fits");
        spaced_ms.push(began.elapsed().as_secs_f32() * 1000.0);
        // The frame after, in which lighting gives back what the model took of the room kept free.
        giving_ms.push(frame_ms(&mut renderer));
        render(&mut renderer, &world, 2);
    }
    let spaced = renderer.mesh_pool();
    eprintln!("after six spaced: {}; loads took {spaced_ms:?} ms", spaced.describe());
    eprintln!("frames: steady {steady:?} ms, after a load {giving_ms:?} ms");
    assert!(spaced.given_back > 0, "lighting gave back room as models took it: {spaced:?}");
    assert_eq!(spaced.given_back_at_once, 0, "and never made a model wait: {spaced:?}");
    assert!(spaced.lighting_reach < filled.lighting_reach, "the farthest went first: {spaced:?} against {filled:?}");
    assert!(spaced.free_vertices + spaced.freeing_vertices >= kept, "the room is kept free again: {spaced:?}");

    // A burst larger than the room kept free, all in one frame: lighting gives back at once.
    let burst = (spaced.free_vertices * 3 / 2) / ball.vertices.len() as u64 + 1;
    let mut burst_ms = Vec::new();
    for _ in 0..burst {
        let began = std::time::Instant::now();
        renderer.add_mesh(&ball).expect("a model in a burst fits");
        burst_ms.push(began.elapsed().as_secs_f32() * 1000.0);
    }
    let after = renderer.mesh_pool();
    eprintln!("after a burst of {burst}: {}; loads took {burst_ms:?} ms", after.describe());
    assert!(after.given_back_at_once > 0, "{after:?}");
    assert!(after.lighting_meshes > 0, "the nearest chunks keep theirs: {after:?}");
    assert!(after.lighting_reach < spaced.lighting_reach, "{after:?} against {spaced:?}");
    // Frames go on, the world's nearest chunks lit, and the room kept free comes back.
    let mut frame_ms = Vec::new();
    for _ in 0..10 {
        let began = std::time::Instant::now();
        render(&mut renderer, &world, 1);
        frame_ms.push(began.elapsed().as_secs_f32() * 1000.0);
    }
    let settled = renderer.mesh_pool();
    eprintln!("settled: {}; frames {frame_ms:?} ms", settled.describe());
    assert!(settled.free_vertices + settled.freeing_vertices >= kept, "{settled:?}");
    assert!(settled.lighting_meshes > 0, "{settled:?}");
}

#[test]
fn a_model_too_large_for_the_space_says_how_full_it_is_and_who_holds_it() {
    use voxear_render::MeshData;
    let Some((mut renderer, _world)) = filled_world() else { return };
    let pool = renderer.mesh_pool();
    // More vertices than the whole space, in a single triangle, so its LODs are quick to make.
    let corner = MeshData::sphere(4, 4).vertices[0];
    let count = pool.vertex_capacity as usize + 1;
    let huge = MeshData { vertices: vec![corner; count], indices: vec![0, 1, 2], ..MeshData::default() };
    let error = format!("{:#}", renderer.add_mesh(&huge).expect_err("cannot fit"));
    eprintln!("{error}");
    assert!(error.contains("out of vertex space"), "{error}");
    assert!(error.contains("models") && error.contains("block lighting") && error.contains("free"), "{error}");
    // Giving back every chunk would not have made it fit, so the world keeps its lighting.
    assert_eq!(renderer.mesh_pool().lighting_meshes, pool.lighting_meshes);
    assert_eq!(renderer.mesh_pool().given_back_at_once, 0);
}

/// A wall of dirt with a row of grass along its top, on a field, seen face on from six metres; the grass creeps over
/// the dirt beside it, and its side's picture is brown with a green lip along its top.
fn creeping_wall_render() -> Option<Vec<u8>> {
    let mut renderer = renderer()?;
    let mut file = BlockFile::default();
    file.ground.size = [32, 32];
    file.ground.height = 4;
    file.blocks[0].material = Some("grass side".into());
    file.blocks[0].top = Some("grass top".into());
    file.blocks[0].overlap = 2;
    let mut blocks = file.make_ground(None);
    for x in 8..24 {
        for y in 4..8 {
            blocks.set([x, y, 18], 2);
        }
        blocks.set([x, 8, 18], 1);
    }
    let size = 16u32;
    let rgba: Vec<u8> =
        (0..size * size).flat_map(|i| if i / size < 3 { [60, 200, 40, 255] } else { [120, 80, 50, 255] }).collect();
    let source =
        voxear_render::TextureSource { name: "grass side", width: size, height: size, rgba: &rgba, srgb: true };
    let side = renderer.add_texture(&source).unwrap();
    let (looks, faces) = file.faces();
    let surfaces: Vec<SurfaceLook> = looks
        .iter()
        .map(|look| {
            let [r, g, b] = look.color;
            let desc = match look.material.as_deref() {
                Some("grass side") => MaterialDesc { base_color_texture: Some(side), ..MaterialDesc::default() },
                _ => MaterialDesc { base_color: [r, g, b, 1.0], ..MaterialDesc::default() },
            };
            SurfaceLook {
                material: renderer.add_material(&MaterialDesc { roughness: 1.0, ..desc }).unwrap(),
                size: 1.0,
                sharpness: 0.0,
                triplanar: true,
                tracks: 0.0,
                fills_in: 0.0,
                liquid: Default::default(),
                glitter: false,
                leafy: false,
                mixed: look.mixed,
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
        light: Default::default(),
        ground_cover: Default::default(),
    };
    world.spawn((BlockWorld::new(blocks, &faces, 1.0), look, Transform::default()));
    world.spawn((Camera::default(), Transform::new(Vec3::new(16.0, 8.0, 12.0), Quat::IDENTITY, Vec3::ONE)));
    let towards_sun = Vec3::new(-0.3, 0.7, -0.6).normalize();
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.4, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    Some(render(&mut renderer, &world, 4))
}

#[test]
fn grass_creeping_down_over_the_dirt_under_it_brings_its_sides_foot_not_the_green_lip_along_its_top() {
    let Some(pixels) = creeping_wall_render() else { return };
    keep_image("blocks creeping wall.png", &pixels);
    // Seen face on from six metres, a metre is 52 pixels high on screen; the eye is level with the grass's foot.
    let half = (30f32).to_radians().tan() * 6.0;
    let row = |y: f32| ((1.0 - (y - 8.0) / half) * 0.5 * HEIGHT as f32) as u32;
    let green = |[r, g, b]: [i32; 3]| g > r + 40 && g > b + 40;
    // The grass's own lip is green.
    let lip = (200..440).filter(|&x| green(rgb_at(&pixels, x, row(8.95)))).count();
    assert!(lip > 200, "the grass's lip is green: {lip} of 240");
    // The dirt just under the grass, where the grass creeps over it, shows no green.
    for y in [7.97, 7.92, 7.85, 7.75] {
        let greens = (200..440).filter(|&x| green(rgb_at(&pixels, x, row(y)))).count();
        assert_eq!(greens, 0, "green on the dirt {:.2} m under the grass", 8.0 - y);
    }
}

/// A field of grass blocks 64 a side with stone laid over its east half and
/// slabs of grass over a strip of its west, red flowers growing on the
/// grass's tops as ground cover where `cover` says, seen straight down from
/// 20 m over its middle. How many pixels are a flower's red, west of the
/// middle, east of it, and over the slabs.
fn flowers_on_grass(renderer: &mut Renderer, cover: bool) -> (usize, usize, usize) {
    let mut file = BlockFile::default();
    file.ground.size = [64, 64];
    file.ground.height = 4;
    file.blocks.push(voxear_terrain::blocks::file::BlockKind::slab_of(file.kind(1).unwrap()));
    let slab = file.blocks.len() as u16;
    let mut blocks = file.make_ground(None);
    for x in 32..64 {
        for z in 0..64 {
            blocks.set([x, 4, z], 3);
        }
    }
    for x in 12..20 {
        for z in 0..64 {
            blocks.set([x, 4, z], slab);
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
    let text = voxear_render::StarterPlant::Flower.model().to_text();
    let model = voxear_render::prepare_model("Flower.boxmodel", &mut |file| match file {
        "Flower.boxmodel" => Ok(text.clone().into_bytes()),
        other => anyhow::bail!("no {other}"),
    })
    .unwrap();
    let flower = renderer.upload_model(&model).unwrap();
    // On the grass's top alone, and its slab's.
    let mut grows_on = [0u32; 8];
    for top in [usize::from(faces[1].top), usize::from(faces[usize::from(slab)].top)] {
        grows_on[top >> 5] |= 1 << (top & 31);
    }
    let ground_cover = match cover {
        true => Arc::from([voxear_render::GroundCoverLook {
            mesh: flower.nodes[0].mesh,
            material: flower.nodes[0].material,
            density: 1.0,
            scale: [1.0, 1.0],
            draw_distance: 60.0,
            surfaces: grows_on,
            color: None,
        }]),
        false => Arc::from([]),
    };
    let default = renderer.add_material(&MaterialDesc::default()).unwrap();
    let mut world = World::new();
    let look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover,
    };
    world.spawn((BlockWorld::new(blocks, &faces, 1.0), look, Transform::default()));
    let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    world.spawn((Camera::default(), Transform::new(Vec3::new(32.0, 24.0, 32.0), down, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.2, -0.9, 0.3).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.4, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    let pixels = render(renderer, &world, 4);
    keep_image(if cover { "ground cover flowers.png" } else { "ground cover none.png" }, &pixels);
    let red = |x: u32, y: u32| {
        let [r, g, b] = rgb_at(&pixels, x, y);
        r > g + 40 && r > b + 40
    };
    let count = |xs: std::ops::Range<u32>| {
        xs.flat_map(|x| (0..HEIGHT).map(move |y| (x, y))).filter(|&(x, y)| red(x, y)).count()
    };
    // A margin either side of the middle, where the stone begins; the slabs from x 12 to 20, at the left edge.
    let (west, east) = (count(WIDTH / 4..WIDTH / 2 - 12), count(WIDTH / 2 + 12..WIDTH));
    let (left, _) = from_above(20.5, 12.5, 32.0);
    let (right, _) = from_above(20.5, 19.5, 32.0);
    (west, east, count(left..right))
}

#[test]
fn ground_cover_grows_on_the_tops_of_the_blocks_that_say_and_nowhere_a_block_lies_over_them() {
    let Some(mut renderer) = renderer() else { return };
    let (west, east, slabs) = flowers_on_grass(&mut renderer, true);
    assert!(west > 1000, "flowers on the open grass: {west} red pixels");
    assert!(east < west / 50, "none under the stone laid over the grass: {east} red pixels");
    assert!(slabs > 300, "and on the slabs of grass, half a block up: {slabs} red pixels");
    let (bare, _, none) = flowers_on_grass(&mut renderer, false);
    assert!(bare + none < 20, "no flowers on grass that grows none: {bare} red pixels");
}

#[test]
fn blocks_of_parts_on_smooth_ground_are_drawn_as_their_boxes_the_ground_running_flat_round_them() {
    use voxear_terrain::blocks::{
        BlockMap,
        block::BlockShape,
        chunk::{AIR, fill_of},
        file::BlockKind,
        shape::BlockState,
    };
    let Some(mut renderer) = renderer() else { return };
    // Green ground; red stone parts: a slab lying low, stairs and a row of fence.
    let mut file = BlockFile { smooth: true, ..BlockFile::default() };
    let ground = BlockKind { material: Some("Ground".into()), ..BlockKind::default() };
    let stone = BlockKind { material: Some("Stone".into()), ..BlockKind::default() };
    let slab = BlockKind::slab_of(&stone);
    let stairs = BlockKind { shape: BlockShape::Stairs, state: BlockState::default().to_byte(), ..stone.clone() };
    let fence = BlockKind { shape: BlockShape::Fence, ..stone.clone() };
    file.blocks = vec![ground, slab, stairs, fence];
    let mut blocks = BlockMap::default();
    for z in 0..64 {
        for x in 0..64 {
            for y in 0..5 {
                let depth = 4.0 - (y as f32 + 0.5);
                blocks.set_cell([x, y, z], if depth > 0.0 { 1 } else { AIR }, fill_of(depth, depth > 0.0));
            }
        }
    }
    blocks.set([28, 4, 32], 2);
    blocks.set([32, 4, 32], 3);
    for x in 35..39 {
        blocks.set([x, 4, 32], 4);
    }
    let (looks, faces) = file.faces();
    let surfaces: Vec<SurfaceLook> = looks
        .iter()
        .map(|look| {
            let color = if look.material.as_deref() == Some("Stone") { [0.7, 0.15, 0.1] } else { [0.2, 0.6, 0.15] };
            let [r, g, b] = color;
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
    let mut world = World::new();
    let look = BlockLook {
        material: default,
        surfaces: Arc::from(surfaces),
        voxels: Default::default(),
        motions: Arc::from([]),
        light: Default::default(),
        ground_cover: Default::default(),
    };
    world.spawn((BlockWorld::made(blocks, &faces, 1.0, true), look, Transform::default()));
    let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    world.spawn((Camera::default(), Transform::new(Vec3::new(32.0, 14.0, 32.0), down, Vec3::ONE)));
    let towards_sun = Vec3::new(-40f32.to_radians().cos(), 50f32.to_radians().sin(), 0.3);
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun.normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    let pixels = render(&mut renderer, &world, 4);
    keep_image("blocks smooth parts.png", &pixels);
    // Seen from 14 m, a point on a top `top` metres up.
    let at = |x: f32, z: f32, top: f32| {
        let (px, py) = from_above(14.0 - top, x, z);
        rgb_at(&pixels, px, py)
    };
    let red = |[r, g, b]: [i32; 3]| r > g + 30 && r > b + 30;
    let green = |[r, g, b]: [i32; 3]| g > r + 10 && g > b;
    assert!(red(at(28.5, 32.5, 4.5)), "the slab's top: {:?}", at(28.5, 32.5, 4.5));
    assert!(red(at(32.5, 32.5, 5.0)), "the stairs: {:?}", at(32.5, 32.5, 5.0));
    assert!(red(at(36.5, 32.5, 5.5)), "a fence post's top: {:?}", at(36.5, 32.5, 5.5));
    // The ground round and between them, flat and green, with no hole where they stand.
    for x in [26.5, 30.5, 34.0] {
        assert!(green(at(x, 32.5, 4.0)), "ground at {x}: {:?}", at(x, 32.5, 4.0));
    }
    assert!(green(at(36.1, 34.5, 4.0)), "beside the fence: {:?}", at(36.1, 34.5, 4.0));
}
