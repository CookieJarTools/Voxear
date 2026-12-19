//! Numbers scripts give custom shaders, drawn on a real GPU: a global value
//! every shader reads, from a `[Globals]` struct, and a renderer's Custom,
//! which one model drawn by two Objs reads apart, in its surface, and in its
//! vertex function, which its shadow follows. Skips itself on machines
//! without a usable Vulkan device. With `VOXEAR_TEST_OUTPUT` set, each
//! picture is kept there, to look at.

use std::collections::BTreeSet;

use voxear_assets::AssetGuid;
use voxear_core::math::{Mat4, Quat, Vec3};
use voxear_ecs::{Entity, World};
use voxear_engine::{
    default_on_gpu, shader_globals,
    shaders::{ShaderRef, ShaderRegistry, dispatch_code, global_values},
};
use voxear_render::{
    AntiAliasing, AntiAliasingMode, Camera, CustomShaderState, Light, MaterialDesc, MeshRenderer, ModelPart,
    ModelRenderer, PostProcess, Primitive, Renderer, RendererSettings, Sky,
};
use voxear_scene::Transform;

const SIZE: (u32, u32) = (640, 360);

const MADNESS: &str = "
[Globals]
struct Madness
{
    [Property, Range(0, 1)] float sanity = 1.0;
    [Property, Color] float3 tint = float3(1.0, 1.0, 1.0);
}
";

// Two shaders that both take the world's tint as sanity goes.
const PAINTED: &str = "
struct Painted
{
    [Property, Color] float3 paint = float3(0.6, 0.6, 0.6);
}

void surface(Painted painted, SurfaceInput input, inout SurfaceOutput surface)
{
    Madness madness = Madness.now();
    surface.color = lerp(painted.paint * madness.tint, painted.paint, madness.sanity);
}
";

const STRIPED: &str = "
struct Striped
{
    [Property, Color] float3 paint = float3(0.6, 0.6, 0.6);
}

void surface(Striped striped, SurfaceInput input, inout SurfaceOutput surface)
{
    Madness madness = Madness.now();
    float stripe = frac(input.uv.x * 8.0) < 0.5 ? 1.0 : 0.8;
    surface.color = lerp(striped.paint * madness.tint, striped.paint, madness.sanity) * stripe;
}
";

// Custom.x moves the model along x; its yzw are its colour.
const WOBBLE: &str = "
[MaxOffset(2.0)]
struct Wobble
{
    [Property] float unused = 0.0;
}

float3 vertex(Wobble wobble, VertexInput input)
{
    return float3(input.custom.x, 0.0, 0.0);
}

void surface(Wobble wobble, SurfaceInput input, inout SurfaceOutput surface)
{
    surface.color = input.custom.yzw;
}
";

