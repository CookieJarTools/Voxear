//! Drawing on a GPU with less memory than is asked of it: a cap on what the
//! renderer may take makes allocations past it fail as if the GPU had run
//! out, and the renderer cuts what it draws to fit, in a fixed order, and
//! last puts what does not fit in the computer's memory, rather than
//! failing. A small scene holds little: what grows with the scene is made
//! as it grows. Each test skips itself without a usable GPU.

use std::sync::Arc;

use voxear_core::math::{Quat, Vec3};
use voxear_ecs::World;
use voxear_render::{
    AntiAliasing, AntiAliasingMode, Camera, Light, MaterialDesc, MeshRenderer, PostProcess, Primitive, Renderer,
    RendererSettings, Sky, VoxelGenerator, VoxelGround, VoxelVolume,
};
use voxear_rhi::{Gpu, MemoryLocation, vk};
use voxear_scene::Transform;

const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;
const MB: u64 = 1 << 20;

fn renderer() -> Option<Renderer> {
    match Renderer::new_offscreen(WIDTH, HEIGHT, &RendererSettings::default()) {
        Ok(renderer) => Some(renderer),
        Err(error) => {
            eprintln!("skipping: no usable GPU ({error:#})");
            None
        }
    }
}

/// An endless volume of rolling hills reaching `distance` metres, with
/// rings `ring_size` times as far each, seen from over its ground.
fn hills(distance: f32, ring_size: f32) -> World {
    let starters = voxear_terrain::generate::starters();
    let world = Arc::new(starters.iter().find(|starter| starter.name == "Rolling Hills").unwrap().world(7, 1.0));
    let ground = world.height_at(0.0, 0.0);
    let mut scene = World::new();
    let volume = VoxelVolume {
        size: Vec3::new(16.0, 48.0, 16.0),
        ground: Some(VoxelGround { grass: 0.5, ..VoxelGround::default() }),
        endless: true,
        reach: 48.0,
        distance,
        ring_size,
        generator: Some(VoxelGenerator { world, floor: ground - 24.0, at: [0.0, 0.0], biomes: None }),
        ..VoxelVolume::default()
    };
    scene.spawn((volume, Transform::default()));
    let look = Quat::from_rotation_x(15f32.to_radians());
    scene.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 24.0 + 30.0, 0.0), look, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.5, -0.6, 0.3).normalize());
    scene.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    scene.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Taa, ..AntiAliasing::default() };
    scene.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    scene
}

/// Draws `world` until its volumes are made, then `more` frames.
fn draw(renderer: &mut Renderer, world: &World, more: u32) -> anyhow::Result<()> {
    let started = std::time::Instant::now();
    let mut time = 0.0;
    loop {
        time += 1.0 / 60.0;
        renderer.render(world, time)?;
        if !renderer.voxel_volumes_making() || started.elapsed().as_secs() > 90 {
            break;
        }
    }
    for _ in 0..more {
        time += 1.0 / 60.0;
        renderer.render(world, time)?;
    }
    Ok(())
}

