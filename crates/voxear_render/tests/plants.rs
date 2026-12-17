//! Plants drawn on a real GPU, offscreen: a plant taken away is not drawn,
//! and the rest are; what is kept, sent and drawn of them is counted.
//! Skips itself on machines without a usable Vulkan device.

use voxear_core::math::{Quat, Vec3};
use voxear_ecs::World;
use voxear_render::{
    AntiAliasing, AntiAliasingMode, Camera, Foliage, Impostors, Light, MaterialDesc, Plant, Plants, PostProcess,
    Primitive, Renderer, RendererSettings, ViewOptions,
};
use voxear_scene::Transform;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;

#[test]
fn a_plant_taken_away_is_not_drawn_and_the_rest_are() {
    let Ok(mut renderer) = Renderer::new_offscreen(WIDTH, HEIGHT, &RendererSettings::default()) else {
        return eprintln!("skipping: no usable GPU");
    };
    let mut world = World::new();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let red =
        renderer.add_material(&MaterialDesc { base_color: [1.0, 0.0, 0.0, 1.0], ..MaterialDesc::default() }).unwrap();
    let foliage = Foliage {
        mesh: cube,
        material: red,
        draw_distance: 100.0,
        fade_distance: 1.0,
        shadow_distance: 0.0,
        healthy_color: [1.0; 3],
        dry_color: [1.0; 3],
        color_spread: 8.0,
        impostors: Impostors::Off,
        impostor_distance: 60.0,
        voxel_impostors: true,
    };
    // Two cubes 2 m across side by side, 10 m ahead of the camera.
    let plants = Plants::new(vec![Plant::new([-2.0, 0.0, 0.0], 0.0, 2.0), Plant::new([2.0, 0.0, 0.0], 0.0, 2.0)]);
    let grove = world.spawn((foliage, plants, Transform::from_position(Vec3::new(0.0, 0.0, 10.0))));
    world.spawn((Camera::default(), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE)));
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    renderer.set_view_options(ViewOptions { debug_view: voxear_render::DEBUG_VIEW_UNLIT, ..ViewOptions::default() });
    let red_at = |renderer: &mut Renderer, world: &World, x: u32| {
        for frame in 0..3 {
            renderer.render(world, frame as f32 / 60.0).unwrap();
        }
        let (_, _, pixels) = renderer.read_pixels().unwrap();
        let i = ((HEIGHT / 2 * WIDTH + x) * 4) as usize;
        pixels[i] > 150 && pixels[i + 1] < 60
    };
    // 2 m either side at 10 m is about a fifth of the way to the screen's side; one cube left, one right.
    let (left, right) = (WIDTH / 2 - 31, WIDTH / 2 + 31);
    assert!(red_at(&mut renderer, &world, left) && red_at(&mut renderer, &world, right), "both drawn");
    world.get_mut::<Plants>(grove).unwrap().remove(1);
    let (left_after, right_after) = (red_at(&mut renderer, &world, left), red_at(&mut renderer, &world, right));
    assert!(left_after != right_after, "one taken away, the other still drawn: {left_after} {right_after}");
}

#[test]
fn the_plants_kept_sent_and_drawn_are_counted() {
    let Ok(mut renderer) = Renderer::new_offscreen(WIDTH, HEIGHT, &RendererSettings::default()) else {
        return eprintln!("skipping: no usable GPU");
    };
    // Made on the GPU from their records, and on the CPU as instances.
    for on_gpu in [true, false] {
        plants_are_counted(&mut renderer, on_gpu);
    }
}