fn keep_image(name: &str, pixels: &[u8]) {
    if let Ok(dir) = std::env::var("VOXEAR_TEST_OUTPUT") {
        let file = std::fs::File::create(std::path::Path::new(&dir).join(name)).unwrap();
        let mut encoder = png::Encoder::new(file, SIZE.0, SIZE.1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header().unwrap().write_image_data(pixels).unwrap();
    }
}

/// The average colour of the square `half` pixels round `centre`.
fn patch(pixels: &[u8], centre: (u32, u32), half: u32) -> [i32; 3] {
    let mut total = [0; 3];
    let mut count = 0;
    for y in centre.1 - half..=centre.1 + half {
        for x in centre.0 - half..=centre.0 + half {
            let i = ((y * SIZE.0 + x) * 4) as usize;
            for c in 0..3 {
                total[c] += i32::from(pixels[i + c]);
            }
            count += 1;
        }
    }
    total.map(|sum| sum / count)
}

/// The middle, across, of the pixels between rows `rows` that `wanted` picks.
fn middle_across(pixels: &[u8], rows: (u32, u32), wanted: impl Fn(&[u8]) -> bool) -> Option<f32> {
    let (mut sum, mut count) = (0.0, 0.0);
    for y in rows.0..rows.1 {
        for x in 0..SIZE.0 {
            let i = ((y * SIZE.0 + x) * 4) as usize;
            if wanted(&pixels[i..i + 4]) {
                sum += x as f32;
                count += 1.0;
            }
        }
    }
    (count > 20.0).then(|| sum / count)
}

fn guid(n: u128) -> AssetGuid {
    AssetGuid::from_u128(0x5ade_0000 + n)
}

/// A material drawn with the project shader `n`, its properties at their defaults.
fn material(renderer: &mut Renderer, registry: &ShaderRegistry, n: u128) -> voxear_render::MaterialHandle {
    let (number, info) = registry.get(ShaderRef::Asset(guid(n))).expect("the shader reads");
    let mut desc = MaterialDesc { base_color: [0.6, 0.6, 0.6, 1.0], shader: number, ..MaterialDesc::default() };
    desc.max_offset = info.max_offset;
    for (slot, property) in desc.properties.iter_mut().zip(&info.properties) {
        *slot = default_on_gpu(property);
    }
    renderer.add_material(&desc).unwrap()
}

/// A world of a grey floor in the sun, seen from `eye` looking along `look`,
/// with nothing on it yet.
fn stage(renderer: &mut Renderer, eye: Vec3, look: Vec3, sun: Vec3) -> World {
    let mut world = World::new();
    let turned = Quat::from_rotation_arc(Vec3::Z, look.normalize());
    world.spawn((Camera::default(), Transform::new(eye, turned, Vec3::ONE)));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let grey = renderer.add_material(&MaterialDesc { base_color: [0.4, 0.4, 0.4, 1.0], ..MaterialDesc::default() });
    let floor = Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(40.0));
    world.spawn((MeshRenderer::new(plane, grey.unwrap()), floor));
    let sun = Quat::from_rotation_arc(Vec3::Z, sun.normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, sharpness: 0.0, ..AntiAliasing::default() };
    let mut post = PostProcess { anti_aliasing, ..PostProcess::neutral() };
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    world.insert_resource(post);
    world
}

fn draw(renderer: &mut Renderer, world: &World) -> Vec<u8> {
    for _ in 0..8 {
        renderer.render(world, 1.0).unwrap();
    }
    renderer.read_pixels().unwrap().2
}

/// A ball drawn by a Model Renderer of one part, at `at`.
fn model(
    world: &mut World,
    sphere: voxear_render::MeshHandle,
    material: voxear_render::MaterialHandle,
    at: Vec3,
) -> Entity {
    let part = ModelPart { mesh: sphere, material, transform: Mat4::IDENTITY, node: 0, skin: None };
    world.spawn((ModelRenderer::new(vec![part]), Transform::new(at, Quat::IDENTITY, Vec3::ONE)))
}