#[test]
fn allocations_past_the_cap_fail_as_out_of_memory_and_give_their_memory_back() {
    let gpu = match Gpu::new_headless() {
        Ok(gpu) => gpu,
        Err(error) => return eprintln!("skipping: no usable GPU ({error:#})"),
    };
    let usage = vk::BufferUsageFlags::STORAGE_BUFFER;
    let start = gpu.memory_budget().held;
    gpu.set_memory_cap(Some(start + 64 * MB));
    let budget = gpu.memory_budget();
    assert!(budget.capped && budget.budget <= start + 64 * MB, "{budget:?}");
    let fits = gpu.create_buffer("fits", 32 * MB, usage, MemoryLocation::GpuOnly).expect("32 MB fits under 64");
    assert_eq!(gpu.memory_budget().held, start + 32 * MB);
    let error = gpu.create_buffer("too large", 48 * MB, usage, MemoryLocation::GpuOnly).err().expect("past the cap");
    assert!(voxear_rhi::out_of_memory(&error), "{error:#}");
    assert!(gpu.memory_left().is_some_and(|left| left <= 32 * MB));
    gpu.destroy_buffer(fits);
    assert_eq!(gpu.memory_budget().held, start, "destroyed, its memory is back");
    // Dropped without being destroyed, as a failed path drops what it made, it comes back once the GPU is idle.
    drop(gpu.create_buffer("dropped", 32 * MB, usage, MemoryLocation::GpuOnly).unwrap());
    assert_eq!(gpu.memory_budget().held, start + 32 * MB);
    gpu.wait_idle();
    gpu.free_dropped();
    assert_eq!(gpu.memory_budget().held, start);
    // Let spill, what does not fit goes in the computer's memory, counted apart, and comes back when let go.
    gpu.set_memory_spill(true);
    let system = gpu.memory_budget().system;
    let spilled = gpu.create_buffer("spilled", 80 * MB, usage, MemoryLocation::GpuOnly).expect("spilled past the cap");
    let budget = gpu.memory_budget();
    assert_eq!((budget.held, budget.spilled), (start, 80 * MB), "{budget:?}");
    assert_eq!(budget.system, system + 80 * MB);
    let written = gpu.create_buffer("written", 80 * MB, usage, MemoryLocation::CpuToGpu).expect("spilled");
    written.write(0, &[1u8; 16]);
    gpu.destroy_buffer(written);
    gpu.destroy_buffer(spilled);
    let budget = gpu.memory_budget();
    assert_eq!((budget.held, budget.spilled, budget.system), (start, 0, system), "{budget:?}");
    gpu.set_memory_spill(false);
    gpu.set_memory_cap(None);
    assert!(!gpu.memory_budget().capped);
}

#[test]
fn an_endless_volume_too_large_for_a_capped_gpu_is_drawn_with_fewer_rings() {
    let Some(mut renderer) = renderer() else { return };
    let world = hills(3000.0, 2.0);
    // As much as it takes, uncapped.
    draw(&mut renderer, &world, 4).expect("frames render uncapped");
    let whole = renderer.memory_use();
    let rings = renderer.voxel_ring_count();
    eprintln!(
        "uncapped: {} MB held, the voxel world {} MB, {rings} rings",
        whole.budget.held / MB,
        whole.voxel_world / MB
    );
    if !whole.cuts.is_empty() {
        return eprintln!("skipping: other programs hold the GPU's memory, cut uncapped: {:?}", whole.cuts);
    }
    // Capped at the rest and half the voxel world, made again: its rings are fewer or smaller, and every frame draws.
    drop(renderer);
    let Some(mut renderer) = self::renderer() else { return };
    let cap = whole.budget.held - whole.voxel_world / 2;
    renderer.set_memory_cap(Some(cap));
    draw(&mut renderer, &world, 30).expect("frames render under the cap");
    let capped = renderer.memory_use();
    eprintln!(
        "capped at {} MB: {} MB held, the voxel world {} MB, {} rings; cut {:?}",
        cap / MB,
        capped.budget.held / MB,
        capped.voxel_world / MB,
        renderer.voxel_ring_count(),
        capped.cuts
    );
    assert!(capped.budget.held <= cap);
    assert!(!capped.cuts.is_empty(), "what was cut is said");
    assert!(capped.cuts[0].contains("Voxel Volume"), "the voxel world's rings are cut first: {:?}", capped.cuts);
    assert!(capped.voxel_world < whole.voxel_world);
    // The same cap cuts the same again: what is cut goes by a fixed order.
    drop(renderer);
    let Some(mut again) = self::renderer() else { return };
    again.set_memory_cap(Some(cap));
    draw(&mut again, &world, 30).expect("frames render under the cap again");
    assert_eq!(again.memory_use().cuts, capped.cuts);
}

