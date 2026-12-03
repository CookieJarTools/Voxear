//! Drawing on a GPU with less memory than is asked of it: a cap on what the
//! renderer may take makes allocations past it fail as if the GPU had run
//! out, and the renderer cuts what it draws to fit, in a fixed order,
//! rather than failing. Each test skips itself without a usable GPU.

use std::sync::Arc;

use voxear_core::math::{Quat, Vec3};
use voxear_ecs::World;
use voxear_render::{
    AntiAliasing, AntiAliasingMode, Camera, Light, PostProcess, Renderer, RendererSettings, Sky, VoxelGenerator,
    VoxelGround, VoxelVolume,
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
    assert_eq!(cuts.len(), 3, "{cuts:?}");
    assert!(cuts[0].contains("shadows"), "{cuts:?}");
    assert!(cuts[1].contains("render scale at most 0.75") && cuts[2].contains("0.5"), "{cuts:?}");
    let error = renderer.fit_after(&out).err().expect("nothing left to cut");
    let said = format!("{error:#}");
    assert!(said.contains("Close other programs using the GPU") && said.contains("render scale"), "{said}");
    // An error of another kind is not the memory's.
    let other = anyhow::anyhow!("a shader would not build");
    assert!(!renderer.fit_after(&other).unwrap());
    // Cut, it still draws.
    draw(&mut renderer, &empty, 4).expect("frames render cut");
}