#[test]
fn global_values_and_each_renderers_custom_reach_its_shaders() {
    let Ok(mut renderer) = Renderer::new_offscreen(SIZE.0, SIZE.1, &RendererSettings::default()) else {
        eprintln!("skipping: no usable GPU");
        return;
    };
    let project = vec![
        (guid(1), "Shaders/Madness.shader".to_string(), MADNESS.to_string()),
        (guid(2), "Shaders/Painted.shader".to_string(), PAINTED.to_string()),
        (guid(3), "Shaders/Striped.shader".to_string(), STRIPED.to_string()),
        (guid(4), "Shaders/Wobble.shader".to_string(), WOBBLE.to_string()),
    ];
    let registry = ShaderRegistry::new(project, &BTreeSet::new());
    for shader in &registry.shaders {
        if let Err(error) = &shader.info {
            panic!("{}: {error}", shader.path);
        }
    }
    renderer.set_custom_shaders(dispatch_code(&registry));
    let world = World::new();
    for _ in 0..1200 {
        let _ = renderer.render(&world, 0.0);
        match renderer.custom_shaders() {
            CustomShaderState::Compiling => std::thread::sleep(std::time::Duration::from_millis(50)),
            CustomShaderState::Failed(error) => {
                panic!("the shaders did not compile: {error}\n{}", dispatch_code(&registry))
            }
            _ => break,
        }
    }
    assert_eq!(*renderer.custom_shaders(), CustomShaderState::Ready);
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();

    // One global value turns both materials red; while sanity is whole, it changes nothing.
    let (painted, striped) = (material(&mut renderer, &registry, 2), material(&mut renderer, &registry, 3));
    let mut world =
        stage(&mut renderer, Vec3::new(0.0, 1.2, -3.0), Vec3::new(0.0, -0.1, 1.0), Vec3::new(0.3, -1.0, 0.4));
    model(&mut world, sphere, painted, Vec3::new(-0.7, 1.0, 0.0));
    model(&mut world, sphere, striped, Vec3::new(0.7, 1.0, 0.0));
    shader_globals::refresh(&mut world, global_values(&registry));
    shader_globals::set(&mut world, "Madness.tint", [1.0, 0.1, 0.1, 0.0]);
    let sane = draw(&mut renderer, &world);
    keep_image("shader values sane.png", &sane);
    shader_globals::set(&mut world, "Madness.sanity", [0.0; 4]);
    let mad = draw(&mut renderer, &world);
    keep_image("shader values mad.png", &mad);
    for (name, at) in [("Painted", (220, 175)), ("Striped", (420, 175))] {
        let (before, after) = (patch(&sane, at, 4), patch(&mad, at, 4));
        assert!(before[0].abs_diff(before[1]) < 12, "{name}: grey while sane: {before:?}");
        assert!(after[0] > after[1] + 40 && after[0] > after[2] + 40, "{name}: red when mad: {after:?}");
    }

    // One model drawn by two Objs: each its own colour, and the second moved by its vertex function.
    let wobble = material(&mut renderer, &registry, 4);
    let eye = Vec3::new(0.0, 7.0, -1.0);
    let down = Vec3::new(0.0, -1.0, 0.25);
    let sun = Vec3::new(0.0, -1.0, 0.7);
    let still = |offset: f32, renderer: &mut Renderer| {
        let mut world = stage(renderer, eye, down, sun);
        let green = model(&mut world, sphere, wobble, Vec3::new(-1.2, 1.0, 0.0));
        let blue = model(&mut world, sphere, wobble, Vec3::new(0.6, 1.0, 0.0));
        world.get_mut::<ModelRenderer>(green).unwrap().custom = [0.0, 0.1, 0.9, 0.1];
        world.get_mut::<ModelRenderer>(blue).unwrap().custom = [offset, 0.1, 0.1, 0.9];
        draw(renderer, &world)
    };
    let home = still(0.0, &mut renderer);
    let moved = still(1.2, &mut renderer);
    keep_image("shader values custom.png", &home);
    keep_image("shader values custom moved.png", &moved);
    let green = |p: &[u8]| p[1] > p[0].saturating_add(50) && p[1] > p[2].saturating_add(50);
    let blue = |p: &[u8]| p[2] > p[0].saturating_add(50) && p[2] > p[1].saturating_add(50);
    let rows = (0, SIZE.1);
    let (green_home, green_moved) = (middle_across(&home, rows, green), middle_across(&moved, rows, green));
    let (blue_home, blue_moved) = (middle_across(&home, rows, blue), middle_across(&moved, rows, blue));
    let (green_home, blue_home) = (green_home.expect("a green ball"), blue_home.expect("a blue ball"));
    assert!(green_home < blue_home, "green on the left, blue on the right: {green_home} {blue_home}");
    assert!((green_moved.unwrap() - green_home).abs() < 3.0, "the green one stays: {green_home} {green_moved:?}");
    let shifted = blue_moved.expect("a blue ball") - blue_home;
    assert!(shifted > 40.0, "the blue one moves right by its Custom: {shifted} pixels");

    // Its shadow, cast beyond it from the sun behind the camera, moves with it: the floor in shade, in the rows
    // above the balls' tops on screen.
    let shade = |p: &[u8]| p[0] < 90 && p[1] < 90 && p[2] < 110;
    let floor_rows = (150, 176);
    let shadows_home = middle_across(&home, floor_rows, shade).expect("shadows on the floor");
    let shadows_moved = middle_across(&moved, floor_rows, shade).expect("shadows on the floor");
    assert!(
        shadows_moved - shadows_home > 15.0,
        "the shadows' middle moves right with the blue ball: {shadows_home} → {shadows_moved}"
    );
}