#[test]
fn with_no_voxel_world_to_cut_shadows_then_the_render_scale_are_cut_and_past_those_it_fails_saying_so() {
    let Some(mut renderer) = renderer() else { return };
    let world = hills(0.0, 1.0);
    let mut empty = World::new();
    for (camera, transform) in world.query_ref::<(&Camera, &Transform)>() {
        empty.spawn((camera.clone(), *transform));
    }
    empty.insert_resource(PostProcess {
        anti_aliasing: AntiAliasing { mode: AntiAliasingMode::Taa, ..AntiAliasing::default() },
        ..PostProcess::neutral()
    });
    draw(&mut renderer, &empty, 2).expect("frames render");
    // Each failure for want of memory cuts the next thing, in order.
    let out = anyhow::Error::new(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY);
    let mut cuts = Vec::new();
    while let Ok(true) = renderer.fit_after(&out) {
        cuts.push(renderer.memory_cuts().last().cloned().unwrap());
        assert!(cuts.len() < 10, "the cuts end: {cuts:?}");
    }
    assert_eq!(cuts.len(), 4, "{cuts:?}");
    assert!(cuts[0].contains("shadows"), "{cuts:?}");
    assert!(cuts[1].contains("render scale at most 0.75") && cuts[2].contains("0.5"), "{cuts:?}");
    assert!(cuts[3].contains("computer's memory"), "{cuts:?}");
    let error = renderer.fit_after(&out).err().expect("nothing left to cut");
    let said = format!("{error:#}");
    assert!(said.contains("Close other programs using the GPU") && said.contains("render scale"), "{said}");
    // An error of another kind is not the memory's.
    let other = anyhow::anyhow!("a shader would not build");
    assert!(!renderer.fit_after(&other).unwrap());
    // Cut, it still draws.
    draw(&mut renderer, &empty, 4).expect("frames render cut");
}

/// The bytes the renderer holds in allocations named `name`.
fn pool(renderer: &Renderer, name: &str) -> u64 {
    renderer.gpu_memory().pools().into_iter().find(|(pool, _)| pool == name).map_or(0, |(_, bytes)| bytes)
}

/// A camera looking down on `count` cubes in a square, a sun over them.
fn cubes(renderer: &mut Renderer, count: usize) -> World {
    let mut world = World::new();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    let side = (count as f32).sqrt().ceil() as usize;
    for at in 0..count {
        let place = Vec3::new((at % side) as f32 * 2.0, 0.0, (at / side) as f32 * 2.0)
            - Vec3::new(side as f32, 0.0, side as f32);
        world.spawn((MeshRenderer::new(cube, material), Transform::from_position(place)));
    }
    let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, side as f32 * 1.5, 0.0), down, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.9, 0.2).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    world
}

#[test]
fn a_small_scene_holds_little_and_what_grows_with_the_scene_grows_as_it_does() {
    let Some(mut renderer) = renderer() else { return };
    let world = cubes(&mut renderer, 10);
    draw(&mut renderer, &world, 4).expect("frames render");
    let small = renderer.memory_use();
    let pools = renderer.gpu_memory().pools();
    eprintln!("ten cubes: {} MB held; {:?}", small.budget.held / MB, &pools[..pools.len().min(12)]);
    // The meshes' space, each view's draw lists and its sea's and grass's buffers are not made whole up front.
    assert!(small.meshes < 32 * MB, "the meshes' space holds {} MB", small.meshes / MB);
    assert!(pool(&renderer, "draws 0") < 4 * MB, "{} bytes of draws", pool(&renderer, "draws 0"));
    assert!(pool(&renderer, "grass blades 0") <= 16, "no grass, no grass blades");
    assert!(pool(&renderer, "ocean fft") <= 16, "no water, no waves");
    assert!(pool(&renderer, "posed vertices") == 0, "no bones, no posed vertices");
    // Past the room the lists start with, they grow, and every cube is drawn.
    let many = cubes(&mut renderer, 6000);
    let first_draws = pool(&renderer, "draws 0");
    draw(&mut renderer, &many, 4).expect("frames render");
    let stats = renderer.stats();
    assert_eq!(stats.instances, 6000, "{stats:?}");
    assert_eq!(stats.frustum_culled + stats.occlusion_culled + stats.drawn_early + stats.drawn_late, 6000, "{stats:?}");
    assert!(pool(&renderer, "draws 0") > first_draws, "the draw lists grew");
}

