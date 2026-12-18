//! Far meshes on a real GPU, rendering offscreen: a cell's far mesh is drawn
//! in place of its Objs past its distance, and its Objs nearer, never both;
//! and what they save on the GPU over a level of many models. Each test
//! skips itself (with a note) on machines without a usable Vulkan device.

use std::sync::Arc;

use voxear_core::math::{Mat4, Quat, Vec3};
use voxear_ecs::{Entity, World};
use voxear_render::far_meshes::{FarSource, bake};
use voxear_render::{
    AntiAliasing, AntiAliasingMode, Camera, FarCell, FarMeshSettings, FarMeshes, FarSection, Light, MaterialDesc,
    MaterialHandle, ModelPart, ModelRenderer, PostProcess, Primitive, Renderer, RendererSettings,
};
use voxear_scene::Transform;

const FRAME: f32 = 1.0 / 60.0;

fn renderer(width: u32, height: u32) -> Option<Renderer> {
    match Renderer::new_offscreen(width, height, &RendererSettings::default()) {
        Ok(renderer) => Some(renderer),
        Err(error) => {
            eprintln!("skipping: no usable GPU ({error:#})");
            None
        }
    }
}

fn keep_image(name: &str, (width, height): (u32, u32), pixels: &[u8]) {
    if let Ok(dir) = std::env::var("VOXEAR_TEST_OUTPUT") {
        let file = std::fs::File::create(std::path::Path::new(&dir).join(name)).unwrap();
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header().unwrap().write_image_data(pixels).unwrap();
    }
}

fn plain_post() -> PostProcess {
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, sharpness: 0.0, ..AntiAliasing::default() };
    let mut post = PostProcess { anti_aliasing, ..PostProcess::neutral() };
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    post.reflections.enabled = false;
    post
}

/// The models of a level: each Obj's Model Renderer, at its place, and its
/// parts' meshes as the bake reads them back, merged into far meshes drawn
/// with `far_material` in place of their own, so the picture tells which
/// is drawn.
fn merged(
    renderer: &Renderer,
    world: &World,
    objs: &[Entity],
    far_material: MaterialHandle,
    settings: FarMeshSettings,
) -> (FarMeshes, f32) {
    let mut sources = Vec::new();
    for (index, &entity) in objs.iter().enumerate() {
        let model = world.get::<ModelRenderer>(entity).unwrap();
        let at = world.get::<Transform>(entity).unwrap();
        let matrix = Mat4::from_scale_rotation_translation(at.scale, at.rotation, at.position);
        for part in model.parts.iter() {
            let mesh = Arc::new(renderer.mesh_source(part.mesh).expect("its mesh reads back"));
            sources.push(FarSource { obj: index as u32, look: 0, model: matrix * part.transform, mesh });
        }
    }
    let started = std::time::Instant::now();
    let cells = bake(&sources, &settings);
    let seconds = started.elapsed().as_secs_f32();
    let cells = cells
        .into_iter()
        .map(|cell| FarCell {
            low: cell.low,
            high: cell.high,
            origin: cell.origin,
            members: cell.objs.iter().map(|&obj| objs[obj as usize]).collect(),
            sections: cell
                .sections
                .into_iter()
                .map(|(_, mesh)| FarSection { mesh: Arc::new(mesh), material: far_material, tints: [0; 3] })
                .collect(),
        })
        .collect();
    (FarMeshes::new(settings, cells), seconds)
}

fn render(renderer: &mut Renderer, world: &World, frames: usize) -> Vec<u8> {
    let mut time = 0.0;
    for _ in 0..frames {
        time += FRAME;
        renderer.render(world, time).expect("frame renders");
    }
    renderer.read_pixels().unwrap().2
}

/// How many pixels are mostly red, and how many mostly green.
fn reds_and_greens(pixels: &[u8]) -> (usize, usize) {
    let mut counts = (0, 0);
    for p in pixels.chunks_exact(4) {
        let (r, g, b) = (u32::from(p[0]), u32::from(p[1]), u32::from(p[2]));
        if r > g + 40 && r > b + 40 {
            counts.0 += 1;
        }
        if g > r + 40 && g > b + 40 {
            counts.1 += 1;
        }
    }
    counts
}

/// A row of red models, each a stack of a cube and a sphere, 60 m in front
/// of the camera, with a sun over them.
fn red_models(renderer: &mut Renderer) -> (World, Vec<Entity>) {
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(24.0, 4.0, 0.0))));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -1.0, 0.4).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(plain_post());
    let red = renderer.add_material(&MaterialDesc { base_color: [1.0, 0.05, 0.05, 1.0], ..MaterialDesc::default() });
    let red = red.unwrap();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let parts = vec![
        ModelPart {
            mesh: cube,
            material: red,
            transform: Mat4::from_scale(Vec3::new(4.0, 4.0, 4.0)),
            node: 0,
            skin: None,
        },
        ModelPart {
            mesh: sphere,
            material: red,
            transform: Mat4::from_scale_rotation_translation(Vec3::splat(3.0), Quat::IDENTITY, Vec3::Y * 3.5),
            node: 1,
            skin: None,
        },
    ];
    let objs = (0..5)
        .map(|at| {
            let place = Vec3::new(at as f32 * 7.0 + 10.0, 2.0, 60.0);
            world.spawn((ModelRenderer::new(parts.clone()), Transform::from_position(place)))
        })
        .collect();
    (world, objs)
}