fn plants_are_counted(renderer: &mut Renderer, on_gpu: bool) {
    let mut world = World::new();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let green =
        renderer.add_material(&MaterialDesc { base_color: [0.2, 0.8, 0.2, 1.0], ..MaterialDesc::default() }).unwrap();
    let foliage = Foliage {
        mesh: cube,
        material: green,
        draw_distance: 100.0,
        fade_distance: 1.0,
        shadow_distance: 50.0,
        healthy_color: [1.0; 3],
        dry_color: [1.0; 3],
        color_spread: 8.0,
        impostors: Impostors::Off,
        impostor_distance: 60.0,
        voxel_impostors: true,
    };
    // A hundred cubes half a metre across, in rows a metre apart, 10 m ahead of the camera and under the sun.
    let grid = (0..100).map(|n| Plant::new([(n % 10) as f32 - 4.5, 0.0, (n / 10) as f32], 0.0, 0.5)).collect();
    let grove = world.spawn((foliage, Plants::new(grid), Transform::from_position(Vec3::new(0.0, -1.0, 10.0))));
    world.spawn((Camera::default(), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -1.0, 0.5).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    // Cascades draw every caster's shadow every frame, where the sun's kept pages draw a still plant's only once.
    let sun_shadows = Some(voxear_render::SunShadows::Cascades);
    renderer.set_view_options(ViewOptions { sun_shadows, plants_on_gpu: on_gpu, ..ViewOptions::default() });
    // The GPU's counts are read back a frame or two after it drew them.
    let counted = |renderer: &mut Renderer, world: &World| {
        for frame in 0..4 {
            renderer.render(world, frame as f32 / 60.0).unwrap();
        }
        renderer.stats().plants
    };
    let plants = counted(renderer, &world);
    // The grid straddles the borders of four chunks 16 m across.
    assert_eq!((plants.foliages, plants.plants, plants.chunks, plants.on_gpu), (1, 100, 4, on_gpu), "{plants:?}");
    assert_eq!((plants.sent, plants.casting, plants.sent_impostors), (100, 100, 0), "{plants:?}");
    assert!(plants.drawn() > 50 && plants.drawn() <= 100, "most in view and none twice: {plants:?}");
    assert_eq!(plants.drawn(), plants.lods[0] + plants.lods[1..].iter().sum::<u32>());
    assert!(plants.shadow_draws >= plants.drawn(), "each casts a shadow at least once: {plants:?}");
    assert!(plants.capacity >= 65_536 && plants.gather_ms >= 0.0, "{plants:?}");

    // Ten cut down are no longer kept or sent; with no shadows, none is drawn into them.
    for number in 0..10 {
        world.get_mut::<Plants>(grove).unwrap().remove(number);
    }
    world.get_mut::<Foliage>(grove).unwrap().shadow_distance = 0.0;
    let plants = counted(renderer, &world);
    assert_eq!((plants.plants, plants.sent, plants.casting, plants.shadow_draws), (90, 90, 0, 0), "{plants:?}");

    // Out of reach, nothing is sent or drawn, though the plants are still kept.
    world.get_mut::<Foliage>(grove).unwrap().draw_distance = 5.0;
    let plants = counted(renderer, &world);
    assert_eq!((plants.plants, plants.chunks_sent, plants.sent, plants.drawn()), (90, 0, 0, 0), "{plants:?}");
}

/// The same leaning, turned, tinted plants, drawn from the records the GPU
/// keeps and from instances made on the CPU, in a Foliage whose Obj is
/// turned and stretched.
#[test]
fn plants_made_on_the_gpu_look_as_those_made_on_the_cpu() {
    let Ok(mut renderer) = Renderer::new_offscreen(WIDTH, HEIGHT, &RendererSettings::default()) else {
        return eprintln!("skipping: no usable GPU");
    };
    let mut world = World::new();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let white =
        renderer.add_material(&MaterialDesc { base_color: [1.0, 1.0, 1.0, 1.0], ..MaterialDesc::default() }).unwrap();
    let foliage = Foliage {
        mesh: cube,
        material: white,
        draw_distance: 100.0,
        fade_distance: 1.0,
        shadow_distance: 50.0,
        healthy_color: [0.2, 0.9, 0.3],
        dry_color: [0.9, 0.7, 0.2],
        color_spread: 2.0,
        impostors: Impostors::Off,
        impostor_distance: 60.0,
        voxel_impostors: true,
    };
    let grid = (0..64)
        .map(|n| {
            let (x, z) = ((n % 8) as f32 - 3.5, (n / 8) as f32);
            let mut plant = Plant::new([x * 1.2, 0.0, z * 1.2], n as f32 * 0.7, 0.4 + (n % 5) as f32 * 0.1);
            plant.lean = [((n % 3) as f32 - 1.0) * 0.3, ((n % 4) as f32 - 1.5) * 0.2];
            plant
        })
        .collect();
    let placed = Transform::new(Vec3::new(0.5, -1.5, 8.0), Quat::from_rotation_y(0.4), Vec3::new(1.0, 1.5, 1.0));
    world.spawn((foliage, Plants::new(grid), placed));
    world.spawn((Camera::default(), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -1.0, 0.5).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    let picture = |renderer: &mut Renderer, on_gpu: bool| {
        renderer.set_view_options(ViewOptions { plants_on_gpu: on_gpu, ..ViewOptions::default() });
        for frame in 0..4 {
            renderer.render(&world, frame as f32 / 60.0).unwrap();
        }
        (renderer.read_pixels().unwrap().2, renderer.stats().plants)
    };
    let (on_cpu, cpu_counts) = picture(&mut renderer, false);
    let (on_gpu, gpu_counts) = picture(&mut renderer, true);
    assert!(!cpu_counts.on_gpu && gpu_counts.on_gpu, "{cpu_counts:?} {gpu_counts:?}");
    assert_eq!((gpu_counts.sent, gpu_counts.casting, gpu_counts.left_out), (64, 64, 0), "{gpu_counts:?}");
    assert_eq!(gpu_counts.drawn(), cpu_counts.drawn(), "{cpu_counts:?} {gpu_counts:?}");
    // The plants cover a good part of the picture, and it is the same but for a rounded pixel here and there.
    let lit = on_gpu.chunks(4).filter(|p| p[0] as u32 + p[1] as u32 + p[2] as u32 > 120).count();
    let differ =
        on_gpu.chunks(4).zip(on_cpu.chunks(4)).filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 12)).count();
    let pixels = (WIDTH * HEIGHT) as usize;
    assert!(lit > pixels / 20, "the plants are drawn: {lit} of {pixels}");
    assert!(differ < pixels / 500, "{differ} pixels of {pixels} differ");
}