#[test]
fn a_scene_far_past_a_capped_gpu_draws_with_what_does_not_fit_in_the_computers_memory() {
    let Some(mut renderer) = renderer() else { return };
    let world = cubes(&mut renderer, 100);
    // Capped at little more than what it holds already: every cut is made, and the rest goes in the computer's memory.
    let held = renderer.memory_use().budget.held;
    renderer.set_memory_cap(Some(held + 4 * MB));
    draw(&mut renderer, &world, 8).expect("frames render past the cap");
    let capped = renderer.memory_use();
    eprintln!(
        "capped at {} MB: {} MB held, {} MB spilled; cut {:?}",
        (held + 4 * MB) / MB,
        capped.budget.held / MB,
        capped.budget.spilled / MB,
        capped.cuts
    );
    assert!(capped.budget.held <= held + 4 * MB, "{:?}", capped.budget);
    assert!(capped.budget.spilled > 0, "{:?}", capped.budget);
    assert!(capped.cuts.last().is_some_and(|cut| cut.contains("computer's memory")), "{:?}", capped.cuts);
    assert!(capped.describe_gpu().contains("in the computer's memory"), "{}", capped.describe_gpu());
    let (_, _, pixels) = renderer.read_pixels().expect("the picture reads back");
    assert!(pixels.chunks(4).any(|pixel| pixel[0] > 20), "the cubes are drawn");
}

/// Lamps over the cubes, each casting shadows: the first of a ring of five, from `first` to before `last`.
fn lamps(world: &mut World, (first, last): (usize, usize)) {
    for at in first..last {
        let turn = at as f32 / 5.0 * std::f32::consts::TAU;
        let place = Vec3::new(turn.cos() * 4.0, 3.0, turn.sin() * 4.0);
        world.spawn((Light::point(Vec3::new(1.0, 0.8, 0.6), 40.0, 12.0), Transform::from_position(place)));
    }
}

/// A hundred cubes under the sun and a lamp, then four more lamps, so the lamps' pool of shadow pages and their
/// atlas grow while the pool holds the first lamp's, which stay as they were drawn; or, `fresh`, all five from the
/// start. The picture after as many frames.
fn grown_or_fresh(fresh: bool) -> Option<Vec<u8>> {
    let mut renderer = renderer()?;
    let mut world = cubes(&mut renderer, 100);
    world.insert_resource(PostProcess {
        anti_aliasing: AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() },
        ..PostProcess::neutral()
    });
    if fresh {
        lamps(&mut world, (0, 5));
        draw(&mut renderer, &world, 12 + 1 + 30).expect("frames render");
    } else {
        lamps(&mut world, (0, 1));
        draw(&mut renderer, &world, 12).expect("frames render");
        let full = (4608 * 4608 * 4) as u64;
        let (sun, lamp) = (pool(&renderer, "virtual shadow pool"), pool(&renderer, "lamp virtual shadow pool"));
        eprintln!("one lamp: sun {} MB, lamps {} MB", sun / MB, lamp / MB);
        assert!(sun < full * 3 / 4, "the sun's pool starts small");
        assert!(lamp < full / 2, "the lamps' pool starts small");
        assert_eq!(pool(&renderer, "local shadow atlas"), 4096 * 512 * 4, "one lamp's six views take a row");
        lamps(&mut world, (1, 5));
        draw(&mut renderer, &world, 30).expect("frames render");
        eprintln!("five lamps: lamps {} MB", pool(&renderer, "lamp virtual shadow pool") / MB);
        assert!(pool(&renderer, "lamp virtual shadow pool") > lamp, "the lamps' pool grew");
        assert_eq!(pool(&renderer, "local shadow atlas"), 4096 * 512 * 4 * 4, "thirty views take four rows");
    }
    Some(renderer.read_pixels().expect("the picture reads back").2)
}

#[test]
fn shadow_pools_start_small_and_grow_keeping_the_pages_they_hold() {
    let Some(grown) = grown_or_fresh(false) else { return };
    let fresh = grown_or_fresh(true).unwrap();
    let differ = |(a, b): (&[u8], &[u8])| a.iter().zip(b).any(|(a, b)| a.abs_diff(*b) > 4);
    let differing = grown.chunks(4).zip(fresh.chunks(4)).filter(|pair| differ(*pair)).count();
    eprintln!("{differing} pixels differ");
    assert!(differing < grown.len() / 4 / 500, "{differing} pixels differ from a renderer that had all five lamps");
}