#[test]
fn a_far_mesh_shows_past_its_distance_and_its_objs_do_not() {
    let size = (640, 360);
    let Some(mut renderer) = renderer(size.0, size.1) else { return };
    let (mut world, objs) = red_models(&mut renderer);
    let green = renderer.add_material(&MaterialDesc { base_color: [0.05, 1.0, 0.05, 1.0], ..MaterialDesc::default() });
    let near = FarMeshSettings { cell_size: 256.0, distance: 100.0, ..FarMeshSettings::default() };
    let (far, _) = merged(&renderer, &world, &objs, green.unwrap(), near);
    assert_eq!(far.cells.len(), 1, "every model in one cell");
    assert_eq!(far.cells[0].members.len(), 5);
    world.insert_resource(far.clone());

    // Within the distance: the models, and none of the far mesh.
    let within = render(&mut renderer, &world, 4);
    keep_image("far meshes within.png", size, &within);
    let (reds, greens) = reds_and_greens(&within);
    assert!(reds > 300, "the models show near: {reds} red pixels");
    assert_eq!(greens, 0, "and the far mesh does not");

    // Past it: the far mesh, and none of the models.
    let mut past = far.clone();
    past.settings.distance = 20.0;
    world.insert_resource(past);
    let beyond = render(&mut renderer, &world, 4);
    keep_image("far meshes past.png", size, &beyond);
    let (reds, greens) = reds_and_greens(&beyond);
    assert!(greens > 300, "the far mesh shows far off: {greens} green pixels");
    assert_eq!(reds, 0, "and the models do not");
    // Covering much of what they covered: a far mesh stands where its models do.
    let (was, now) = (reds_and_greens(&within).0 as f32, greens as f32);
    assert!(now > was * 0.8 && now < was * 1.2, "{now} green pixels where {was} were red");

    // Switched off: the models again, at any distance.
    let mut off = far;
    off.settings = FarMeshSettings { enabled: false, ..off.settings };
    off.settings.distance = 20.0;
    world.insert_resource(off);
    let (reds, greens) = reds_and_greens(&render(&mut renderer, &world, 4));
    assert!(reds > 300 && greens == 0, "{reds} red and {greens} green pixels with far meshes off");
}

/// What far meshes save on the GPU: a level of 3,600 models of 2,000
/// triangles each over 1.2 km, seen across from one corner at 1920×1080,
/// the least of 60 frames' GPU time with far meshes off and on.
#[test]
fn what_far_meshes_save() {
    let size = (1920, 1080);
    let Some(mut renderer) = renderer(size.0, size.1) else { return };
    let mut world = World::new();
    let look = Quat::from_rotation_y(std::f32::consts::FRAC_PI_4) * Quat::from_rotation_x(0.08);
    world.spawn((Camera::default(), Transform::new(Vec3::new(-20.0, 12.0, -20.0), look, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -1.0, 0.4).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(plain_post());
    let stone = renderer.add_material(&MaterialDesc { base_color: [0.7, 0.6, 0.5, 1.0], ..MaterialDesc::default() });
    let stone = stone.unwrap();
    let sphere = renderer.add_mesh(&voxear_render::MeshData::sphere(32, 16)).unwrap();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let parts = vec![
        ModelPart {
            mesh: cube,
            material: stone,
            transform: Mat4::from_scale(Vec3::new(6.0, 5.0, 8.0)),
            node: 0,
            skin: None,
        },
        ModelPart {
            mesh: sphere,
            material: stone,
            transform: Mat4::from_scale_rotation_translation(Vec3::splat(5.0), Quat::IDENTITY, Vec3::Y * 4.0),
            node: 1,
            skin: None,
        },
        ModelPart {
            mesh: sphere,
            material: stone,
            transform: Mat4::from_scale_rotation_translation(
                Vec3::splat(2.0),
                Quat::IDENTITY,
                Vec3::new(3.0, 6.0, 3.0),
            ),
            node: 2,
            skin: None,
        },
    ];
    let mut objs = Vec::new();
    for x in 0..60 {
        for z in 0..60 {
            let place = Vec3::new(x as f32 * 20.0, 2.5, z as f32 * 20.0);
            let turn = Quat::from_rotation_y((x * 7 + z * 13) as f32 * 0.37);
            objs.push(world.spawn((ModelRenderer::new(parts.clone()), Transform::new(place, turn, Vec3::ONE))));
        }
    }
    let settings = FarMeshSettings::default();
    let (far, seconds) = merged(&renderer, &world, &objs, stone, settings);
    eprintln!(
        "baked {} cells of {} models in {seconds:.2} s: {} triangles",
        far.cells.len(),
        objs.len(),
        far.triangles()
    );
    let least = |renderer: &mut Renderer, world: &World| {
        let mut least = f32::MAX;
        let mut time = 0.0;
        for _ in 0..64 {
            time += FRAME;
            renderer.render(world, time).expect("frame renders");
            // None is timed until a frame has come back.
            let ms = renderer.gpu_frame_ms();
            if ms > 0.0 {
                least = least.min(ms);
            }
        }
        least
    };
    let off = far.with_settings(FarMeshSettings { enabled: false, ..settings });
    world.insert_resource(off);
    let before = least(&mut renderer, &world);
    keep_image("far meshes off.png", size, &renderer.read_pixels().unwrap().2);
    world.insert_resource(far);
    let after = least(&mut renderer, &world);
    keep_image("far meshes on.png", size, &renderer.read_pixels().unwrap().2);
    eprintln!("at 1920×1080, least of 64 frames: {before:.3} ms with far meshes off, {after:.3} ms on");
    assert!(after < before * 1.1, "far meshes cost no more: {after:.3} ms against {before:.3} ms");
}