/// A field of more plants than a view draws Objs, all made and drawn on the
/// GPU.
#[test]
fn more_plants_than_the_objs_cap_are_drawn_on_the_gpu() {
    let Ok(mut renderer) = Renderer::new_offscreen(WIDTH, HEIGHT, &RendererSettings::default()) else {
        return eprintln!("skipping: no usable GPU");
    };
    let mut world = World::new();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let green =
        renderer.add_material(&MaterialDesc { base_color: [0.2, 0.8, 0.2, 1.0], ..MaterialDesc::default() }).unwrap();
    let foliage = Foliage {
        mesh: cube,
        material: green,
        draw_distance: 100.0,
        fade_distance: 1.0,
        shadow_distance: 0.0,
        healthy_color: [1.0; 3],
        dry_color: [1.0; 3],
        color_spread: 8.0,
        impostors: Impostors::Off,
        impostor_distance: 60.0,
        voxel_impostors: true,
    };
    // A wall of 320 by 320 small cubes 10 cm apart, standing 30 m ahead, facing the camera: none hides another.
    let side = 320;
    let wall = (0..side * side)
        .map(|n| Plant::new([(n % side) as f32 * 0.1 - 16.0, (n / side) as f32 * 0.1 - 16.0, 0.0], 0.0, 0.05))
        .collect();
    world.spawn((foliage, Plants::new(wall), Transform::from_position(Vec3::new(0.0, 0.0, 30.0))));
    world.spawn((Camera::default(), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE)));
    for frame in 0..4 {
        renderer.render(&world, frame as f32 / 60.0).unwrap();
    }
    let plants = renderer.stats().plants;
    assert!(plants.on_gpu, "{plants:?}");
    assert_eq!((plants.plants, plants.sent, plants.left_out), (102_400, 102_400, 0), "{plants:?}");
    assert!(plants.drawn() > 65_536, "past the 65,536 Objs a view draws: {plants:?}");
}
