//! End-to-end checks on a real GPU, rendering offscreen. Each test skips
//! itself (with a note) on machines without a usable Vulkan device.

use voxear_core::math::{Quat, Vec3};
use voxear_ecs::World;
use voxear_render::{
    Camera, CookedModel, Light, MaterialDesc, MeshRenderer, Primitive, RenderStats, Renderer, RendererSettings,
    ViewOptions,
};
use voxear_scene::Transform;

const FRAME: f32 = 1.0 / 60.0;

fn renderer() -> Option<Renderer> {
    renderer_with(&RendererSettings::default())
}

fn renderer_with(settings: &RendererSettings) -> Option<Renderer> {
    match Renderer::new_offscreen(640, 360, settings) {
        Ok(renderer) => Some(renderer),
        Err(error) => {
            eprintln!("skipping: no usable GPU ({error:#})");
            None
        }
    }
}

/// Renders `frames` frames and returns the stats of the last one. Stats come
/// back a couple of frames late, so a few extra frames are rendered first.
fn run(renderer: &mut Renderer, world: &World, time: &mut f32, frames: u32) -> RenderStats {
    for _ in 0..frames + 2 {
        *time += FRAME;
        renderer.render(world, *time).expect("frame renders");
    }
    renderer.stats()
}

/// A camera looking down +Z at a wall, with a row of spheres hidden behind
/// it and another row in plain view.
fn wall_scene(renderer: &mut Renderer) -> World {
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.0, -10.0))));
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    world.spawn((
        MeshRenderer::new(cube, material),
        Transform::new(Vec3::new(-4.0, 1.0, 0.0), Quat::IDENTITY, Vec3::new(8.0, 6.0, 0.5)),
    ));
    for i in 0..5 {
        let hidden = Vec3::new(-6.0 + i as f32, 1.0, 6.0);
        let visible = Vec3::new(2.0 + i as f32, 1.0, 6.0);
        world.spawn((MeshRenderer::new(sphere, material), Transform::from_position(hidden)));
        world.spawn((MeshRenderer::new(sphere, material), Transform::from_position(visible)));
    }
    world
}

#[test]
fn the_wall_hides_what_is_behind_it() {
    let Some(mut renderer) = renderer() else { return };
    let world = wall_scene(&mut renderer);
    let mut time = 0.0;
    let stats = run(&mut renderer, &world, &mut time, 4);
    assert_eq!(stats.instances, 11);
    assert_eq!(stats.occlusion_culled, 5, "{stats:?}");
    assert_eq!(stats.drawn_early + stats.drawn_late, 6, "{stats:?}");
}

#[test]
fn a_lamp_only_reaches_the_clusters_around_it() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = wall_scene(&mut renderer);
    world.spawn((Light::point(Vec3::ONE, 5.0, 2.0), Transform::from_position(Vec3::new(4.0, 1.0, 4.0))));
    let mut time = 0.0;
    let stats = run(&mut renderer, &world, &mut time, 2);
    assert_eq!(stats.cluster_max_lights, 1);
    assert!(stats.cluster_light_links > 0, "{stats:?}");
    // A 2 m light 14 m away should touch a small part of the 3,456-cluster grid.
    assert!(stats.cluster_light_links < 200, "{stats:?}");
}

#[test]
fn lod_changes_fade_then_settle() {
    let Some(mut renderer) = renderer() else { return };
    // One large sphere close up, so it starts at its most detailed LOD.
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 0.0, -4.0))));
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    world
        .spawn((MeshRenderer::new(sphere, material), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(3.0))));
    let mut time = 0.0;
    let settled = run(&mut renderer, &world, &mut time, 4);
    assert_eq!(settled.fade_draws, 0, "first appearances snap: {settled:?}");

    // A much looser error budget moves the sphere to a coarser LOD.
    renderer.set_view_options(ViewOptions { lod_threshold: 16.0, ..ViewOptions::default() });
    let fading = run(&mut renderer, &world, &mut time, 1);
    assert!(fading.fade_draws > 0, "{fading:?}");

    // Fades take a quarter of a second.
    let done = run(&mut renderer, &world, &mut time, 30);
    assert_eq!(done.fade_draws, 0, "{done:?}");
}

#[test]
fn a_renderer_can_force_a_lod_or_bias_the_pick() {
    let Some(mut renderer) = renderer() else { return };
    // A large sphere close up, at its most detailed LOD.
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 0.0, -4.0))));
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    let close = Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(3.0));
    let ball = world.spawn((MeshRenderer::new(sphere, material), close));
    let mut time = 0.0;
    let near = run(&mut renderer, &world, &mut time, 4);
    assert!(near.lods[0] > 0, "{near:?}");

    // Forced, it draws the LOD it is told at any distance.
    world.get_mut::<MeshRenderer>(ball).unwrap().forced_lod = Some(2);
    let forced = run(&mut renderer, &world, &mut time, 30);
    assert!(forced.lods[2] > 0 && forced.lods[0] == 0, "{forced:?}");

    // A large bias lets far more error through, so a simpler LOD comes sooner.
    fn renderer_of(world: &mut World, ball: voxear_ecs::Entity) -> &mut MeshRenderer {
        world.get_mut::<MeshRenderer>(ball).unwrap()
    }
    let settings = renderer_of(&mut world, ball);
    (settings.forced_lod, settings.lod_bias) = (None, 6.0);
    let biased = run(&mut renderer, &world, &mut time, 30);
    assert_eq!(biased.lods[0], 0, "{biased:?}");

    // Where its LODs end, by how much of the screen it covers: close up it covers more than all of it, so ends
    // past the whole screen send it to its simplest, and ends at nothing keep it at its most detailed.
    renderer_of(&mut world, ball).lod_transitions = Some([3.0, 2.9, 2.8, 2.7, 2.6]);
    let simplest = run(&mut renderer, &world, &mut time, 30);
    assert_eq!(simplest.lods[0], 0, "{simplest:?}");
    renderer_of(&mut world, ball).lod_transitions = Some([0.0; 5]);
    let detailed = run(&mut renderer, &world, &mut time, 30);
    assert!(detailed.lods[0] > 0 && detailed.lods[1..].iter().all(|&n| n == 0), "{detailed:?}");
}

#[test]
fn an_obj_new_to_its_place_in_the_list_does_not_fade_in() {
    let Some(mut renderer) = renderer() else { return };
    // A small sphere far off, drawn at a coarse LOD, until it settles.
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 0.0, -4.0))));
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    let far =
        world.spawn((MeshRenderer::new(sphere, material), Transform::from_position(Vec3::new(0.0, 0.0, 80.0))));
    let mut time = 0.0;
    run(&mut renderer, &world, &mut time, 4);

    // Another, close up, takes its place in the list, as when a scene opens
    // in place of another: it shows at once, not fading in from the old LOD.
    world.despawn(far);
    world
        .spawn((MeshRenderer::new(sphere, material), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(3.0))));
    let swapped = run(&mut renderer, &world, &mut time, 1);
    assert_eq!(swapped.fade_draws, 0, "{swapped:?}");
}

/// How a render culls meshlets: not at all, drawing whole LODs; with a
/// compute pass and indirect draws; or with task and mesh shaders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Meshlets {
    Off,
    Compute,
    MeshShaders,
}

/// The ways meshlets are culled on this GPU.
const CULLED: [Meshlets; 2] = [Meshlets::Compute, Meshlets::MeshShaders];

/// A renderer that culls meshlets as `meshlets` says, with these view
/// options, or none on a GPU without the mesh shaders it asks for.
fn renderer_culling(meshlets: Meshlets, options: ViewOptions) -> Option<Renderer> {
    let mut renderer = renderer()?;
    renderer.set_mesh_shaders(meshlets == Meshlets::MeshShaders);
    if meshlets == Meshlets::MeshShaders && !renderer.uses_mesh_shaders() {
        eprintln!("skipping the mesh shader path: this GPU has no mesh shaders");
        return None;
    }
    renderer.set_view_options(ViewOptions { meshlet_culling: meshlets != Meshlets::Off, ..options });
    Some(renderer)
}

/// A sunlit floor with a wall across it, a row of spheres behind the wall, a
/// large one in plain view, one in full detail half out of it and, with
/// `far_caster`, one off to the side whose shadow falls in view: meshlets go
/// for every reason, in the view and the shadows.
fn meshlet_scene(renderer: &mut Renderer, far_caster: bool) -> World {
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 2.0, -10.0))));
    let sun = Quat::from_rotation_x(0.9) * Quat::from_rotation_y(-0.6);
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    let place = |position: Vec3, scale: Vec3| Transform::new(position, Quat::IDENTITY, scale);
    world.spawn((MeshRenderer::new(plane, material), place(Vec3::new(0.0, 0.0, 10.0), Vec3::splat(60.0))));
    world.spawn((MeshRenderer::new(cube, material), place(Vec3::new(-4.0, 1.5, 0.0), Vec3::new(8.0, 3.0, 0.5))));
    for i in 0..5 {
        world
            .spawn((MeshRenderer::new(sphere, material), place(Vec3::new(-6.5 + i as f32 * 1.5, 1.0, 4.0), Vec3::ONE)));
    }
    world.spawn((MeshRenderer::new(sphere, material), place(Vec3::new(3.0, 1.5, -4.0), Vec3::splat(3.0))));
    let edge = world.spawn((MeshRenderer::new(sphere, material), place(Vec3::new(-14.5, 2.0, 4.0), Vec3::splat(4.0))));
    world.get_mut::<MeshRenderer>(edge).unwrap().forced_lod = Some(0);
    if far_caster {
        world.spawn((MeshRenderer::new(sphere, material), place(Vec3::new(21.0, 8.0, 4.0), Vec3::splat(4.0))));
    }
    world
}

/// The scene's last frame, its meshlets culled as `meshlets` says, in a
/// debug view, and the stats of the frame `run` reports.
fn meshlet_render(meshlets: Meshlets, far_caster: bool, debug_view: u32) -> Option<(Vec<u8>, RenderStats)> {
    let mut renderer = renderer_culling(meshlets, ViewOptions { debug_view, ..ViewOptions::default() })?;
    let world = meshlet_scene(&mut renderer, far_caster);
    let stats = run(&mut renderer, &world, &mut 0.0, 6);
    Some((renderer.read_pixels().unwrap().2, stats))
}

/// How many pixels of two images differ by more than a step in any channel.
fn differing_pixels(a: &[u8], b: &[u8]) -> usize {
    a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 1)).count()
}

#[test]
fn meshlet_culling_draws_the_same_image() {
    let Some((whole, whole_stats)) = meshlet_render(Meshlets::Off, true, 0) else { return };
    assert_eq!(whole_stats.meshlets, 0, "without meshlet culling, nothing is counted: {whole_stats:?}");
    let mut culled_stats = Vec::new();
    for meshlets in CULLED {
        let Some((culled, stats)) = meshlet_render(meshlets, true, 0) else { continue };
        assert_eq!(differing_pixels(&culled, &whole), 0, "{meshlets:?}: {stats:?}");
        assert!(stats.meshlets_drawn > 0 && stats.meshlets_drawn < stats.meshlets, "some go: {stats:?}");
        assert_eq!(
            stats.meshlets,
            stats.meshlets_frustum_culled
                + stats.meshlets_cone_culled
                + stats.meshlets_occlusion_culled
                + stats.meshlets_drawn,
            "every meshlet tested is drawn or culled for one reason"
        );
        assert!(stats.meshlets_frustum_culled > 0, "part of a sphere lies out of view: {stats:?}");
        assert_eq!(stats.drawn_early + stats.drawn_late, whole_stats.drawn_early + whole_stats.drawn_late);
        culled_stats.push(stats);
    }
    if let [compute, mesh] = culled_stats[..] {
        let counts = |s: RenderStats| {
            [s.meshlets, s.meshlets_frustum_culled, s.meshlets_cone_culled, s.meshlets_drawn, s.shadow_meshlets]
        };
        assert_eq!(counts(compute), counts(mesh), "both paths cull the same meshlets");
    }
}

#[test]
fn both_paths_colour_the_same_meshlets() {
    let meshlets_view = voxear_render::DEBUG_VIEW_MESHLETS;
    let (Some((compute, _)), Some((mesh, _))) = (
        meshlet_render(Meshlets::Compute, false, meshlets_view),
        meshlet_render(Meshlets::MeshShaders, false, meshlets_view),
    ) else {
        return;
    };
    assert_eq!(differing_pixels(&compute, &mesh), 0);
}

/// One sphere in full detail, alone, scaled by `scale`, its meshlets culled
/// as `meshlets` says, in a debug view: its last frame and the stats `run`
/// reports.
fn lone_sphere(meshlets: Meshlets, scale: Vec3, debug_view: u32) -> Option<(Vec<u8>, RenderStats)> {
    let mut renderer = renderer_culling(meshlets, ViewOptions { debug_view, ..ViewOptions::default() })?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 0.0, -6.0))));
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    let ball = world.spawn((MeshRenderer::new(sphere, material), Transform::new(Vec3::ZERO, Quat::IDENTITY, scale)));
    world.get_mut::<MeshRenderer>(ball).unwrap().forced_lod = Some(0);
    let stats = run(&mut renderer, &world, &mut 0.0, 4);
    Some((renderer.read_pixels().unwrap().2, stats))
}

#[test]
fn meshlets_facing_away_are_culled() {
    let mirror = Vec3::new(-1.0, 1.0, 1.0);
    let Some((whole, _)) = lone_sphere(Meshlets::Off, Vec3::ONE, 0) else { return };
    let (whole_mirrored, _) = lone_sphere(Meshlets::Off, mirror, 0).unwrap();
    for meshlets in CULLED {
        let Some((culled, stats)) = lone_sphere(meshlets, Vec3::ONE, 0) else { continue };
        // Its meshlets' normals spread too wide for those around its outline to be judged, but the ones at its
        // back face away whole.
        assert_eq!(stats.meshlets_frustum_culled, 0, "{stats:?}");
        assert!(stats.meshlets_cone_culled * 8 > stats.meshlets, "its back faces away: {stats:?}");
        assert!(stats.meshlets_drawn * 2 >= stats.meshlets, "and the half facing the camera is drawn: {stats:?}");
        assert_eq!(differing_pixels(&culled, &whole), 0, "{meshlets:?}");

        // Mirrored, its triangles' winding turns round on screen, so the rasterizer keeps the inside of its far
        // half, and the cones turn round with it.
        let (culled, mirrored) = lone_sphere(meshlets, mirror, 0).unwrap();
        assert!(mirrored.meshlets_cone_culled > 0, "{mirrored:?}");
        assert_eq!(differing_pixels(&culled, &whole_mirrored), 0, "{meshlets:?}");

        // The wireframe view shows the back faces, so nothing faces away there.
        let (_, wireframe) = lone_sphere(meshlets, Vec3::ONE, voxear_render::DEBUG_VIEW_WIREFRAME).unwrap();
        assert_eq!(wireframe.meshlets_cone_culled, 0, "{wireframe:?}");
    }
}

/// A card two units wide in front of the camera, lit by a sun shining the
/// way the camera looks, drawn with a two-sided material or not, its front
/// towards the camera or its back, and scaled by `scale`, its meshlets
/// culled as `meshlets` says: the colour in the middle of the view.
fn card(meshlets: Meshlets, front: bool, two_sided: bool, scale: Vec3) -> Option<[u8; 4]> {
    let mut renderer = renderer_culling(meshlets, ViewOptions::default())?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 0.0, -3.0))));
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::default()));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let desc = MaterialDesc { base_color: [0.9, 0.35, 0.1, 1.0], two_sided, ..MaterialDesc::default() };
    let material = renderer.add_material(&desc).unwrap();
    // The plane faces +Y: a quarter turn about X faces it towards the camera, or away.
    let turn = Quat::from_rotation_x(if front { -std::f32::consts::FRAC_PI_2 } else { std::f32::consts::FRAC_PI_2 });
    world.spawn((MeshRenderer::new(plane, material), Transform::new(Vec3::ZERO, turn, scale * 2.0)));
    run(&mut renderer, &world, &mut 0.0, 4);
    let (width, height, pixels) = renderer.read_pixels().unwrap();
    let at = ((height / 2 * width + width / 2) * 4) as usize;
    Some(pixels[at..at + 4].try_into().unwrap())
}

/// The most two colours differ by in any channel.
fn colour_difference(a: [u8; 4], b: [u8; 4]) -> u8 {
    a.iter().zip(&b).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0)
}

/// What lights a sheet's shadow test: the sun, high and from the left, with
/// its shadows drawn one way, or a point lamp up and to the left, with its own.
#[derive(Clone, Copy, Debug)]
enum SheetLight {
    Sun(voxear_render::SunShadows),
    Lamp(voxear_render::LampShadows),
}

/// The floor seen from above under `light`, with a sheet a metre square a
/// metre over its middle, facing up or turned to face down, in a material
/// two-sided or not.
fn sheet_shadow_render(light: SheetLight, face_down: bool, two_sided: bool, meshlets: Meshlets) -> Option<Vec<u8>> {
    use voxear_render::{AntiAliasing, AntiAliasingMode, PostProcess, Sky};
    let options = match light {
        SheetLight::Sun(sun_shadows) => ViewOptions { sun_shadows: Some(sun_shadows), ..ViewOptions::default() },
        SheetLight::Lamp(lamp_shadows) => ViewOptions { lamp_shadows: Some(lamp_shadows), ..ViewOptions::default() },
    };
    let mut renderer = renderer_culling(meshlets, options)?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::new(LAMP_CAMERA, lamp_camera_rotation(), Vec3::ONE)));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let floor = renderer.add_material(&MaterialDesc::default()).unwrap();
    let sheet = renderer.add_material(&MaterialDesc { two_sided, ..MaterialDesc::default() }).unwrap();
    world.spawn((MeshRenderer::new(plane, floor), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(40.0))));
    let turn = if face_down { Quat::from_rotation_x(std::f32::consts::PI) } else { Quat::IDENTITY };
    world.spawn((MeshRenderer::new(plane, sheet), Transform::new(Vec3::new(0.0, 1.0, 0.0), turn, Vec3::ONE)));
    let frames = match light {
        SheetLight::Sun(_) => {
            let towards_sun = Vec3::new(-20f32.to_radians().sin(), 20f32.to_radians().cos(), 0.0);
            let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
            world.spawn((Light::directional(Vec3::ONE, 2.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
            world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
            12
        }
        SheetLight::Lamp(_) => {
            world.spawn((Light::point(Vec3::ONE, 40.0, 20.0), Transform::from_position(SHEET_LAMP)));
            world.insert_resource(Sky { ambient: 0.0, ..Sky::default() });
            // Long enough for the floor and the sheet to stand still and go into the pages.
            30
        }
    };
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    let mut post = PostProcess { anti_aliasing, ..PostProcess::neutral() };
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    world.insert_resource(post);
    run(&mut renderer, &world, &mut 0.0, frames);
    Some(renderer.read_pixels().unwrap().2)
}

/// The lamp over the sheet, two metres to its left and three up from it.
const SHEET_LAMP: Vec3 = Vec3::new(-2.0, 4.0, 0.0);

#[test]
fn shadows_cull_a_single_sided_sheets_back_but_a_two_sided_one_casts_from_both() {
    use voxear_render::{LampShadows, SunShadows};
    let lights = [
        SheetLight::Sun(SunShadows::Virtual),
        SheetLight::Sun(SunShadows::Cascades),
        SheetLight::Lamp(LampShadows::Virtual),
        SheetLight::Lamp(LampShadows::Atlas),
    ];
    for light in lights {
        // Under the sheet's shadow, off to the right of where the sheet itself shows from above, and in the open:
        // for the lamp, as far from it and as steeply lit, on its other side.
        let (shade, open) = match light {
            SheetLight::Sun(_) => (Vec3::new(0.7, 0.0, 0.0), Vec3::new(-3.0, 0.0, 0.0)),
            SheetLight::Lamp(_) => (Vec3::new(1.0, 0.0, 0.0), Vec3::new(2.0 * SHEET_LAMP.x - 1.0, 0.0, 0.0)),
        };
        for meshlets in [Meshlets::Off, Meshlets::Compute, Meshlets::MeshShaders] {
            let (Some(up), Some(down), Some(both)) = (
                sheet_shadow_render(light, false, false, meshlets),
                sheet_shadow_render(light, true, false, meshlets),
                sheet_shadow_render(light, true, true, meshlets),
            ) else {
                continue;
            };
            keep_image(&format!("sheet facing the light {light:?} {meshlets:?}.png"), &up);
            keep_image(&format!("sheet turned away {light:?} {meshlets:?}.png"), &down);
            keep_image(&format!("two-sided sheet turned away {light:?} {meshlets:?}.png"), &both);
            let lit = floor_brightness(&up, open);
            let shaded = floor_brightness(&up, shade);
            assert!(shaded * 2 < lit, "{light:?} {meshlets:?}: facing the light, it casts: {shaded} against {lit}");
            let through = floor_brightness(&down, shade);
            // Within a twentieth of the open floor, which may lie farther off and fall off a little; a shadow is
            // under half.
            let passes = through * 20 >= lit * 19;
            assert!(passes, "{light:?} {meshlets:?}: one-sided and turned away, it passes: {through} against {lit}");
            let behind = floor_brightness(&both, shade);
            assert!(behind * 2 < lit, "{light:?} {meshlets:?}: two-sided, it casts from behind: {behind}, {lit}");
        }
    }
}

#[test]
fn a_two_sided_material_draws_a_cards_back_lit_as_its_front() {
    let mirror = Vec3::new(-1.0, 1.0, 1.0);
    for meshlets in [Meshlets::Off, Meshlets::Compute, Meshlets::MeshShaders] {
        let Some(front) = card(meshlets, true, false, Vec3::ONE) else { continue };
        let back = card(meshlets, false, false, Vec3::ONE).unwrap();
        assert!(
            colour_difference(back, front) > 30,
            "{meshlets:?}: one-sided, its back is not drawn: {back:?} {front:?}"
        );
        // Its back faces the sun as the front did, its normal turned round with it, so it is lit alike.
        for (seen, scale) in [("front", Vec3::ONE), ("back", Vec3::ONE), ("back", mirror)] {
            let drawn = card(meshlets, seen == "front", true, scale).unwrap();
            assert!(
                colour_difference(drawn, front) <= 6,
                "{meshlets:?}: two-sided, its {seen} at {scale} is lit as the front: {drawn:?} {front:?}"
            );
        }
    }
}

/// A flat grid of `n` by `n` quads a unit wide, in the XY plane and facing
/// -Z, towards a camera behind it.
fn grid(n: u32) -> voxear_render::MeshData {
    let mut mesh = voxear_render::MeshData::default();
    for y in 0..=n {
        for x in 0..=n {
            mesh.vertices.push(voxear_render::Vertex {
                position: [x as f32 / n as f32 - 0.5, y as f32 / n as f32 - 0.5, 0.0],
                normal: [0.0, 0.0, -1.0],
                uv: [x as f32 / n as f32, y as f32 / n as f32],
                tangent: [1.0, 0.0, 0.0, 1.0],
                ..voxear_render::Vertex::default()
            });
        }
    }
    let at = |x: u32, y: u32| y * (n + 1) + x;
    for y in 0..n {
        for x in 0..n {
            mesh.indices.extend([at(x, y), at(x, y + 1), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1), at(x + 1, y)]);
        }
    }
    mesh
}

#[test]
fn a_draw_whose_meshlets_all_survive_draws_every_one() {
    let render = |meshlets: Meshlets| {
        let mut renderer = renderer_culling(meshlets, ViewOptions::default())?;
        let mut world = World::new();
        world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 0.0, -0.9))));
        let mesh = renderer.add_mesh(&grid(128)).unwrap();
        let material = renderer.add_material(&MaterialDesc::default()).unwrap();
        let wall = world.spawn((MeshRenderer::new(mesh, material), Transform::IDENTITY));
        world.get_mut::<MeshRenderer>(wall).unwrap().forced_lod = Some(0);
        let stats = run(&mut renderer, &world, &mut 0.0, 3);
        Some((renderer.read_pixels().unwrap().2, stats))
    };
    let Some((whole, _)) = render(Meshlets::Off) else { return };
    for meshlets in CULLED {
        let Some((culled, stats)) = render(meshlets) else { continue };
        // Far more meshlets than one round of the meshlet pass, every one of them in view and facing it.
        assert!(stats.meshlets > 200, "{stats:?}");
        assert_eq!(stats.meshlets_drawn, stats.meshlets, "{stats:?}");
        assert_eq!(differing_pixels(&culled, &whole), 0, "{meshlets:?}");
    }
}

#[test]
fn meshlets_newly_in_view_behind_the_wall_are_culled() {
    for meshlets in CULLED {
        let Some(mut renderer) = renderer_culling(meshlets, ViewOptions::default()) else { continue };
        let mut world = meshlet_scene(&mut renderer, false);
        let mut time = 0.0;
        run(&mut renderer, &world, &mut time, 4);
        // A tall pillar and a ball appear half behind the wall: new this frame, they are drawn late, after the
        // depth pyramid, which hides the meshlets of their lower halves. The ball in full detail, as a coarser LOD's
        // few meshlets are each too large to lie wholly behind the wall.
        let cube = renderer.primitive(Primitive::Cube).unwrap();
        let material = renderer.add_material(&MaterialDesc::default()).unwrap();
        let pillar = Transform::new(Vec3::new(-2.0, 3.0, 3.0), Quat::IDENTITY, Vec3::new(0.5, 6.0, 0.5));
        world.spawn((MeshRenderer::new(cube, material), pillar));
        let sphere = renderer.primitive(Primitive::Sphere).unwrap();
        let ball = Transform::new(Vec3::new(-2.0, 2.5, 3.0), Quat::IDENTITY, Vec3::splat(2.5));
        let ball = world.spawn((MeshRenderer::new(sphere, material), ball));
        world.get_mut::<MeshRenderer>(ball).unwrap().forced_lod = Some(0);
        let appeared = run(&mut renderer, &world, &mut time, 1);
        assert!(appeared.drawn_late > 0, "{meshlets:?}: {appeared:?}");
        assert!(appeared.meshlets_occlusion_culled > 0, "{meshlets:?}: {appeared:?}");
    }
}

#[test]
fn shadows_with_meshlet_culling_match_and_reach_from_out_of_view() {
    let Some((whole, _)) = meshlet_render(Meshlets::Off, false, 0) else { return };
    for meshlets in CULLED {
        let (Some((with_caster, stats)), Some((without, _))) =
            (meshlet_render(meshlets, true, 0), meshlet_render(meshlets, false, 0))
        else {
            continue;
        };
        assert!(stats.shadow_meshlets > 0, "{stats:?}");
        assert!(differing_pixels(&with_caster, &without) > 100, "the caster out of view still shadows the floor in it");
        assert_eq!(differing_pixels(&without, &whole), 0, "{meshlets:?}");
    }
}

#[test]
fn the_meshlets_view_colours_each_meshlet() {
    for meshlets in CULLED {
        let options = ViewOptions { debug_view: voxear_render::DEBUG_VIEW_MESHLETS, ..Default::default() };
        let Some(mut renderer) = renderer_culling(meshlets, options) else { continue };
        let mut world = World::new();
        world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 0.0, -2.5))));
        let sphere = renderer.primitive(Primitive::Sphere).unwrap();
        let material = renderer.add_material(&MaterialDesc::default()).unwrap();
        let ball = world.spawn((MeshRenderer::new(sphere, material), Transform::from_position(Vec3::ZERO)));
        world.get_mut::<MeshRenderer>(ball).unwrap().forced_lod = Some(0);
        run(&mut renderer, &world, &mut 0.0, 3);
        let (width, height, pixels) = renderer.read_pixels().unwrap();
        let mut colours = std::collections::HashSet::new();
        for y in (height / 4..height * 3 / 4).step_by(8) {
            for x in (width / 2 - height / 4..width / 2 + height / 4).step_by(8) {
                let i = ((y * width + x) * 4) as usize;
                colours.insert([pixels[i], pixels[i + 1], pixels[i + 2]].map(|c| c / 16));
            }
        }
        assert!(colours.len() > 8, "{meshlets:?}: only {} colours across the sphere", colours.len());
    }
}

/// A camera-facing quad, two-sided so winding never hides it, with a base
/// colour texture and a flat normal map, embedded as PNGs.
fn textured_quad() -> Vec<u8> {
    let mut buffer = Vec::new();
    let positions = [[-1f32, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0]];
    for p in positions {
        p.iter().for_each(|v| buffer.extend_from_slice(&v.to_le_bytes()));
    }
    for _ in 0..4 {
        [0f32, 0.0, -1.0].iter().for_each(|v| buffer.extend_from_slice(&v.to_le_bytes()));
    }
    for uv in [[0f32, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]] {
        uv.iter().for_each(|v| buffer.extend_from_slice(&v.to_le_bytes()));
    }
    for index in [0u16, 1, 2, 0, 2, 3, 0, 2, 1, 0, 3, 2] {
        buffer.extend_from_slice(&index.to_le_bytes());
    }
    let png = |pixel: [u8; 4]| {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, 4, 4);
            encoder.set_color(png::ColorType::Rgba);
            let pixels: Vec<u8> = (0..16).flat_map(|_| pixel).collect();
            encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
        }
        bytes
    };
    let data = |bytes: &[u8], mime: &str| format!("data:{mime};base64,{}", base64::encode(bytes));
    format!(
        r#"{{
          "asset": {{ "version": "2.0" }},
          "buffers": [{{ "uri": "{buffer}", "byteLength": {length} }}],
          "bufferViews": [
            {{ "buffer": 0, "byteOffset": 0, "byteLength": 48 }},
            {{ "buffer": 0, "byteOffset": 48, "byteLength": 48 }},
            {{ "buffer": 0, "byteOffset": 96, "byteLength": 32 }},
            {{ "buffer": 0, "byteOffset": 128, "byteLength": 24 }}
          ],
          "accessors": [
            {{ "bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [-1, -1, 0], "max": [1, 1, 0] }},
            {{ "bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC3" }},
            {{ "bufferView": 2, "componentType": 5126, "count": 4, "type": "VEC2" }},
            {{ "bufferView": 3, "componentType": 5123, "count": 12, "type": "SCALAR" }}
          ],
          "images": [{{ "uri": "{colour}" }}, {{ "uri": "{normal}" }}],
          "textures": [{{ "source": 0 }}, {{ "source": 1 }}],
          "materials": [{{
            "pbrMetallicRoughness": {{ "baseColorTexture": {{ "index": 0 }}, "metallicFactor": 0, "roughnessFactor": 1 }},
            "normalTexture": {{ "index": 1 }}
          }}],
          "meshes": [{{ "primitives": [{{ "attributes": {{ "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 }}, "indices": 3, "material": 0 }}] }}],
          "nodes": [{{ "mesh": 0 }}],
          "scenes": [{{ "nodes": [0] }}]
        }}"#,
        buffer = data(&buffer, "application/octet-stream"),
        length = buffer.len(),
        colour = data(&png([220, 120, 40, 255]), "image/png"),
        normal = data(&png([128, 128, 255, 255]), "image/png"),
    )
    .into_bytes()
}

/// Renders the quad with its textures as given, or cooked (BC7 and BC5 with
/// mips, written out and read back), and returns the pixel at the centre and
/// at a corner.
fn render_quad(cooked: bool) -> Option<([u8; 4], [u8; 4])> {
    let mut renderer = renderer()?;
    let gltf = textured_quad();
    let mut model = voxear_render::prepare_model("Quad.gltf", &mut |_| Ok(gltf.clone())).unwrap();
    let imported = if cooked {
        model.compress_textures();
        let bytes = model.cook().unwrap().to_bytes();
        renderer.upload_cooked(&CookedModel::from_bytes("Quad.gltf", &bytes).unwrap()).unwrap()
    } else {
        renderer.upload_model(&model).unwrap()
    };
    Some(centre_and_corner(&mut renderer, &imported))
}

fn centre_and_corner(renderer: &mut Renderer, imported: &voxear_render::ImportedModel) -> ([u8; 4], [u8; 4]) {
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 0.0, -3.0))));
    world.spawn((
        MeshRenderer::new(imported.nodes[0].mesh, imported.nodes[0].material),
        Transform::IDENTITY,
    ));
    run(renderer, &world, &mut 0.0, 8);
    let (width, height, pixels) = renderer.read_pixels().unwrap();
    let at = |x: u32, y: u32| {
        let i = ((y * width + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
    };
    (at(width / 2, height / 2), at(2, 2))
}

/// A cooked quad whose 512×512 gradient texture spans many GDeflate tiles.
fn large_cooked_quad() -> CookedModel {
    let gltf = textured_quad();
    let mut model = voxear_render::prepare_model("Quad.gltf", &mut |_| Ok(gltf.clone())).unwrap();
    model.replace_texture(
        0,
        512,
        512,
        (0..512 * 512).flat_map(|i| [(i % 512 / 2) as u8, (i / 1024) as u8, 90, 255]).collect(),
    );
    model.compress_textures();
    CookedModel::from_bytes("Quad.gltf", &model.cook().unwrap().to_bytes()).unwrap()
}

#[test]
fn the_gpu_and_the_cpu_decompress_to_the_same_image() {
    let Some(mut renderer) = renderer() else { return };
    if !renderer.decompresses_on_gpu() {
        eprintln!("skipping: this GPU cannot decompress GDeflate");
        return;
    }
    let model = large_cooked_quad();
    assert!(model.is_compressed());
    let on_gpu = renderer.upload_cooked(&model).unwrap();
    assert!(renderer.asset_usage().decompressed_on_gpu > 512 * 512, "the GPU did the decompressing");
    let gpu = centre_and_corner(&mut renderer, &on_gpu);

    let Some(mut cpu_renderer) = renderer_without_gpu_decompression() else { return };
    let on_cpu = cpu_renderer.upload_cooked(&model).unwrap();
    assert_eq!(cpu_renderer.asset_usage().decompressed_on_gpu, 0);
    assert_eq!(centre_and_corner(&mut cpu_renderer, &on_cpu), gpu);
    assert_ne!(gpu.0, gpu.1, "the quad covers the centre");
}

fn renderer_without_gpu_decompression() -> Option<Renderer> {
    let mut renderer = renderer()?;
    renderer.set_gpu_decompression(false);
    Some(renderer)
}

#[test]
fn cooked_textures_look_like_their_source() {
    let (Some(source), Some(cooked)) = (render_quad(false), render_quad(true)) else { return };
    assert_ne!(source.0, source.1, "the quad covers the centre");
    let difference = (0..3).map(|c| source.0[c].abs_diff(cooked.0[c])).max().unwrap();
    assert!(difference <= 4, "BC7 and BC5 stay within a few levels: {:?} vs {:?}", source.0, cooked.0);
}

#[test]
fn a_model_uploaded_with_the_next_frame_draws_as_one_uploaded_at_once() {
    let Some(at_once) = render_quad(true) else { return };
    let Some(mut renderer) = renderer() else { return };
    let gltf = textured_quad();
    let mut model = voxear_render::prepare_model("Quad.gltf", &mut |_| Ok(gltf.clone())).unwrap();
    let source = renderer.upload_with_frame(|renderer| renderer.upload_model(&model)).unwrap();
    assert_eq!(centre_and_corner(&mut renderer, &source), render_quad(false).unwrap(), "as its source");
    model.compress_textures();
    let cooked = CookedModel::from_bytes("Quad.gltf", &model.cook().unwrap().to_bytes()).unwrap();
    let cooked = renderer.upload_with_frame(|renderer| renderer.upload_cooked(&cooked)).unwrap();
    assert_eq!(centre_and_corner(&mut renderer, &cooked), at_once, "cooked");
}

#[test]
fn the_ui_draws_over_the_frame() {
    use voxear_ui::{Color, Style, TextStyle, Ui};

    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::IDENTITY));
    let mut ui = Ui::new();
    let root = ui.root();
    let style = Style::column().at(20.0, 20.0).width(200.0).padding(16.0).radius(12.0);
    let panel = ui.panel(root, style.background(Color::hex(0xff0000)).border(2.0, Color::hex(0x00ff00)));
    ui.label(panel, "Voxear", TextStyle::default().size(24.0));
    let (width, height) = (640, 360);
    renderer.set_ui(&ui.frame(width, height, 1.0)).unwrap();
    run(&mut renderer, &world, &mut 0.0, 1);

    let (_, _, pixels) = renderer.read_pixels().unwrap();
    let at = |x: u32, y: u32| {
        let i = ((y * width + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    let [x, y, w, h] = ui.rect(panel).map(|v| v as u32);
    assert_eq!(at(x + w - 20, y + h / 2), [255, 0, 0], "the panel is filled");
    assert_eq!(at(x, y + h / 2), [0, 255, 0], "its left edge is the border");
    assert_eq!(at(x + w - 1, y + h / 2), [0, 255, 0], "and its right");
    let corner = at(x, y);
    assert!(corner[0] < 200 && corner[1] < 200, "the corner is rounded off, got {corner:?}");
    let text = (x + 16..x + 100).flat_map(|tx| (y + 16..y + h - 16).map(move |ty| (tx, ty)));
    let brightest = text.map(|(tx, ty)| at(tx, ty).into_iter().min().unwrap()).max().unwrap();
    assert!(brightest > 230, "white text is drawn, brightest {brightest}");

    renderer.set_ui(&voxear_ui::UiFrame::default()).unwrap();
    run(&mut renderer, &world, &mut 0.0, 1);
    let (_, _, pixels) = renderer.read_pixels().unwrap();
    let i = (((y + h / 2) * width + x + w - 20) * 4) as usize;
    assert_ne!(pixels[i..i + 3], [255, 0, 0], "an empty frame clears the UI");
}

/// The game's UI is laid out for its own area and drawn moved there, under
/// the window's UI, each with its own glyph atlas.
#[test]
fn the_games_ui_draws_in_its_area_under_the_windows() {
    use voxear_ui::{Color, Style, Ui};

    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::IDENTITY));
    let (width, height) = (640, 360);
    let mut game = Ui::new();
    let root = game.root();
    game.panel(root, Style::default().at(10.0, 10.0).width(60.0).height(60.0).background(Color::hex(0xff0000)));
    renderer.set_game_ui(&game.frame(300, 200, 1.0), [200, 100]).unwrap();
    let mut window = Ui::new();
    let root = window.root();
    window.panel(root, Style::default().at(240.0, 100.0).width(20.0).height(200.0).background(Color::hex(0x0000ff)));
    renderer.set_ui(&window.frame(width, height, 1.0)).unwrap();
    run(&mut renderer, &world, &mut 0.0, 1);

    let (_, _, pixels) = renderer.read_pixels().unwrap();
    let at = |x: u32, y: u32| {
        let i = ((y * width + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    assert_eq!(at(225, 135), [255, 0, 0], "the game's panel, moved to its area at 200, 100");
    assert_ne!(at(35, 35), [255, 0, 0], "not where it would be in the window's own space");
    assert_eq!(at(250, 135), [0, 0, 255], "the window's UI over it");

    renderer.set_game_ui(&voxear_ui::UiFrame::default(), [0, 0]).unwrap();
    run(&mut renderer, &world, &mut 0.0, 1);
    let (_, _, pixels) = renderer.read_pixels().unwrap();
    let i = ((135 * width + 225) * 4) as usize;
    assert_ne!(pixels[i..i + 3], [255, 0, 0], "an empty frame takes the game's UI away");
}

/// A second output, as the window of a panel floated on the desktop, draws
/// the views put there and a UI of its own, and is cleared for its UI when
/// no view draws into it.
#[test]
fn a_second_output_draws_its_own_views_and_ui() {
    use voxear_render::OutputId;
    use voxear_ui::{Color, Style, Ui};

    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    let camera = world.spawn((Camera::default(), Transform::IDENTITY));
    let magenta = [255, 0, 255];
    renderer.set_clear_color([1.0, 0.0, 1.0, 1.0]);
    renderer.set_view_rect(Some([0, 0, 100, 100]));
    let (width, height) = (320, 200);
    let second = renderer.add_offscreen_output(width, height).unwrap();
    assert_eq!(renderer.outputs(), [OutputId::MAIN, second]);
    let mut ui = Ui::new();
    let root = ui.root();
    ui.panel(root, Style::default().at(20.0, 20.0).width(60.0).height(60.0).background(Color::hex(0xff0000)));
    renderer.set_output_ui(second, &ui.frame(width, height, 1.0)).unwrap();
    let options = ViewOptions { camera: Some(camera), ..ViewOptions::default() };
    renderer.set_more_views_in(&[(second, [100, 0, 200, 200], options)]).unwrap();
    run(&mut renderer, &world, &mut 0.0, 1);

    let (w, h, pixels) = renderer.read_output_pixels(second).unwrap();
    assert_eq!((w, h), (width, height));
    let at = |pixels: &[u8], width: u32, x: u32, y: u32| {
        let i = ((y * width + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    assert_eq!(at(&pixels, width, 50, 50), [255, 0, 0], "its own UI");
    assert_eq!(at(&pixels, width, 10, 150), magenta, "cleared around its view");
    assert_ne!(at(&pixels, width, 200, 100), magenta, "its view is drawn");
    let (main_width, _, main) = renderer.read_pixels().unwrap();
    assert_ne!(at(&main, main_width, 50, 50), [255, 0, 0], "the first output has none of its UI");
    assert_eq!(at(&main, main_width, 200, 100), magenta, "nor its view");

    renderer.set_more_views_in(&[]).unwrap();
    run(&mut renderer, &world, &mut 0.0, 1);
    let (_, _, pixels) = renderer.read_output_pixels(second).unwrap();
    assert_eq!(at(&pixels, width, 200, 100), magenta, "with no view it is cleared for its UI");
    assert_eq!(at(&pixels, width, 50, 50), [255, 0, 0]);

    renderer.remove_output(second);
    run(&mut renderer, &world, &mut 0.0, 1);
    assert!(renderer.read_output_pixels(second).is_err(), "gone");
    assert_eq!(renderer.outputs(), [OutputId::MAIN]);
}

/// Captures read an area of the output back, before the UI draws or after,
/// in the order asked for.
#[test]
fn captures_read_an_area_back_before_or_after_the_ui() {
    use voxear_render::Capture;
    use voxear_ui::{Color, Style, Ui};

    let Some(mut renderer) = renderer() else { return };
    let world = wall_scene(&mut renderer);
    let mut ui = Ui::new();
    let root = ui.root();
    ui.panel(root, Style::default().at(0.0, 0.0).width(100.0).height(100.0).background(Color::hex(0xff0000)));
    renderer.set_ui(&ui.frame(640, 360, 1.0)).unwrap();
    let mut time = 0.0;
    run(&mut renderer, &world, &mut time, 1);
    assert!(renderer.take_capture().is_none(), "none asked for");

    renderer.request_capture(Capture { area: Some([10, 10, 40, 30]), before_ui: true });
    renderer.request_capture(Capture { area: Some([10, 10, 40, 30]), before_ui: false });
    renderer.request_capture(Capture { area: Some([600, 340, 100, 100]), before_ui: false });
    run(&mut renderer, &world, &mut time, 3);
    let under = renderer.take_capture().expect("the view before the UI");
    let over = renderer.take_capture().expect("the window after it");
    let edge = renderer.take_capture().expect("an area off the edge");
    assert!(renderer.take_capture().is_none());

    assert_eq!((under.width, under.height, under.rgba.len()), (40, 30, 40 * 30 * 4));
    let first = |image: &voxear_render::CapturedImage| [image.rgba[0], image.rgba[1], image.rgba[2], image.rgba[3]];
    assert_ne!(first(&under)[..3], [255, 0, 0], "under the panel, the scene");
    assert_eq!(first(&over), [255, 0, 0, 255], "over it, the panel, opaque");
    assert_eq!((edge.width, edge.height), (40, 20), "kept inside the output");
}

/// The frame debugger lists the frame's passes and their images, and shows
/// the one looked at as it stood after its pass, in the channels asked for.
#[test]
fn the_frame_debugger_shows_an_image_after_its_pass() {
    use voxear_render::{Channels, FrameLook};
    use voxear_ui::{Color, Style, Ui};

    let Some(mut renderer) = renderer() else { return };
    let world = wall_scene(&mut renderer);
    let mut ui = Ui::new();
    let root = ui.root();
    ui.panel(root, Style::default().at(0.0, 0.0).width(100.0).height(100.0).background(Color::hex(0xff0000)));
    let shown = ui.image(root);
    ui.set_inline_style(shown, "position: absolute; left: 320px; top: 0px; width: 320px; height: 180px");
    renderer.set_ui(&ui.frame(640, 360, 1.0)).unwrap();
    renderer.set_frame_debugger(true, None);
    let mut time = 0.0;
    run(&mut renderer, &world, &mut time, 1);

    let passes = renderer.frame_passes();
    let names: Vec<&str> = passes.iter().map(|p| p.name.as_str()).collect();
    assert!(names.contains(&"Opaque (early)") && names.contains(&"Composite"), "{names:?}");
    let opaque = passes.iter().find(|p| p.name == "Opaque (early)").unwrap();
    let depth = opaque.images.iter().find(|i| i.name == "depth").expect("the opaque pass draws depth");
    assert!(depth.writes && depth.depth && depth.channels == 1 && depth.viewable);
    assert_eq!(depth.size, [640, 360]);
    let ui_pass = passes.iter().position(|p| p.name == "UI").unwrap();
    let output = passes[ui_pass].images.iter().position(|i| i.name == "output").unwrap();
    assert_eq!(passes[ui_pass].images[output].used, "Drawn into");
    assert!(renderer.frame_debugger_view().is_none(), "nothing looked at yet");

    let look = FrameLook { pass: ui_pass, image: output, ..FrameLook::default() };
    renderer.set_frame_debugger(true, Some(look));
    run(&mut renderer, &world, &mut time, 1);
    let (image, size) = renderer.frame_debugger_view().expect("a view of what is looked at");
    assert_eq!(size, [640, 360]);
    ui.set_image(shown, Some(image));
    renderer.set_ui(&ui.frame(640, 360, 1.0)).unwrap();
    run(&mut renderer, &world, &mut time, 1);
    let at = |pixels: &[u8], x: u32, y: u32| {
        let i = ((y * 640 + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    let (_, _, pixels) = renderer.read_pixels().unwrap();
    assert_eq!(at(&pixels, 50, 50), [255, 0, 0], "the red panel itself");
    let red = at(&pixels, 345, 25);
    assert!(red[0] > 240 && red[1] < 16 && red[2] < 16, "the view of the window after the UI, at half size: {red:?}");

    renderer.set_frame_debugger(true, Some(FrameLook { channels: Channels::Green, ..look }));
    run(&mut renderer, &world, &mut time, 1);
    let (_, _, pixels) = renderer.read_pixels().unwrap();
    assert!(at(&pixels, 345, 25).iter().all(|&c| c < 16), "red has no green, so the green channel is black");

    // Depth, looked at with more exposure, shows the wall in grey.
    let pass = renderer.frame_passes().iter().position(|p| p.name == "Opaque (early)").unwrap();
    let image = renderer.frame_passes()[pass].images.iter().position(|i| i.name == "depth").unwrap();
    let depth = FrameLook { pass, image, mip: 0, channels: Channels::Red, exposure: 8.0 };
    renderer.set_frame_debugger(true, Some(depth));
    run(&mut renderer, &world, &mut time, 1);
    let (_, _, pixels) = renderer.read_pixels().unwrap();
    let wall = at(&pixels, 400, 100);
    assert!(wall[0] > 0 && wall[0] == wall[1] && wall[1] == wall[2], "the wall's depth as grey: {wall:?}");
    assert_eq!(at(&pixels, 600, 20), [0, 0, 0], "the sky is as far as depth goes");

    renderer.set_frame_debugger(false, None);
    run(&mut renderer, &world, &mut time, 1);
    assert!(renderer.frame_passes().is_empty() && renderer.frame_debugger_view().is_none(), "off, it keeps nothing");
}

/// A panel with `backdrop-filter` shows the view under it blurred: the
/// wall's sharp edge behind it comes out soft, while beside it the edge stays
/// sharp. Set `VOXEAR_TEST_OUTPUT` to a folder to keep the image.
#[test]
fn backdrops_blur_the_view_behind_them() {
    use voxear_ui::{Color, Style, Ui};

    let Some(mut renderer) = renderer() else { return };
    let world = wall_scene(&mut renderer);
    let (width, height) = (640, 360);
    run(&mut renderer, &world, &mut 0.0, 2);
    let (_, _, plain) = renderer.read_pixels().unwrap();
    // The wall's right edge, as the largest jump between neighbours along a row.
    let edge = |pixels: &[u8], y: u32, from: u32, to: u32| {
        let at = |x: u32| {
            let i = ((y * width + x) * 4) as usize;
            pixels[i] as i32 + pixels[i + 1] as i32 + pixels[i + 2] as i32
        };
        (from..to).map(|x| (at(x + 1) - at(x)).abs()).max().unwrap()
    };
    let (row, left, right) = (150, 250, 390);
    let sharp = edge(&plain, row, left, right);
    assert!(sharp > 60, "the wall has a sharp edge to blur: {sharp}");

    let mut ui = Ui::new();
    let root = ui.root();
    let mut style = Style::column().at(left as f32, 100.0).width((right - left) as f32).height(100.0).radius(10.0);
    style.background = Some(Color::hex(0x000000).with_alpha(0));
    style.backdrop_blur = 16.0;
    ui.panel(root, style);
    renderer.set_ui(&ui.frame(width, height, 1.0)).unwrap();
    run(&mut renderer, &world, &mut 0.0, 2);
    let (_, _, frosted) = renderer.read_pixels().unwrap();
    let soft = edge(&frosted, row, left + 12, right - 12);
    assert!(soft * 3 < sharp, "behind the panel the edge is blurred: {soft} against {sharp}");
    assert!(edge(&frosted, 260, left, right) > 60, "below the panel it is still sharp");
    if let Ok(dir) = std::env::var("VOXEAR_TEST_OUTPUT") {
        let file = std::fs::File::create(std::path::Path::new(&dir).join("backdrop.png")).unwrap();
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header().unwrap().write_image_data(&frosted).unwrap();
    }
}

/// A styled list of 100,000 rows and a tree, scrolled, with a selection,
/// drawn over a frame. Set `VOXEAR_TEST_OUTPUT` to a folder to keep the image.
#[test]
fn lists_and_trees_draw_clipped_and_selected() {
    use voxear_ui::{ItemFns, NodeId, Style, TextStyle, TreeItems, Ui};

    struct Folders;
    impl TreeItems for Folders {
        fn children(&self, parent: Option<u64>) -> Vec<u64> {
            match parent {
                None => (1..=6).collect(),
                Some(folder @ 1..=6) => (1..=3).map(|i| folder * 10 + i).collect(),
                Some(_) => Vec::new(),
            }
        }
        fn make(&mut self, ui: &mut Ui, row: NodeId) {
            ui.label(row, "", TextStyle::default());
        }
        fn bind(&mut self, ui: &mut Ui, row: NodeId, item: u64) {
            let label = ui.children(row)[0];
            let name = if item < 10 { format!("Folder {item}") } else { format!("Obj {item}") };
            ui.set_text(label, &name);
        }
    }

    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::IDENTITY));
    let mut ui = Ui::new();
    let root = ui.root();
    let sheet = r#"
        .side { padding: 6px; background-color: #111216; border-radius: 10px; font-size: 12px; color: #c8c9d0; }
        .list-row { padding: 0px 8px; border-radius: 6px; }
        .list-row:hover { background-color: #1c1d22; }
        .list-row:selected { background-color: #2b2f55; color: #ffffff; }
        .tree-arrow { color: #6b6c75; }
    "#;
    ui.add_sheet(root, voxear_ui::StyleSheet::parse("Test.vss", sheet));
    let side = ui.panel(root, Style::default().at(16.0, 16.0).width(260.0).height(300.0));
    ui.add_class(side, "side");
    let list = ui.list_view(
        side,
        22.0,
        100_000,
        ItemFns {
            make: |ui: &mut Ui, row: NodeId| {
                ui.label(row, "", TextStyle::default());
            },
            bind: |ui: &mut Ui, row: NodeId, index: usize| {
                let label = ui.children(row)[0];
                ui.set_text(label, &format!("Item {index}"));
            },
        },
    );
    ui.set_style(list, Style::column().scroll().grow());
    let other = ui.panel(root, Style::default().at(300.0, 16.0).width(260.0).height(300.0));
    ui.add_class(other, "side");
    let tree = ui.tree_view(other, 22.0, Folders);
    ui.set_style(tree, Style::column().scroll().grow());
    ui.set_expanded(tree, 2, true);

    let (width, height) = (640, 360);
    ui.frame(width, height, 1.0);
    ui.set_scroll(list, [0.0, 22.0 * 49_998.0]);
    ui.set_selection(list, &[50_000]);
    ui.frame(width, height, 1.0);
    let rows: Vec<NodeId> =
        ui.children(tree).into_iter().filter(|&r| ui.has_class(r, "list-row") && ui.is_visible(r)).collect();
    let file = *rows.iter().find(|&&r| ui.rect(r)[1] > ui.rect(rows[0])[1] + 50.0).unwrap();
    let [x, y, w, h] = ui.rect(file);
    ui.pointer_move(x + w / 2.0, y + h / 2.0);
    ui.pointer_button(true);
    ui.pointer_button(false);
    renderer.set_ui(&ui.frame(width, height, 1.0)).unwrap();
    run(&mut renderer, &world, &mut 0.0, 1);
    let (_, _, pixels) = renderer.read_pixels().unwrap();
    if let Ok(dir) = std::env::var("VOXEAR_TEST_OUTPUT") {
        let file = std::fs::File::create(std::path::Path::new(&dir).join("lists.png")).unwrap();
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
    }

    let at = |x: f32, y: f32| {
        let i = ((y as u32 * width + x as u32) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    let selected = [0x2b, 0x2f, 0x55];
    let [lx, ly, lw, _] = ui.viewport(list);
    assert_eq!(at(lx + lw - 30.0, ly + 2.0 * 22.0 + 11.0), selected, "item 50,000 is third from the top, selected");
    assert_eq!(at(x + w - 20.0, y + h / 2.0), selected, "the clicked tree row is selected");
    assert_eq!(ui.selected_items(tree).len(), 1);
}

/// The input controls with the default theme: a focused text field with a
/// selection, a toggle, a slider, a foldout and a button. Set
/// `VOXEAR_TEST_OUTPUT` to keep the image.
#[test]
fn controls_draw_with_the_default_theme() {
    use voxear_ui::{Key, Modifiers, Shape, Ui};

    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::IDENTITY));
    let mut ui = Ui::new();
    let root = ui.root();
    let markup = r#"
        <vui>
            <Panel style="position: absolute; left: 16px; top: 16px; width: 280px; padding: 12px; gap: 8px;
                          background-color: #0f1011; border-radius: 12px; border: 1px solid #1f2023">
                <TextField name="name" placeholder="Name" value="Firefly spawner" />
                <Toggle name="fly" value="true">Can fly</Toggle>
                <Toggle name="static" class="checkbox" value="true">Static</Toggle>
                <Slider name="speed" min="0" max="20" value="6" step="0.5" />
                <Segmented value="1">
                    <Segment icon="select" />
                    <Segment icon="move" />
                    <Segment icon="rotate" />
                    <Segment icon="scale" />
                    <Segment text="Pivot" icon="pivot" />
                </Segmented>
                <Foldout text="Movement" open="false">
                    <Label>Speed</Label>
                </Foldout>
                <Button>Bake path</Button>
                <Button style="border: 1px dashed #2e3035; background-color: transparent; color: #8a8f98">
                    <Icon icon="plus" />
                    <Label>Add Component</Label>
                </Button>
            </Panel>
            <Panel name="overlay" style="position: absolute; left: 340px; top: 40px; width: 200px; height: 120px;
                          border-radius: 12px; background-color: rgba(15, 16, 17, 0.82);
                          border: 1px solid #2e3035; box-shadow: 0px 16px 40px rgba(0, 0, 0, 0.4)" />
            <Panel name="canvas" style="position: absolute; left: 340px; top: 200px; width: 120px; height: 120px" />
        </vui>"#;
    let document = ui.load_markup(root, "Form.vui", markup, &mut |_| Err("no files".into())).unwrap();
    let canvas = ui.find(document, "canvas").unwrap();
    let red = voxear_ui::Color::hex(0xeb5757);
    ui.set_shapes(
        canvas,
        vec![
            Shape::Line { from: [60.0, 60.0], to: [100.0, 60.0], width: 2.0, color: red },
            Shape::Circle { center: [100.0, 60.0], radius: 9.0, fill: red, border: None },
            Shape::Circle {
                center: [60.0, 60.0],
                radius: 40.0,
                fill: voxear_ui::Color::TRANSPARENT,
                border: Some((1.0, voxear_ui::Color::hex(0x2e3035))),
            },
        ],
    );
    let (width, height) = (640, 360);
    ui.frame(width, height, 1.0);
    let name = ui.find(document, "name").unwrap();
    ui.focus(name);
    ui.set_modifiers(Modifiers { shift: false, control: true });
    ui.key_down(Key::Right);
    ui.set_modifiers(Modifiers { shift: true, control: true });
    ui.key_down(Key::Right);
    ui.set_modifiers(Modifiers::default());
    renderer.set_ui(&ui.frame(width, height, 1.0)).unwrap();
    run(&mut renderer, &world, &mut 0.0, 1);
    let (_, _, pixels) = renderer.read_pixels().unwrap();
    if let Ok(dir) = std::env::var("VOXEAR_TEST_OUTPUT") {
        let file = std::fs::File::create(std::path::Path::new(&dir).join("controls.png")).unwrap();
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
    }
    let at = |x: f32, y: f32| {
        let i = ((y as u32 * width + x as u32) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    let accent = [0x79, 0x88, 0xff];
    let fly = ui.find(document, "fly").unwrap();
    let pill = ui.children(fly)[0];
    let [x, y, w, h] = ui.rect(pill);
    assert_eq!((w, h), (26.0, 14.0), "a toggle is a 26 by 14 pill");
    assert_eq!(at(x + 5.0, y + 7.0), accent, "an on switch fills with the accent");
    assert_eq!(at(x + 19.0, y + 7.0), [0xff, 0xff, 0xff], "with its knob over on the right");
    let check_box = ui.children(ui.find(document, "static").unwrap())[0];
    let [x, y, ..] = ui.rect(check_box);
    assert_eq!(at(x + 2.0, y + 7.0), accent, "a ticked checkbox fills with the accent");
    let [x, y, _, h] = ui.rect(name);
    assert_eq!(at(x, y + h / 2.0), accent, "the focused field's border is the accent");
    let [x, y, w, h] = ui.rect(ui.find(document, "overlay").unwrap());
    let (below, beside) = (at(x + w / 2.0, y + h + 10.0), at(x + w + 90.0, y + h + 10.0));
    assert!(below[0] + 8 < beside[0], "the overlay's shadow darkens what is under it: {below:?} {beside:?}");
    let [x, y, ..] = ui.rect(canvas);
    assert_eq!(at(x + 100.0, y + 60.0), [0xeb, 0x57, 0x57], "a circle drawn on a canvas");
    assert_eq!(at(x + 80.0, y + 60.0), [0xeb, 0x57, 0x57], "and the line to it");
    assert!(ui.take_warnings().is_empty());
}

/// A split view, tabs, a grid-laid inspector and an open dropdown, as the
/// editor will use them. Set `VOXEAR_TEST_OUTPUT` to keep the image.
#[test]
fn panes_draw_an_editor_like_layout() {
    use voxear_ui::Ui;

    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::IDENTITY));
    let mut ui = Ui::new();
    let root = ui.root();
    let markup = r#"
        <vui>
            <SplitView name="split" size="170" style="position: absolute; left: 12px; top: 12px; right: 12px; bottom: 12px;
                                                       font-size: 12px; color: #c8c9d0">
                <Panel style="padding: 10px; gap: 6px; background-color: #111216; border-radius: 10px; flex-grow: 1">
                    <Label style="font-weight: 600; color: #e8e8ec">Hierarchy</Label>
                    <Label>Main Camera</Label>
                    <Label>Sun</Label>
                    <Label>Lamp</Label>
                </Panel>
                <Tabs selected="2" style="padding: 10px; background-color: #111216; border-radius: 10px; flex-grow: 1">
                    <Tab text="Scene" />
                    <Tab text="Game" />
                    <Tab text="Inspector">
                        <Panel style="display: grid; grid-template-columns: 90px 1fr; gap: 8px; align-items: center">
                            <Label>Name</Label><TextField value="Lamp" />
                            <Label>Shading</Label>
                            <Dropdown name="shading" value="0"><Option>Lit</Option><Option>Unlit</Option><Option>Wireframe</Option></Dropdown>
                            <Label>Intensity</Label><Slider min="0" max="10" value="3" />
                            <Label>Shadows</Label><Toggle value="true">Cast</Toggle>
                        </Panel>
                    </Tab>
                </Tabs>
            </SplitView>
        </vui>"#;
    let document = ui.load_markup(root, "Editor.vui", markup, &mut |_| Err("no files".into())).unwrap();
    let (width, height) = (640, 360);
    ui.frame(width, height, 1.0);
    let shading = ui.find(document, "shading").unwrap();
    ui.open_dropdown(shading);
    renderer.set_ui(&ui.frame(width, height, 1.0)).unwrap();
    run(&mut renderer, &world, &mut 0.0, 1);
    let (_, _, pixels) = renderer.read_pixels().unwrap();
    if let Ok(dir) = std::env::var("VOXEAR_TEST_OUTPUT") {
        let file = std::fs::File::create(std::path::Path::new(&dir).join("panes.png")).unwrap();
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
    }
    let split = ui.find(document, "split").unwrap();
    let divider = ui.children(split)[1];
    let [x, y, _, h] = ui.rect(divider);
    let i = (((y + h / 2.0) as u32 * width + x as u32 + 1) * 4) as usize;
    assert_eq!(pixels[i..i + 3], [0x25, 0x27, 0x2b], "the divider between the panes");
    assert!(ui.take_warnings().is_empty());
}

/// A docked editor layout, caught mid-drag: the ghost of a tab and the
/// preview of where it would land. Set `VOXEAR_TEST_OUTPUT` to keep the image.
#[test]
fn docking_draws_areas_and_a_drag_preview() {
    use voxear_ui::{NodeId, Ui};

    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::IDENTITY));
    let mut ui = Ui::new();
    let root = ui.root();
    let markup = r#"
        <vui>
            <DockSpace name="dock" layout="row(150, [hierarchy, project], column(230, [scene, game], row(250, [console], [inspector])))"
                       style="position: absolute; left: 8px; top: 8px; right: 8px; bottom: 8px; font-size: 12px; color: #c8c9d0">
                <DockPanel id="hierarchy" title="Hierarchy"><Label>Main Camera</Label><Label>Sun</Label><Label>Lamp</Label></DockPanel>
                <DockPanel id="project" title="Project"><Label>Assets</Label></DockPanel>
                <DockPanel id="scene" title="Scene" />
                <DockPanel id="game" title="Game" />
                <DockPanel id="console" title="Console"><Label>Loaded game scripts</Label></DockPanel>
                <DockPanel id="inspector" title="Inspector">
                    <Panel style="display: grid; grid-template-columns: 70px 1fr; gap: 6px; align-items: center">
                        <Label>Name</Label><TextField value="Lamp" />
                        <Label>Intensity</Label><Slider min="0" max="10" value="3" />
                    </Panel>
                </DockPanel>
            </DockSpace>
        </vui>"#;
    let document = ui.load_markup(root, "Editor.vui", markup, &mut |_| Err("no files".into())).unwrap();
    let (width, height) = (640, 360);
    ui.frame(width, height, 1.0);
    let dock = ui.find(document, "dock").unwrap();
    fn find_tab(ui: &Ui, node: NodeId, title: &str) -> Option<NodeId> {
        if ui.has_class(node, "tab") && ui.text(node) == title {
            return Some(node);
        }
        ui.children(node).into_iter().find_map(|child| find_tab(ui, child, title))
    }
    let console = find_tab(&ui, dock, "Console").unwrap();
    let scene_area = ui.parent(ui.parent(find_tab(&ui, dock, "Scene").unwrap()).unwrap()).unwrap();
    let [cx, cy, cw, ch] = ui.rect(console);
    let [sx, sy, _, sh] = ui.rect(scene_area);
    ui.pointer_move(cx + cw / 2.0, cy + ch / 2.0);
    ui.pointer_button(true);
    ui.pointer_move(sx + 40.0, sy + sh / 2.0 - 10.0);
    ui.pointer_move(sx + 30.0, sy + sh / 2.0);
    renderer.set_ui(&ui.frame(width, height, 1.0)).unwrap();
    run(&mut renderer, &world, &mut 0.0, 1);
    let (_, _, pixels) = renderer.read_pixels().unwrap();
    if let Ok(dir) = std::env::var("VOXEAR_TEST_OUTPUT") {
        let file = std::fs::File::create(std::path::Path::new(&dir).join("dock.png")).unwrap();
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
    }
    let [x, y, ..] = ui.rect(scene_area);
    let i = (((y + 4.0) as u32 * width + x as u32) * 4) as usize;
    assert!(pixels[i + 2] > 0xa0, "the preview's accent edge over the scene's left half");
    assert!(ui.take_warnings().is_empty());
}

/// The 3D view drawn into part of the output, as the editor's Scene panel
/// does, and through a chosen camera rather than the first one.
#[test]
fn the_view_draws_into_a_rect_through_a_chosen_camera() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 0.0, -100.0))));
    let chosen = world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 0.0, -3.0))));
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let material =
        renderer.add_material(&MaterialDesc { base_color: [1.0, 0.1, 0.1, 1.0], ..Default::default() }).unwrap();
    world.spawn((MeshRenderer::new(cube, material), Transform::IDENTITY));
    renderer.set_view_rect(Some([320, 40, 200, 200]));
    renderer.set_view_options(ViewOptions { camera: Some(chosen), ..ViewOptions::default() });
    run(&mut renderer, &world, &mut 0.0, 3);
    let (width, _, pixels) = renderer.read_pixels().unwrap();
    let at = |x: u32, y: u32| {
        let i = ((y * width + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    assert_eq!(at(10, 10), [0, 0, 0], "outside the view is cleared");
    assert_eq!(at(600, 300), [0, 0, 0]);
    let centre = at(420, 140);
    // Lit only by the sky, so a dim red, but clearly red.
    assert!(
        centre[0] > 60 && centre[0] > 2 * centre[1],
        "the near camera sees the red cube filling the view's middle: {centre:?}"
    );
    let sky = at(325, 45);
    assert!(sky[2] > sky[0], "the view's corner shows sky: {sky:?}");
}

#[test]
fn a_preview_draws_an_object_on_its_background_for_the_ui_to_show() {
    use voxear_render::{PreviewOptions, PreviewPart};
    use voxear_ui::{ImageRef, Style, Ui};

    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::IDENTITY));
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let red =
        renderer.add_material(&MaterialDesc { base_color: [0.9, 0.05, 0.05, 1.0], ..MaterialDesc::default() }).unwrap();
    let part = PreviewPart { mesh: cube, material: red, transform: voxear_core::math::Mat4::IDENTITY };
    let options = PreviewOptions { size: 128, background: [0.0, 0.0, 1.0, 1.0], ..PreviewOptions::default() };
    let id = renderer.add_preview(vec![part], options);
    assert!(renderer.preview(id).is_none(), "drawn with the next frame");
    let mut time = 0.0;
    run(&mut renderer, &world, &mut time, 1);
    let image = renderer.preview(id).expect("drawn");
    assert_eq!(image.size, 128);

    // Shown at its own size by an image in the UI.
    let mut ui = Ui::new();
    let root = ui.root();
    let shown = ui.image(root);
    ui.set_inline_style(shown, "position: absolute; left: 20px; top: 20px; width: 128px; height: 128px");
    ui.set_image(shown, Some(ImageRef { texture: image.texture.0, uv: image.uv }));
    let _ = Style::default();
    let (width, height) = (640, 360);
    renderer.set_ui(&ui.frame(width, height, 1.0)).unwrap();
    run(&mut renderer, &world, &mut time, 1);
    let (_, _, pixels) = renderer.read_pixels().unwrap();
    let at = |x: u32, y: u32| {
        let i = ((y * width + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
    };
    if let Ok(dir) = std::env::var("VOXEAR_TEST_OUTPUT") {
        let file = std::fs::File::create(std::path::Path::new(&dir).join("preview.png")).unwrap();
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
    }
    let middle = at(20 + 64, 20 + 64);
    assert!(middle[0] > 80 && middle[0] > middle[1] * 2 && middle[0] > middle[2] * 2, "the red cube, got {middle:?}");
    let corner = at(22, 22);
    assert!(corner[2] > 200 && corner[0] < 40, "the blue background, got {corner:?}");

    // Asked again with a clear background, the cube's edges are smooth and the rest shows what is behind.
    renderer.set_preview(id, None, PreviewOptions { background: [0.0; 4], ..options });
    run(&mut renderer, &world, &mut time, 1);
    run(&mut renderer, &world, &mut time, 1);
    let (_, _, pixels) = renderer.read_pixels().unwrap();
    let i = ((22 * width + 22) * 4) as usize;
    assert!(pixels[i + 2] < 200, "no blue once the background is clear, got {:?}", &pixels[i..i + 4]);
    renderer.free_preview(id);
    assert!(renderer.preview(id).is_none());
}

#[test]
fn a_previews_pixels_read_back_and_save_as_a_png() {
    use voxear_render::{PreviewOptions, PreviewPart};

    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::IDENTITY));
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let green =
        renderer.add_material(&MaterialDesc { base_color: [0.1, 0.8, 0.2, 1.0], ..MaterialDesc::default() }).unwrap();
    let part = PreviewPart { mesh: sphere, material: green, transform: voxear_core::math::Mat4::IDENTITY };
    let id = renderer.add_preview(vec![part], PreviewOptions { size: 64, ..PreviewOptions::default() });
    renderer.read_preview(id);
    let mut time = 0.0;
    let mut pixels = None;
    for _ in 0..6 {
        run(&mut renderer, &world, &mut time, 0);
        pixels = pixels.or_else(|| renderer.preview_pixels(id));
    }
    let pixels = pixels.expect("read back within a few frames");
    assert_eq!((pixels.size, pixels.rgba.len()), (64, 64 * 64 * 4));
    let at = |x: usize, y: usize| &pixels.rgba[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4];
    let middle = at(32, 32);
    assert!(middle[3] == 255 && middle[1] > middle[0] && middle[1] > middle[2], "a green ball, got {middle:?}");
    assert_eq!(at(1, 1)[3], 0, "on a clear background");
    assert!(renderer.preview_pixels(id).is_none(), "handed over once");

    let file = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("preview-ball.png");
    pixels.save_png(&file).unwrap();
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&file).unwrap()));
    let info = decoder.read_info().unwrap().info().clone();
    assert_eq!((info.width, info.height, info.color_type), (64, 64, png::ColorType::Rgba));
}

#[test]
fn a_preview_with_a_camera_of_its_own_is_seen_from_there_as_large_as_a_view_may_be() {
    use voxear_render::{MAX_VIEW_SIZE, PreviewCamera, PreviewOptions, PreviewPart};

    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::IDENTITY));
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let red =
        renderer.add_material(&MaterialDesc { base_color: [0.9, 0.05, 0.05, 1.0], ..MaterialDesc::default() }).unwrap();
    let part = PreviewPart { mesh: cube, material: red, transform: voxear_core::math::Mat4::IDENTITY };
    // A few small previews first, so the view has to find room among them.
    let small: Vec<_> = (0..3).map(|_| renderer.add_preview(vec![part], PreviewOptions::default())).collect();
    // The cube from straight in front, four metres back, a little to one side: not where framing would put it.
    let camera = PreviewCamera { position: Vec3::new(0.6, 0.0, -4.0), target: Vec3::new(0.6, 0.0, 0.0), near: 0.05 };
    let options = PreviewOptions {
        size: 4096,
        camera: Some(camera),
        rotation: Quat::IDENTITY,
        background: [0.0, 0.0, 1.0, 1.0],
        ..PreviewOptions::default()
    };
    let view = renderer.add_preview(vec![part], options);
    renderer.read_preview(view);
    let mut time = 0.0;
    let mut pixels = None;
    for _ in 0..8 {
        run(&mut renderer, &world, &mut time, 0);
        small.iter().for_each(|&id| drop(renderer.preview(id)));
        pixels = pixels.or_else(|| renderer.preview_pixels(view));
    }
    let pixels = pixels.expect("read back within a few frames");
    assert_eq!(pixels.size, MAX_VIEW_SIZE, "a view asked larger is drawn at the most a view may be");
    assert_eq!(renderer.preview(view).unwrap().size, MAX_VIEW_SIZE);
    assert!(small.iter().all(|&id| renderer.preview(id).is_some()), "the small ones are still drawn");

    // Where its camera puts a point is where the point is drawn: just inside the cube's near upper corner is
    // the cube, just outside is the background.
    let size = pixels.size as f32;
    let drawn = |point: Vec3| {
        let clip = camera.view_projection(options.fov_degrees) * point.extend(1.0);
        let (x, y) = ((clip.x / clip.w * 0.5 + 0.5) * size, (clip.y / clip.w * 0.5 + 0.5) * size);
        let at = ((y as usize) * pixels.size as usize + x as usize) * 4;
        [pixels.rgba[at], pixels.rgba[at + 1], pixels.rgba[at + 2]]
    };
    let inside = drawn(Vec3::new(0.47, 0.47, -0.5));
    let outside = drawn(Vec3::new(0.53, 0.53, -0.5));
    assert!(inside[0] > 80 && inside[0] > inside[2] * 2, "the red cube, got {inside:?}");
    assert!(outside[2] > 200 && outside[0] < 40, "the blue background, got {outside:?}");
    // To one side of the middle, as the camera is to the other.
    let middle = drawn(Vec3::new(0.6, 0.0, -0.5));
    assert!(middle[2] > 200, "the cube is left of the image's middle, got {middle:?}");
}

#[test]
fn a_full_preview_atlas_grows_and_draws_everything_again() {
    use voxear_render::{PreviewOptions, PreviewPart};

    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::IDENTITY));
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    let part = PreviewPart { mesh: cube, material, transform: voxear_core::math::Mat4::IDENTITY };
    // The first atlas holds sixteen of these; the twentieth makes it grow.
    let ids: Vec<_> = (0..20)
        .map(|_| renderer.add_preview(vec![part], PreviewOptions { size: 256, ..PreviewOptions::default() }))
        .collect();
    let mut time = 0.0;
    for _ in 0..8 {
        run(&mut renderer, &world, &mut time, 0);
        for &id in &ids {
            renderer.preview(id);
        }
    }
    let images: Vec<_> = ids.iter().map(|&id| renderer.preview(id).expect("every preview is drawn")).collect();
    let far = images.iter().map(|image| image.uv[2].max(image.uv[3])).fold(0.0, f32::max);
    assert!(far <= 1.0 && far > 0.5, "in a bigger atlas, where 256 pixels is an eighth: {far}");
    assert!(images.iter().all(|image| image.uv[2] - image.uv[0] == 0.125), "each a 256-pixel cell of 2048");
}

/// Where the camera of [`corner_scene`] stands, looking into the corner.
const CORNER_CAMERA: Vec3 = Vec3::new(1.5, 2.2, -2.5);

fn corner_camera_rotation() -> Quat {
    let forward = (Vec3::new(-1.0, 0.6, 2.0) - CORNER_CAMERA).normalize();
    Quat::from_rotation_y(forward.x.atan2(forward.z)) * Quat::from_rotation_x(-forward.y.asin())
}

/// A floor lit only by the sky, with two walls meeting it in a corner at
/// (-2, 0, 3), and post-processing that keeps the image steady: no TAA, so
/// no jitter, and fixed exposure.
fn corner_scene(renderer: &mut Renderer, ambient_occlusion: voxear_render::AmbientOcclusion) -> World {
    use voxear_render::{AntiAliasing, AntiAliasingMode, PostProcess};
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::new(CORNER_CAMERA, corner_camera_rotation(), Vec3::ONE)));
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    let place = |position: Vec3, scale: Vec3| Transform::new(position, Quat::IDENTITY, scale);
    world.spawn((MeshRenderer::new(plane, material), place(Vec3::ZERO, Vec3::splat(30.0))));
    world.spawn((MeshRenderer::new(cube, material), place(Vec3::new(0.0, 1.5, 3.25), Vec3::new(8.0, 3.0, 0.5))));
    world.spawn((MeshRenderer::new(cube, material), place(Vec3::new(-2.25, 1.5, 0.0), Vec3::new(0.5, 3.0, 8.0))));
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { ambient_occlusion, anti_aliasing, ..PostProcess::neutral() });
    world
}

/// The pixel `point` of the corner scene lands on.
fn corner_pixel(point: Vec3) -> (u32, u32) {
    use voxear_core::math::{Mat4, camera::lh::proj::vulkan};
    let view = Mat4::from_rotation_translation(corner_camera_rotation(), CORNER_CAMERA).inverse();
    let clip = vulkan::perspective_infinite_reverse(60f32.to_radians(), 640.0 / 360.0, 0.1) * view * point.extend(1.0);
    let (x, y) = (clip.x / clip.w * 0.5 + 0.5, clip.y / clip.w * 0.5 + 0.5);
    assert!((0.0..1.0).contains(&x) && (0.0..1.0).contains(&y), "{point} is in view");
    ((x * 640.0) as u32, (y * 360.0) as u32)
}

/// On the floor right in the corner, and out in the open, away from the walls.
const IN_THE_CORNER: Vec3 = Vec3::new(-1.95, 0.0, 2.95);
const OPEN_FLOOR: Vec3 = Vec3::new(1.0, 0.0, 0.5);

/// The corner scene's last frame, meshlets culled as `meshlets` says.
fn corner_render(
    meshlets: Meshlets,
    ambient_occlusion: voxear_render::AmbientOcclusion,
    debug_view: u32,
) -> Option<Vec<u8>> {
    let mut renderer = renderer_culling(meshlets, ViewOptions { debug_view, ..ViewOptions::default() })?;
    let world = corner_scene(&mut renderer, ambient_occlusion);
    run(&mut renderer, &world, &mut 0.0, 6);
    Some(renderer.read_pixels().unwrap().2)
}

/// Keeps a 640×360 image as `name` when `VOXEAR_TEST_OUTPUT` names a folder.
fn keep_image(name: &str, pixels: &[u8]) {
    if let Ok(dir) = std::env::var("VOXEAR_TEST_OUTPUT") {
        let file = std::fs::File::create(std::path::Path::new(&dir).join(name)).unwrap();
        let mut encoder = png::Encoder::new(file, 640, 360);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header().unwrap().write_image_data(pixels).unwrap();
    }
}

fn rgb_at(pixels: &[u8], (x, y): (u32, u32)) -> [i32; 3] {
    let i = ((y * 640 + x) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2]].map(i32::from)
}

#[test]
fn ambient_occlusion_darkens_a_corner_but_not_an_open_floor() {
    use voxear_render::AmbientOcclusion;
    let on = AmbientOcclusion::default();
    let off = AmbientOcclusion { enabled: false, ..on };
    let (Some(lit), Some(occluded)) =
        (corner_render(Meshlets::Compute, off, 0), corner_render(Meshlets::Compute, on, 0))
    else {
        return;
    };
    keep_image("corner without ao.png", &lit);
    keep_image("corner with ao.png", &occluded);
    let brightness = |pixels: &[u8], point: Vec3| rgb_at(pixels, corner_pixel(point)).iter().sum::<i32>();
    let (corner_lit, corner_occluded) = (brightness(&lit, IN_THE_CORNER), brightness(&occluded, IN_THE_CORNER));
    assert!(corner_occluded * 100 < corner_lit * 85, "the corner darkens: {corner_occluded} from {corner_lit}");
    let (open_lit, open_occluded) =
        (rgb_at(&lit, corner_pixel(OPEN_FLOOR)), rgb_at(&occluded, corner_pixel(OPEN_FLOOR)));
    assert!(
        open_lit.iter().zip(open_occluded).all(|(a, b)| a.abs_diff(b) <= 2),
        "the open floor does not: {open_occluded:?} against {open_lit:?}"
    );

    // The debug view shows what is left of the sky's light, as grey.
    let Some(view) = corner_render(Meshlets::Compute, on, voxear_render::DEBUG_VIEW_AMBIENT_OCCLUSION) else { return };
    keep_image("corner ao view.png", &view);
    let (corner, open) = (rgb_at(&view, corner_pixel(IN_THE_CORNER)), rgb_at(&view, corner_pixel(OPEN_FLOOR)));
    assert!(corner[0] == corner[1] && corner[1] == corner[2] && corner[0] < 200, "{corner:?}");
    assert!(open.iter().all(|&c| c >= 250), "{open:?}");
}

#[test]
fn ambient_occlusion_at_strength_0_matches_it_off() {
    use voxear_render::AmbientOcclusion;
    let none = AmbientOcclusion { strength: 0.0, ..AmbientOcclusion::default() };
    let off = AmbientOcclusion { enabled: false, ..none };
    // Every way of drawing, as each draws its depth first in its own way.
    for meshlets in [Meshlets::Off, Meshlets::Compute, Meshlets::MeshShaders] {
        let (Some(without), Some(with)) = (corner_render(meshlets, off, 0), corner_render(meshlets, none, 0)) else {
            continue;
        };
        let differing = without.iter().zip(&with).filter(|(a, b)| a != b).count();
        assert_eq!(differing, 0, "{meshlets:?}: drawn depth first, the same image to the pixel");
    }
}

#[test]
fn a_tint_colours_only_occluded_light() {
    use voxear_render::AmbientOcclusion;
    let grey = AmbientOcclusion::default();
    let purple = AmbientOcclusion { tint: [0.6, 0.1, 0.7], ..grey };
    let (Some(plain), Some(tinted)) =
        (corner_render(Meshlets::Compute, grey, 0), corner_render(Meshlets::Compute, purple, 0))
    else {
        return;
    };
    let (open_plain, open_tinted) =
        (rgb_at(&plain, corner_pixel(OPEN_FLOOR)), rgb_at(&tinted, corner_pixel(OPEN_FLOOR)));
    assert!(
        open_plain.iter().zip(open_tinted).all(|(a, b)| a.abs_diff(b) <= 1),
        "the open floor is untouched: {open_tinted:?} against {open_plain:?}"
    );
    let (corner_plain, corner_tinted) =
        (rgb_at(&plain, corner_pixel(IN_THE_CORNER)), rgb_at(&tinted, corner_pixel(IN_THE_CORNER)));
    let gained = [0, 1, 2].map(|c| corner_tinted[c] - corner_plain[c]);
    assert!(
        gained[0] > 4 && gained[2] > 4 && gained[1] < gained[0].min(gained[2]),
        "the corner turns purple, more red and blue than green: {corner_tinted:?} from {corner_plain:?}"
    );
}

#[test]
fn half_resolution_ambient_occlusion_looks_as_full_resolution_does() {
    use voxear_render::AmbientOcclusion;
    let half = AmbientOcclusion::default();
    let full = AmbientOcclusion { full_resolution: true, ..half };
    let view = voxear_render::DEBUG_VIEW_AMBIENT_OCCLUSION;
    let (Some(searched), Some(filled)) =
        (corner_render(Meshlets::Compute, full, view), corner_render(Meshlets::Compute, half, view))
    else {
        return;
    };
    keep_image("corner ao full resolution.png", &searched);
    keep_image("corner ao half resolution.png", &filled);
    // Over the whole picture, grey by grey, half resolution strays little on average.
    let greys = |pixels: &[u8]| pixels.chunks_exact(4).map(|pixel| i32::from(pixel[0])).collect::<Vec<_>>();
    let (searched_greys, filled_greys) = (greys(&searched), greys(&filled));
    let total: i32 = searched_greys.iter().zip(&filled_greys).map(|(a, b)| (a - b).abs()).sum();
    let mean = total as f32 / searched_greys.len() as f32;
    assert!(mean < 3.0, "on average {mean} greys apart");
    let corner = |pixels: &[u8]| rgb_at(pixels, corner_pixel(IN_THE_CORNER))[0];
    assert!(corner(&searched).abs_diff(corner(&filled)) <= 12, "{} and {}", corner(&searched), corner(&filled));
    assert!(rgb_at(&filled, corner_pixel(OPEN_FLOOR)).iter().all(|&c| c >= 250), "the open floor stays open");
}

const LAMP_CAMERA: Vec3 = Vec3::new(0.0, 10.0, 0.0);

/// Looking straight down, with +Z up the screen.
fn lamp_camera_rotation() -> Quat {
    Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)
}

/// A floor at night with no light but `lights`, seen from above, and
/// post-processing that keeps the image steady.
fn lamp_render(lights: &[(Light, Transform)]) -> Option<Vec<u8>> {
    lamp_render_with(renderer()?, lights)
}

/// The same, with a renderer already holding what the lights need.
fn lamp_render_with(mut renderer: Renderer, lights: &[(Light, Transform)]) -> Option<Vec<u8>> {
    use voxear_render::{AntiAliasing, AntiAliasingMode, PostProcess, Sky};
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::new(LAMP_CAMERA, lamp_camera_rotation(), Vec3::ONE)));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    world.spawn((MeshRenderer::new(plane, material), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(40.0))));
    for &(light, transform) in lights {
        world.spawn((light, transform));
    }
    world.insert_resource(Sky { ambient: 0.0, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    // The floor's light is measured, not the lamp's: a lamp past its range would show as a point over it.
    world.insert_resource(voxear_render::far_lights::FarLights { enabled: false, ..Default::default() });
    run(&mut renderer, &world, &mut 0.0, 3);
    Some(renderer.read_pixels().unwrap().2)
}

/// How bright the floor is at `point`, red, green and blue together.
fn floor_brightness(pixels: &[u8], point: Vec3) -> i32 {
    use voxear_core::math::{Mat4, camera::lh::proj::vulkan};
    let view = Mat4::from_rotation_translation(lamp_camera_rotation(), LAMP_CAMERA).inverse();
    let clip = vulkan::perspective_infinite_reverse(60f32.to_radians(), 640.0 / 360.0, 0.1) * view * point.extend(1.0);
    let (x, y) = (clip.x / clip.w * 0.5 + 0.5, clip.y / clip.w * 0.5 + 0.5);
    assert!((0.0..1.0).contains(&x) && (0.0..1.0).contains(&y), "{point} is in view");
    rgb_at(pixels, ((x * 640.0) as u32, (y * 360.0) as u32)).iter().sum()
}

/// One metre up, facing down at the floor, or up away from it.
fn hanging(facing_down: bool) -> Transform {
    let angle = if facing_down { std::f32::consts::FRAC_PI_2 } else { -std::f32::consts::FRAC_PI_2 };
    Transform::new(Vec3::new(0.0, 1.0, 0.0), Quat::from_rotation_x(angle), Vec3::ONE)
}

#[test]
fn area_lights_light_what_lies_in_front_of_them_and_fade_with_distance() {
    let warm = Vec3::new(1.0, 0.9, 0.8);
    for light in [Light::rectangle(warm, 4.0, 6.0, 1.0, 0.5), Light::disc(warm, 4.0, 6.0, 0.4)] {
        let (Some(down), Some(up)) = (lamp_render(&[(light, hanging(true))]), lamp_render(&[(light, hanging(false))]))
        else {
            return;
        };
        keep_image(&format!("{:?} light.png", light.kind), &down);
        let under = floor_brightness(&down, Vec3::ZERO);
        let near = floor_brightness(&down, Vec3::new(2.0, 0.0, 0.0));
        let far = floor_brightness(&down, Vec3::new(4.0, 0.0, 0.0));
        let beyond = floor_brightness(&down, Vec3::new(7.5, 0.0, 0.0));
        assert!(under > 150, "{:?}: the floor under the light is lit: {under}", light.kind);
        assert!(under > near && near > far, "{:?}: it fades: {under}, {near}, {far}", light.kind);
        // Black is dithered by a step or two, so dark means no more than that.
        assert!(beyond <= 6, "{:?}: nothing beyond its range: {beyond}", light.kind);
        let behind = floor_brightness(&up, Vec3::ZERO);
        assert!(behind <= 6, "{:?}: facing away, the floor is dark: {behind}", light.kind);
    }
}

#[test]
fn a_tube_lights_along_its_length() {
    let tube = Light::tube(Vec3::ONE, 4.0, 6.0, 4.0, 0.05);
    let along_x = Transform::from_position(Vec3::new(0.0, 1.0, 0.0));
    let Some(pixels) = lamp_render(&[(tube, along_x)]) else { return };
    keep_image("tube light.png", &pixels);
    let middle = floor_brightness(&pixels, Vec3::ZERO);
    let towards_end = floor_brightness(&pixels, Vec3::new(1.5, 0.0, 0.0));
    let beside = floor_brightness(&pixels, Vec3::new(0.0, 0.0, 1.5));
    let past_end = floor_brightness(&pixels, Vec3::new(3.5, 0.0, 0.0));
    assert!(middle > 150, "{middle}");
    assert!(towards_end * 10 > middle * 7, "nearly as bright along it: {towards_end} of {middle}");
    assert!(beside < towards_end, "dimmer off to the side at the same distance from the middle: {beside}");
    assert!(past_end < towards_end, "and past its end: {past_end}");

    // A point light of the same intensity gives the same light from far off.
    let point = Light::point(Vec3::ONE, 4.0, 6.0);
    let Some(single) = lamp_render(&[(point, along_x)]) else { return };
    let (tube_far, point_far) = (
        floor_brightness(&pixels, Vec3::new(0.0, 0.0, 4.5)),
        floor_brightness(&single, Vec3::new(0.0, 0.0, 4.5)),
    );
    assert!(tube_far > 0 && point_far > 0, "{tube_far} {point_far}");
}

/// The sky alone, with the atmosphere lit by a sun `elevation` degrees up,
/// in front of a camera at head height looking along `looking`.
fn atmosphere_render(elevation: f32, looking: Vec3) -> Option<Vec<u8>> {
    use voxear_render::{AntiAliasing, AntiAliasingMode, PostProcess, Sky, SkyMode};
    let mut renderer = renderer()?;
    let mut world = World::new();
    let camera = Quat::from_rotation_arc(Vec3::Z, looking.normalize());
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 1.7, 0.0), camera, Vec3::ONE)));
    let towards_sun = Vec3::new(0.0, elevation.to_radians().sin(), elevation.to_radians().cos());
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    world.spawn((Light::directional(Vec3::ONE, 1.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { mode: SkyMode::Atmosphere, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    run(&mut renderer, &world, &mut 0.0, 3);
    Some(renderer.read_pixels().unwrap().2)
}

/// A dark ridge `height` metres high and `away` metres off, under the
/// atmosphere's sky with `distance_haze`, the haze closing in `far_haze`
/// metres off (none at 0), seen from head height looking along `looking`.
fn far_ridge_render((away, height): (f32, f32), (distance_haze, far_haze): (f32, f32), looking: Vec3) -> Option<Vec<u8>> {
    use voxear_render::{AntiAliasing, AntiAliasingMode, FarHaze, PostProcess, Sky, SkyMode};
    let mut renderer = renderer()?;
    let mut world = World::new();
    let camera = Quat::from_rotation_arc(Vec3::Z, looking.normalize());
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 1.7, 0.0), camera, Vec3::ONE)));
    let towards_sun = Vec3::new(0.3, 0.6, 0.4).normalize();
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    world.spawn((Light::directional(Vec3::ONE, 1.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let dark = MaterialDesc { base_color: [0.08, 0.08, 0.09, 1.0], ..MaterialDesc::default() };
    let rock = renderer.add_material(&dark).unwrap();
    let ridge = Transform::new(Vec3::new(0.0, height * 0.5, away), Quat::IDENTITY, Vec3::new(away * 1.5, height, 200.0));
    world.spawn((MeshRenderer::new(cube, rock), ridge));
    world.insert_resource(Sky { mode: SkyMode::Atmosphere, distance_haze, ..Sky::default() });
    if far_haze > 0.0 {
        world.insert_resource(FarHaze(far_haze));
    }
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    run(&mut renderer, &world, &mut 0.0, 3);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn far_land_fades_into_the_sky_where_the_view_ends_and_past_the_hazes_table() {
    let looking = bearing(2.0, 0.0);
    let renders = [
        far_ridge_render((3000.0, 160.0), (2.0, 0.0), looking),
        far_ridge_render((3000.0, 160.0), (2.0, 3300.0), looking),
        far_ridge_render((24_000.0, 1500.0), (10.0, 0.0), looking),
    ];
    let [Some(clear), Some(closed), Some(beyond)] = renders else { return };
    keep_image("far ridge clear.png", &clear);
    keep_image("far ridge in far haze.png", &closed);
    keep_image("far ridge past the haze table.png", &beyond);
    // The ridge's face a degree up, against the sky as high up beside its end.
    let contrast = |pixels: &[u8], up: f32| {
        let ridge = rgb_at(pixels, sky_pixel(looking, bearing(up, -28.0)));
        let sky = rgb_at(pixels, sky_pixel(looking, bearing(up, -42.0)));
        (0..3).map(|c| (ridge[c] - sky[c]).abs()).sum::<i32>()
    };
    let (before, after) = (contrast(&clear, 1.0), contrast(&closed, 1.0));
    assert!(before > 60, "a dark ridge against the sky, in light haze: {before}");
    assert!(after * 5 < before, "faded into the sky where the view ends: {after} against {before}");
    // 24 km off, past the haze table's last slice at the usual haze, the air goes on as it was.
    let far = contrast(&beyond, 1.5);
    assert!(far * 5 < before, "lost in the haze so far off: {far}");
}

/// The pixel a direction lands on, seen from a camera looking along `looking`.
fn sky_pixel(looking: Vec3, direction: Vec3) -> (u32, u32) {
    use voxear_core::math::{Mat4, camera::lh::proj::vulkan};
    let view = Mat4::from_quat(Quat::from_rotation_arc(Vec3::Z, looking.normalize())).inverse();
    let clip = vulkan::perspective_infinite_reverse(60f32.to_radians(), 640.0 / 360.0, 0.1) * view * direction.extend(0.0);
    let (x, y) = (clip.x / clip.w * 0.5 + 0.5, clip.y / clip.w * 0.5 + 0.5);
    assert!((0.0..1.0).contains(&x) && (0.0..1.0).contains(&y), "{direction} is in view");
    ((x * 640.0) as u32, (y * 360.0) as u32)
}

/// A direction `elevation` degrees up and `across` degrees to the right of +Z.
fn bearing(elevation: f32, across: f32) -> Vec3 {
    let (e, a) = (elevation.to_radians(), across.to_radians());
    Vec3::new(e.cos() * a.sin(), e.sin(), e.cos() * a.cos())
}

#[test]
fn the_atmosphere_is_brightest_towards_the_sun_and_reddens_as_it_sets() {
    let ahead = bearing(8.0, 0.0);
    let behind = Vec3::new(-ahead.x, ahead.y, -ahead.z);
    let (Some(towards), Some(away)) = (atmosphere_render(20.0, ahead), atmosphere_render(20.0, behind)) else {
        return;
    };
    keep_image("atmosphere towards the sun.png", &towards);
    keep_image("atmosphere away from the sun.png", &away);
    // Beside the sun, against the same part of the sky the other way.
    let near_sun = rgb_at(&towards, sky_pixel(ahead, bearing(14.0, 15.0)));
    let mirrored = bearing(14.0, 15.0);
    let opposite = rgb_at(&away, sky_pixel(behind, Vec3::new(-mirrored.x, mirrored.y, -mirrored.z)));
    let sum = |rgb: [i32; 3]| rgb.iter().sum::<i32>();
    assert!(sum(near_sun) > sum(opposite), "brighter by the sun: {near_sun:?} against {opposite:?}");
    assert!(opposite[2] > opposite[0], "blue away from the sun: {opposite:?}");

    let (Some(noon), Some(sunset)) = (atmosphere_render(60.0, ahead), atmosphere_render(2.0, ahead)) else { return };
    keep_image("atmosphere at noon.png", &noon);
    keep_image("atmosphere at sunset.png", &sunset);
    let horizon = sky_pixel(ahead, bearing(4.0, 20.0));
    let warmth = |rgb: [i32; 3]| rgb[0] as f32 / rgb[2].max(1) as f32;
    let (at_noon, at_sunset) = (rgb_at(&noon, horizon), rgb_at(&sunset, horizon));
    assert!(
        warmth(at_sunset) > warmth(at_noon) * 1.3,
        "redder at sunset: {at_sunset:?} against {at_noon:?} at noon"
    );
}

/// A floor at night lit by `light` hanging facing down, after `prepare`
/// gives the renderer what the light needs.
fn hanging_light_render(prepare: impl FnOnce(&mut Renderer) -> Light, height: f32) -> Option<Vec<u8>> {
    let mut renderer = renderer()?;
    let light = prepare(&mut renderer);
    let place = Transform::new(Vec3::new(0.0, height, 0.0), Quat::from_rotation_x(std::f32::consts::FRAC_PI_2), Vec3::ONE);
    lamp_render_with(renderer, &[(light, place)])
}

/// The floor seen from above, lit by `light` two metres up and two to the
/// left, with a box half way between them, so its shadow falls round the
/// middle when the light casts one. A small flame is drawn round the light,
/// as the Sponza demo's candles have, which must not shut its light in.
fn boxed_light_render(light: Light, meshlets: Meshlets) -> Option<Vec<u8>> {
    let mut renderer = renderer_culling(meshlets, ViewOptions::default())?;
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::new(LAMP_CAMERA, lamp_camera_rotation(), Vec3::ONE)));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    world.spawn((MeshRenderer::new(plane, material), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(40.0))));
    world.spawn((MeshRenderer::new(cube, material), Transform::new(Vec3::new(-1.0, 1.0, 0.0), Quat::IDENTITY, Vec3::splat(0.6))));
    let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    let at = Vec3::new(-2.0, 2.0, 0.0);
    world.spawn((light, Transform::new(at, down, Vec3::ONE)));
    let flame = Transform::new(at, Quat::IDENTITY, Vec3::new(0.08, 0.14, 0.08));
    world.spawn((MeshRenderer::new(sphere, material), flame));
    world.insert_resource(voxear_render::Sky { ambient: 0.0, ..voxear_render::Sky::default() });
    let anti_aliasing = voxear_render::AntiAliasing { mode: voxear_render::AntiAliasingMode::Off, ..Default::default() };
    world.insert_resource(voxear_render::PostProcess { anti_aliasing, ..voxear_render::PostProcess::neutral() });
    run(&mut renderer, &world, &mut 0.0, 3);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn local_lights_cast_shadows_unless_told_not_to() {
    let white = Vec3::ONE;
    let kinds = [
        Light::point(white, 6.0, 10.0),
        Light::spot(white, 6.0, 10.0, 110.0, 130.0),
        Light::rectangle(white, 6.0, 10.0, 0.3, 0.3),
        Light::tube(white, 6.0, 10.0, 0.4, 0.03),
    ];
    let paths = [Meshlets::Off, Meshlets::Compute, Meshlets::MeshShaders];
    for (light, meshlets) in kinds.into_iter().flat_map(|light| paths.map(|meshlets| (light, meshlets))) {
        assert!(light.shadows, "{:?} casts shadows by default", light.kind);
        let unshadowed = Light { shadows: false, ..light };
        let (Some(open), Some(shadowed)) = (boxed_light_render(unshadowed, meshlets), boxed_light_render(light, meshlets))
        else {
            continue;
        };
        keep_image(&format!("{:?} light shadow.png", light.kind), &shadowed);
        // Behind the box from the light, and as far on the light's other side, where nothing is in the way.
        let (behind, clear) = (Vec3::new(0.2, 0.0, 0.0), Vec3::new(-4.2, 0.0, 0.0));
        let (open_behind, open_clear) = (floor_brightness(&open, behind), floor_brightness(&open, clear));
        let (shadow, lit) = (floor_brightness(&shadowed, behind), floor_brightness(&shadowed, clear));
        assert!(open_behind > 60, "{:?}: without shadows, the light reaches past the box: {open_behind}", light.kind);
        assert!(shadow * 4 < open_behind, "{:?}: with them, the box shades the floor: {shadow} against {open_behind}", light.kind);
        assert!((lit - open_clear).abs() <= 6, "{:?}: where nothing is in the way, as lit as before: {lit}, {open_clear}", light.kind);
    }
}

/// The boxed light's scene (see `boxed_light_render`) in a world to change
/// and draw again: the floor, the box, the light and its flame. Returns the
/// box and the light.
fn boxed_light_world(renderer: &mut Renderer, light: Light) -> (World, voxear_ecs::Entity, voxear_ecs::Entity) {
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::new(LAMP_CAMERA, lamp_camera_rotation(), Vec3::ONE)));
    world.spawn((MeshRenderer::new(plane, material), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(40.0))));
    let boxed = world.spawn((MeshRenderer::new(cube, material), box_at(Vec3::new(-1.0, 1.0, 0.0))));
    let (at, down) = (Vec3::new(-2.0, 2.0, 0.0), Quat::from_rotation_x(std::f32::consts::FRAC_PI_2));
    let lamp = world.spawn((light, Transform::new(at, down, Vec3::ONE)));
    world.spawn((MeshRenderer::new(sphere, material), Transform::new(at, Quat::IDENTITY, Vec3::new(0.08, 0.14, 0.08))));
    world.insert_resource(voxear_render::Sky { ambient: 0.0, ..voxear_render::Sky::default() });
    let anti_aliasing =
        voxear_render::AntiAliasing { mode: voxear_render::AntiAliasingMode::Off, ..Default::default() };
    world.insert_resource(voxear_render::PostProcess { anti_aliasing, ..voxear_render::PostProcess::neutral() });
    (world, boxed, lamp)
}

fn box_at(position: Vec3) -> Transform {
    Transform::new(position, Quat::IDENTITY, Vec3::splat(0.6))
}

/// The pixels after `frames` more frames, and how many draws went into
/// shadows in the last of them.
fn draw_frames(renderer: &mut Renderer, world: &World, time: &mut f32, frames: u32) -> (Vec<u8>, u32) {
    let stats = run(renderer, world, time, frames);
    (renderer.read_pixels().unwrap().2, stats.shadow_draws)
}

/// The most two pictures differ by in any channel of any pixel.
fn most_apart(a: &[u8], b: &[u8]) -> u8 {
    a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0)
}

/// How far apart two pictures drawn after different numbers of frames may
/// be: the dither over the output turns each frame, a level or two.
const DITHER_APART: u8 = 3;

#[test]
fn kept_local_shadows_draw_the_same_image_as_drawing_them_whole_every_frame() {
    let white = Vec3::ONE;
    let kinds = [Light::point(white, 6.0, 10.0), Light::rectangle(white, 6.0, 10.0, 0.3, 0.3)];
    let paths = [Meshlets::Off, Meshlets::Compute, Meshlets::MeshShaders];
    for (light, meshlets) in kinds.into_iter().flat_map(|light| paths.map(|meshlets| (light, meshlets))) {
        let render = |caching: bool| {
            let options = ViewOptions { local_shadow_cache: caching, ..atlas_lamps() };
            let mut renderer = renderer_culling(meshlets, options)?;
            let (world, ..) = boxed_light_world(&mut renderer, light);
            // Long enough for what stands still to be kept, and the stats to come back from the frames after.
            Some(draw_frames(&mut renderer, &world, &mut 0.0, 24))
        };
        let (Some((kept, kept_draws)), Some((whole, whole_draws))) = (render(true), render(false)) else { continue };
        keep_image(&format!("{:?} kept local shadow.png", light.kind), &kept);
        assert!(whole_draws > 0, "{:?} {meshlets:?}: drawn whole, the light's shadow draws each frame", light.kind);
        assert_eq!(
            kept_draws, 0,
            "{:?} {meshlets:?}: kept, nothing is drawn into it once all stands still",
            light.kind
        );
        let apart = most_apart(&kept, &whole);
        assert!(apart <= 1, "{:?} {meshlets:?}: the same picture, kept or not: {apart} apart", light.kind);
    }
}

#[test]
fn kept_local_shadows_follow_what_moves_comes_and_goes_and_the_light_moving() {
    let light = Light::point(Vec3::ONE, 6.0, 10.0);
    let (behind, clear) = (Vec3::new(0.2, 0.0, 0.0), Vec3::new(-4.2, 0.0, 0.0));
    let moved = Vec3::new(-1.0, 1.0, 2.0);
    let behind_moved = Vec3::new(0.2, 0.0, 4.0);
    // What drawing it whole shows with the box moved, with no history to keep.
    let whole = |box_place: Option<Vec3>, light_at: Vec3| {
        let options = ViewOptions { local_shadow_cache: false, ..ViewOptions::default() };
        let mut renderer = renderer_culling(Meshlets::Off, options)?;
        let (mut world, boxed, lamp) = boxed_light_world(&mut renderer, light);
        match box_place {
            Some(place) => *world.get_mut::<Transform>(boxed).unwrap() = box_at(place),
            None => {
                world.despawn(boxed);
            }
        }
        world.get_mut::<Transform>(lamp).unwrap().position = light_at;
        Some(draw_frames(&mut renderer, &world, &mut 0.0, 3).0)
    };
    let Some(mut renderer) = renderer_culling(Meshlets::Off, atlas_lamps()) else { return };
    let (mut world, boxed, lamp) = boxed_light_world(&mut renderer, light);
    let mut time = 0.0;
    let (still, draws) = draw_frames(&mut renderer, &world, &mut time, 24);
    assert_eq!(draws, 0, "all of it kept");
    assert!(floor_brightness(&still, behind) * 4 < floor_brightness(&still, clear), "the box's shadow behind it");

    // The box moves: its shadow goes with it the frame it moves, and stays once it is kept again.
    *world.get_mut::<Transform>(boxed).unwrap() = box_at(moved);
    let (moving, _) = draw_frames(&mut renderer, &world, &mut time, 1);
    keep_image("kept local shadow, the box moved.png", &moving);
    let Some(expected) = whole(Some(moved), Vec3::new(-2.0, 2.0, 0.0)) else { return };
    let apart = most_apart(&moving, &expected);
    assert!(apart <= DITHER_APART, "the frame the box moves, as drawn whole: {apart} apart");
    assert!(floor_brightness(&moving, behind) * 4 > floor_brightness(&moving, clear) * 3, "lit where it stood");
    assert!(floor_brightness(&moving, behind_moved) * 4 < floor_brightness(&moving, clear), "shadowed where it went");
    let (kept_again, draws) = draw_frames(&mut renderer, &world, &mut time, 24);
    assert_eq!(draws, 0, "kept again once it stands still");
    let apart = most_apart(&kept_again, &expected);
    assert!(apart <= DITHER_APART, "and drawn the same: {apart} apart");

    // The box goes.
    world.despawn(boxed);
    let (gone, _) = draw_frames(&mut renderer, &world, &mut time, 1);
    let Some(expected) = whole(None, Vec3::new(-2.0, 2.0, 0.0)) else { return };
    keep_image("kept local shadow, the box gone.png", &gone);
    keep_image("kept local shadow, the box gone, drawn whole.png", &expected);
    let apart = most_apart(&gone, &expected);
    assert!(apart <= DITHER_APART, "gone, its shadow goes too: {apart} apart");

    // The light moves, drawn whole while it does.
    let to = Vec3::new(-2.0, 2.0, 1.0);
    world.get_mut::<Transform>(lamp).unwrap().position = to;
    let (lamp_moved, _) = draw_frames(&mut renderer, &world, &mut time, 1);
    let Some(expected) = whole(None, to) else { return };
    let apart = most_apart(&lamp_moved, &expected);
    assert!(apart <= DITHER_APART, "the light moved, its shadows with it: {apart} apart");
}

/// View options drawing lamps' shadows into the atlas, kept as the kept
/// atlas keeps them, rather than into virtual shadow pages.
fn atlas_lamps() -> ViewOptions {
    ViewOptions { lamp_shadows: Some(voxear_render::LampShadows::Atlas), ..ViewOptions::default() }
}

/// The floor by the end of a wall lit by a point lamp three metres up and
/// three to the left of it, seen from 1.2 metres above, two metres out
/// along the edge of the wall's shadow, which crosses the picture's middle
/// left to right: shadowed below it, lit above it.
fn lamp_edge_render(lamp_shadows: voxear_render::LampShadows, meshlets: Meshlets) -> Option<Vec<u8>> {
    let options = ViewOptions { lamp_shadows: Some(lamp_shadows), ..ViewOptions::default() };
    let mut renderer = renderer_culling(meshlets, options)?;
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    let mut world = World::new();
    let eye = Transform::new(Vec3::new(2.0, 1.2, 0.0), lamp_camera_rotation(), Vec3::ONE);
    world.spawn((Camera::default(), eye));
    world.spawn((MeshRenderer::new(plane, material), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(40.0))));
    let wall = Transform::new(Vec3::new(0.0, 3.0, -5.0), Quat::IDENTITY, Vec3::new(0.5, 6.0, 10.0));
    world.spawn((MeshRenderer::new(cube, material), wall));
    let lamp = Light::point(Vec3::ONE, 40.0, 20.0);
    world.spawn((lamp, Transform::from_position(Vec3::new(-3.0, 3.0, 0.0))));
    world.insert_resource(voxear_render::Sky { ambient: 0.0, ..voxear_render::Sky::default() });
    let anti_aliasing =
        voxear_render::AntiAliasing { mode: voxear_render::AntiAliasingMode::Off, ..Default::default() };
    let mut post = voxear_render::PostProcess { anti_aliasing, ..voxear_render::PostProcess::neutral() };
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    world.insert_resource(post);
    // Long enough for the wall and floor to stand still and go into the pages.
    run(&mut renderer, &world, &mut 0.0, 30);
    Some(renderer.read_pixels().unwrap().2)
}

/// How many pixels down the picture's middle column the shadow's edge takes
/// to go from a tenth of the way from dark to lit to nine tenths.
fn edge_pixels(pixels: &[u8]) -> usize {
    let column: Vec<i32> = (0..360).map(|y| rgb_at(pixels, (320, y)).iter().sum()).collect();
    let (dark, lit) = (*column.iter().min().unwrap(), *column.iter().max().unwrap());
    let range = lit - dark;
    column.iter().filter(|&&value| value > dark + range / 10 && value < dark + range * 9 / 10).count()
}

#[test]
fn a_lamps_virtual_shadow_is_sharper_than_its_atlas_view_near_the_camera() {
    use voxear_render::LampShadows;
    for meshlets in [Meshlets::Off, Meshlets::Compute, Meshlets::MeshShaders] {
        let (Some(paged), Some(atlas)) =
            (lamp_edge_render(LampShadows::Virtual, meshlets), lamp_edge_render(LampShadows::Atlas, meshlets))
        else {
            continue;
        };
        keep_image(&format!("lamp edge virtual {meshlets:?}.png"), &paged);
        keep_image(&format!("lamp edge atlas {meshlets:?}.png"), &atlas);
        let (sharp, soft) = (edge_pixels(&paged), edge_pixels(&atlas));
        assert!(sharp * 3 <= soft, "{meshlets:?}: the edge takes {sharp} pixels from its pages, {soft} from the atlas");
        // The same shadow either way: dark below the edge, lit above it.
        for pixels in [&paged, &atlas] {
            let (below, above) = (rgb_at(pixels, (320, 300))[0], rgb_at(pixels, (320, 60))[0]);
            assert!(below * 4 < above, "{meshlets:?}: shadowed below the edge ({below}), lit above it ({above})");
        }
    }
}

#[test]
fn lamp_pages_are_kept_while_nothing_moves_and_what_moves_casts_over_them() {
    let light = Light::point(Vec3::ONE, 6.0, 10.0);
    let (behind, clear) = (Vec3::new(0.2, 0.0, 0.0), Vec3::new(-4.2, 0.0, 0.0));
    let moved = Vec3::new(-1.0, 1.0, 2.0);
    let behind_moved = Vec3::new(0.2, 0.0, 4.0);
    for meshlets in [Meshlets::Off, Meshlets::Compute, Meshlets::MeshShaders] {
        // The atlas drawn whole each frame, with the box where it is.
        let whole = |place: Vec3| {
            let options = ViewOptions { local_shadow_cache: false, ..ViewOptions::default() };
            let mut renderer = renderer_culling(meshlets, options)?;
            let (mut world, boxed, _) = boxed_light_world(&mut renderer, light);
            *world.get_mut::<Transform>(boxed).unwrap() = box_at(place);
            Some(draw_frames(&mut renderer, &world, &mut 0.0, 3).0)
        };
        let Some(mut renderer) = renderer_culling(meshlets, ViewOptions::default()) else { continue };
        let (mut world, boxed, _) = boxed_light_world(&mut renderer, light);
        let mut time = 0.0;
        let stats = run(&mut renderer, &world, &mut time, 24);
        let still = renderer.read_pixels().unwrap().2;
        keep_image(&format!("lamp pages still {meshlets:?}.png"), &still);
        assert!(stats.lamp_shadow_pages > 0, "{meshlets:?}: pages held");
        assert_eq!(
            (stats.lamp_shadow_drawn, stats.shadow_draws),
            (0, 0),
            "{meshlets:?}: nothing drawn once all is kept"
        );
        let Some(expected) = whole(Vec3::new(-1.0, 1.0, 0.0)) else { continue };
        let apart = most_apart(&still, &expected);
        assert!(apart <= 4, "{meshlets:?}: the pages show what the atlas drawn whole does: {apart} apart");

        // The box moves: drawn into the atlas over the pages the frame it moves, and gone from where it stood.
        *world.get_mut::<Transform>(boxed).unwrap() = box_at(moved);
        let (moving, _) = draw_frames(&mut renderer, &world, &mut time, 1);
        keep_image(&format!("lamp pages box moved {meshlets:?}.png"), &moving);
        assert!(
            floor_brightness(&moving, behind) * 4 > floor_brightness(&moving, clear) * 3,
            "{meshlets:?}: lit where it stood"
        );
        assert!(
            floor_brightness(&moving, behind_moved) * 4 < floor_brightness(&moving, clear),
            "{meshlets:?}: shadowed where it went"
        );
        let Some(expected) = whole(moved) else { continue };
        let apart = most_apart(&moving, &expected);
        assert!(apart <= 4, "{meshlets:?}: the frame it moves, as drawn whole: {apart} apart");

        // Standing still again, it goes into the pages, and nothing is drawn after.
        let stats = run(&mut renderer, &world, &mut time, 24);
        let kept = renderer.read_pixels().unwrap().2;
        assert_eq!((stats.lamp_shadow_drawn, stats.shadow_draws), (0, 0), "{meshlets:?}: kept again");
        let apart = most_apart(&kept, &expected);
        assert!(apart <= 4, "{meshlets:?}: and drawn the same: {apart} apart");
    }
}

/// The local shadow passes' GPU time in a hall of 400 pillars and balls
/// lit by eight lamps, each pass's least over 60 frames, summed, after the
/// hall has stood still long enough to be kept; one ball circles by a lamp
/// all along. With `caching` off, the lamps' shadows are drawn whole every
/// frame. Not run with the rest: `cargo test -p voxear_render --test gpu
/// -- --ignored --nocapture local_shadow_timings`.
fn local_shadow_time(caching: bool) -> Option<(f32, Vec<(String, f32)>)> {
    let least = hall_pass_times(ViewOptions { local_shadow_cache: caching, ..atlas_lamps() }, None)?;
    let local: Vec<(String, f32)> = least.into_iter().filter(|(name, _)| name.contains("ocal shadow")).collect();
    Some((local.iter().map(|(_, ms)| ms).sum(), local))
}

/// Each pass's least GPU time over 60 frames in the hall of pillars and
/// balls, lit by eight point lights, or by eight rectangle lights a metre
/// a side, facing down, with or without soft shadows.
fn hall_pass_times(options: ViewOptions, rectangles: Option<bool>) -> Option<Vec<(String, f32)>> {
    let mut renderer =
        renderer_culling(Meshlets::MeshShaders, options.clone()).or_else(|| renderer_culling(Meshlets::Compute, options))?;
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    let mut world = World::new();
    let looking = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -0.5, 1.0).normalize());
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 6.0, -14.0), looking, Vec3::ONE)));
    world.spawn((MeshRenderer::new(plane, material), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(80.0))));
    for i in 0..20 {
        for j in 0..20 {
            let at = Vec3::new(i as f32 * 1.5 - 14.25, 0.0, j as f32 * 1.5 - 4.0);
            let (mesh, place) = match (i + j) % 2 {
                0 => (cube, Transform::new(at + Vec3::Y * 1.0, Quat::IDENTITY, Vec3::new(0.4, 2.0, 0.4))),
                _ => (sphere, Transform::new(at + Vec3::Y * 0.5, Quat::IDENTITY, Vec3::ONE)),
            };
            world.spawn((MeshRenderer::new(mesh, material), place));
        }
    }
    for lamp in 0..8 {
        let at = Vec3::new((lamp % 4) as f32 * 7.0 - 10.5, 2.6, (lamp / 4) as f32 * 9.0 + 2.0);
        let color = Vec3::new(1.0, 0.8, 0.6);
        let light = match rectangles {
            Some(soft) => Light { soft_shadows: soft, ..Light::rectangle(color, 8.0, 8.0, 1.0, 1.0) },
            None => Light::point(color, 8.0, 8.0),
        };
        let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        world.spawn((light, Transform::new(at, down, Vec3::ONE)));
    }
    let ball = world.spawn((MeshRenderer::new(sphere, material), Transform::from_position(Vec3::new(-10.5, 0.5, 4.0))));
    world.insert_resource(voxear_render::Sky { ambient: 0.05, ..voxear_render::Sky::default() });
    let mut time = 0.0;
    let mut least: Vec<(String, f32)> = Vec::new();
    for frame in 0..100 {
        let turn = frame as f32 * 0.1;
        world.get_mut::<Transform>(ball).unwrap().position =
            Vec3::new(-10.5 + turn.cos() * 1.2, 0.5, 2.0 + turn.sin() * 1.2);
        time += FRAME;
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
    Some(least)
}

#[test]
#[ignore]
fn local_shadow_timings() {
    let (Some((whole, whole_passes)), Some((kept, kept_passes))) = (local_shadow_time(false), local_shadow_time(true))
    else {
        return;
    };
    println!("drawn whole every frame: {whole:.3} ms {whole_passes:?}");
    println!("what stands still kept:  {kept:.3} ms {kept_passes:?}");
    let (Some(hard), Some(soft)) =
        (hall_pass_times(atlas_lamps(), Some(false)), hall_pass_times(atlas_lamps(), Some(true)))
    else {
        return;
    };
    for (name, ms) in &soft {
        let before = hard.iter().find(|(known, _)| known == name).map_or(0.0, |(_, ms)| *ms);
        if (ms - before).abs() > 0.005 {
            println!("{name}: {before:.3} ms with hard shadows, {ms:.3} ms soft");
        }
    }
}

/// The hall's passes with lamps' shadows in the kept atlas and in virtual
/// shadow pages, point lamps and soft rectangles, each pass's least over 60
/// frames. Not run with the rest: `cargo test -p voxear_render --test gpu
/// -- --ignored --nocapture lamp_page_timings`.
#[test]
#[ignore]
fn lamp_page_timings() {
    let paged = ViewOptions { lamp_shadows: Some(voxear_render::LampShadows::Virtual), ..ViewOptions::default() };
    for rectangles in [None, Some(true)] {
        let (Some(atlas), Some(pages)) =
            (hall_pass_times(atlas_lamps(), rectangles), hall_pass_times(paged.clone(), rectangles))
        else {
            return;
        };
        let names: Vec<&String> = atlas.iter().chain(&pages).map(|(name, _)| name).collect();
        let mut shown: Vec<&String> = Vec::new();
        for name in names {
            if shown.contains(&name) {
                continue;
            }
            shown.push(name);
            let of = |times: &[(String, f32)]| times.iter().find(|(known, _)| known == name).map_or(0.0, |(_, ms)| *ms);
            let (before, after) = (of(&atlas), of(&pages));
            if (before - after).abs() > 0.003 || name.contains("hadow") || name.contains("Opaque") {
                println!("{rectangles:?} {name}: {before:.3} ms atlas, {after:.3} ms pages");
            }
        }
    }
}

/// The floor lit by a rectangle light `size` metres a side, three metres
/// up and three to the left, facing down, beside a wall standing on the
/// floor at its middle and running from there off along -z: its shadow's
/// edge runs across the floor along +x from the wall's end, near the wall
/// cast by its foot and far from it by higher up.
fn area_shadow_render(size: f32, soft: bool) -> Option<Vec<u8>> {
    let light = Light { soft_shadows: soft, ..Light::rectangle(Vec3::ONE, 40.0, 20.0, size, size) };
    wall_shadow_render(light, Quat::from_rotation_x(std::f32::consts::FRAC_PI_2))
}

/// The wall's shadow (see `area_shadow_render`) from `light`, turned by
/// `turn`, three metres up and three to the left.
fn wall_shadow_render(light: Light, turn: Quat) -> Option<Vec<u8>> {
    let mut renderer = renderer()?;
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::new(LAMP_CAMERA, lamp_camera_rotation(), Vec3::ONE)));
    world.spawn((MeshRenderer::new(plane, material), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(40.0))));
    let wall = Transform::new(Vec3::new(0.0, 3.0, -5.0), Quat::IDENTITY, Vec3::new(0.5, 6.0, 10.0));
    world.spawn((MeshRenderer::new(cube, material), wall));
    world.spawn((light, Transform::new(Vec3::new(-3.0, 3.0, 0.0), turn, Vec3::ONE)));
    world.insert_resource(voxear_render::Sky { ambient: 0.0, ..voxear_render::Sky::default() });
    let anti_aliasing =
        voxear_render::AntiAliasing { mode: voxear_render::AntiAliasingMode::Off, ..Default::default() };
    let mut post = voxear_render::PostProcess { anti_aliasing, ..voxear_render::PostProcess::neutral() };
    post.ambient_occlusion.enabled = false;
    world.insert_resource(post);
    run(&mut renderer, &world, &mut 0.0, 3);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn an_area_lights_shadow_softens_with_its_size_and_away_from_what_casts_it() {
    assert!(Light::rectangle(Vec3::ONE, 1.0, 1.0, 1.0, 1.0).soft_shadows, "soft by default");
    let (Some(small), Some(large), Some(hard)) =
        (area_shadow_render(0.1, true), area_shadow_render(1.0, true), area_shadow_render(1.0, false))
    else {
        return;
    };
    keep_image("area light shadow small.png", &small);
    keep_image("area light shadow large.png", &large);
    keep_image("area light shadow hard.png", &hard);
    let (near, far) = (penumbra_width(&large, 0.8), penumbra_width(&large, 4.5));
    let (small_far, hard_far) = (penumbra_width(&small, 4.5), penumbra_width(&hard, 4.5));
    assert!(far > near * 2.0, "softer far from the wall: {far} m against {near} m by its foot");
    assert!(far > small_far * 2.0, "softer from a larger light: {far} m against {small_far} m");
    assert!(far > hard_far * 2.0, "and softer than with soft shadows off: {far} m against {hard_far} m");
}

#[test]
fn a_point_lights_radius_softens_its_shadow() {
    let bulb = |radius: f32| Light { radius, ..Light::point(Vec3::ONE, 40.0, 20.0) };
    assert_eq!(bulb(0.0).radius, Light::point(Vec3::ONE, 1.0, 1.0).radius, "a point of light by default");
    let (Some(point), Some(wide)) =
        (wall_shadow_render(bulb(0.0), Quat::IDENTITY), wall_shadow_render(bulb(0.5), Quat::IDENTITY))
    else {
        return;
    };
    keep_image("point light radius 0.png", &point);
    keep_image("point light radius 0.5.png", &wide);
    let (hard, soft) = (penumbra_width(&point, 4.5), penumbra_width(&wide, 4.5));
    let near = penumbra_width(&wide, 0.8);
    assert!(soft > hard * 2.0, "a bulb half a metre round softens it: {soft} m against {hard} m");
    assert!(soft > near * 2.0, "most far from the wall: {soft} m against {near} m by its foot");
}

#[test]
fn a_tubes_shadow_softens_along_its_length_more_than_across_it() {
    let tube = Light::tube(Vec3::ONE, 40.0, 20.0, 2.0, 0.03);
    // Along x, its length lies along the shadow's edge; turned to run along z, across it.
    let (Some(along), Some(across)) = (
        wall_shadow_render(tube, Quat::IDENTITY),
        wall_shadow_render(tube, Quat::from_rotation_y(std::f32::consts::FRAC_PI_2)),
    ) else {
        return;
    };
    keep_image("tube along the edge.png", &along);
    keep_image("tube across the edge.png", &across);
    let (narrow, wide) = (penumbra_width(&along, 4.5), penumbra_width(&across, 4.5));
    assert!(wide > narrow * 2.0, "softer where its length runs across the edge: {wide} m against {narrow} m");
}

#[test]
fn a_spot_lights_cookie_shapes_its_light() {
    let half_and_half = |renderer: &mut Renderer| {
        // Black on the left, white on the right, at a size uploads keep as it is.
        let rgba: Vec<u8> = (0..16 * 4).flat_map(|i| if i % 16 < 8 { [0, 0, 0, 255] } else { [255; 4] }).collect();
        let source = voxear_render::TextureSource { name: "half", width: 16, height: 4, rgba: &rgba, srgb: false };
        let cookie = renderer.add_texture(&source).unwrap();
        Light { cookie: Some(cookie), ..Light::spot(Vec3::ONE, 6.0, 8.0, 50.0, 60.0) }
    };
    let Some(pixels) = hanging_light_render(half_and_half, 3.0) else { return };
    keep_image("spot cookie.png", &pixels);
    let (dark, lit) =
        (floor_brightness(&pixels, Vec3::new(-0.8, 0.0, 0.0)), floor_brightness(&pixels, Vec3::new(0.8, 0.0, 0.0)));
    assert!(lit > 100, "the white half shines: {lit}");
    assert!(dark <= 6, "the black half does not: {dark}");
}

#[test]
fn an_ies_profile_dims_a_light_where_its_fitting_is_dark() {
    const DOWNLIGHT: &str = "IESNA:LM-63-2002\nTILT=NONE\n1 1000 1.0 7 1 1 2 0.1 0.1 0.0\n1.0 1.0 12\n\
                             0 15 30 45 60 75 90\n0\n1000 950 800 500 200 50 0\n";
    let profile = voxear_render::IesProfile::parse(DOWNLIGHT).unwrap();
    let plain = |_: &mut Renderer| Light::point(Vec3::ONE, 4.0, 8.0);
    let profiled = move |renderer: &mut Renderer| {
        let profile = renderer.add_light_profile(&profile).unwrap();
        Light { profile: Some(profile), ..Light::point(Vec3::ONE, 4.0, 8.0) }
    };
    let (Some(bare), Some(shaped)) = (hanging_light_render(plain, 1.0), hanging_light_render(profiled, 1.0)) else {
        return;
    };
    keep_image("ies profile.png", &shaped);
    let (under_bare, under_shaped) = (floor_brightness(&bare, Vec3::ZERO), floor_brightness(&shaped, Vec3::ZERO));
    assert!(under_shaped * 10 >= under_bare * 9, "straight down it is as bright: {under_shaped} of {under_bare}");
    let aside = Vec3::new(3.0, 0.0, 0.0);
    let (aside_bare, aside_shaped) = (floor_brightness(&bare, aside), floor_brightness(&shaped, aside));
    assert!(aside_shaped * 3 < aside_bare, "far to the side, the fitting is dark: {aside_shaped} of {aside_bare}");
}

/// Fog at head height looking out over open ground under an overhead sun,
/// with a roof shading the left half of the view and, optionally, a lamp
/// floating in front.
fn fog_render(volumetric: bool, lamp: bool) -> Option<Vec<u8>> {
    use voxear_render::{AntiAliasing, AntiAliasingMode, Fog, PostProcess, Sky};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, 0.0))));
    let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, down, Vec3::ONE)));
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    let roof = Transform::new(Vec3::new(-50.0, 12.0, 50.0), Quat::IDENTITY, Vec3::new(100.0, 0.5, 120.0));
    world.spawn((MeshRenderer::new(cube, material), roof));
    if lamp {
        let at = Transform::from_position(Vec3::new(1.5, 1.5, 4.0));
        world.spawn((Light::point(Vec3::new(1.0, 0.6, 0.3), 8.0, 3.0), at));
    }
    world.insert_resource(Sky { ambient: 0.0, ..Sky::default() });
    let fog = Fog { volumetric, density: 0.05, height_falloff: 0.0001, ..Fog::default() };
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { fog, anti_aliasing, ..PostProcess::neutral() });
    run(&mut renderer, &world, &mut 0.0, 8);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn volumetric_fog_is_dark_in_shadow_and_glows_round_a_lamp() {
    let (Some(shafts), Some(lamp), Some(plain)) = (fog_render(true, false), fog_render(true, true), fog_render(false, true))
    else {
        return;
    };
    keep_image("volumetric fog.png", &shafts);
    keep_image("volumetric fog lamp.png", &lamp);
    keep_image("plain fog lamp.png", &plain);
    let sum = |pixels: &[u8], at: (u32, u32)| rgb_at(pixels, at).iter().sum::<i32>();
    // Just above the horizon, looking out under the roof and beside it.
    let (shaded, sunlit) = (sum(&shafts, (120, 170)), sum(&shafts, (520, 170)));
    assert!(sunlit > shaded + 30, "the sunlit fog is brighter than the fog under the roof: {sunlit} against {shaded}");
    let (plain_left, plain_right) = (sum(&plain, (120, 170)), sum(&plain, (520, 170)));
    assert!(plain_left.abs_diff(plain_right) <= 6, "plain fog knows nothing of shadows: {plain_left}, {plain_right}");

    // The lamp lights the fog round it, which plain fog cannot.
    let beside_lamp = |pixels: &[u8]| sum(pixels, (400, 190));
    assert!(beside_lamp(&lamp) > beside_lamp(&shafts) + 20, "{} against {}", beside_lamp(&lamp), beside_lamp(&shafts));
    let red_glow = rgb_at(&lamp, (400, 190))[0] - rgb_at(&shafts, (400, 190))[0];
    assert!(red_glow > 0, "the glow takes the lamp's colour");
}

/// A tall wall on a floor seen from above, ending at z = 0, its shadow cast
/// along +X by a sun 40 degrees from straight down, as soft as `softness`
/// makes it. The shadow's edge runs along X from where the wall ends.
fn post_shadow_render(softness: f32) -> Option<Vec<u8>> {
    let mut renderer = renderer()?;
    let (world, _) = post_shadow_world(&mut renderer, softness);
    run(&mut renderer, &world, &mut 0.0, 3);
    Some(renderer.read_pixels().unwrap().2)
}

/// The wall's world (see `post_shadow_render`), and a box on the floor in
/// the sun clear of the wall's shadow, for a test to move.
fn post_shadow_world(renderer: &mut Renderer, softness: f32) -> (World, voxear_ecs::Entity) {
    use voxear_render::{AntiAliasing, AntiAliasingMode, PostProcess, Sky};
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::new(LAMP_CAMERA, lamp_camera_rotation(), Vec3::ONE)));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    world.spawn((MeshRenderer::new(plane, material), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(40.0))));
    let wall = Transform::new(Vec3::new(0.0, 3.0, -5.0), Quat::IDENTITY, Vec3::new(0.5, 6.0, 10.0));
    world.spawn((MeshRenderer::new(cube, material), wall));
    let towards_sun = Vec3::new(-40f32.to_radians().sin(), 40f32.to_radians().cos(), 0.0);
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    let light = Light { softness, ..Light::directional(Vec3::ONE, 2.0) };
    world.spawn((light, Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    let boxed = world.spawn((MeshRenderer::new(cube, material), Transform::from_position(Vec3::new(-6.0, 0.5, 3.0))));
    world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    let mut post = PostProcess { anti_aliasing, ..PostProcess::neutral() };
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    world.insert_resource(post);
    (world, boxed)
}

fn sun_renderer(sun_shadows: voxear_render::SunShadows) -> Option<Renderer> {
    let mut renderer = renderer()?;
    renderer.set_view_options(ViewOptions { sun_shadows: Some(sun_shadows), ..ViewOptions::default() });
    Some(renderer)
}

/// The share of pixels two pictures shade differently: dark in one and not
/// in the other.
fn shaded_apart(a: &[u8], b: &[u8]) -> f32 {
    let dark = |pixels: &[u8], i: usize| pixels[i * 4..i * 4 + 3].iter().map(|&c| u32::from(c)).sum::<u32>() < 300;
    let apart = (0..640 * 360).filter(|&i| dark(a, i) != dark(b, i)).count();
    apart as f32 / (640.0 * 360.0)
}

#[test]
fn virtual_shadows_cast_the_cascades_shadows_as_sharp_or_sharper() {
    use voxear_render::SunShadows;
    let render = |sun| {
        let mut renderer = sun_renderer(sun)?;
        let (world, _) = post_shadow_world(&mut renderer, 0.0);
        Some(draw_frames(&mut renderer, &world, &mut 0.0, 12))
    };
    let (Some((cascades, _)), Some((pages, _))) = (render(SunShadows::Cascades), render(SunShadows::Virtual)) else {
        return;
    };
    keep_image("sun shadow cascades.png", &cascades);
    keep_image("sun shadow virtual.png", &pages);
    let apart = shaded_apart(&cascades, &pages);
    assert!(apart < 0.01, "the same shadows: {:.2}% of pixels shaded differently", apart * 100.0);
    let (edge_cascades, edge_pages) = (penumbra_width(&cascades, 2.0), penumbra_width(&pages, 2.0));
    assert!(edge_pages <= edge_cascades, "as sharp or sharper: {edge_pages} m against {edge_cascades} m");
}

#[test]
fn virtual_shadow_pages_are_kept_while_nothing_moves_and_drawn_again_where_something_does() {
    use voxear_render::SunShadows;
    let Some(mut renderer) = sun_renderer(SunShadows::Virtual) else { return };
    let (mut world, boxed) = post_shadow_world(&mut renderer, 0.0);
    let mut time = 0.0;
    run(&mut renderer, &world, &mut time, 30);
    let still = renderer.stats();
    assert!(still.virtual_shadow_pages > 0, "pages held");
    assert_eq!(still.virtual_shadow_drawn, 0, "none drawn again while nothing moves");
    // The box moves: the pages where it stood are drawn again without it, and while it moves those it stands in are
    // copied each frame with it drawn over them.
    let moved = Vec3::new(-6.0, 0.5, -1.0);
    world.get_mut::<Transform>(boxed).unwrap().position = moved;
    time += FRAME;
    renderer.render(&world, time).unwrap();
    assert!(renderer.stats().virtual_shadow_drawn > 0, "pages drawn again where the box stood");
    assert!(renderer.stats().virtual_shadow_moving > 0, "and those it stands in copied, it drawn over them");
    time += FRAME;
    renderer.render(&world, time).unwrap();
    let moving = renderer.stats();
    assert_eq!(moving.virtual_shadow_drawn, 0, "nothing drawn again the next frame");
    assert!(moving.virtual_shadow_moving > 0, "the box still counted as moving, its pages copied");
    let (settled, _) = draw_frames(&mut renderer, &world, &mut time, 30);
    assert_eq!(renderer.stats().virtual_shadow_drawn, 0, "and kept again once it stands still");
    assert_eq!(renderer.stats().virtual_shadow_moving, 0, "copying nothing");
    keep_image("virtual shadows, the box moved.png", &settled);
    // As a view that never saw it stand anywhere else.
    let Some(mut fresh) = sun_renderer(SunShadows::Virtual) else { return };
    let (mut world, boxed) = post_shadow_world(&mut fresh, 0.0);
    world.get_mut::<Transform>(boxed).unwrap().position = moved;
    let (expected, _) = draw_frames(&mut fresh, &world, &mut 0.0, 30);
    let apart = shaded_apart(&settled, &expected);
    assert!(apart < 0.001, "shadowed as a fresh view: {:.3}% apart", apart * 100.0);
}

/// How wide, in metres, the shadow's edge goes from mostly shaded to mostly
/// lit, across it at `x`, averaged along a band either side of it so each
/// pixel's noise evens out.
fn penumbra_width(pixels: &[u8], x: f32) -> f32 {
    let step = 0.02;
    let across = |z: f32| (-4..=4).map(|i| floor_brightness(pixels, Vec3::new(x + i as f32 * 0.04, 0.0, z))).sum::<i32>();
    let values: Vec<i32> = (0..150).map(|i| across(-1.5 + i as f32 * step)).collect();
    let (shaded, lit) = (*values.iter().min().unwrap(), *values.iter().max().unwrap());
    let range = (lit - shaded) as f32;
    let between = values.iter().filter(|&&v| (v - shaded) as f32 > range * 0.2 && ((v - shaded) as f32) < range * 0.8);
    between.count() as f32 * step
}

#[test]
fn a_soft_sun_softens_shadows_more_the_farther_they_fall() {
    let (Some(hard), Some(soft)) = (post_shadow_render(0.0), post_shadow_render(4.0)) else { return };
    keep_image("hard shadow.png", &hard);
    keep_image("soft shadow.png", &soft);
    let (soft_near, soft_far) = (penumbra_width(&soft, 0.6), penumbra_width(&soft, 4.5));
    let hard_far = penumbra_width(&hard, 4.5);
    assert!(soft_far > soft_near * 2.0, "wider far from the wall: {soft_far} m against {soft_near} m by its foot");
    assert!(soft_far > hard_far * 2.0, "wider than a hard shadow: {soft_far} m against {hard_far} m");
}

/// A box on a floor 120 m away, beyond the reach of the cascades, seen
/// through a narrow lens under a low sun, with contact shadows on or off.
fn far_box_render(contact: bool) -> Option<Vec<u8>> {
    far_box_render_with(contact, voxear_render::SunShadows::Cascades, 120.0)
}

/// The same `away` metres off, the sun's shadows drawn `sun_shadows`.
fn far_box_render_with(contact: bool, sun_shadows: voxear_render::SunShadows, away: f32) -> Option<Vec<u8>> {
    use voxear_render::{AntiAliasing, AntiAliasingMode, ContactShadows, PostProcess, Sky};
    let mut renderer = sun_renderer(sun_shadows)?;
    let mut world = World::new();
    let camera = Camera { fov_y_degrees: 4.0 * 120.0 / away, ..Camera::default() };
    let looking = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -20.0, away).normalize());
    world.spawn((camera, Transform::new(Vec3::new(0.0, 20.0, 0.0), looking, Vec3::ONE)));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    let floor = Transform::new(Vec3::new(0.0, 0.0, away), Quat::IDENTITY, Vec3::splat(40.0));
    world.spawn((MeshRenderer::new(plane, material), floor));
    world.spawn((MeshRenderer::new(cube, material), Transform::from_position(Vec3::new(0.0, 0.5, away))));
    // Low, from the left, so the box's shadow falls to its right on screen.
    let towards_sun = Vec3::new(-1.0, 0.5, 0.0).normalize();
    world.spawn((Light::directional(Vec3::ONE, 2.0), Transform::new(Vec3::ZERO, Quat::from_rotation_arc(Vec3::Z, -towards_sun), Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    // No sharpening, which rings round any new dark edge.
    let anti_aliasing = AntiAliasing { sharpness: 0.0, ..anti_aliasing };
    let contact_shadows = ContactShadows { enabled: contact, length: 1.5, thickness: 1.0, steps: 24 };
    let mut post = PostProcess { anti_aliasing, contact_shadows, ..PostProcess::neutral() };
    post.ambient_occlusion.enabled = false;
    world.insert_resource(post);
    run(&mut renderer, &world, &mut 0.0, 12);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn virtual_shadows_reach_a_box_six_hundred_metres_off_where_cascades_do_not() {
    use voxear_render::SunShadows;
    let (Some(cascades), Some(pages)) = (
        far_box_render_with(false, SunShadows::Cascades, 600.0),
        far_box_render_with(false, SunShadows::Virtual, 600.0),
    ) else {
        return;
    };
    keep_image("far box, cascades.png", &cascades);
    keep_image("far box, virtual shadows.png", &pages);
    let darker: Vec<usize> = (0..640 * 360)
        .filter(|&i| {
            let (a, b) = (&cascades[i * 4..i * 4 + 3], &pages[i * 4..i * 4 + 3]);
            a.iter().zip(b).map(|(a, b)| i32::from(*a) - i32::from(*b)).sum::<i32>() > 30
        })
        .collect();
    // The floor is seen nearly edge on from so far away: the shadow is a strip a pixel or two high, on the box's right.
    assert!(darker.len() > 60, "the box's shadow on the floor: {} pixels darker", darker.len());
    assert!(darker.iter().all(|&i| i % 640 >= 320), "all of it to the box's right, away from the sun");
}

#[test]
fn contact_shadows_darken_the_floor_by_a_box_where_shadow_maps_do_not_reach() {
    let (Some(without), Some(with)) = (far_box_render(false), far_box_render(true)) else { return };
    keep_image("far box without contact shadows.png", &without);
    keep_image("far box with contact shadows.png", &with);
    // The floor just to the box's right, where its shadow falls.
    let darkened = (0..640 * 360).filter(|&i| {
        let (a, b) = (&without[i * 4..i * 4 + 3], &with[i * 4..i * 4 + 3]);
        a.iter().zip(b).map(|(a, b)| i32::from(*a) - i32::from(*b)).sum::<i32>() > 30
    });
    let count = darkened.count();
    // The floor is seen nearly edge on from so far away, so the strip is thin.
    assert!(count > 200, "contact shadows darken part of the floor: {count} pixels");
    let lighter = (0..640 * 360).filter(|&i| {
        let (a, b) = (&without[i * 4..i * 4 + 3], &with[i * 4..i * 4 + 3]);
        a.iter().zip(b).map(|(a, b)| i32::from(*b) - i32::from(*a)).sum::<i32>() > 6
    });
    assert_eq!(lighter.count(), 0, "and lighten nothing");
}

/// A lookup table of `size`, made by `grade` from each colour it holds, in
/// the strip `[post.grading] lut` reads.
fn lut(size: u32, grade: impl Fn([u8; 3]) -> [u8; 3]) -> Vec<u8> {
    let level = |value: u32| ((value * 255 + (size - 1) / 2) / (size - 1)) as u8;
    let mut rgba = Vec::new();
    for green in 0..size {
        for blue in 0..size {
            for red in 0..size {
                let [r, g, b] = grade([level(red), level(green), level(blue)]);
                rgba.extend([r, g, b, 255]);
            }
        }
    }
    rgba
}

/// Coloured cubes on a grey floor in daylight, with `post` and, perhaps, a
/// lookup table and post volumes, the camera at `camera`.
fn graded_render(
    post: voxear_render::PostProcess,
    table: Option<&[u8]>,
    volumes: &[(voxear_render::PostVolume, Transform)],
    camera: Vec3,
) -> Option<Vec<u8>> {
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::new(camera, Quat::from_rotation_x(0.3), Vec3::ONE)));
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let grey = renderer.add_material(&MaterialDesc::default()).unwrap();
    world.spawn((MeshRenderer::new(plane, grey), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(60.0))));
    for (x, colour) in [(-1.5, [0.9, 0.2, 0.2, 1.0]), (0.0, [0.2, 0.8, 0.3, 1.0]), (1.5, [0.2, 0.3, 0.9, 1.0])] {
        let material = renderer.add_material(&MaterialDesc { base_color: colour, ..MaterialDesc::default() }).unwrap();
        let place = Transform::from_position(Vec3::new(x + camera.x, 0.5, camera.z + 5.0));
        world.spawn((MeshRenderer::new(cube, material), place));
    }
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -1.0, 0.5).normalize());
    world.spawn((Light::directional(Vec3::ONE, 2.5), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    for (volume, place) in volumes {
        world.spawn((volume.clone(), *place));
    }
    let mut post = post;
    post.grading.lut = table.map(|rgba| renderer.add_lut(rgba, (rgba.len() as f64 / 4.0).cbrt().round() as u32).unwrap());
    world.insert_resource(post);
    run(&mut renderer, &world, &mut 0.0, 3);
    Some(renderer.read_pixels().unwrap().2)
}

fn steady_post() -> voxear_render::PostProcess {
    use voxear_render::{AntiAliasing, AntiAliasingMode, PostProcess};
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, sharpness: 0.0, ..AntiAliasing::default() };
    PostProcess { anti_aliasing, ..PostProcess::neutral() }
}

/// The largest difference in any channel between two pictures.
fn largest_difference(a: &[u8], b: &[u8]) -> i32 {
    a.iter().zip(b).map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs()).max().unwrap_or(0)
}

#[test]
fn a_lookup_table_grades_the_picture_as_much_as_it_is_asked() {
    let at = Vec3::new(0.0, 1.6, 0.0);
    let neutral = lut(32, |colour| colour);
    let reds = lut(32, |[r, g, b]| [((u32::from(r) + u32::from(g) + u32::from(b)) / 3) as u8, 0, 0]);
    let (Some(plain), Some(through_neutral), Some(red)) = (
        graded_render(steady_post(), None, &[], at),
        graded_render(steady_post(), Some(&neutral), &[], at),
        graded_render(steady_post(), Some(&reds), &[], at),
    ) else {
        return;
    };
    keep_image("graded red.png", &red);
    let off = largest_difference(&plain, &through_neutral);
    assert!(off <= 3, "a neutral table changes nothing but rounding: {off}");
    let green_left = red.chunks_exact(4).map(|pixel| i32::from(pixel[1])).max().unwrap();
    assert!(green_left <= 2, "everything is red: green reaches {green_left}");

    let mut half = steady_post();
    half.grading.lut_contribution = 0.5;
    let Some(halfway) = graded_render(half, Some(&reds), &[], at) else { return };
    let pixel = (320, 250);
    let (a, b, c) = (rgb_at(&plain, pixel)[1], rgb_at(&halfway, pixel)[1], rgb_at(&red, pixel)[1]);
    assert!(b < a && b > c, "half the table: green {b} between {a} and {c}");
}

#[test]
fn a_post_volume_changes_the_picture_where_the_camera_is_inside_it() {
    use voxear_render::{PostVolume, VolumeShape};
    let grey: toml::Table = toml::from_str("grading = { saturation = 0.0 }").unwrap();
    let volume = PostVolume { shape: VolumeShape::Box, blend_distance: 2.0, overrides: grey, ..PostVolume::default() };
    let room = Transform::new(Vec3::new(0.0, 2.0, 0.0), Quat::IDENTITY, Vec3::new(8.0, 4.0, 8.0));
    let (inside, outside) = (Vec3::new(0.0, 1.6, 0.0), Vec3::new(30.0, 1.6, 0.0));
    let (Some(plain), Some(within), Some(beyond)) = (
        graded_render(steady_post(), None, &[], inside),
        graded_render(steady_post(), None, &[(volume.clone(), room)], inside),
        graded_render(steady_post(), None, &[(volume, room)], outside),
    ) else {
        return;
    };
    keep_image("post volume inside.png", &within);
    let colourful = |pixels: &[u8]| pixels.chunks_exact(4).map(|p| i32::from(p[0].max(p[1]).max(p[2]) - p[0].min(p[1]).min(p[2]))).max().unwrap();
    assert!(colourful(&plain) > 60, "the cubes have colour: {}", colourful(&plain));
    assert!(colourful(&within) <= 3, "inside the volume everything is grey: {}", colourful(&within));
    assert!(colourful(&beyond) > 60, "well outside it, colour is back: {}", colourful(&beyond));
}

/// The coloured cubes after enough frames for TAA to settle, drawn at
/// `scale` of the picture's size, with TAA on or off.
fn upscaled_render(scale: f32, taa: bool) -> Option<Vec<u8>> {
    use voxear_render::{AntiAliasing, AntiAliasingMode};
    let mode = if taa { AntiAliasingMode::Taa } else { AntiAliasingMode::Off };
    let anti_aliasing = AntiAliasing { mode, sharpness: 0.0, render_scale: scale, ..AntiAliasing::default() };
    let post = voxear_render::PostProcess { anti_aliasing, ..steady_post() };
    let mut renderer = renderer()?;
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
    run(&mut renderer, &world, &mut 0.0, 40);
    Some(renderer.read_pixels().unwrap().2)
}

/// The average difference per channel between two pictures.
fn mean_difference(a: &[u8], b: &[u8]) -> f32 {
    let total: i64 = a.iter().zip(b).map(|(a, b)| (i64::from(*a) - i64::from(*b)).abs()).sum();
    total as f32 / a.len() as f32
}

#[test]
fn taa_upscales_a_scene_drawn_at_half_size_close_to_the_full_one() {
    let (Some(full), Some(half)) = (upscaled_render(1.0, true), upscaled_render(0.5, true)) else { return };
    keep_image("taa full size.png", &full);
    keep_image("taa upscaled from half.png", &half);
    let apart = mean_difference(&full, &half);
    assert!(apart < 2.0, "upscaled from a quarter of the pixels, it is close: {apart} apart on average");

    // Without TAA there is nothing to build the picture from, so the scale is not used.
    let (Some(plain), Some(plain_scaled)) = (upscaled_render(1.0, false), upscaled_render(0.5, false)) else { return };
    assert_eq!(mean_difference(&plain, &plain_scaled), 0.0, "without TAA the scene is drawn at full size");
}

/// A white floor seen from above, with a sunlit red wall standing on it
/// along X at z = 1.
fn gi_render(bounce: Bounce) -> Option<Vec<u8>> {
    use voxear_render::Sky;
    let mut renderer = bounce_renderer(bounce)?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::new(LAMP_CAMERA, lamp_camera_rotation(), Vec3::ONE)));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let white = renderer.add_material(&MaterialDesc { base_color: [0.9, 0.9, 0.9, 1.0], ..MaterialDesc::default() }).unwrap();
    let red = renderer.add_material(&MaterialDesc { base_color: [0.9, 0.05, 0.05, 1.0], ..MaterialDesc::default() }).unwrap();
    world.spawn((MeshRenderer::new(plane, white), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(40.0))));
    let wall = Transform::new(Vec3::new(2.0, 1.0, 1.25), Quat::IDENTITY, Vec3::new(3.0, 2.0, 0.5));
    world.spawn((MeshRenderer::new(cube, red), wall));
    // The sun from the open side, low enough to light the wall's face towards the camera's floor.
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -0.6, 0.8).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky::default());
    let mut post = steady_post();
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    post.global_illumination = bounce_settings(bounce);
    world.insert_resource(post);
    // Long enough for every probe to be traced again since the GI warmed up.
    run(&mut renderer, &world, &mut 0.0, 34);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn gi_bounces_a_walls_colour_and_keeps_the_sky_from_behind_it() {
    let (Some(plain), Some(lit)) = (gi_render(Bounce::Off), gi_render(Bounce::Traced)) else { return };
    keep_image("gi off.png", &plain);
    keep_image("gi on.png", &lit);
    // On the floor in front of the red wall's sunlit face, the floor turns redder.
    let near_wall = |pixels: &[u8]| rgb_at(pixels, floor_pixel(Vec3::new(2.0, 0.0, 0.5)));
    let (before, after) = (near_wall(&plain), near_wall(&lit));
    let redness = |rgb: [i32; 3]| rgb[0] - (rgb[1] + rgb[2]) / 2;
    assert!(redness(after) > redness(before) + 6, "the wall's red bounces onto the floor: {after:?} from {before:?}");
    // In the wall's shadow behind it, past where its top hides the floor from above, the wall keeps out
    // some of the sky, which the plain ambient cannot do; the sunlit floor round it gives some back.
    let behind = |pixels: &[u8]| rgb_at(pixels, floor_pixel(Vec3::new(2.0, 0.0, 2.4))).iter().sum::<i32>();
    let open = |pixels: &[u8]| rgb_at(pixels, floor_pixel(Vec3::new(-5.0, 0.0, -3.0))).iter().sum::<i32>();
    assert!(behind(&lit) * 100 < behind(&plain) * 97, "darker behind the wall: {} from {}", behind(&lit), behind(&plain));
    assert!(open(&lit) * 10 > open(&plain) * 8, "out in the open, little changes: {} from {}", open(&lit), open(&plain));
}

/// The pixel the floor at `point` lands on, seen from the lamp camera.
fn floor_pixel(point: Vec3) -> (u32, u32) {
    use voxear_core::math::{Mat4, camera::lh::proj::vulkan};
    let view = Mat4::from_rotation_translation(lamp_camera_rotation(), LAMP_CAMERA).inverse();
    let clip = vulkan::perspective_infinite_reverse(60f32.to_radians(), 640.0 / 360.0, 0.1) * view * point.extend(1.0);
    let (x, y) = (clip.x / clip.w * 0.5 + 0.5, clip.y / clip.w * 0.5 + 0.5);
    ((x * 640.0) as u32, (y * 360.0) as u32)
}

/// A polished floor with a red cube on it, seen from head height, with
/// TAA, after enough frames that reflections have last frame's picture to
/// read, with screen-space reflections on or off.
fn reflection_render(on: bool) -> Option<Vec<u8>> {
    use voxear_render::{AntiAliasing, AntiAliasingMode, Reflections};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 1.0, 0.0), Quat::from_rotation_x(0.25), Vec3::ONE)));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let polished = MaterialDesc { base_color: [0.05, 0.05, 0.05, 1.0], roughness: 0.05, ..MaterialDesc::default() };
    let floor = renderer.add_material(&polished).unwrap();
    let red = renderer.add_material(&MaterialDesc { base_color: [0.9, 0.05, 0.05, 1.0], ..MaterialDesc::default() }).unwrap();
    world.spawn((MeshRenderer::new(plane, floor), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(40.0))));
    world.spawn((MeshRenderer::new(cube, red), Transform::new(Vec3::new(0.0, 0.5, 4.0), Quat::IDENTITY, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -1.0, 0.5).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Taa, sharpness: 0.0, ..AntiAliasing::default() };
    let reflections = Reflections { enabled: on, ..Reflections::default() };
    world.insert_resource(voxear_render::PostProcess { anti_aliasing, reflections, ..steady_post() });
    run(&mut renderer, &world, &mut 0.0, 12);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn a_polished_floor_reflects_what_stands_on_it() {
    let (Some(without), Some(with)) = (reflection_render(false), reflection_render(true)) else { return };
    keep_image("floor without reflections.png", &without);
    keep_image("floor with reflections.png", &with);
    // Just below the cube's foot on screen, the floor mirrors its red front: how much redder than it is
    // green and blue there, on average.
    let redness = |pixels: &[u8]| {
        let patch: Vec<i32> = (200..240)
            .flat_map(|y| (290..350).map(move |x| (x, y)))
            .map(|at| {
                let [r, g, b] = rgb_at(pixels, at);
                r - (g + b) / 2
            })
            .collect();
        patch.iter().sum::<i32>() / patch.len() as i32
    };
    let (red_without, red_with) = (redness(&without), redness(&with));
    assert!(red_with > red_without + 20, "the cube shows in the floor: {red_with} redder there, from {red_without}");
}

/// Where the chrome ball of [`chrome_ball_render`] stands, and how big it is.
const CHROME_BALL: Vec3 = Vec3::new(0.0, 0.9, 0.0);
const CHROME_BALL_RADIUS: f32 = 0.9;

/// A chrome ball on a grey floor between a purple and a blue cube, seen
/// from three metres, after enough frames of TAA that screen-space
/// reflections show what is round it, turned `turn` radians about its
/// upright.
fn chrome_ball_render(turn: f32) -> Option<Vec<u8>> {
    use voxear_render::{AntiAliasing, AntiAliasingMode, Reflections};
    let mut renderer = renderer()?;
    let mut world = World::new();
    let eye = Vec3::new(0.0, 1.6, -3.0);
    let forward = (CHROME_BALL - eye).normalize();
    let looking = Quat::from_rotation_y(forward.x.atan2(forward.z)) * Quat::from_rotation_x(-forward.y.asin());
    world.spawn((Camera::default(), Transform::new(eye, looking, Vec3::ONE)));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let mut material = |base_color: [f32; 4], metallic: f32, roughness: f32| {
        renderer.add_material(&MaterialDesc { base_color, metallic, roughness, ..MaterialDesc::default() }).unwrap()
    };
    let (grey, purple, blue) = (
        material([0.42, 0.44, 0.46, 1.0], 0.0, 0.9),
        material([0.55, 0.36, 0.96, 1.0], 0.0, 0.35),
        material([0.24, 0.62, 0.98, 1.0], 0.0, 0.5),
    );
    let chrome = material([0.95, 0.93, 0.9, 1.0], 1.0, 0.05);
    world.spawn((MeshRenderer::new(plane, grey), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(30.0))));
    for (x, colour) in [(-2.2, purple), (2.2, blue)] {
        let place = Transform::new(Vec3::new(x, 0.75, -0.5), Quat::IDENTITY, Vec3::splat(1.5));
        world.spawn((MeshRenderer::new(cube, colour), place));
    }
    let ball = Transform::new(CHROME_BALL, Quat::from_rotation_y(turn), Vec3::splat(2.0 * CHROME_BALL_RADIUS));
    world.spawn((MeshRenderer::new(sphere, chrome), ball));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -1.0, 0.5).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Taa, sharpness: 0.0, ..AntiAliasing::default() };
    let reflections = Reflections { enabled: true, ..Reflections::default() };
    let mut post = voxear_render::PostProcess { anti_aliasing, reflections, ..steady_post() };
    post.ambient_occlusion.enabled = false;
    world.insert_resource(post);
    run(&mut renderer, &world, &mut 0.0, 12);
    Some(renderer.read_pixels().unwrap().2)
}

/// The pixels within `share` of a ball's radius of its centre on screen, at
/// the middle of a 640×360 picture whose camera looks at it from `distance`.
fn ball_pixels(distance: f32, radius: f32, share: f32) -> Vec<(u32, u32)> {
    let pixels_per_unit = 180.0 / 30f32.to_radians().tan();
    let across = pixels_per_unit * (radius / distance).asin().tan() * share;
    let reach = across.ceil() as i32;
    (-reach..=reach)
        .flat_map(|y| (-reach..=reach).map(move |x| (x, y)))
        .filter(|&(x, y)| ((x * x + y * y) as f32) < across * across)
        .map(|(x, y)| ((320 + x) as u32, (180 + y) as u32))
        .collect()
}

#[test]
fn a_chrome_ball_mirrors_its_surroundings_smoothly_not_triangle_by_triangle() {
    // Turned by half the width of one of its triangles, a smooth ball mirrors the same; one whose reflections are
    // traced from its flat triangles shows each as a block of one colour, and the blocks move as it turns.
    let half_a_triangle = std::f32::consts::PI / 64.0;
    let (Some(still), Some(turned)) = (chrome_ball_render(0.0), chrome_ball_render(half_a_triangle)) else { return };
    keep_image("chrome ball.png", &still);
    keep_image("chrome ball turned.png", &turned);
    let distance = Vec3::new(0.0, 1.6, -3.0).distance(CHROME_BALL);
    let ball = ball_pixels(distance, CHROME_BALL_RADIUS, 0.85);
    let moved = |at: &(u32, u32)| {
        let (a, b) = (rgb_at(&still, *at), rgb_at(&turned, *at));
        (0..3).map(|c| a[c].abs_diff(b[c])).sum::<u32>() > 24
    };
    let changed = ball.iter().filter(|at| moved(at)).count();
    assert!(changed * 100 < ball.len(), "{changed} of the ball's {} pixels changed as it turned", ball.len());
}

#[test]
fn a_lod_crossfade_leaves_no_dark_patches_of_ambient_occlusion() {
    // A matte ball alone in the sky, which nothing occludes, seen through ambient occlusion's debug view.
    let options = ViewOptions { debug_view: voxear_render::DEBUG_VIEW_AMBIENT_OCCLUSION, ..ViewOptions::default() };
    let Some(mut renderer) = renderer_culling(Meshlets::Compute, options) else { return };
    let mut world = World::new();
    let camera = world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 0.0, -3.0))));
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    world.spawn((MeshRenderer::new(sphere, material), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(3.0))));
    let mut time = 0.0;
    let near = run(&mut renderer, &world, &mut time, 4);
    assert!(near.lods[0] > 0 && near.fade_draws == 0, "{near:?}");

    // Backing away until it crossfades to a simpler LOD, and a few frames into the fade, where the depth is
    // either LOD's, pixel by pixel.
    let mut distance = 3.0;
    while run(&mut renderer, &world, &mut time, 0).fade_draws == 0 {
        distance += 0.05;
        assert!(distance < 12.0, "the ball never changed LOD");
        world.get_mut::<Transform>(camera).unwrap().position = Vec3::new(0.0, 0.0, -distance);
    }
    let fading = run(&mut renderer, &world, &mut time, 4);
    assert!(fading.fade_draws > 0, "{fading:?}");
    let pixels = renderer.read_pixels().unwrap().2;
    keep_image("lod crossfade ao.png", &pixels);
    let ball = ball_pixels(distance, 1.5, 0.85);
    let darkened = ball.iter().filter(|&&at| rgb_at(&pixels, at)[0] < 245).count();
    assert!(darkened * 200 < ball.len(), "{darkened} of the ball's {} pixels are occluded", ball.len());
}

/// A chrome ball three metres ahead of a camera with GI off, and a red cube
/// behind the camera, out of view, lit by a sun from beyond the ball, after
/// enough frames of TAA for reflections; its rays traced in software when
/// `software`, so reflections fall back to the screen.
fn mirror_behind_render(software: bool) -> Option<Vec<u8>> {
    use voxear_render::{AntiAliasing, AntiAliasingMode, Reflections};
    let mut renderer = renderer_with(&RendererSettings { software_rays: software, ..Default::default() })?;
    if !software && !renderer.gpu().ray_tracing {
        eprintln!("skipping the ray-traced reflections: this GPU has no ray tracing");
        return None;
    }
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 0.9, -3.0))));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let mut material = |base_color: [f32; 4], metallic: f32, roughness: f32| {
        renderer.add_material(&MaterialDesc { base_color, metallic, roughness, ..MaterialDesc::default() }).unwrap()
    };
    let (grey, red, chrome) = (
        material([0.42, 0.44, 0.46, 1.0], 0.0, 0.9),
        material([0.9, 0.05, 0.05, 1.0], 0.0, 0.5),
        material([0.95, 0.93, 0.9, 1.0], 1.0, 0.05),
    );
    world.spawn((MeshRenderer::new(plane, grey), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(30.0))));
    let place = |position: Vec3, size: f32| Transform::new(position, Quat::IDENTITY, Vec3::splat(size));
    world.spawn((MeshRenderer::new(cube, red), place(Vec3::new(0.0, 1.5, -6.0), 3.0)));
    world.spawn((MeshRenderer::new(sphere, chrome), place(Vec3::new(0.0, 0.9, 0.0), 1.8)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -1.0, -0.5).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Taa, sharpness: 0.0, ..AntiAliasing::default() };
    let reflections = Reflections { enabled: true, ..Reflections::default() };
    world.insert_resource(voxear_render::PostProcess { anti_aliasing, reflections, ..steady_post() });
    run(&mut renderer, &world, &mut 0.0, 12);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn without_gi_a_chrome_ball_still_mirrors_what_is_behind_the_camera() {
    let (Some(traced), Some(on_screen)) = (mirror_behind_render(false), mirror_behind_render(true)) else { return };
    keep_image("mirror behind traced.png", &traced);
    keep_image("mirror behind on screen.png", &on_screen);
    // The middle of the ball looks straight back past the camera, at the red cube.
    let redness = |pixels: &[u8]| {
        let patch = ball_pixels(3.0, 0.9, 0.2);
        let sum: i32 = patch.iter().map(|&at| rgb_at(pixels, at)).map(|[r, g, b]| r - (g + b) / 2).sum();
        sum / patch.len() as i32
    };
    let (traced_red, screen_red) = (redness(&traced), redness(&on_screen));
    assert!(traced_red > 40, "traced, the ball shows the red cube behind the camera: {traced_red} redder");
    assert!(screen_red < 10, "the screen holds no such cube: {screen_red} redder");
}

#[test]
fn under_taa_a_lod_crossfade_blends_rather_than_leaving_a_dither_pattern() {
    use voxear_render::{AntiAliasing, AntiAliasingMode, PostProcess};
    // A white ball against the sky, close up, at its most detailed LOD.
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 0.0, -4.0))));
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    world.spawn((MeshRenderer::new(sphere, material), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(3.0))));
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Taa, sharpness: 0.0, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..steady_post() });
    let mut time = 0.0;
    run(&mut renderer, &world, &mut time, 20);
    let settled = renderer.read_pixels().unwrap().2;

    // Sent to its simplest LOD, whose few flat sides lie well inside the round one's outline, and half way through
    // the quarter-second fade: in the ring between the two outlines, a dither held still stippled sky and ball.
    renderer.set_view_options(ViewOptions { lod_threshold: 256.0, ..ViewOptions::default() });
    let fading = run(&mut renderer, &world, &mut time, 6);
    assert!(fading.fade_draws > 0, "{fading:?}");
    let blending = renderer.read_pixels().unwrap().2;
    keep_image("crossfade under taa.png", &blending);
    let inner: std::collections::HashSet<_> = ball_pixels(4.0, 1.5, 0.8).into_iter().collect();
    let ring: Vec<_> = ball_pixels(4.0, 1.5, 0.97).into_iter().filter(|at| !inner.contains(at)).collect();
    // How much each pixel of the ring differs from the mean of the four beside it.
    let grain = |pixels: &[u8]| {
        let grey = |x: u32, y: u32| rgb_at(pixels, (x, y)).iter().sum::<i32>();
        let off = |&(x, y): &(u32, u32)| {
            let around = grey(x - 1, y) + grey(x + 1, y) + grey(x, y - 1) + grey(x, y + 1);
            i64::from((4 * grey(x, y) - around).abs())
        };
        ring.iter().map(off).sum::<i64>()
    };
    let (still, faded) = (grain(&settled), grain(&blending));
    assert!(faded * 10 < still * 18, "as grainy as {faded} half way through the fade, from {still} before it");
}

/// The lamp camera's floor under a sun 40 degrees from straight down, a
/// tall wall's shadow falling along +X from where it ends at z = 0, with
/// `light` as the sun and, perhaps, a look's `sun_look` over it.
fn shadow_tint_render(light: Light, sun_look: Option<voxear_render::SunLook>) -> Option<Vec<u8>> {
    use voxear_render::Sky;
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::new(LAMP_CAMERA, lamp_camera_rotation(), Vec3::ONE)));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let material = renderer.add_material(&MaterialDesc::default()).unwrap();
    world.spawn((MeshRenderer::new(plane, material), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(40.0))));
    let wall = Transform::new(Vec3::new(0.0, 3.0, -5.0), Quat::IDENTITY, Vec3::new(0.5, 6.0, 10.0));
    world.spawn((MeshRenderer::new(cube, material), wall));
    let towards_sun = Vec3::new(-40f32.to_radians().sin(), 40f32.to_radians().cos(), 0.0);
    world.spawn((light, Transform::new(Vec3::ZERO, Quat::from_rotation_arc(Vec3::Z, -towards_sun), Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    if let Some(look) = sun_look {
        world.insert_resource(look);
    }
    let mut post = steady_post();
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    world.insert_resource(post);
    run(&mut renderer, &world, &mut 0.0, 3);
    Some(renderer.read_pixels().unwrap().2)
}

/// In the wall's shadow, and out in the sun.
const IN_SHADOW: Vec3 = Vec3::new(2.0, 0.0, -2.5);
const IN_SUN: Vec3 = Vec3::new(2.0, 0.0, 2.5);

#[test]
fn a_shadow_tint_colours_shade_far_more_than_sunlit_ground() {
    let plain = Light::directional(Vec3::ONE, 2.0);
    let tinted = Light { shadow_tint: Vec3::new(0.4, 0.05, 0.3), ..plain };
    let (Some(before), Some(after)) = (shadow_tint_render(plain, None), shadow_tint_render(tinted, None)) else {
        return;
    };
    keep_image("shadow untinted.png", &before);
    keep_image("shadow tinted.png", &after);
    let (shade_before, shade_after) = (rgb_at(&before, floor_pixel(IN_SHADOW)), rgb_at(&after, floor_pixel(IN_SHADOW)));
    let purpleness = |rgb: [i32; 3]| rgb[0] + rgb[2] - 2 * rgb[1];
    assert!(purpleness(shade_after) > purpleness(shade_before) + 10, "{shade_after:?} from {shade_before:?}");
    // The sun at an angle leaves a little of the tint on lit ground too, as the light turns away.
    let (sun_before, sun_after) = (rgb_at(&before, floor_pixel(IN_SUN)), rgb_at(&after, floor_pixel(IN_SUN)));
    let (in_sun, in_shade) = (purpleness(sun_after) - purpleness(sun_before), purpleness(shade_after) - purpleness(shade_before));
    assert!(in_sun * 3 < in_shade, "the sunlit floor changes far less: {sun_after:?} from {sun_before:?}");
}

#[test]
fn a_sun_look_colours_the_sun_and_tints_its_shadows() {
    use voxear_render::SunLook;
    let light = Light::directional(Vec3::ONE, 2.0);
    let look = SunLook {
        tint: Vec3::new(1.0, 0.6, 0.3),
        strength: 1.0,
        softness: 0.5,
        shadow_tint: Vec3::new(0.0, 0.0, 0.4),
        shadow_distance: voxear_render::SHADOW_DISTANCE,
        shadow_split: voxear_render::SHADOW_SPLIT,
        canopy: 0.0,
        sun_shadows: voxear_render::SunShadows::Virtual,
        lamp_shadows: voxear_render::LampShadows::Virtual,
    };
    let (Some(before), Some(after)) = (shadow_tint_render(light, None), shadow_tint_render(light, Some(look))) else {
        return;
    };
    let warmth = |rgb: [i32; 3]| rgb[0] - rgb[2];
    let (sun_before, sun_after) = (rgb_at(&before, floor_pixel(IN_SUN)), rgb_at(&after, floor_pixel(IN_SUN)));
    assert!(warmth(sun_after) > warmth(sun_before) + 20, "the sun turns warm: {sun_after:?} from {sun_before:?}");
    let (shade_before, shade_after) = (rgb_at(&before, floor_pixel(IN_SHADOW)), rgb_at(&after, floor_pixel(IN_SHADOW)));
    assert!(warmth(shade_after) < warmth(shade_before) - 5, "and its shadows blue: {shade_after:?} from {shade_before:?}");
}

/// A thin green panel standing between the camera and a low sun, seen from
/// its shaded side, lit as leaves are or as a plain surface.
fn backlit_panel_render(foliage: bool) -> Option<Vec<u8>> {
    use voxear_render::Sky;
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 1.0, -4.0), Quat::IDENTITY, Vec3::ONE)));
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let leaf = MaterialDesc { base_color: [0.2, 0.6, 0.1, 1.0], foliage, ..MaterialDesc::default() };
    let material = renderer.add_material(&leaf).unwrap();
    world.spawn((MeshRenderer::new(cube, material), Transform::new(Vec3::new(0.0, 1.0, 0.0), Quat::IDENTITY, Vec3::new(4.0, 3.0, 0.05))));
    // Low, ahead of the camera, behind the panel.
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -0.2, -1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    let mut post = steady_post();
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    world.insert_resource(post);
    run(&mut renderer, &world, &mut 0.0, 3);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn foliage_lets_the_sun_through_from_behind() {
    let (Some(plain), Some(leaf)) = (backlit_panel_render(false), backlit_panel_render(true)) else { return };
    keep_image("backlit panel.png", &plain);
    keep_image("backlit leaf.png", &leaf);
    let (before, after) = (rgb_at(&plain, (320, 180)), rgb_at(&leaf, (320, 180)));
    assert!(after[1] > before[1] + 20, "the leaf glows green against the sun: {after:?} from {before:?}");
    assert!(after[1] > after[0] && after[1] > after[2], "in its own colour: {after:?}");
}

/// A bright white sphere on black with bloom tinted `tint`.
fn bloom_render(tint: [f32; 3]) -> Option<Vec<u8>> {
    use voxear_render::{Bloom, Sky};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 0.0, -5.0))));
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let glowing = MaterialDesc { base_color: [0.0, 0.0, 0.0, 1.0], emissive: [40.0; 3], ..MaterialDesc::default() };
    let material = renderer.add_material(&glowing).unwrap();
    world.spawn((MeshRenderer::new(sphere, material), Transform::from_position(Vec3::ZERO)));
    world.insert_resource(Sky { ambient: 0.0, ..Sky::default() });
    let mut post = steady_post();
    post.bloom = Bloom { enabled: true, intensity: 0.2, tint, ..Bloom::default() };
    world.insert_resource(post);
    run(&mut renderer, &world, &mut 0.0, 3);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn a_bloom_tint_colours_the_glow_but_not_the_light() {
    let (Some(white), Some(gold)) = (bloom_render([1.0; 3]), bloom_render([1.0, 0.7, 0.2])) else { return };
    keep_image("bloom white.png", &white);
    keep_image("bloom gold.png", &gold);
    // Beside the sphere, where only its glow reaches.
    let (glow_white, glow_gold) = (rgb_at(&white, (420, 180)), rgb_at(&gold, (420, 180)));
    assert!(glow_white[0] > 5, "the glow reaches out: {glow_white:?}");
    assert!(glow_gold[0] - glow_gold[2] > glow_white[0] - glow_white[2] + 5, "{glow_gold:?} from {glow_white:?}");
}

/// How a test scene's light bounces.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Bounce {
    Off,
    /// Probes whose rays are traced by the GPU's ray tracing.
    Traced,
    /// The same probes, their rays traced in a compute shader.
    Software,
}

/// A renderer for `bounce`, or none where this GPU cannot trace rays.
fn bounce_renderer(bounce: Bounce) -> Option<Renderer> {
    let renderer = renderer_with(&RendererSettings { software_rays: bounce == Bounce::Software, ..Default::default() })?;
    if bounce == Bounce::Traced && !renderer.gpu().ray_tracing {
        eprintln!("skipping the ray-traced scene: this GPU has no ray tracing");
        return None;
    }
    Some(renderer)
}

/// The GI settings for `bounce`.
fn bounce_settings(bounce: Bounce) -> voxear_render::GlobalIllumination {
    voxear_render::GlobalIllumination {
        enabled: bounce != Bounce::Off,
        probe_spacing: 0.5,
        ..Default::default()
    }
}

/// A white floor seen from head height, looking along +Z and a little
/// down, with a red wall standing behind the camera, out of view, lit by a
/// sun ahead, under a dim sky so bounced light shows as it does indoors.
fn wall_behind_render(bounce: Bounce) -> Option<Vec<u8>> {
    wall_behind_cut_out(bounce, None)
}

/// The wall-behind scene, its wall cut out where its picture's alpha, all
/// `alpha` over, is below a half.
fn wall_behind_cut_out(bounce: Bounce, alpha: Option<u8>) -> Option<Vec<u8>> {
    use voxear_render::Sky;
    let mut renderer = bounce_renderer(bounce)?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 1.5, 0.0), Quat::from_rotation_x(0.6), Vec3::ONE)));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let white = renderer.add_material(&MaterialDesc { base_color: [0.9, 0.9, 0.9, 1.0], ..MaterialDesc::default() }).unwrap();
    let picture = alpha.map(|alpha| {
        let rgba: Vec<u8> = (0..16).flat_map(|_| [255, 255, 255, alpha]).collect();
        let source = voxear_render::TextureSource { name: "holes", width: 4, height: 4, rgba: &rgba, srgb: true };
        renderer.add_texture(&source).unwrap()
    });
    let red = MaterialDesc {
        base_color: [0.9, 0.05, 0.05, 1.0],
        base_color_texture: picture,
        alpha_cutoff: alpha.map(|_| 0.5),
        ..MaterialDesc::default()
    };
    let red = renderer.add_material(&red).unwrap();
    world.spawn((MeshRenderer::new(plane, white), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(40.0))));
    let wall = Transform::new(Vec3::new(0.0, 2.0, -1.0), Quat::IDENTITY, Vec3::new(8.0, 4.0, 0.5));
    world.spawn((MeshRenderer::new(cube, red), wall));
    // Ahead of the camera and low, lighting the wall's face towards the floor in view, and the floor little.
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -0.25, -1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.2, ..Sky::default() });
    let mut post = steady_post();
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    post.global_illumination = bounce_settings(bounce);
    world.insert_resource(post);
    // Long enough for every probe to be traced again since the GI warmed up.
    run(&mut renderer, &world, &mut 0.0, 34);
    Some(renderer.read_pixels().unwrap().2)
}

/// When in the day the courtyard below is lit.
#[derive(Clone, Copy, Debug, PartialEq)]
enum TimeOfDay {
    Dawn,
    Morning,
    Noon,
    Dusk,
    Midnight,
}

impl TimeOfDay {
    /// The light the sky's sun (or at midnight, the moon) comes from: its
    /// height above the horizon and its bearing from +Z towards +X, in
    /// degrees, its colour and its strength.
    fn light(self) -> (f32, f32, Vec3, f32) {
        match self {
            TimeOfDay::Dawn => (3.0, 120.0, Vec3::ONE, 3.0),
            TimeOfDay::Morning => (25.0, 140.0, Vec3::ONE, 3.0),
            TimeOfDay::Noon => (70.0, 180.0, Vec3::ONE, 3.0),
            TimeOfDay::Dusk => (3.0, 240.0, Vec3::ONE, 3.0),
            TimeOfDay::Midnight => (40.0, 200.0, Vec3::new(0.6, 0.7, 1.0), 0.06),
        }
    }
}

/// A courtyard of pale stone, ten metres across, walled on three sides and
/// open to the south, with a roofed walk along its north wall and a post in
/// its middle, seen from the south; lit by the atmosphere's sun at `time`
/// (or the moon), perhaps with torches under the walk, GI on or off, and
/// `post` for the exposure.
fn courtyard_render(time: TimeOfDay, torches: bool, gi: bool, post: voxear_render::PostProcess) -> Option<Vec<u8>> {
    use voxear_render::{GlobalIllumination, Sky, SkyMode};
    let mut renderer = renderer()?;
    let mut world = World::new();
    let looking = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -0.35, 1.0).normalize());
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 3.0, -8.0), looking, Vec3::ONE)));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let stone = renderer.add_material(&MaterialDesc { base_color: [0.7, 0.66, 0.6, 1.0], ..MaterialDesc::default() }).unwrap();
    world.spawn((MeshRenderer::new(plane, stone), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(60.0))));
    let block = |position: Vec3, scale: Vec3| (MeshRenderer::new(cube, stone), Transform::new(position, Quat::IDENTITY, scale));
    world.spawn(block(Vec3::new(0.0, 3.0, 5.25), Vec3::new(11.0, 6.0, 0.5)));
    world.spawn(block(Vec3::new(5.25, 3.0, 0.0), Vec3::new(0.5, 6.0, 11.0)));
    world.spawn(block(Vec3::new(-5.25, 3.0, 0.0), Vec3::new(0.5, 6.0, 11.0)));
    world.spawn(block(Vec3::new(0.0, 3.1, 4.0), Vec3::new(10.0, 0.2, 2.0)));
    world.spawn(block(Vec3::new(0.0, 1.5, 0.0), Vec3::new(1.0, 3.0, 1.0)));
    let (elevation, bearing, colour, strength) = time.light();
    let (e, b) = (elevation.to_radians(), bearing.to_radians());
    let towards = Vec3::new(e.cos() * b.sin(), e.sin(), e.cos() * b.cos());
    world.spawn((Light::directional(colour, strength), Transform::new(Vec3::ZERO, Quat::from_rotation_arc(Vec3::Z, -towards), Vec3::ONE)));
    if torches {
        for x in [-3.0, 0.0, 3.0] {
            let torch = Light::point(Vec3::new(1.0, 0.55, 0.2), 6.0, 4.0);
            world.spawn((torch, Transform::from_position(Vec3::new(x, 2.0, 4.6))));
        }
    }
    world.insert_resource(Sky { mode: SkyMode::Atmosphere, ..Sky::default() });
    let mut post = post;
    post.contact_shadows.enabled = false;
    post.global_illumination = GlobalIllumination { enabled: gi, probe_spacing: 0.5, ..GlobalIllumination::default() };
    world.insert_resource(post);
    run(&mut renderer, &world, &mut 0.0, 34);
    Some(renderer.read_pixels().unwrap().2)
}

/// How bright a picture is on average, from 0 to 255.
fn mean_brightness(pixels: &[u8]) -> f32 {
    let total: u64 = pixels.chunks(4).map(|p| u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2])).sum();
    total as f32 / (pixels.len() / 4 * 3) as f32
}

/// How much redder than blue a patch round `at` is, against how bright it is.
fn warmth(pixels: &[u8], (x, y): (u32, u32)) -> f32 {
    let (mut red, mut blue, mut all) = (0, 0, 0);
    for dy in 0..8 {
        for dx in 0..8 {
            let [r, g, b] = rgb_at(pixels, (x + dx, y + dy));
            (red, blue, all) = (red + r, blue + b, all + r + g + b);
        }
    }
    (red - blue) as f32 / all.max(1) as f32
}

/// How much redder than blue a whole picture is, against how bright it is.
fn picture_warmth(pixels: &[u8]) -> f32 {
    let (mut red, mut blue, mut all) = (0i64, 0i64, 0i64);
    for p in pixels.chunks(4) {
        let [r, g, b] = [p[0], p[1], p[2]].map(i64::from);
        (red, blue, all) = (red + r, blue + b, all + r + g + b);
    }
    (red - blue) as f32 / all.max(1) as f32
}

#[test]
fn the_courtyard_brightens_from_dawn_to_noon_and_darkens_through_dusk_to_midnight() {
    use TimeOfDay::*;
    let Some(_) = renderer() else { return };
    let render = |time| courtyard_render(time, false, true, steady_post()).unwrap();
    let pictures = [Dawn, Morning, Noon, Dusk, Midnight].map(|time| (time, render(time)));
    for (time, pixels) in &pictures {
        keep_image(&format!("courtyard {time:?}.png"), pixels);
    }
    let [dawn, morning, noon, dusk, midnight] = pictures.each_ref().map(|(_, pixels)| mean_brightness(pixels));
    assert!(noon > morning && morning > dawn, "brighter as the sun climbs: {dawn:.0}, {morning:.0}, {noon:.0}");
    assert!(noon > dusk, "darker as it sets: {noon:.0} to {dusk:.0}");
    assert!((dawn - dusk).abs() < dawn * 0.25, "dawn and dusk mirror each other: {dawn:.0} and {dusk:.0}");
    assert!(midnight * 4.0 < dusk, "midnight, under the moon, far darker than dusk: {midnight:.0} against {dusk:.0}");
}

#[test]
fn a_low_sun_lights_walls_warmer_than_the_noon_sun() {
    use TimeOfDay::*;
    let Some(_) = renderer() else { return };
    let render = |time| courtyard_render(time, false, true, steady_post()).unwrap();
    let (dawn, noon, dusk) = (render(Dawn), render(Noon), render(Dusk));
    // Dawn lights the west wall, on the left, and dusk the east wall, on the right.
    let (left, right) = ((30, 100), (600, 100));
    let (dawn_left, noon_left) = (warmth(&dawn, left), warmth(&noon, left));
    let (dusk_right, noon_right) = (warmth(&dusk, right), warmth(&noon, right));
    assert!(dawn_left > noon_left + 0.15, "dawn's light is redder: {dawn_left:.2} against noon's {noon_left:.2}");
    assert!(dusk_right > noon_right + 0.15, "and dusk's: {dusk_right:.2} against noon's {noon_right:.2}");
}

#[test]
fn torches_light_the_night_warm_and_their_light_bounces_with_gi() {
    let Some(_) = renderer() else { return };
    let render = |torches, gi| courtyard_render(TimeOfDay::Midnight, torches, gi, steady_post()).unwrap();
    let (moonlit, plain, bounced) = (render(false, true), render(true, false), render(true, true));
    keep_image("courtyard torches without gi.png", &plain);
    keep_image("courtyard torches with gi.png", &bounced);
    let (cold, warm) = (picture_warmth(&moonlit), picture_warmth(&bounced));
    assert!(warm > cold + 0.1, "torchlight warms the night: {warm:.2} against the moon's {cold:.2}");
    let (direct, with_bounce) = (mean_brightness(&plain), mean_brightness(&bounced));
    assert!(with_bounce > direct * 1.2, "their light bounces off the walk onto the walls: {with_bounce:.0} from {direct:.0}");
}

#[test]
fn auto_exposure_keeps_midnight_darker_than_noon() {
    let Some(_) = renderer() else { return };
    let render = |time| courtyard_render(time, false, true, voxear_render::PostProcess::default()).unwrap();
    let (noon, midnight) = (mean_brightness(&render(TimeOfDay::Noon)), mean_brightness(&render(TimeOfDay::Midnight)));
    assert!(midnight * 3.0 < noon, "the eye adapts, but night stays night: {midnight:.0} against {noon:.0}");
}

/// The sky seen looking up at the moon or the sun 40 degrees high,
/// under the atmosphere or a dark gradient, with auto exposure as a scene
/// has it.
fn night_sky_render(body: voxear_render::SkyBody, atmosphere: bool) -> Option<Vec<u8>> {
    use voxear_render::{Sky, SkyMode};
    let mut renderer = renderer()?;
    let mut world = World::new();
    let towards = Vec3::new(0.0, 40f32.to_radians().sin(), 40f32.to_radians().cos());
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 1.7, 0.0), Quat::from_rotation_arc(Vec3::Z, towards), Vec3::ONE)));
    // The moon as games make it, bright enough to see by; the sun as by day.
    let light = match body {
        voxear_render::SkyBody::Moon => Light { body, ..Light::directional(Vec3::new(0.6, 0.7, 1.0), 0.15) },
        voxear_render::SkyBody::Sun => Light::directional(Vec3::ONE, 3.0),
    };
    world.spawn((light, Transform::new(Vec3::ZERO, Quat::from_rotation_arc(Vec3::Z, -towards), Vec3::ONE)));
    let sky = match atmosphere {
        true => Sky { mode: SkyMode::Atmosphere, ..Sky::default() },
        false => Sky {
            zenith: Vec3::new(0.002, 0.003, 0.008),
            horizon: Vec3::new(0.004, 0.005, 0.01),
            ground: Vec3::splat(0.002),
            ..Sky::default()
        },
    };
    world.insert_resource(sky);
    let anti_aliasing = voxear_render::AntiAliasing { mode: voxear_render::AntiAliasingMode::Off, ..Default::default() };
    world.insert_resource(voxear_render::PostProcess { anti_aliasing, ..Default::default() });
    run(&mut renderer, &world, &mut 0.0, 30);
    Some(renderer.read_pixels().unwrap().2)
}

/// Pixels in the picture's top third far brighter than the sky round them: stars.
fn star_count(pixels: &[u8]) -> usize {
    let bright = |at| rgb_at(pixels, at).iter().sum::<i32>();
    (2..118u32)
        .flat_map(|y| (2..638u32).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let around = (bright((x - 2, y)) + bright((x + 2, y)) + bright((x, y - 2)) + bright((x, y + 2))) / 4;
            bright((x, y)) > around + 60 && bright((x, y)) >= bright((x + 1, y)) && bright((x, y)) >= bright((x, y + 1))
        })
        .count()
}

#[test]
fn under_the_moon_the_sky_is_dark_with_stars_and_the_moons_disc() {
    use voxear_render::SkyBody;
    let (Some(moonlit), Some(sunlit)) = (night_sky_render(SkyBody::Moon, true), night_sky_render(SkyBody::Sun, true))
    else {
        return;
    };
    keep_image("night sky moon.png", &moonlit);
    keep_image("night sky sun.png", &sunlit);
    let sky = |pixels: &[u8]| mean_brightness(&pixels[..640 * 100 * 4]);
    assert!(star_count(&moonlit) > 5, "stars show under the moon: {}", star_count(&moonlit));
    assert_eq!(star_count(&sunlit), 0, "but not in a day sky");
    // Looking straight at it, the moon's disc lies in the middle of the picture, far brighter than the sky.
    let moon = rgb_at(&moonlit, (320, 180)).iter().sum::<i32>() as f32 / 3.0;
    assert!(moon > sky(&moonlit) * 3.0 + 60.0, "the moon's disc shows: {moon:.0} against the sky's {:.0}", sky(&moonlit));
    assert!(sky(&moonlit) < sky(&sunlit) / 2.0, "the night sky is darker: {:.0} against {:.0}", sky(&moonlit), sky(&sunlit));
    let Some(gradient) = night_sky_render(SkyBody::Moon, false) else { return };
    assert!(star_count(&gradient) > 5, "and over a dark gradient sky too");
}


/// A closed box of walls, floor and roof, three metres inside each way,
/// under a bright sun and sky, seen from inside. Nothing outside can light
/// the inside.
fn sealed_box_render(bounce: Bounce) -> Option<Vec<u8>> {
    use voxear_render::Sky;
    let mut renderer = bounce_renderer(bounce)?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 1.5, -1.0), Quat::IDENTITY, Vec3::ONE)));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let pale = renderer.add_material(&MaterialDesc { base_color: [0.8, 0.8, 0.8, 1.0], ..MaterialDesc::default() }).unwrap();
    world.spawn((MeshRenderer::new(plane, pale), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(60.0))));
    let slab = |position: Vec3, scale: Vec3| (MeshRenderer::new(cube, pale), Transform::new(position, Quat::IDENTITY, scale));
    world.spawn(slab(Vec3::new(0.0, 1.5, 1.75), Vec3::new(4.0, 3.0, 0.5)));
    world.spawn(slab(Vec3::new(0.0, 1.5, -1.75), Vec3::new(4.0, 3.0, 0.5)));
    world.spawn(slab(Vec3::new(1.75, 1.5, 0.0), Vec3::new(0.5, 3.0, 4.0)));
    world.spawn(slab(Vec3::new(-1.75, 1.5, 0.0), Vec3::new(0.5, 3.0, 4.0)));
    world.spawn(slab(Vec3::new(0.0, 3.25, 0.0), Vec3::new(4.0, 0.5, 4.0)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.8, 0.5).normalize());
    world.spawn((Light::directional(Vec3::ONE, 8.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky::default());
    let mut post = steady_post();
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    post.global_illumination = bounce_settings(bounce);
    world.insert_resource(post);
    run(&mut renderer, &world, &mut 0.0, 30);
    Some(renderer.read_pixels().unwrap().2)
}

/// Checks that nothing lights the sealed box's inside with `bounce`'s GI,
/// where the plain sky light, without GI, does.
fn assert_sealed_box_stays_dark(bounce: Bounce, name: &str) {
    let (Some(open_sky), Some(traced)) = (sealed_box_render(Bounce::Off), sealed_box_render(bounce)) else {
        return;
    };
    keep_image("sealed box plain sky.png", &open_sky);
    keep_image(name, &traced);
    let (lit, dark) = (mean_brightness(&open_sky), mean_brightness(&traced));
    assert!(lit > 20.0, "without GI, the plain sky light reaches inside: {lit:.1}");
    assert!(dark < 1.0, "with {bounce:?} GI, nothing does: {dark:.2}");
}

/// The sealed box's ceiling, lit only by what a lamp shining down on the
/// floor bounces up: how bright it is with the lamp on, and how bright a
/// third of a second after it goes out.
fn bounce_after_lamp_goes_out(bounce: Bounce) -> Option<(f32, f32)> {
    use voxear_render::Sky;
    let mut renderer = bounce_renderer(bounce)?;
    let mut world = World::new();
    let up = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, 1.0, 0.3).normalize());
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 1.2, -1.0), up, Vec3::ONE)));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    // A room of middling grey, as most are: light bouncing round it loses half at each wall.
    let pale = renderer.add_material(&MaterialDesc { base_color: [0.5, 0.5, 0.5, 1.0], ..MaterialDesc::default() }).unwrap();
    world.spawn((MeshRenderer::new(plane, pale), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(60.0))));
    let slab = |position: Vec3, scale: Vec3| (MeshRenderer::new(cube, pale), Transform::new(position, Quat::IDENTITY, scale));
    world.spawn(slab(Vec3::new(0.0, 1.5, 1.75), Vec3::new(4.0, 3.0, 0.5)));
    world.spawn(slab(Vec3::new(0.0, 1.5, -1.75), Vec3::new(4.0, 3.0, 0.5)));
    world.spawn(slab(Vec3::new(1.75, 1.5, 0.0), Vec3::new(0.5, 3.0, 4.0)));
    world.spawn(slab(Vec3::new(-1.75, 1.5, 0.0), Vec3::new(0.5, 3.0, 4.0)));
    world.spawn(slab(Vec3::new(0.0, 3.25, 0.0), Vec3::new(4.0, 0.5, 4.0)));
    let down = Quat::from_rotation_arc(Vec3::Z, -Vec3::Y);
    let lamp = world.spawn((Light::spot(Vec3::ONE, 40.0, 6.0, 30.0, 50.0), Transform::new(Vec3::new(0.0, 2.9, 0.0), down, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.0, ..Sky::default() });
    let mut post = steady_post();
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    post.global_illumination = bounce_settings(bounce);
    // Fixed, so the eye does not brighten the dark room after.
    post.exposure.auto = false;
    world.insert_resource(post);
    let mut time = 0.0;
    run(&mut renderer, &world, &mut time, 90);
    let pixels = renderer.read_pixels().unwrap().2;
    keep_image("bounce lamp on.png", &pixels);
    let lit = mean_brightness(&pixels);
    world.despawn(lamp);
    run(&mut renderer, &world, &mut time, 20);
    let pixels = renderer.read_pixels().unwrap().2;
    keep_image("bounce lamp off.png", &pixels);
    let after = mean_brightness(&pixels);
    Some((lit, after))
}

#[test]
fn bounced_light_goes_out_soon_after_its_lamp() {
    let Some((lit, after)) = bounce_after_lamp_goes_out(Bounce::Traced) else { return };
    assert!(lit > 10.0, "the ceiling takes the light the floor bounces: {lit:.1}");
    assert!(after < lit * 0.15, "a third of a second after the lamp goes out, its bounce has too: {after:.1} of {lit:.1}");
}

#[test]
fn no_light_leaks_into_a_sealed_box_with_ray_traced_gi() {
    assert_sealed_box_stays_dark(Bounce::Traced, "sealed box ray traced.png");
}

#[test]
fn no_light_leaks_into_a_sealed_box_with_software_rays() {
    assert_sealed_box_stays_dark(Bounce::Software, "sealed box software rays.png");
}

/// How much redder than green and blue the floor is along the bottom of
/// the wall-behind picture, nearest the wall.
fn floor_redness(pixels: &[u8]) -> i32 {
    let patch: Vec<i32> = (330..350)
        .flat_map(|y| (200..440).map(move |x| (x, y)))
        .map(|at| {
            let [r, g, b] = rgb_at(pixels, at);
            r - (g + b) / 2
        })
        .collect();
    patch.iter().sum::<i32>() / patch.len() as i32
}

/// Checks that `bounce`'s GI carries the hidden wall's red onto the floor.
fn assert_floor_takes_the_hidden_walls_red(bounce: Bounce, name: &str) {
    let (Some(plain), Some(lit)) = (wall_behind_render(Bounce::Off), wall_behind_render(bounce)) else { return };
    keep_image("wall behind gi off.png", &plain);
    keep_image(name, &lit);
    let (before, after) = (floor_redness(&plain), floor_redness(&lit));
    assert!(after > before + 6, "the floor takes the hidden wall's red: {after} redder, from {before}");
}

#[test]
fn ray_traced_gi_bounces_the_colour_of_a_wall_the_camera_cannot_see() {
    assert_floor_takes_the_hidden_walls_red(Bounce::Traced, "wall behind ray traced.png");
}

#[test]
fn software_rays_bounce_the_colour_of_a_wall_the_camera_cannot_see() {
    assert_floor_takes_the_hidden_walls_red(Bounce::Software, "wall behind software rays.png");
}

/// Checks that `bounce`'s rays pass through a cut-out wall's holes: one cut
/// away all over bounces no red, and one whose picture is solid bounces it
/// as a plain wall does.
fn assert_rays_pass_through_cut_outs(bounce: Bounce, name: &str) {
    let renders = (wall_behind_render(Bounce::Off), wall_behind_cut_out(bounce, Some(0)), wall_behind_cut_out(bounce, Some(255)));
    let (Some(plain), Some(holes), Some(solid)) = renders else { return };
    keep_image(name, &holes);
    let (before, through, kept) = (floor_redness(&plain), floor_redness(&holes), floor_redness(&solid));
    assert!(through <= before + 2, "a wall cut away all over bounces no red: {through}, from {before}");
    assert!(kept > before + 6, "a cut-out wall whose picture is solid bounces its red: {kept}, from {before}");
}

#[test]
fn ray_traced_gi_passes_through_a_cut_out_materials_holes() {
    assert_rays_pass_through_cut_outs(Bounce::Traced, "cut-out wall ray traced.png");
}

#[test]
fn software_rays_pass_through_a_cut_out_materials_holes() {
    assert_rays_pass_through_cut_outs(Bounce::Software, "cut-out wall software rays.png");
}

/// A red wall and a blue one side by side, meeting at the middle of the
/// picture, seen from three metres off through a glass pane of `pane`'s
/// material standing a metre and a half in front of them, or with no pane.
fn glass_render(pane: Option<MaterialDesc>) -> Option<Vec<u8>> {
    glass_panes_render(&pane.map(|desc| (desc, -1.5)).into_iter().collect::<Vec<_>>())
}

/// The glass scene with panes of these materials, each this far along +Z,
/// towards the walls.
fn glass_panes_render(panes: &[(MaterialDesc, f32)]) -> Option<Vec<u8>> {
    use voxear_render::Sky;
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -3.0))));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let pale = renderer.add_material(&MaterialDesc { base_color: [0.6, 0.6, 0.6, 1.0], ..MaterialDesc::default() }).unwrap();
    let red = renderer.add_material(&MaterialDesc { base_color: [0.9, 0.05, 0.05, 1.0], ..MaterialDesc::default() }).unwrap();
    let blue = renderer.add_material(&MaterialDesc { base_color: [0.05, 0.1, 0.9, 1.0], ..MaterialDesc::default() }).unwrap();
    world.spawn((MeshRenderer::new(plane, pale), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(40.0))));
    let wall = |x: f32| Transform::new(Vec3::new(x, 2.0, 0.0), Quat::IDENTITY, Vec3::new(4.0, 4.0, 0.2));
    world.spawn((MeshRenderer::new(cube, red), wall(-2.0)));
    world.spawn((MeshRenderer::new(cube, blue), wall(2.0)));
    for &(desc, z) in panes {
        let glass = renderer.add_material(&desc).unwrap();
        let at = Transform::new(Vec3::new(0.0, 1.5, z), Quat::IDENTITY, Vec3::new(2.0, 1.5, 0.02));
        world.spawn((MeshRenderer::new(cube, glass), at));
    }
    // From behind the camera and above, lighting the walls' faces.
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.6, 1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky::default());
    let mut post = steady_post();
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    world.insert_resource(post);
    run(&mut renderer, &world, &mut 0.0, 4);
    Some(renderer.read_pixels().unwrap().2)
}

/// The average colour of a patch of the picture, `half` pixels each way
/// round `centre`.
fn patch_rgb(pixels: &[u8], centre: (u32, u32), half: u32) -> [i32; 3] {
    let points: Vec<[i32; 3]> = (centre.1 - half..=centre.1 + half)
        .flat_map(|y| (centre.0 - half..=centre.0 + half).map(move |x| (x, y)))
        .map(|at| rgb_at(pixels, at))
        .collect();
    let count = points.len() as i32;
    [0, 1, 2].map(|c| points.iter().map(|p| p[c]).sum::<i32>() / count)
}

/// Clear glass, as the built-in material is.
fn clear_glass() -> MaterialDesc {
    MaterialDesc { roughness: 0.05, glass: true, ..MaterialDesc::default() }
}

#[test]
fn clear_glass_shows_what_lies_behind_it() {
    let (Some(open), Some(glazed)) = (glass_render(None), glass_render(Some(clear_glass()))) else { return };
    keep_image("glass none.png", &open);
    keep_image("glass clear.png", &glazed);
    // Through the pane's middle, left of the seam: the red wall, much as without the pane.
    let (before, after) = (patch_rgb(&open, (250, 180), 6), patch_rgb(&glazed, (250, 180), 6));
    assert!(after[0] > after[1] + 60 && after[0] > after[2] + 60, "the red wall shows through: {after:?}");
    let apart = (0..3).map(|c| (after[c] - before[c]).abs()).max().unwrap_or(0);
    assert!(apart < 30, "and looks much as it does without the pane: {after:?} from {before:?}");
}

#[test]
fn tinted_glass_colours_what_lies_behind_it() {
    let green = MaterialDesc { base_color: [0.3, 1.0, 0.3, 1.0], ..clear_glass() };
    let (Some(clear), Some(tinted)) = (glass_render(Some(clear_glass())), glass_render(Some(green))) else { return };
    keep_image("glass green.png", &tinted);
    let (before, after) = (patch_rgb(&clear, (250, 180), 6), patch_rgb(&tinted, (250, 180), 6));
    assert!(after[0] * 10 < before[0] * 8, "green glass takes red out: {after:?} from {before:?}");
    let greener = |rgb: [i32; 3]| rgb[1] - rgb[0];
    assert!(greener(after) > greener(before) + 30, "and leaves the green: {after:?} from {before:?}");
}

#[test]
fn rough_glass_blurs_what_lies_behind_it() {
    let frosted = MaterialDesc { roughness: 0.6, ..clear_glass() };
    let (Some(clear), Some(rough)) = (glass_render(Some(clear_glass())), glass_render(Some(frosted))) else { return };
    keep_image("glass frosted.png", &rough);
    // How sharply red turns to blue across the seam, a few pixels either side of it.
    let sharpness = |pixels: &[u8]| {
        let (left, right) = (patch_rgb(pixels, (312, 180), 2), patch_rgb(pixels, (328, 180), 2));
        (left[0] - right[0]).abs() + (left[2] - right[2]).abs()
    };
    let (sharp, soft) = (sharpness(&clear), sharpness(&rough));
    assert!(soft * 2 < sharp, "frosted glass softens the seam: {soft} against {sharp}");
}

#[test]
fn glass_shows_through_glass() {
    let green = MaterialDesc { base_color: [0.3, 1.0, 0.3, 1.0], ..clear_glass() };
    let behind = glass_panes_render(&[(green, -0.8)]);
    let both = glass_panes_render(&[(clear_glass(), -1.5), (green, -0.8)]);
    let (Some(behind), Some(both)) = (behind, both) else { return };
    keep_image("glass behind glass.png", &both);
    let (alone, through) = (patch_rgb(&behind, (250, 180), 6), patch_rgb(&both, (250, 180), 6));
    let greener = |rgb: [i32; 3]| rgb[1] - rgb[0];
    assert!(greener(alone) > -40, "the green pane alone tints the red wall: {alone:?}");
    let apart = (greener(through) - greener(alone)).abs();
    assert!(apart < 25, "and shows through the clear pane: {through:?} for {alone:?}");
}

/// A green glass ball behind a large frosted pane turned across the view,
/// the ball's middle nearer the camera than the pane's.
fn ball_behind_frosted_render() -> Option<Vec<u8>> {
    use voxear_render::Sky;
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, 0.0))));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let pale = MaterialDesc { base_color: [0.6, 0.6, 0.6, 1.0], ..MaterialDesc::default() };
    let pale = renderer.add_material(&pale).unwrap();
    world.spawn((MeshRenderer::new(plane, pale), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(40.0))));
    let frosted = renderer.add_material(&MaterialDesc { roughness: 0.8, ..clear_glass() }).unwrap();
    let green = renderer.add_material(&MaterialDesc { base_color: [0.1, 1.0, 0.1, 1.0], ..clear_glass() }).unwrap();
    // From (-2, 1.5) to (10, 7.5) across the floor, its middle six metres off; the ball four and a half off, behind
    // it, as the pane passes two and a half off in front of the camera.
    let across = Vec3::new(12.0, 0.0, 6.0);
    let turn = Quat::from_rotation_arc(Vec3::X, across.normalize());
    let pane = Transform::new(Vec3::new(4.0, 1.5, 4.5), turn, Vec3::new(across.length(), 3.0, 0.02));
    world.spawn((MeshRenderer::new(cube, frosted), pane));
    world.spawn((MeshRenderer::new(sphere, green), Transform::new(BALL_BEHIND, Quat::IDENTITY, Vec3::splat(0.6))));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.6, 1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky::default());
    let mut post = steady_post();
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    world.insert_resource(post);
    run(&mut renderer, &world, &mut 0.0, 4);
    Some(renderer.read_pixels().unwrap().2)
}

const BALL_BEHIND: Vec3 = Vec3::new(0.0, 1.5, 4.5);

#[test]
fn glass_behind_frosted_glass_shows_blurred_through_it() {
    let Some(pixels) = ball_behind_frosted_render() else { return };
    keep_image("ball behind frosted glass.png", &pixels);
    // The ball is straight ahead, in the middle of the picture; how sharply its green ends a little out from it.
    let (inside, outside) = (patch_rgb(&pixels, (320, 180), 3), patch_rgb(&pixels, (320 + 40, 180), 3));
    let greener = |rgb: [i32; 3]| rgb[1] - (rgb[0] + rgb[2]) / 2;
    let edge = greener(inside) - greener(outside);
    assert!(edge < 25, "seen through the frosted pane, not drawn over it: {inside:?} against {outside:?}");
}

/// A dim room seen through a frosted pane, with a ball of light behind it
/// `size` pixels across, as small as a highlight on a shiny ball or as big as
/// a lamp, `shift` pixels right of the picture's middle, or none.
fn speck_behind_frosted_render(shift: Option<f32>, size: f32) -> Option<Vec<u8>> {
    use voxear_render::{Exposure, Sky};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -3.0))));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let pale = renderer.add_material(&MaterialDesc { base_color: [0.6, 0.6, 0.6, 1.0], ..MaterialDesc::default() }).unwrap();
    world.spawn((MeshRenderer::new(plane, pale), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(40.0))));
    let wall = Transform::new(Vec3::new(0.0, 2.0, 0.5), Quat::IDENTITY, Vec3::new(8.0, 4.0, 0.2));
    world.spawn((MeshRenderer::new(cube, pale), wall));
    let frosted = renderer.add_material(&MaterialDesc { roughness: 0.45, ..clear_glass() }).unwrap();
    let pane = Transform::new(Vec3::new(0.0, 1.5, -1.5), Quat::IDENTITY, Vec3::new(2.0, 1.5, 0.02));
    world.spawn((MeshRenderer::new(cube, frosted), pane));
    if let Some(shift) = shift {
        let bright = MaterialDesc { base_color: [0.0, 0.0, 0.0, 1.0], emissive: [40.0; 3], ..MaterialDesc::default() };
        let bright = renderer.add_material(&bright).unwrap();
        // A pixel three metres off is about a centimetre across, as the camera sees 60 degrees over 360 pixels.
        let pixel = 2.0 * 3.0 * 30f32.to_radians().tan() / 360.0;
        let at = Vec3::new(shift * pixel, 1.5, 0.0);
        world.spawn((MeshRenderer::new(sphere, bright), Transform::new(at, Quat::IDENTITY, Vec3::splat(size * pixel))));
    }
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.6, 1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 0.1), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.02, ..Sky::default() });
    let mut post = steady_post();
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    // Exposed for a dark room, as candlelight is, so what is dim in the picture's own numbers shows.
    post.exposure = Exposure { compensation: 5.0, ..post.exposure };
    world.insert_resource(post);
    run(&mut renderer, &world, &mut 0.0, 4);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn a_highlight_behind_frosted_glass_does_not_flash_as_it_moves() {
    let Some(dark) = speck_behind_frosted_render(None, 0.0) else { return };
    let brightness = |pixels: &[u8]| patch_rgb(pixels, (320, 180), 12).iter().sum::<i32>();
    let shifts = [0.0, 0.25, 0.5, 0.75, 1.0];
    let glows: Vec<i32> = shifts
        .iter()
        .filter_map(|&shift| speck_behind_frosted_render(Some(shift), 1.5))
        .enumerate()
        .map(|(n, pixels)| {
            keep_image(&format!("speck behind frosted glass {n}.png"), &pixels);
            brightness(&pixels) - brightness(&dark)
        })
        .collect();
    let (least, most) = (*glows.iter().min().unwrap(), *glows.iter().max().unwrap());
    assert!(most - least <= 6, "the speck's glow holds steady as it moves by quarter pixels: {glows:?}");
    // A lamp a few dozen pixels across still glows through the pane.
    let Some(lamp) = speck_behind_frosted_render(Some(0.0), 30.0) else { return };
    keep_image("lamp behind frosted glass.png", &lamp);
    let glow = brightness(&lamp) - brightness(&dark);
    assert!(glow > 150, "a lamp behind the pane glows through it: {glow}");
}

/// A project's custom shaders as the engine writes them (`voxear_engine::
/// shaders::dispatch_code`), by hand: 1 sets the colour, 2 is unlit, 3
/// moves vertices up a metre, 4 lights in two flat bands.
const CUSTOM_SHADERS: &str = r#"
#pragma once
namespace shader_1 {
struct Paint { float3 color; };
void surface(Paint paint, SurfaceInput input, inout SurfaceOutput surface) {
    surface.color = paint.color;
    surface.roughness = 1.0;
}
}
namespace shader_2 {
[Unlit]
struct Glow { float3 color; };
void surface(Glow glow, SurfaceInput input, inout SurfaceOutput surface) { surface.color = glow.color; }
}
namespace shader_3 {
struct Lift { float height; };
float3 vertex(Lift lift, VertexInput input) { return float3(0.0, lift.height, 0.0); }
}
namespace shader_4 {
struct Toon { float3 color; };
float3 light(Toon toon, LightInput light, SurfaceOutput surface) {
    return (dot(surface.normal, light.direction) > 0.3 ? 1.0 : 0.2) * toon.color * light.color;
}
}
float4* customValues(uint material) { return buffers()->materialProperties + material * MATERIAL_PROPERTIES; }
void customSurface(uint material, SurfaceInput input, inout SurfaceOutput surface) {
    switch (buffers()->materials[material].shader) {
    case 1: { shader_1::Paint p; p.color = customValues(material)[0].xyz; shader_1::surface(p, input, surface); break; }
    case 2: { shader_2::Glow p; p.color = customValues(material)[0].xyz; shader_2::surface(p, input, surface); break; }
    default: break;
    }
}
float3 customVertex(uint material, VertexInput input) {
    switch (buffers()->materials[material].shader) {
    case 3: { shader_3::Lift p; p.height = customValues(material)[0].x; return shader_3::vertex(p, input); }
    default: return 0.0;
    }
}
bool customUnlit(uint material) { return buffers()->materials[material].shader == 2; }
bool customLighting(uint material) { return buffers()->materials[material].shader == 4; }
float3 customLight(uint material, LightInput light, SurfaceOutput surface) {
    shader_4::Toon p; p.color = customValues(material)[0].xyz;
    return shader_4::light(p, light, surface);
}
"#;

/// A white ball on a grey floor under the sun, seen from in front, drawn
/// with custom shader `shader` and its first property `value`, or the
/// standard shader for 0.
/// When a test's custom shaders compile: while it draws, as the editor
/// compiles them, or before, as a game build does.
enum Compiled {
    WhileDrawing,
    Before,
}

fn custom_shader_render(shader: u32, value: [f32; 4], compiled: Compiled) -> Option<Vec<u8>> {
    use voxear_render::{CustomShaderState, Sky};
    let mut renderer = renderer()?;
    match compiled {
        Compiled::WhileDrawing => {
            renderer.set_custom_shaders(CUSTOM_SHADERS.to_string());
        }
        Compiled::Before => {
            let dir = std::env::temp_dir().join(format!("voxear-built-shaders-{}", std::process::id()));
            let modules = voxear_render::compile_custom_shaders(CUSTOM_SHADERS, &dir).unwrap();
            renderer.use_custom_modules(&modules).unwrap();
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.0, -4.0))));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let grey = MaterialDesc { base_color: [0.3, 0.3, 0.3, 1.0], ..MaterialDesc::default() };
    let grey = renderer.add_material(&grey).unwrap();
    world.spawn((MeshRenderer::new(plane, grey), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(40.0))));
    let mut ball = MaterialDesc { base_color: [1.0; 4], shader, ..MaterialDesc::default() };
    ball.properties[0] = value;
    let ball = renderer.add_material(&ball).unwrap();
    world.spawn((MeshRenderer::new(sphere, ball), Transform::new(Vec3::new(0.0, 1.0, 0.0), Quat::IDENTITY, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.5, -0.6, 1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.2, ..Sky::default() });
    let mut post = steady_post();
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    world.insert_resource(post);
    // Compiling takes seconds, on its own thread, drawing with the shaders as they were meanwhile.
    for _ in 0..600 {
        run(&mut renderer, &world, &mut 0.0, 1);
        match renderer.custom_shaders() {
            CustomShaderState::Compiling => std::thread::sleep(std::time::Duration::from_millis(50)),
            CustomShaderState::Failed(error) => panic!("the custom shaders did not compile: {error}"),
            _ => break,
        }
    }
    assert_eq!(*renderer.custom_shaders(), CustomShaderState::Ready);
    run(&mut renderer, &world, &mut 0.0, 4);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn custom_shaders_set_the_surface_light_it_their_way_go_unlit_and_move_vertices() {
    let Some(standard) = custom_shader_render(0, [0.0; 4], Compiled::WhileDrawing) else { return };
    keep_image("custom standard.png", &standard);
    // The ball's middle, a little up and left, lit by the sun.
    let at = (300, 150);
    let white = patch_rgb(&standard, at, 3);
    assert!(white[0] > 120 && (white[0] - white[2]).abs() < 30, "the standard white ball: {white:?}");

    let painted = custom_shader_render(1, [0.05, 0.1, 1.0, 0.0], Compiled::WhileDrawing).unwrap();
    keep_image("custom surface.png", &painted);
    let blue = patch_rgb(&painted, at, 3);
    assert!(blue[2] > blue[0] + 60, "a surface function paints it blue: {blue:?}");
    let built = custom_shader_render(1, [0.05, 0.1, 1.0, 0.0], Compiled::Before).unwrap();
    let built = patch_rgb(&built, at, 3);
    let alike = built.iter().zip(blue).all(|(a, b)| (a - b).abs() < 6);
    assert!(alike, "compiled before, as a game is: {built:?} where compiled while drawing gave {blue:?}");

    let unlit = custom_shader_render(2, [0.0, 1.0, 0.0, 0.0], Compiled::WhileDrawing).unwrap();
    keep_image("custom unlit.png", &unlit);
    let (lit_side, dark_side) = (patch_rgb(&unlit, at, 3), patch_rgb(&unlit, (340, 205), 3));
    assert!(lit_side[1] > lit_side[0] + 100, "unlit green: {lit_side:?}");
    assert!((lit_side[1] - dark_side[1]).abs() < 12, "the same all over, lit or not: {lit_side:?} {dark_side:?}");

    let toon = custom_shader_render(4, [1.0, 0.4, 0.1, 0.0], Compiled::WhileDrawing).unwrap();
    keep_image("custom light.png", &toon);
    let band = patch_rgb(&toon, at, 3);
    assert!(band[0] > band[2] + 60, "lit by its own light function, in its colour: {band:?}");

    let lifted = custom_shader_render(3, [1.0, 0.0, 0.0, 0.0], Compiled::WhileDrawing).unwrap();
    keep_image("custom vertex.png", &lifted);
    // A metre above the ball: sky, a little blue, without the lift, and the ball, grey, with it.
    let above = (320, 105);
    let blueness = |rgb: [i32; 3]| rgb[2] - rgb[0];
    let (sky, ball) = (patch_rgb(&standard, above, 3), patch_rgb(&lifted, above, 3));
    assert!(blueness(ball) + 15 < blueness(sky), "a vertex function lifts it: {ball:?} where the sky was {sky:?}");
}

/// A floor in the sun, seen from above and in front, with a pane of glass
/// standing two metres wide across the sun's light, or none: the floor
/// where the light comes through the pane is in view, the pane itself is
/// not in front of it.
fn glass_light_render(pane: Option<MaterialDesc>) -> Option<Vec<u8>> {
    use voxear_render::Sky;
    let mut renderer = renderer()?;
    let mut world = World::new();
    let look = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -5.0, -5.5).normalize());
    world.spawn((Camera::default(), Transform::new(GLASS_LIGHT_CAMERA, look, Vec3::ONE)));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let pale = MaterialDesc { base_color: [0.7, 0.7, 0.7, 1.0], ..MaterialDesc::default() };
    let pale = renderer.add_material(&pale).unwrap();
    world.spawn((MeshRenderer::new(plane, pale), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(40.0))));
    if let Some(desc) = pane {
        let glass = renderer.add_material(&desc).unwrap();
        let at = Transform::new(Vec3::new(0.0, 1.5, 0.0), Quat::IDENTITY, Vec3::new(2.0, 2.0, 0.02));
        world.spawn((MeshRenderer::new(cube, glass), at));
    }
    // Down through the pane towards +Z, onto the floor from a little under a metre to a little over four behind it.
    let sun = Quat::from_rotation_arc(Vec3::Z, GLASS_SUN.normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.1, ..Sky::default() });
    let mut post = steady_post();
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    world.insert_resource(post);
    run(&mut renderer, &world, &mut 0.0, 8);
    Some(renderer.read_pixels().unwrap().2)
}

const GLASS_LIGHT_CAMERA: Vec3 = Vec3::new(0.0, 5.0, 7.5);
const GLASS_SUN: Vec3 = Vec3::new(0.0, -0.6, 1.0);

/// The colour of the floor at `point` in the glass light picture.
fn glass_floor_rgb(pixels: &[u8], point: Vec3) -> [i32; 3] {
    use voxear_core::math::{Mat4, camera::lh::proj::vulkan};
    let look = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -5.0, -5.5).normalize());
    let view = Mat4::from_rotation_translation(look, GLASS_LIGHT_CAMERA).inverse();
    let clip = vulkan::perspective_infinite_reverse(60f32.to_radians(), 640.0 / 360.0, 0.1) * view * point.extend(1.0);
    let (x, y) = (clip.x / clip.w * 0.5 + 0.5, clip.y / clip.w * 0.5 + 0.5);
    assert!((0.0..1.0).contains(&x) && (0.0..1.0).contains(&y), "{point} is in view");
    patch_rgb(pixels, ((x * 640.0) as u32, (y * 360.0) as u32), 3)
}

/// Where the sun's light through the pane at `height` up its middle, `x`
/// across, meets the floor.
fn through_pane(x: f32, height: f32) -> Vec3 {
    let sun = GLASS_SUN.normalize();
    Vec3::new(x, 1.5 + height, 0.0) + sun * ((1.5 + height) / -sun.y)
}

#[test]
fn light_through_glass_takes_its_colour() {
    let green = MaterialDesc { base_color: [0.3, 1.0, 0.3, 1.0], ..clear_glass() };
    let renders = (glass_light_render(None), glass_light_render(Some(clear_glass())), glass_light_render(Some(green)));
    let (Some(open), Some(clear), Some(tinted)) = renders else { return };
    keep_image("glass light none.png", &open);
    keep_image("glass light clear.png", &clear);
    keep_image("glass light green.png", &tinted);
    let behind = through_pane(0.0, 0.0);
    let [lit, through, green] = [&open, &clear, &tinted].map(|pixels| glass_floor_rgb(pixels, behind));
    assert!(lit[0] > 100, "the floor is in the sun: {lit:?}");
    assert!(through[0] * 10 > lit[0] * 8, "clear glass lets most of the sun through: {through:?} of {lit:?}");
    assert!(green[0] * 10 < lit[0] * 6, "green glass takes red out of it: {green:?} of {lit:?}");
    assert!(green[1] > green[0] + 40, "and leaves the floor green: {green:?}");
}

#[test]
fn frosted_glass_spreads_the_light_it_lets_through() {
    let blue = MaterialDesc { base_color: [0.15, 0.3, 1.0, 1.0], ..clear_glass() };
    let frosted = MaterialDesc { roughness: 0.9, ..blue };
    let (Some(sharp), Some(soft)) = (glass_light_render(Some(blue)), glass_light_render(Some(frosted))) else { return };
    keep_image("glass light blue.png", &sharp);
    keep_image("glass light frosted.png", &soft);
    // Just past the pane's side, far behind it, where its sharp light ends.
    let past = through_pane(1.25, 0.5);
    let blueness = |rgb: [i32; 3]| rgb[2] - rgb[0];
    let (outside, spread) = (glass_floor_rgb(&sharp, past), glass_floor_rgb(&soft, past));
    assert!(blueness(outside) < 10, "clear glass's light ends at its outline: {outside:?}");
    assert!(blueness(spread) > blueness(outside) + 10, "frosted glass's spreads past it: {spread:?} from {outside:?}");
}

/// The camera looking along a low sun at a small ball high above a floor,
/// at `height`, whose shadow falls far ahead of it, cascades away.
const BALL_CAMERA: Vec3 = Vec3::new(0.0, 3.0, -2.0);
const BALL_LOOK: Vec3 = Vec3::new(0.0, -0.3, 1.0);
const BALL_SUN: Vec3 = Vec3::new(0.0, -0.5, 1.0);

fn high_ball_render(ball: bool) -> Option<Vec<u8>> {
    use voxear_render::Sky;
    let mut renderer = renderer()?;
    let mut world = World::new();
    let look = Quat::from_rotation_arc(Vec3::Z, BALL_LOOK.normalize());
    world.spawn((Camera::default(), Transform::new(BALL_CAMERA, look, Vec3::ONE)));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let pale = MaterialDesc { base_color: [0.7, 0.7, 0.7, 1.0], ..MaterialDesc::default() };
    let pale = renderer.add_material(&pale).unwrap();
    world.spawn((MeshRenderer::new(plane, pale), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(80.0))));
    if ball {
        let leaves = MaterialDesc { base_color: [0.2, 0.4, 0.1, 1.0], foliage: true, ..MaterialDesc::default() };
        let leaves = renderer.add_material(&leaves).unwrap();
        // A tree's ball of leaves: under a metre across, four up.
        let high = Transform::new(Vec3::new(0.0, 4.0, 0.0), Quat::IDENTITY, Vec3::splat(1.3));
        world.spawn((MeshRenderer::new(sphere, leaves), high));
    }
    let sun = Quat::from_rotation_arc(Vec3::Z, BALL_SUN.normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.1, ..Sky::default() });
    let mut post = steady_post();
    post.ambient_occlusion.enabled = false;
    post.contact_shadows.enabled = false;
    world.insert_resource(post);
    run(&mut renderer, &world, &mut 0.0, 4);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn a_small_caster_high_up_shadows_the_floor_far_from_it() {
    use voxear_core::math::{Mat4, camera::lh::proj::vulkan};
    let (Some(open), Some(shaded)) = (high_ball_render(false), high_ball_render(true)) else { return };
    keep_image("high ball.png", &shaded);
    // Where the sun through the ball's middle meets the floor, eight metres on.
    let sun = BALL_SUN.normalize();
    let shadow = Vec3::new(0.0, 4.0, 0.0) + sun * (4.0 / -sun.y);
    let look = Quat::from_rotation_arc(Vec3::Z, BALL_LOOK.normalize());
    let view = Mat4::from_rotation_translation(look, BALL_CAMERA).inverse();
    let clip = vulkan::perspective_infinite_reverse(60f32.to_radians(), 640.0 / 360.0, 0.1) * view * shadow.extend(1.0);
    let (x, y) = (clip.x / clip.w * 0.5 + 0.5, clip.y / clip.w * 0.5 + 0.5);
    assert!((0.0..1.0).contains(&x) && (0.0..1.0).contains(&y), "the shadow is in view");
    let at = ((x * 640.0) as u32, (y * 360.0) as u32);
    let (lit, dark) = (patch_rgb(&open, at, 3), patch_rgb(&shaded, at, 3));
    assert!(dark[0] * 2 < lit[0], "the ball's shadow is there, cascades from the ball: {dark:?} against {lit:?}");
}

/// A dark pole standing against the sky in front of the camera, drawn with
/// a material that bends in the wind, in a Wind Zone of `strength` blowing
/// to the camera's right, or none.
fn wind_render(strength: Option<f32>) -> Option<Vec<u8>> {
    use voxear_render::{Sky, WindZone};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 3.0, -9.0))));
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let plant = MaterialDesc { base_color: [0.02, 0.02, 0.02, 1.0], wind_bend: 2.0, ..MaterialDesc::default() };
    let dark = renderer.add_material(&plant).unwrap();
    world.spawn((MeshRenderer::new(cube, dark), Transform::new(Vec3::new(0.0, 3.0, 0.0), Quat::IDENTITY, Vec3::new(0.3, 6.0, 0.3))));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.2, -0.7, 0.6).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    if let Some(strength) = strength {
        // Steady, so the pole leans as far every frame.
        let wind = WindZone { strength, gusts: 0.0, turbulence: 0.0, ..WindZone::default() };
        world.spawn((wind, Transform::new(Vec3::ZERO, Quat::from_rotation_y(std::f32::consts::FRAC_PI_2), Vec3::ONE)));
    }
    world.insert_resource(Sky::default());
    world.insert_resource(steady_post());
    run(&mut renderer, &world, &mut 0.0, 3);
    Some(renderer.read_pixels().unwrap().2)
}

/// Across row `y`, the middle of the pole: where the darkest pixels are.
fn pole_centre(pixels: &[u8], y: u32) -> f32 {
    let dark: Vec<u32> = (0..640).filter(|&x| rgb_at(pixels, (x, y)).iter().sum::<i32>() < 350).collect();
    assert!(!dark.is_empty(), "the pole crosses row {y}");
    dark.iter().sum::<u32>() as f32 / dark.len() as f32
}

#[test]
fn plants_bend_downwind_from_the_ground_up() {
    let (Some(still), Some(windy)) = (wind_render(None), wind_render(Some(3.0))) else { return };
    keep_image("wind still.png", &still);
    keep_image("wind blowing.png", &windy);
    let (top, bottom) = (85, 260);
    let lean = |pixels: &[u8]| pole_centre(pixels, top) - pole_centre(pixels, bottom);
    assert!(lean(&still).abs() < 2.0, "without wind the pole stands straight: {}", lean(&still));
    assert!(lean(&windy) > 8.0, "in the wind its top leans downwind: {}", lean(&windy));
    // A cube has vertices only at its ends, so the foot is the row just above its base.
    assert!((pole_centre(&windy, 282) - pole_centre(&still, 282)).abs() < 2.0, "and its foot stays put");
}

#[test]
fn foliage_bends_away_from_what_passes_through_it_and_springs_back() {
    use voxear_render::{FoliageInteraction, Sky};
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 3.0, -9.0))));
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let plant = MaterialDesc { base_color: [0.02, 0.02, 0.02, 1.0], wind_bend: 1.0, ..MaterialDesc::default() };
    let dark = renderer.add_material(&plant).unwrap();
    let pole = Transform::new(Vec3::new(0.0, 3.0, 0.0), Quat::IDENTITY, Vec3::new(0.3, 6.0, 0.3));
    world.spawn((MeshRenderer::new(cube, dark), pole));
    world.insert_resource(Sky::default());
    world.insert_resource(steady_post());
    // Something just left of the pole, as high as its pivot in its middle where it bends from, reaching over it, with
    // no wind at all.
    let beside = Transform::from_position(Vec3::new(-0.6, 3.0, 0.0));
    let pusher = world.spawn((FoliageInteraction { radius: 1.5, strength: 1.0 }, beside));
    let mut time = 0.0;
    run(&mut renderer, &world, &mut time, 3);
    let pushed = renderer.read_pixels().unwrap().2;
    keep_image("foliage pushed.png", &pushed);
    let lean = |pixels: &[u8]| pole_centre(pixels, 85) - pole_centre(pixels, 260);
    assert!(lean(&pushed) > 8.0, "the pole leans away from what stands beside it: {}", lean(&pushed));

    world.despawn(pusher);
    run(&mut renderer, &world, &mut time, 300);
    let after = renderer.read_pixels().unwrap().2;
    assert!(lean(&after).abs() < 2.0, "and springs back once it has gone: {}", lean(&after));
}

/// A starter plant standing at the level's middle against the sky, seen from `eye`, in a Wind Zone of `wind`
/// blowing to the camera's right or none, with something walking at `walker` or nothing.
fn starter_plant_render(
    plant: voxear_render::StarterPlant,
    eye: Vec3,
    wind: Option<f32>,
    walker: Option<Vec3>,
) -> Option<Vec<u8>> {
    starter_plant_moving(plant, eye, wind, walker, None, 3)
}

/// As `starter_plant_render`, with plants moving as `motion` says or as a world without it has them, after `frames`
/// frames.
fn starter_plant_moving(
    plant: voxear_render::StarterPlant,
    eye: Vec3,
    wind: Option<f32>,
    walker: Option<Vec3>,
    motion: Option<voxear_render::FoliageMotion>,
    frames: u32,
) -> Option<Vec<u8>> {
    use voxear_render::{FoliageInteraction, Sky, Walkers, WindZone};
    let mut renderer = renderer()?;
    let text = plant.model().to_text();
    let model = voxear_render::prepare_model("Plant.boxmodel", &mut |file| match file {
        "Plant.boxmodel" => Ok(text.clone().into_bytes()),
        other => anyhow::bail!("no {other}"),
    })
    .unwrap();
    let imported = renderer.upload_model(&model).unwrap();
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(eye)));
    world.spawn((MeshRenderer::new(imported.nodes[0].mesh, imported.nodes[0].material), Transform::default()));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.2, -0.7, 0.6).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    if let Some(strength) = wind {
        // Steady, so the plant leans as far every frame.
        let wind = WindZone { strength, gusts: 0.0, turbulence: 0.0, ..WindZone::default() };
        world.spawn((wind, Transform::new(Vec3::ZERO, Quat::from_rotation_y(std::f32::consts::FRAC_PI_2), Vec3::ONE)));
    }
    if let Some(at) = walker {
        world.insert_resource(Walkers(vec![(at, FoliageInteraction { radius: 1.2, strength: 1.0 })]));
    }
    if let Some(motion) = motion {
        world.insert_resource(motion);
    }
    world.insert_resource(Sky::default());
    world.insert_resource(steady_post());
    run(&mut renderer, &world, &mut 0.0, frames);
    Some(renderer.read_pixels().unwrap().2)
}

/// How many pixels are of a green plant in one picture and not the other.
fn green_moved(a: &[u8], b: &[u8]) -> usize {
    let green = |pixels: &[u8], x: u32, y: u32| {
        let [r, g, b] = rgb_at(pixels, (x, y));
        g > r + 8 && g > b + 8
    };
    (0..360).flat_map(|y| (0..640).map(move |x| (x, y))).filter(|&(x, y)| green(a, x, y) != green(b, x, y)).count()
}

/// How far right of its foot a green plant's top is, in pixels: the middle of its green across its highest rows
/// against its lowest.
fn green_lean(pixels: &[u8]) -> f32 {
    let green = |x: u32, y: u32| {
        let [r, g, b] = rgb_at(pixels, (x, y));
        g > r + 8 && g > b + 8
    };
    let rows: Vec<u32> = (0..360).filter(|&y| (0..640).any(|x| green(x, y))).collect();
    assert!(rows.len() > 20, "the plant is in view: {} rows of it", rows.len());
    let middle = |rows: &[u32]| {
        let across: Vec<u32> = rows.iter().flat_map(|&y| (0..640).filter(move |&x| green(x, y))).collect();
        across.iter().sum::<u32>() as f32 / across.len() as f32
    };
    let band = (rows.len() / 6).max(2);
    middle(&rows[..band]) - middle(&rows[rows.len() - band..])
}

#[test]
fn a_plant_of_cubes_leans_in_the_wind_and_away_from_what_walks_through_it() {
    use voxear_render::StarterPlant;
    // A pine, eight metres tall, from far enough to see all of it.
    let pine = |wind| starter_plant_render(StarterPlant::Pine, Vec3::new(0.0, 4.0, -13.0), wind, None);
    let Some(still) = pine(None) else { return };
    let windy = pine(Some(3.0)).unwrap();
    keep_image("pine still.png", &still);
    keep_image("pine in the wind.png", &windy);
    let (stood, leant) = (green_lean(&still), green_lean(&windy));
    assert!(leant - stood > 5.0, "its top leans downwind: {leant} against {stood}");
    // A rock in the same wind is as it is without.
    let rock = |wind| starter_plant_render(StarterPlant::Rock, Vec3::new(0.0, 0.6, -3.0), wind, None).unwrap();
    assert!(rock(None) == rock(Some(3.0)), "a rock does not bend");

    // A tuft of grass, from close by, with someone standing just left of it and no wind at all.
    let tuft = |walker| starter_plant_render(StarterPlant::Tuft, Vec3::new(0.0, 0.35, -1.6), None, walker);
    let (alone, pushed) = (tuft(None).unwrap(), tuft(Some(Vec3::new(-0.5, 0.0, 0.0))).unwrap());
    keep_image("tuft alone.png", &alone);
    keep_image("tuft pushed.png", &pushed);
    let (stood, leant) = (green_lean(&alone), green_lean(&pushed));
    assert!(leant - stood > 12.0, "its blades lean away from who stands beside it: {leant} against {stood}");
}

#[test]
fn a_fair_days_wind_stirs_plants_of_cubes_as_the_game_says_and_bend_zero_holds_them() {
    use voxear_render::{FoliageMotion, StarterPlant};
    let eye = Vec3::new(0.0, 0.35, -1.6);
    let tuft = |motion, frames| starter_plant_moving(StarterPlant::Tuft, eye, None, None, motion, frames);
    // A breeze with no Wind Zone: the tuft is somewhere else from moment to moment.
    let breeze = FoliageMotion { wind: 1.0, ..FoliageMotion::default() };
    let Some(early) = tuft(Some(breeze), 3) else { return };
    let later = tuft(Some(breeze), 45).unwrap();
    keep_image("tuft in a breeze.png", &early);
    keep_image("tuft in a breeze later.png", &later);
    let stirred = green_moved(&early, &later);
    assert!(stirred > 150, "a fair day's wind stirs it: {stirred} pixels");
    // A world without the game's say has no fair day's wind, as before; and bend 0 holds it in the breeze.
    let calm = green_moved(&tuft(None, 3).unwrap(), &tuft(None, 45).unwrap());
    let held = FoliageMotion { bend: 0.0, ..breeze };
    let unbent = green_moved(&tuft(Some(held), 3).unwrap(), &tuft(Some(held), 45).unwrap());
    assert!(calm < 10 && unbent < 10, "still: {calm} and {unbent} pixels");
    // Bent twice as far, it moves further.
    let twice = FoliageMotion { bend: 2.0, ..breeze };
    let more = green_moved(&tuft(Some(twice), 3).unwrap(), &tuft(Some(twice), 45).unwrap());
    assert!(more > stirred, "twice the bend moves it further: {more} against {stirred} pixels");
}

#[test]
fn what_walks_through_plants_pushes_only_what_is_rooted_as_high_as_it_and_not_with_interaction_off() {
    use voxear_render::{FoliageMotion, StarterPlant};
    let eye = Vec3::new(0.0, 0.35, -1.6);
    let still = Some(FoliageMotion { wind: 0.0, ..FoliageMotion::default() });
    let tuft = |walker, motion| starter_plant_moving(StarterPlant::Tuft, eye, None, walker, motion, 3);
    let Some(alone) = tuft(None, still) else { return };
    // Someone beside it leans it over; someone on a bridge four metres over it does not.
    let beside = tuft(Some(Vec3::new(-0.5, 0.0, 0.0)), still).unwrap();
    let over = tuft(Some(Vec3::new(-0.5, 4.0, 0.0)), still).unwrap();
    keep_image("tuft under a bridge.png", &over);
    let (pushed, bridged) = (green_moved(&alone, &beside), green_moved(&alone, &over));
    assert!(pushed > 150, "someone beside it pushes it: {pushed} pixels");
    assert!(bridged < 10, "someone high over it does not: {bridged} pixels");
    // With interaction off, nothing beside it pushes it.
    let off = Some(FoliageMotion { interaction: false, wind: 0.0, ..FoliageMotion::default() });
    let ignored = green_moved(&alone, &tuft(Some(Vec3::new(-0.5, 0.0, 0.0)), off).unwrap());
    assert!(ignored < 10, "nothing pushes with interaction off: {ignored} pixels");
}

#[test]
fn every_starter_plant_shows_against_the_sky_each_its_own_shape() {
    use voxear_render::{Sky, StarterPlant};
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    let camera = world.spawn((Camera::default(), Transform::default()));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.7, 0.5).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky::default());
    world.insert_resource(steady_post());
    let mut shown = Vec::new();
    for plant in StarterPlant::ALL {
        let text = plant.model().to_text();
        let model = voxear_render::prepare_model("Plant.boxmodel", &mut |file| match file {
            "Plant.boxmodel" => Ok(text.clone().into_bytes()),
            other => anyhow::bail!("no {other}"),
        })
        .unwrap();
        let imported = renderer.upload_model(&model).unwrap();
        let standing =
            world.spawn((MeshRenderer::new(imported.nodes[0].mesh, imported.nodes[0].material), Transform::default()));
        // From a little above its middle, near enough to fill the picture, a little to one side.
        let [wide, tall, deep] = plant.size();
        let back = wide.max(tall).max(deep) * 0.95 + 0.3;
        let eye = Vec3::new(back * 0.35, tall * 0.5 + back * 0.3, -back);
        let towards = (Vec3::new(0.0, tall * 0.45, 0.0) - eye).normalize();
        let facing = Quat::from_rotation_y(towards.x.atan2(towards.z)) * Quat::from_rotation_x(-towards.y.asin());
        *world.get_mut::<Transform>(camera).unwrap() = Transform::new(eye, facing, Vec3::ONE);
        run(&mut renderer, &world, &mut 0.0, 3);
        let pixels = renderer.read_pixels().unwrap().2;
        world.despawn(standing);
        keep_image(&format!("starter {}.png", plant.name()), &pixels);
        // What is no sky: far from the colour of the picture's corner.
        let sky = rgb_at(&pixels, (2, 2));
        let of_it = (0..360u32)
            .flat_map(|y| (0..640u32).map(move |x| (x, y)))
            .filter(|&at| (0..3).any(|c| rgb_at(&pixels, at)[c].abs_diff(sky[c]) > 40))
            .count();
        assert!(of_it > 1500, "{} shows: {of_it} pixels", plant.name());
        shown.push(pixels);
    }
    // No two alike.
    for (at, one) in shown.iter().enumerate() {
        assert!(shown[at + 1..].iter().all(|other| other != one), "{}", StarterPlant::ALL[at].name());
    }
}

#[test]
fn a_pulsing_glow_rises_and_falls_and_a_steady_one_stays() {
    use voxear_render::{Glow, Sky};
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 0.0, -5.0))));
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let glowing = |glow| MaterialDesc { base_color: [0.0, 0.0, 0.0, 1.0], emissive: [0.0, 2.0, 1.0], glow, glow_speed: 0.5, ..MaterialDesc::default() };
    let pulse = renderer.add_material(&glowing(Glow::Pulse)).unwrap();
    let steady = renderer.add_material(&glowing(Glow::Steady)).unwrap();
    world.spawn((MeshRenderer::new(sphere, pulse), Transform::from_position(Vec3::new(-1.0, 0.0, 0.0))));
    world.spawn((MeshRenderer::new(sphere, steady), Transform::from_position(Vec3::new(1.0, 0.0, 0.0))));
    world.insert_resource(Sky { ambient: 0.0, ..Sky::default() });
    world.insert_resource(steady_post());
    let mut time = 0.0;
    let mut seen = Vec::new();
    // Over two seconds, one turn of the pulse, every quarter of a second.
    for _ in 0..8 {
        run(&mut renderer, &world, &mut time, 15);
        let pixels = renderer.read_pixels().unwrap().2;
        seen.push((rgb_at(&pixels, (240, 180))[1], rgb_at(&pixels, (400, 180))[1]));
    }
    let (pulsing, steady): (Vec<i32>, Vec<i32>) = seen.into_iter().unzip();
    let spread = |values: &[i32]| values.iter().max().unwrap() - values.iter().min().unwrap();
    assert!(spread(&pulsing) > 60, "the pulse rises and falls: {pulsing:?}");
    assert!(spread(&steady) < 8, "the steady glow stays: {steady:?}");
}

#[test]
fn one_obj_draws_a_whole_model_each_part_where_the_model_puts_it() {
    use voxear_render::{ModelPart, ModelRenderer, Sky};
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 0.0, -6.0))));
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let red = renderer.add_material(&MaterialDesc { base_color: [0.9, 0.05, 0.05, 1.0], ..MaterialDesc::default() }).unwrap();
    let green = renderer.add_material(&MaterialDesc { base_color: [0.05, 0.9, 0.05, 1.0], ..MaterialDesc::default() }).unwrap();
    let part = |material, x: f32| ModelPart {
        mesh: cube,
        material,
        transform: voxear_core::math::Mat4::from_translation(Vec3::new(x, 0.0, 0.0)),
        node: 0,
        skin: None,
    };
    // Half again as large, so its parts sit a half again as far apart.
    let model = world.spawn((ModelRenderer::new(vec![part(red, -1.0), part(green, 1.0)]), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(1.5))));
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, Quat::from_rotation_x(0.5), Vec3::ONE)));
    world.insert_resource(Sky { ambient: 1.0, ..Sky::default() });
    world.insert_resource(steady_post());
    run(&mut renderer, &world, &mut 0.0, 3);
    let pixels = renderer.read_pixels().unwrap().2;
    keep_image("model renderer.png", &pixels);
    let (left, right) = (rgb_at(&pixels, (210, 180)), rgb_at(&pixels, (430, 180)));
    // Its shaded side takes a little of the light the sunlit ground throws back up, a little paler.
    assert!(left[0] > left[1] + 60, "the red part on the left: {left:?}");
    assert!(right[1] > right[0] + 60, "the green part on the right: {right:?}");
    let [r, g, _] = rgb_at(&pixels, (320, 180));
    assert!((r - g).abs() < 40, "the sky in the gap between them, neither part: {:?}", rgb_at(&pixels, (320, 180)));
    let stats = renderer.stats();
    assert_eq!(stats.instances, 2, "each part an instance");
    world.despawn(model);
    run(&mut renderer, &world, &mut 0.0, 1);
    assert_eq!(renderer.stats().instances, 0);
}

#[test]
fn a_mesh_without_normals_does_not_black_out_the_picture_through_bloom() {
    use voxear_render::Sky;
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.0, -4.0))));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let pale = renderer.add_material(&MaterialDesc { base_color: [0.8, 0.8, 0.8, 1.0], ..MaterialDesc::default() }).unwrap();
    world.spawn((MeshRenderer::new(plane, pale), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(20.0))));
    // A cube whose normals and tangents have been lost, as some models' seams have them.
    let mut broken = voxear_render::MeshData::cube();
    for vertex in &mut broken.vertices {
        vertex.normal = [0.0; 3];
        vertex.tangent = [0.0; 4];
    }
    let mesh = renderer.add_mesh(&broken).unwrap();
    world.spawn((MeshRenderer::new(mesh, pale), Transform::from_position(Vec3::new(0.0, 1.0, 0.0))));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.8, 0.5).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky::default());
    let mut post = steady_post();
    post.bloom.enabled = true;
    post.bloom.intensity = 0.3;
    post.bloom.scatter = 0.95;
    world.insert_resource(post);
    run(&mut renderer, &world, &mut 0.0, 3);
    let pixels = renderer.read_pixels().unwrap().2;
    keep_image("no normals.png", &pixels);
    // NaN from the cube would spread over every pixel through bloom; the floor round it stays lit.
    let floor = rgb_at(&pixels, (100, 300)).iter().sum::<i32>();
    assert!(floor > 150, "the floor is lit, not blacked out: {floor}");
    assert!(rgb_at(&pixels, (320, 160)).iter().sum::<i32>() > 60, "and the cube is drawn: {:?}", rgb_at(&pixels, (320, 160)));
}

/// A green leafy ball over pale ground, the sun behind it throwing its
/// shadow towards the camera, at `time` of the year in Seasons that turn
/// every plant together, or with no Seasons.
fn seasons_render(time: Option<f32>, leaves: voxear_render::Leaves) -> Option<Vec<u8>> {
    use voxear_render::{Seasons, Sky};
    let mut renderer = renderer()?;
    let mut world = World::new();
    let looking = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -0.3, 1.0).normalize());
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 2.0, -5.0), looking, Vec3::ONE)));
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let pale = renderer.add_material(&MaterialDesc { base_color: [0.8, 0.8, 0.8, 1.0], ..MaterialDesc::default() }).unwrap();
    world.spawn((MeshRenderer::new(plane, pale), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(40.0))));
    let leaf = MaterialDesc { base_color: [0.15, 0.5, 0.08, 1.0], foliage: true, leaves, ..MaterialDesc::default() };
    let material = renderer.add_material(&leaf).unwrap();
    world.spawn((MeshRenderer::new(sphere, material), Transform::new(Vec3::new(0.0, 1.5, 0.0), Quat::IDENTITY, Vec3::splat(2.0))));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -0.6, -0.8).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    if let Some(time) = time {
        world.spawn((Seasons { time_of_year: time, variation: 0.0, ..Seasons::default() }, Transform::default()));
    }
    world.insert_resource(Sky { ambient: 0.6, ..Sky::default() });
    world.insert_resource(steady_post());
    run(&mut renderer, &world, &mut 0.0, 3);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn leaves_turn_in_autumn_and_take_snow_in_winter_unless_they_stay() {
    use voxear_render::{Leaves, Season};
    let render = |season: Option<Season>, leaves| seasons_render(season.map(Season::time), leaves);
    let Some(none) = render(None, Leaves::Turn) else { return };
    let (summer, autumn) = (render(Some(Season::Summer), Leaves::Turn).unwrap(), render(Some(Season::Autumn), Leaves::Turn).unwrap());
    let (winter, pine) = (render(Some(Season::Winter), Leaves::Turn).unwrap(), render(Some(Season::Winter), Leaves::Stay).unwrap());
    keep_image("seasons summer.png", &summer);
    keep_image("seasons autumn.png", &autumn);
    keep_image("seasons winter.png", &winter);
    keep_image("seasons winter pine.png", &pine);
    let (ball, top, shadow) = ((320, 150), (320, 62), (320, 300));
    let sum = |pixel: [i32; 3]| pixel.iter().sum::<i32>();
    let difference = |a: [i32; 3], b: [i32; 3]| a.iter().zip(b).map(|(x, y)| (x - y).abs()).max().unwrap_or(0);
    assert!(difference(rgb_at(&summer, ball), rgb_at(&none, ball)) <= 2, "summer leaves are as made");
    let [r, g, _] = rgb_at(&summer, ball);
    assert!(g > r, "green in summer: {:?}", rgb_at(&summer, ball));
    let [r, g, _] = rgb_at(&autumn, ball);
    assert!(r > g, "and orange in autumn: {:?}", rgb_at(&autumn, ball));
    // Winter: snow on top, and the leaves all still there, shadow and all.
    assert!(sum(rgb_at(&winter, top)) > sum(rgb_at(&summer, top)) + 60, "snow on top in winter: {:?}", rgb_at(&winter, top));
    assert!((sum(rgb_at(&winter, shadow)) - sum(rgb_at(&summer, shadow))).abs() < 30, "the leaves stay on, shadow and all");
    // A pine's needles stay green under their snow.
    let [r, g, _] = rgb_at(&pine, ball);
    assert!(g > r, "a pine stays green: {:?}", rgb_at(&pine, ball));
}

/// A field of small dark plants scattered over pale ground ahead of the
/// camera, 80 metres deep, as one Foliage, drawn out to `draw` metres.
fn foliage_render(draw: f32) -> Option<(Vec<u8>, RenderStats)> {
    foliage_tinted(draw, [0.02, 0.03, 0.02], ([1.0; 3], [1.0; 3]))
}

/// The same field, its plants `color` and tinted between two colours.
fn foliage_tinted(draw: f32, color: [f32; 3], (healthy, dry): ([f32; 3], [f32; 3])) -> Option<(Vec<u8>, RenderStats)> {
    use voxear_render::{Foliage, Plants, Sky, scatter};
    let mut renderer = renderer()?;
    let mut world = World::new();
    let looking = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -0.25, 1.0).normalize());
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 2.0, -2.0), looking, Vec3::ONE)));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let pale = renderer.add_material(&MaterialDesc { base_color: [0.9, 0.9, 0.85, 1.0], ..MaterialDesc::default() }).unwrap();
    let [r, g, b] = color;
    let dark = renderer.add_material(&MaterialDesc { base_color: [r, g, b, 1.0], ..MaterialDesc::default() }).unwrap();
    world.spawn((MeshRenderer::new(plane, pale), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(400.0))));
    let plants = scatter([40.0, 80.0], 4.0, 3, [0.15, 0.25]);
    assert!(plants.len() > 12_000, "a field of them: {}", plants.len());
    let foliage = Foliage {
        mesh: cube,
        material: dark,
        draw_distance: draw,
        fade_distance: 3.0,
        shadow_distance: 15.0,
        healthy_color: healthy,
        dry_color: dry,
        color_spread: 2.0,
        impostors: voxear_render::Impostors::Auto,
        impostor_distance: 60.0,
        voxel_impostors: true,
    };
    world.spawn((foliage, Plants::new(plants), Transform::from_position(Vec3::new(0.0, 0.1, 40.0))));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.8, 0.4).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky::default());
    world.insert_resource(steady_post());
    let stats = run(&mut renderer, &world, &mut 0.0, 3);
    Some((renderer.read_pixels().unwrap().2, stats))
}

/// How many of a band of rows' pixels are dark: plants, against the pale ground.
fn dark_share(pixels: &[u8], rows: std::ops::Range<u32>) -> f32 {
    let points: Vec<(u32, u32)> = rows.flat_map(|y| (0..640).map(move |x| (x, y))).collect();
    let dark = points.iter().filter(|&&at| rgb_at(pixels, at).iter().sum::<i32>() < 150).count();
    dark as f32 / points.len() as f32
}

#[test]
fn plants_are_tinted_between_their_healthy_and_dry_colours_in_patches() {
    // White plants, tinted between red and blue in patches two metres across.
    let Some((pixels, _)) = foliage_tinted(25.0, [0.9; 3], ([1.0, 0.1, 0.1], [0.1, 0.1, 1.0])) else { return };
    keep_image("foliage tinted.png", &pixels);
    let near: Vec<[i32; 3]> = (300..360).flat_map(|y| (0..640).step_by(4).map(move |x| (x, y))).map(|at| rgb_at(&pixels, at)).collect();
    // Their sides take the light the sunlit ground throws back up too, which pales the colours a little.
    let reddish = near.iter().filter(|[r, _, b]| *r > *b + 30).count();
    let bluish = near.iter().filter(|[r, _, b]| *b > *r + 30).count();
    assert!(reddish > 50 && bluish > 50, "patches of both: {reddish} reddish, {bluish} bluish");
}

#[test]
fn foliage_draws_thousands_of_plants_out_to_its_draw_distance() {
    let Some((pixels, stats)) = foliage_render(25.0) else { return };
    keep_image("foliage field.png", &pixels);
    // Near the camera, the bottom of the picture; past 30 metres, the rows just under the horizon, which is at
    // row 96 with the camera two metres up looking 14 degrees down.
    let (near, far) = (dark_share(&pixels, 300..360), dark_share(&pixels, 100..118));
    assert!(near > 0.15, "plants cover the ground near the camera: {near}");
    assert!(far < 0.01, "and none show past their draw distance: {far}");
    let Some((all, _)) = foliage_render(200.0) else { return };
    assert!(dark_share(&all, 100..118) > 0.05, "where a longer draw distance shows them");
    let drawn = stats.drawn_early + stats.drawn_late;
    assert!(stats.instances > 1000 && drawn > 1000, "drawn as instances: {} of {}", drawn, stats.instances);
    assert!(stats.instances < 8000, "only those within their draw distance: {}", stats.instances);
}

/// A spire leaning to one side, so a picture of it upside down or turned
/// the wrong way shows: a square base two metres across, its tip a metre
/// over to +X and three up.
fn leaning_spire() -> voxear_render::MeshData {
    let mut mesh = voxear_render::MeshData::default();
    let tip = Vec3::new(1.0, 3.0, 0.0);
    let base = [Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 0.0, -1.0), Vec3::new(1.0, 0.0, 1.0), Vec3::new(-1.0, 0.0, 1.0)];
    for side in 0..4 {
        let (a, b) = (base[side], base[(side + 1) % 4]);
        let normal = (tip - a).cross(b - a).normalize();
        let at = mesh.vertices.len() as u32;
        for corner in [a, b, tip] {
            mesh.vertices.push(voxear_render::Vertex {
                position: corner.to_array(),
                normal: normal.to_array(),
                uv: [0.5, 0.5],
                tangent: [1.0, 0.0, 0.0, 1.0],
                ..voxear_render::Vertex::default()
            });
        }
        mesh.indices.extend([at, at + 2, at + 1]);
    }
    mesh
}

/// One spire, red, as a Foliage's single plant turned a quarter round, 18
/// metres in front of the camera, drawn as itself or as its impostor.
fn spire_render(impostors: voxear_render::Impostors) -> Option<Vec<u8>> {
    use voxear_render::{Foliage, Plant, Plants, Sky};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -18.0))));
    let spire = renderer.add_mesh(&leaning_spire()).unwrap();
    let red = renderer.add_material(&MaterialDesc { base_color: [0.8, 0.05, 0.03, 1.0], ..MaterialDesc::default() }).unwrap();
    let plants = vec![Plant::new([0.0, 0.0, 0.0], 90.0, 1.0)];
    let foliage = Foliage {
        mesh: spire,
        material: red,
        draw_distance: 100.0,
        fade_distance: 2.0,
        shadow_distance: 0.0,
        healthy_color: [1.0; 3],
        dry_color: [1.0; 3],
        color_spread: 8.0,
        impostors,
        impostor_distance: 5.0,
        voxel_impostors: true,
    };
    // The Obj turned too, so the impostor follows the plant's turn and its Obj's together.
    world.spawn((foliage, Plants::new(plants), Transform::new(Vec3::ZERO, Quat::from_rotation_y(0.6), Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.8, 0.4).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky::default());
    world.insert_resource(steady_post());
    // The first frame asks for the impostor, the next bakes it, and those after draw it.
    run(&mut renderer, &world, &mut 0.0, 4);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn far_plants_are_drawn_as_impostors_that_look_like_them() {
    use voxear_render::Impostors;
    let Some(mesh) = spire_render(Impostors::Off) else { return };
    let impostor = spire_render(Impostors::From).unwrap();
    keep_image("impostor mesh.png", &mesh);
    keep_image("impostor picture.png", &impostor);
    let red = |pixels: &[u8]| -> Vec<bool> {
        pixels.chunks(4).map(|p| i32::from(p[0]) > i32::from(p[1]) + 40 && i32::from(p[0]) > i32::from(p[2]) + 40).collect()
    };
    let (seen, pictured) = (red(&mesh), red(&impostor));
    let both = seen.iter().zip(&pictured).filter(|(a, b)| **a && **b).count();
    let either = seen.iter().zip(&pictured).filter(|(a, b)| **a || **b).count();
    let covered = seen.iter().filter(|a| **a).count();
    assert!(covered > 500, "the spire is in view: {covered} pixels");
    assert_ne!(mesh, impostor, "the impostor is drawn, not the mesh");
    // The same shape, the right way up and round, give or take the picture's angle and its pixels.
    let overlap = both as f32 / either.max(1) as f32;
    assert!(overlap > 0.8, "the impostor covers what the spire does: {overlap:.2} of {covered} pixels");
    // And lit much as it is: the average red within it.
    let average = |pixels: &[u8], mask: &[bool]| {
        let (sum, n) = pixels.chunks(4).zip(mask).filter(|(_, m)| **m).fold((0u32, 0u32), |(s, n), (p, _)| (s + u32::from(p[0]), n + 1));
        sum as f32 / n.max(1) as f32
    };
    let (lit, pictured_lit) = (average(&mesh, &seen), average(&impostor, &pictured));
    assert!((lit - pictured_lit).abs() < 30.0, "lit alike: {lit:.0} and {pictured_lit:.0}");
}

/// A starter tree as a Foliage's one plant at the level's middle, seen
/// from `eye` looking at a point three metres up it, drawn as its mesh or
/// from five metres on as its voxel impostor, or nothing but the sky,
/// casting shadows or not; and how many plants were drawn as voxel
/// impostors.
fn tree_seen(
    renderer: &mut Renderer,
    eye: Vec3,
    tree: Option<(voxear_render::MeshHandle, voxear_render::MaterialHandle, bool)>,
    shadows: bool,
) -> (Vec<u8>, u32) {
    use voxear_render::{Foliage, Impostors, Plant, Plants, Sky};
    let mut world = World::new();
    let looking = Quat::from_rotation_arc(Vec3::Z, (Vec3::new(0.0, 3.0, 0.0) - eye).normalize());
    world.spawn((Camera::default(), Transform::new(eye, looking, Vec3::ONE)));
    if let Some((mesh, material, voxels)) = tree {
        let foliage = Foliage {
            mesh,
            material,
            draw_distance: 200.0,
            fade_distance: 1.0,
            shadow_distance: if shadows { 50.0 } else { 0.0 },
            healthy_color: [1.0; 3],
            dry_color: [1.0; 3],
            color_spread: 8.0,
            impostors: if voxels { Impostors::From } else { Impostors::Off },
            impostor_distance: 5.0,
            voxel_impostors: true,
        };
        world.spawn((foliage, Plants::new(vec![Plant::new([0.0, 0.0, 0.0], 30.0, 1.0)]), Transform::default()));
    }
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.8, 0.4).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky::default());
    world.insert_resource(steady_post());
    let stats = run(renderer, &world, &mut 0.0, 3);
    (renderer.read_pixels().unwrap().2, stats.voxel_impostors)
}

#[test]
fn a_voxel_impostor_covers_the_pixels_its_plant_does_from_every_side() {
    let Some(mut renderer) = renderer() else { return };
    let text = voxear_render::StarterPlant::Tree.model().to_text();
    let model = voxear_render::prepare_model("Tree.boxmodel", &mut |file| match file {
        "Tree.boxmodel" => Ok(text.clone().into_bytes()),
        other => anyhow::bail!("no {other}"),
    })
    .unwrap();
    let imported = renderer.upload_model(&model).unwrap();
    let (mesh, material) = (imported.nodes[0].mesh, imported.nodes[0].material);
    // Round it, from four sides a little above, and from high over it.
    let eyes = [
        Vec3::new(0.0, 5.0, -16.0),
        Vec3::new(16.0, 5.0, 0.0),
        Vec3::new(0.0, 5.0, 16.0),
        Vec3::new(-16.0, 5.0, 0.0),
        Vec3::new(3.0, 18.0, -6.0),
    ];
    // Without shadows: a plant's mesh casts through a coarser LOD than it is drawn with, its impostor its very cubes.
    // Every side first, as the sun's pages keep what was cast till something there changes.
    let mut walked_from = Vec::new();
    for (side, eye) in eyes.into_iter().enumerate() {
        let (sky, _) = tree_seen(&mut renderer, eye, None, false);
        let (seen, none) = tree_seen(&mut renderer, eye, Some((mesh, material, false)), false);
        let (walked, drawn) = tree_seen(&mut renderer, eye, Some((mesh, material, true)), false);
        keep_image(&format!("voxel impostor mesh {side}.png"), &seen);
        keep_image(&format!("voxel impostor walked {side}.png"), &walked);
        assert_eq!(none, 0, "the mesh is drawn as itself");
        assert_eq!(drawn, 1, "and from five metres on as its voxel impostor");
        // Where each covers the sky.
        let over = |pixels: &[u8]| -> Vec<bool> {
            pixels
                .chunks(4)
                .zip(sky.chunks(4))
                .map(|(p, s)| p.iter().zip(s).take(3).any(|(a, b)| a.abs_diff(*b) > 6))
                .collect()
        };
        let (mesh_mask, walked_mask) = (over(&seen), over(&walked));
        let both = mesh_mask.iter().zip(&walked_mask).filter(|(a, b)| **a && **b).count();
        let either = mesh_mask.iter().zip(&walked_mask).filter(|(a, b)| **a || **b).count();
        let covered = mesh_mask.iter().filter(|a| **a).count();
        assert!(covered > 2000, "the tree is in view from side {side}: {covered} pixels");
        let overlap = both as f32 / either.max(1) as f32;
        assert!(overlap > 0.97, "the impostor covers what the tree does from side {side}: {overlap:.3} of {covered}");
        // No pixel the depth pass took and the shading left black, where a ray grazes a cube's side.
        let dark = |p: &[u8]| p.iter().take(3).map(|&c| u32::from(c)).sum::<u32>() < 6;
        let holes = seen.chunks(4).zip(walked.chunks(4)).filter(|(m, w)| !dark(m) && dark(w)).count();
        assert_eq!(holes, 0, "black pixels in the impostor from side {side}");
        // And coloured and lit alike where both are.
        let (mut sum, mut n) = (0i64, 0i64);
        for ((a, b), (m, w)) in seen.chunks(4).zip(walked.chunks(4)).zip(mesh_mask.iter().zip(&walked_mask)) {
            if *m && *w {
                sum += (0..3).map(|c| i64::from(a[c].abs_diff(b[c]))).sum::<i64>();
                n += 3;
            }
        }
        let average = sum as f32 / n.max(1) as f32;
        assert!(average < 12.0, "and looks as it does from side {side}: {average:.1} apart on average");
        walked_from.push((walked, walked_mask));
    }
    // Its cubes shade those under them, from the sunlit sides: the first and the fourth, and from above.
    for side in [0, 3, 4] {
        let (shaded, _) = tree_seen(&mut renderer, eyes[side], Some((mesh, material, true)), true);
        keep_image(&format!("voxel impostor shaded {side}.png"), &shaded);
        let (walked, mask) = &walked_from[side];
        let light = |pixels: &[u8]| -> f32 {
            let covered = pixels.chunks(4).zip(mask).filter(|(_, w)| **w);
            let (sum, n) = covered.fold((0u32, 0u32), |(sum, n), (p, _)| (sum + u32::from(p[1]), n + 1));
            sum as f32 / n.max(1) as f32
        };
        let (lit, dark) = (light(walked), light(&shaded));
        assert!(dark < lit * 0.985, "the impostor shades itself from side {side}: {dark:.1} against {lit:.1}");
    }
}

/// The pole of `wind_render` in a steady wind, its top's vertices given wind
/// masks `top` and its foot's none.
fn masked_pole_render(top: [u8; 4]) -> Option<Vec<u8>> {
    use voxear_render::{MeshData, Sky, WindZone};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 3.0, -9.0))));
    let mut pole = MeshData::primitive(Primitive::Cube);
    for vertex in pole.vertices.iter_mut().filter(|vertex| vertex.position[1] > 0.0) {
        vertex.wind = top;
    }
    let pole = renderer.add_mesh(&pole).unwrap();
    let plant = MaterialDesc { base_color: [0.02, 0.02, 0.02, 1.0], wind_bend: 1.0, ..MaterialDesc::default() };
    let dark = renderer.add_material(&plant).unwrap();
    world.spawn((MeshRenderer::new(pole, dark), Transform::new(Vec3::new(0.0, 3.0, 0.0), Quat::IDENTITY, Vec3::new(0.3, 6.0, 0.3))));
    let wind = WindZone { strength: 2.0, gusts: 0.0, turbulence: 0.0, ..WindZone::default() };
    world.spawn((wind, Transform::new(Vec3::ZERO, Quat::from_rotation_y(std::f32::consts::FRAC_PI_2), Vec3::ONE)));
    world.insert_resource(Sky::default());
    world.insert_resource(steady_post());
    run(&mut renderer, &world, &mut 0.0, 3);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn wind_masks_sway_branches_further_than_the_trunk() {
    let Some(plain) = masked_pole_render(voxear_render::NO_WIND_MASKS) else { return };
    let branch = masked_pole_render([0, 0, 255, 0]).unwrap();
    keep_image("wind masks plain.png", &plain);
    keep_image("wind masks branch.png", &branch);
    let (top, bottom) = (85, 260);
    let lean = |pixels: &[u8]| pole_centre(pixels, top) - pole_centre(pixels, bottom);
    assert!(lean(&plain) > 4.0, "the pole leans in the wind: {}", lean(&plain));
    assert!(lean(&branch) > lean(&plain) + 4.0, "a branch sways further downwind: {} and {}", lean(&branch), lean(&plain));
    assert!((pole_centre(&branch, 282) - pole_centre(&plain, 282)).abs() < 2.0, "and the trunk's foot stays put");
}

/// The sea in `weather`, seen from four metres up, the sun low ahead.
fn ocean_render(weather: voxear_render::Weather) -> Option<Vec<u8>> {
    ocean_spray_render(weather, voxear_render::Ocean::default().spray)
}

/// The sea of ocean_render, with as much spray as `spray` says.
fn ocean_spray_render(weather: voxear_render::Weather, spray: f32) -> Option<Vec<u8>> {
    use voxear_render::{Ocean, Sky};
    let mut renderer = renderer()?;
    let mut world = World::new();
    let look = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -0.08, 1.0).normalize());
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 4.0, 0.0), look, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.35, -1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.6, ..Sky::default() });
    let turned = Transform::new(Vec3::ZERO, Quat::from_rotation_y(0.4), Vec3::ONE);
    world.spawn((Ocean { weather, spray, ..Ocean::default() }, turned));
    let mut time = 40.0;
    run(&mut renderer, &world, &mut time, 20);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn the_sea_is_blue_water_and_a_storm_breaks_into_whitecaps() {
    use voxear_render::Weather;
    let Some(calm) = ocean_render(Weather::Calm) else { return };
    keep_image("ocean calm.png", &calm);
    let stormy = ocean_render(Weather::Stormy).unwrap();
    keep_image("ocean stormy.png", &stormy);
    // Below the horizon, away from the sun's path: water, its blue over its red.
    let water = patch_rgb(&calm, (560, 320), 6);
    assert!(water[2] > water[0] + 15, "the sea is blue: {water:?}");
    // Whitecaps: bright, nearly grey pixels below the horizon, out of the sun's glitter on the left.
    let foam = |pixels: &[u8]| {
        (220..360u32)
            .flat_map(|y| (400..640u32).map(move |x| (x, y)))
            .filter(|&at| {
                let [r, g, b] = rgb_at(pixels, at);
                r > 95 && (b - r).abs() < 40 && (g - r).abs() < 40
            })
            .count()
    };
    let (calm_foam, storm_foam) = (foam(&calm), foam(&stormy));
    assert!(storm_foam > calm_foam * 2 + 50, "a storm's whitecaps: {storm_foam} pixels against {calm_foam} when calm");
}

#[test]
fn a_storm_throws_spray_off_its_breaking_crests() {
    use voxear_render::Weather;
    let Some(bare) = ocean_spray_render(Weather::Stormy, 0.0) else { return };
    let spray = ocean_spray_render(Weather::Stormy, 2.0).unwrap();
    keep_image("ocean spray.png", &spray);
    // Pale drops where the bare sea was darker, below the horizon.
    let paler = (200..360u32)
        .flat_map(|y| (0..640u32).map(move |x| (x, y)))
        .filter(|&at| rgb_at(&spray, at).iter().sum::<i32>() > rgb_at(&bare, at).iter().sum::<i32>() + 45)
        .count();
    assert!(paler > 25, "spray off the crests: {paler} pixels");
}

#[test]
fn a_calm_wind_zone_smooths_the_sea_inside_it() {
    use voxear_render::{Ocean, Sky, Weather, WindShape, WindZone};
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    // From high over the sea, looking down, the left half under a calm Box.
    let (eye, look) = (Vec3::new(0.0, 40.0, 0.0), Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -1.0, 0.001).normalize()));
    world.spawn((Camera::default(), Transform::new(eye, look, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.6, -1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.6, ..Sky::default() });
    world.spawn((Ocean { weather: Weather::Stormy, ..Ocean::default() }, Transform::default()));
    let calm = WindZone { shape: WindShape::Box, strength: 0.0, size: [60.0, 20.0, 120.0], falloff: 2.0, ..WindZone::default() };
    world.spawn((calm, Transform::from_position(Vec3::new(-32.0, 0.0, 0.0))));
    run(&mut renderer, &world, &mut 40.0, 20);
    let pixels = renderer.read_pixels().unwrap().2;
    keep_image("calm wind zone.png", &pixels);
    // How much the sea's brightness varies over a patch: its waves and their foam.
    let rough = |centre: Vec3| {
        let (x, y) = on_screen(eye, look, centre);
        let values: Vec<f32> = (0..24u32)
            .flat_map(|dy| (0..24u32).map(move |dx| (x - 12 + dx, y - 12 + dy)))
            .map(|at| rgb_at(&pixels, at).iter().sum::<i32>() as f32)
            .collect();
        let mean = values.iter().sum::<f32>() / values.len() as f32;
        (values.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / values.len() as f32).sqrt()
    };
    let (inside, outside) = (rough(Vec3::new(-12.0, 0.0, 0.0)), rough(Vec3::new(12.0, 0.0, 0.0)));
    assert!(inside < outside * 0.6, "the sea's roughness inside the calm zone {inside}, outside it {outside}");
}

/// A stream over sand, level, then down through rapids, then level again.
fn stream_render(time: f32) -> Option<(Vec<u8>, Vec3, Quat)> {
    use voxear_render::{Sky, Stream};
    use voxear_scene::{Path, PathPoint};
    let mut renderer = renderer()?;
    let mut world = World::new();
    let eye = Vec3::new(7.0, 5.0, -3.0);
    let look = Quat::from_rotation_arc(Vec3::Z, (Vec3::new(0.0, -1.5, 12.0) - eye).normalize());
    world.spawn((Camera::default(), Transform::new(eye, look, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.4, -0.6, 0.6).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.6, ..Sky::default() });
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let sand = MaterialDesc { base_color: [0.76, 0.66, 0.48, 1.0], roughness: 0.9, ..MaterialDesc::default() };
    let sand = renderer.add_material(&sand).unwrap();
    world.spawn((MeshRenderer::new(plane, sand), Transform::new(Vec3::new(0.0, -3.0, 0.0), Quat::IDENTITY, Vec3::splat(200.0))));
    let point = |y: f32, z: f32| PathPoint { position: [0.0, y, z], width: 4.0 };
    let path = Path { points: vec![point(0.0, 0.0), point(0.0, 12.0), point(-1.5, 17.0), point(-1.5, 30.0)], closed: false };
    world.spawn((Stream::default(), path, Transform::default()));
    let mut time = time;
    run(&mut renderer, &world, &mut time, 10);
    Some((renderer.read_pixels().unwrap().2, eye, look))
}

#[test]
fn a_stream_runs_along_its_path_and_breaks_white_where_it_runs_steep() {
    let Some((pixels, eye, look)) = stream_render(10.0) else { return };
    keep_image("stream.png", &pixels);
    // Its water where it runs level, the sand's warmth gone under it.
    let water = patch_rgb(&pixels, on_screen(eye, look, Vec3::new(0.0, 0.0, 6.0)), 2);
    assert!(water[1] > water[0] + 10, "the stream's water: {water:?}");
    let sand = patch_rgb(&pixels, on_screen(eye, look, Vec3::new(5.0, -3.0, 6.0)), 2);
    assert!(sand[0] > sand[2] + 10, "dry sand beside it: {sand:?}");
    // White water down the drop and churning on past its foot, and none on the level stretch above it: how much of
    // each stretch is white.
    let white = |z: [f32; 2], y: [f32; 2]| {
        let (a, b) = (on_screen(eye, look, Vec3::new(-1.5, y[1], z[1])), on_screen(eye, look, Vec3::new(1.5, y[0], z[0])));
        let spots: Vec<[i32; 3]> =
            (a.1.min(b.1)..=a.1.max(b.1)).flat_map(|y| (a.0.min(b.0)..=a.0.max(b.0)).map(move |x| (x, y))).map(|at| rgb_at(&pixels, at)).collect();
        spots.iter().filter(|c| c.iter().all(|&channel| channel > 130)).count() as f32 / spots.len() as f32
    };
    let (level, steep) = (white([3.0, 9.0], [0.0, 0.0]), white([13.0, 18.5], [-0.4, -1.5]));
    assert!(steep > 0.15 && level < 0.02, "rapids white, the level stretch not: {steep} and {level}");
    // Its ripples drift downstream: half a second on, the water there is not as it was.
    let (later, ..) = stream_render(10.5).unwrap();
    let at = on_screen(eye, look, Vec3::new(0.0, 0.0, 6.0));
    let changed = (0..8u32).flat_map(|dy| (0..8u32).map(move |dx| (at.0 - 4 + dx, at.1 - 4 + dy))).filter(|&p| rgb_at(&pixels, p) != rgb_at(&later, p)).count();
    assert!(changed > 16, "its ripples move: {changed} of 64 pixels changed");
}

/// A level stream six metres wide flowing at `speed`, with a rock standing
/// in its middle fourteen metres down it, seen from downstream of the rock,
/// looking back up at it; over sand a metre under it, or with `deep` over
/// dark ground far below, so only its surface shows.
fn rock_in_stream_render(speed: f32, deep: bool) -> Option<(Vec<u8>, Vec3, Quat)> {
    use voxear_render::{Sky, Stream};
    use voxear_scene::{Path, PathPoint};
    let mut renderer = renderer()?;
    let mut world = World::new();
    let eye = Vec3::new(3.5, 3.0, 21.0);
    let look = Quat::from_rotation_arc(Vec3::Z, (Vec3::new(0.0, 0.0, 14.5) - eye).normalize());
    world.spawn((Camera::default(), Transform::new(eye, look, Vec3::ONE)));
    // The sun behind the camera, so its glare on the water is out of the picture.
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(-0.4, -0.6, -0.6).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.6, ..Sky::default() });
    world.insert_resource(steady_post());
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let (colour, under) = if deep { ([0.03, 0.03, 0.03, 1.0], -8.0) } else { ([0.76, 0.66, 0.48, 1.0], -1.0) };
    let bed = renderer.add_material(&MaterialDesc { base_color: colour, roughness: 0.9, ..MaterialDesc::default() }).unwrap();
    world.spawn((MeshRenderer::new(plane, bed), Transform::new(Vec3::new(0.0, under, 0.0), Quat::IDENTITY, Vec3::splat(200.0))));
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let stone = renderer.add_material(&MaterialDesc { base_color: [0.3, 0.3, 0.3, 1.0], roughness: 0.9, ..MaterialDesc::default() }).unwrap();
    world.spawn((MeshRenderer::new(sphere, stone), Transform::new(Vec3::new(0.0, -0.1, 14.0), Quat::IDENTITY, Vec3::splat(1.4))));
    let point = |z: f32| PathPoint { position: [0.0, 0.0, z], width: 6.0 };
    let path = Path { points: vec![point(0.0), point(20.0), point(40.0)], closed: false };
    world.spawn((Stream { speed, ..Stream::default() }, path, Transform::default()));
    run(&mut renderer, &world, &mut 10.0, 6);
    Some((renderer.read_pixels().unwrap().2, eye, look))
}

#[test]
fn a_calm_stream_lies_smooth_a_fast_one_is_rough_and_leaves_white_water_below_a_rock() {
    let Some((calm, eye, look)) = rock_in_stream_render(0.5, false) else { return };
    let (fast, ..) = rock_in_stream_render(3.5, false).unwrap();
    keep_image("stream calm.png", &calm);
    keep_image("stream fast.png", &fast);
    // How much each pixel differs from the next over a patch of open water beside the rock, with nothing showing
    // through it: ripples make it large.
    let rough = |speed: f32| {
        let (pixels, ..) = rock_in_stream_render(speed, true).unwrap();
        let pixels = &pixels[..];
        let at = on_screen(eye, look, Vec3::new(-1.8, 0.0, 15.0));
        let grey = |p: (u32, u32)| rgb_at(pixels, p).iter().sum::<i32>();
        let spots = (0..24u32).flat_map(|dy| (0..40u32).map(move |dx| (at.0 - 20 + dx, at.1 - 12 + dy)));
        spots.map(|p| (grey((p.0 + 1, p.1)) - grey(p)).abs()).sum::<i32>() as f32 / (24.0 * 40.0)
    };
    let (smooth, rippled) = (rough(0.5), rough(3.5));
    assert!(rippled > smooth * 1.5 + 0.5, "fast water rougher than calm: {rippled} and {smooth}");
    // How white the water is a metre below the rock, where what it disturbs is carried, and a metre and a half
    // above it, where the water has not met it yet: by its dimmest colour.
    let whiteness = |pixels: &[u8], z: f32| *patch_rgb(pixels, on_screen(eye, look, Vec3::new(0.0, 0.0, z)), 3).iter().min().unwrap();
    let (below, above) = (whiteness(&fast, 15.7), whiteness(&fast, 11.8));
    assert!(below > above + 20, "white water below a rock in fast water: {below} against {above} above it");
    let (still_below, still_above) = (whiteness(&calm, 15.7), whiteness(&calm, 11.8));
    assert!(still_below - still_above < (below - above) / 2, "and none in calm water: {still_below} against {still_above}");
    // Calm water over sand shows the sand, and is nowhere white.
    let open = patch_rgb(&calm, on_screen(eye, look, Vec3::new(-1.8, 0.0, 15.0)), 4);
    assert!(open.iter().all(|&c| c < 215) && open[0] + 25 > open[2], "the bed through calm water: {open:?}");
}

#[test]
fn lava_glows_where_it_sets_out_crusts_over_from_its_banks_and_a_lake_of_it_cracks() {
    use voxear_render::{Liquid, Pool, Sky, Stream};
    use voxear_scene::{Path, PathPoint};
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    let eye = Vec3::new(0.0, 12.0, -8.0);
    let look = Quat::from_rotation_arc(Vec3::Z, (Vec3::new(0.0, 0.0, 15.0) - eye).normalize());
    world.spawn((Camera::default(), Transform::new(eye, look, Vec3::ONE)));
    // Dusk, so the glow shows.
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.4, -0.3, 0.6).normalize());
    world.spawn((Light::directional(Vec3::ONE, 0.3), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.1, ..Sky::default() });
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let rock = MaterialDesc { base_color: [0.12, 0.11, 0.1, 1.0], roughness: 0.8, ..MaterialDesc::default() };
    let rock = renderer.add_material(&rock).unwrap();
    world.spawn((MeshRenderer::new(plane, rock), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(200.0))));
    // Level, at a metre a second: as many seconds old as metres from where it sets out. Its banks have crusted over
    // after a few metres; its middle runs on molten for some twenty.
    let point = |z: f32| PathPoint { position: [0.0, 0.3, z], width: 4.0 };
    let path = Path { points: vec![point(0.0), point(20.0), point(40.0)], closed: false };
    world.spawn((Stream { liquid: Liquid::Lava, cooling: 10.0, ..Stream::default() }, path, Transform::default()));
    // A lake that crusts over in a few seconds, so that even where it has just turned over it has plates to show.
    let lake = Pool { liquid: Liquid::Lava, size: [6.0, 6.0], depth: 0.5, cooling: 6.0, ..Pool::default() };
    world.spawn((lake, Transform::from_position(Vec3::new(8.0, 0.2, 14.0))));
    run(&mut renderer, &world, &mut 100.0, 10);
    let pixels = renderer.read_pixels().unwrap().2;
    keep_image("lava.png", &pixels);
    // How much of a stretch of the flow glows: across its middle half, or along one bank.
    let shown = &pixels;
    let glowing = |x: [f32; 2], z: [f32; 2]| {
        let (a, b) = (on_screen(eye, look, Vec3::new(x[0], 0.3, z[1])), on_screen(eye, look, Vec3::new(x[1], 0.3, z[0])));
        let spots: Vec<[i32; 3]> =
            (a.1.min(b.1)..=a.1.max(b.1)).flat_map(|y| (a.0.min(b.0)..=a.0.max(b.0)).map(move |x| rgb_at(shown, (x, y)))).collect();
        spots.iter().filter(|c| c[0] > 120 && c[0] > c[2] + 60).count() as f32 / spots.len() as f32
    };
    let fresh = patch_rgb(&pixels, on_screen(eye, look, Vec3::new(0.0, 0.3, 3.0)), 3);
    assert!(fresh[0] > 120 && fresh[0] > fresh[1] + 10 && fresh[1] > fresh[2] + 20, "molten where it sets out: {fresh:?}");
    let (source, middle, bank) = (glowing([-1.0, 1.0], [2.5, 5.0]), glowing([-0.8, 0.8], [7.0, 15.0]), glowing([1.2, 1.7], [7.0, 15.0]));
    assert!(source > 0.6, "molten where it sets out: {source}");
    assert!(middle > 0.12 && middle > bank * 2.0, "a molten channel between crusted banks ten metres on: {middle} and {bank}");
    let old = glowing([-1.0, 1.0], [32.0, 38.0]);
    assert!(old < source * 0.5, "crusted over, but for its cracks, thirty metres on: {old} against {source}");
    // The lake: dark plates, and molten lava glowing between them.
    let (centre, corner) = (on_screen(eye, look, Vec3::new(8.0, 0.2, 14.0)), on_screen(eye, look, Vec3::new(10.0, 0.2, 16.0)));
    let reach = centre.0.abs_diff(corner.0).max(centre.1.abs_diff(corner.1)).max(4);
    let area: Vec<[i32; 3]> = (centre.1 - reach..centre.1 + reach)
        .flat_map(|y| (centre.0 - reach..centre.0 + reach).map(move |x| (x, y)))
        .map(|at| rgb_at(&pixels, at))
        .collect();
    // Its cracks are a pixel or so wide from here, so they glow less than the flow's molten rock does.
    let glowing = area.iter().filter(|c| c[0] > 90 && c[0] > c[2] + 40).count();
    // Crust is dim, and no redder than the dusk makes the rock round it.
    let dark = area.iter().filter(|c| c[0] < 90 && c[0] < c[2] + 15).count();
    assert!(glowing * 25 > area.len() && dark * 4 > area.len(), "plates and cracks: {glowing} glowing, {dark} dark of {}", area.len());
    // The molten rock far brighter than the crust: the brightest of it against the darkest fifth.
    let mut reds: Vec<i32> = area.iter().map(|c| c[0]).collect();
    reds.sort_unstable();
    let (darkest, brightest) = (reds[reds.len() / 5], reds[reds.len() * 49 / 50]);
    assert!(brightest > 130 && brightest > darkest * 2, "molten rock against crust: {brightest} against {darkest}");
}

/// A lake of lava twenty metres a side at night, seen from its edge along
/// its surface, with nothing else to see: how many pixels above it glow at
/// `time`, where only what stands up out of it shows, a bubble's dome or
/// the blobs one threw up.
fn lava_standing(renderer: &mut Renderer, cooling: f32, time: f32) -> (usize, Vec<u8>) {
    use voxear_render::{Liquid, Pool, Sky};
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 0.3, -10.5))));
    world.insert_resource(Sky { zenith: Vec3::ZERO, horizon: Vec3::ZERO, ground: Vec3::ZERO, ambient: 0.0, stars: 0.0, ..Sky::default() });
    world.insert_resource(steady_post());
    world.spawn((Pool { liquid: Liquid::Lava, size: [20.0, 20.0], depth: 1.0, cooling, ..Pool::default() }, Transform::default()));
    let mut time = time;
    run(renderer, &world, &mut time, 1);
    let pixels = renderer.read_pixels().unwrap().2;
    // The lake's far edge lies a few pixels under the middle of the picture.
    let above = (0..172u32).flat_map(|y| (0..640u32).map(move |x| (x, y))).filter(|&at| rgb_at(&pixels, at)[0] > 60).count();
    (above, pixels)
}

#[test]
fn a_lava_lakes_bubbles_swell_and_burst_and_throw_up_spatter_and_a_crusted_one_lies_still() {
    let Some(mut renderer) = renderer() else { return };
    // Twelve seconds of a lake that is mostly molten, a picture every 0.4 s.
    let counts: Vec<usize> = (0..30)
        .map(|i| {
            let (above, pixels) = lava_standing(&mut renderer, 40.0, 100.0 + 0.4 * i as f32);
            if i % 6 == 0 {
                keep_image(&format!("lava bubbles {i}.png"), &pixels);
            }
            above
        })
        .collect();
    let most = *counts.iter().max().unwrap();
    let showing = counts.iter().filter(|&&count| count > 12).count();
    assert!(most > 60, "a dome or spatter stands well up out of it at some moment: {counts:?}");
    assert!(showing >= 8, "and something does at many moments: {counts:?}");
    let changes = counts.windows(2).filter(|pair| pair[0].abs_diff(pair[1]) > 8).count();
    assert!(changes >= 8, "they come and go: {counts:?}");
    // One that crusts over in a second lies still.
    let still: usize = (0..10).map(|i| lava_standing(&mut renderer, 1.0, 100.0 + 1.1 * i as f32).0).sum();
    assert_eq!(still, 0, "nothing rises from a crusted lake");
}

#[test]
fn lava_lights_the_rock_beside_it() {
    use voxear_render::{Liquid, Pool, Sky};
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    let eye = Vec3::new(7.0, 5.0, -13.0);
    let look = Quat::from_rotation_arc(Vec3::Z, (Vec3::new(7.0, 1.0, 5.0) - eye).normalize());
    world.spawn((Camera::default(), Transform::new(eye, look, Vec3::ONE)));
    world.insert_resource(Sky { zenith: Vec3::ZERO, horizon: Vec3::ZERO, ground: Vec3::ZERO, ambient: 0.0, stars: 0.0, ..Sky::default() });
    world.insert_resource(steady_post());
    world.spawn((Pool { liquid: Liquid::Lava, size: [8.0, 8.0], depth: 1.0, ..Pool::default() }, Transform::default()));
    // A pale wall at the lake's far edge, and another like it fourteen metres along.
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let pale = renderer.add_material(&MaterialDesc { base_color: [0.8, 0.8, 0.8, 1.0], roughness: 0.9, ..MaterialDesc::default() }).unwrap();
    for x in [0.0, 14.0] {
        world.spawn((MeshRenderer::new(cube, pale), Transform::new(Vec3::new(x, 1.5, 5.0), Quat::IDENTITY, Vec3::new(6.0, 3.0, 1.0))));
    }
    run(&mut renderer, &world, &mut 100.0, 4);
    let pixels = renderer.read_pixels().unwrap().2;
    keep_image("lava light.png", &pixels);
    let beside = patch_rgb(&pixels, on_screen(eye, look, Vec3::new(0.0, 1.5, 4.5)), 3);
    let far = patch_rgb(&pixels, on_screen(eye, look, Vec3::new(14.0, 1.5, 4.5)), 3);
    assert!(beside[0] > 40 && beside[0] > beside[2] * 2, "lit orange by the lake at its foot: {beside:?}");
    assert!(far[0] * 8 < beside[0], "and the one out of its reach dark: {far:?}");
}

#[test]
fn up_close_the_sea_has_ripples_finer_than_its_waves() {
    use voxear_render::{Ocean, Sky};
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    // Two metres over the water, looking down into the sun's glints.
    let look = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -0.6, 1.0).normalize());
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 2.0, 0.0), look, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -0.4, -1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.6, ..Sky::default() });
    world.spawn((Ocean::default(), Transform::default()));
    run(&mut renderer, &world, &mut 30.0, 20);
    let pixels = renderer.read_pixels().unwrap().2;
    keep_image("sea up close.png", &pixels);
    // How much each pixel differs from the next across the lower half: ripples a few pixels wide make it large,
    // the waves' long smooth swells small.
    let grey = |at: (u32, u32)| {
        let [r, g, b] = rgb_at(&pixels, at);
        (r + g + b) / 3
    };
    let (mut total, mut count) = (0, 0);
    for y in 200..340u32 {
        for x in 40..600u32 {
            total += (grey((x + 1, y)) - grey((x, y))).abs();
            count += 1;
        }
    }
    // About 2.2 with the ripple cascades, 0.7 without them.
    let detail = total as f32 / count as f32;
    assert!(detail > 1.4, "ripples up close: {detail}");
}

#[test]
fn half_in_the_water_the_view_splits_at_the_waterline() {
    use voxear_render::{Pool, Sky};
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    // Two centimetres under a still pool, looking along it: the near plane crosses the surface above its middle.
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, -0.02, 0.0))));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.2, -0.75, 0.6).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.6, ..Sky::default() });
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let sand = MaterialDesc { base_color: [0.76, 0.66, 0.48, 1.0], roughness: 0.9, ..MaterialDesc::default() };
    let sand = renderer.add_material(&sand).unwrap();
    world.spawn((MeshRenderer::new(plane, sand), Transform::new(Vec3::new(0.0, -8.0, 0.0), Quat::IDENTITY, Vec3::splat(200.0))));
    world.spawn((Pool { size: [60.0, 60.0], depth: 9.0, ..Pool::default() }, Transform::from_position(Vec3::new(0.0, 0.0, 10.0))));
    // A windless day far off, so the Pool, which has the sea's short waves, lies still.
    let still = voxear_render::Ocean { weather: voxear_render::Weather::Custom, wind: 0.2, swell_wind: 0.2, ..Default::default() };
    world.spawn((still, Transform::from_position(Vec3::new(0.0, -50.0, 0.0))));
    run(&mut renderer, &world, &mut 30.0, 10);
    let pixels = renderer.read_pixels().unwrap().2;
    keep_image("half in.png", &pixels);
    // Above the waterline the sky, as it is, bluest; below it, the water's green over everything.
    let sky = patch_rgb(&pixels, (320, 40), 4);
    let under = patch_rgb(&pixels, (320, 300), 4);
    assert!(sky[2] > sky[1] && under[1] > under[0] + 15 && under[1] > under[2], "sky {sky:?} over water {under:?}");
    // The meniscus: a dark line across the view between them.
    let line = (60..200u32).find(|&y| {
        let [r, g, b] = rgb_at(&pixels, (320, y));
        r + g + b < (sky[0] + sky[1] + sky[2]) / 2
    });
    assert!(line.is_some_and(|y| y < 180), "a dark line above the middle: {line:?}");
}

/// A still sea seen from a metre and a half under it, looking up across
/// Snell's window towards a red box standing out of the water, or none.
fn window_render(boxed: bool) -> Option<Vec<u8>> {
    use voxear_render::{Ocean, Sky, Weather};
    let mut renderer = renderer()?;
    let mut world = World::new();
    let look = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, 0.55, 1.0).normalize());
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, -1.5, 0.0), look, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.8, 0.5).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.6, ..Sky::default() });
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let sand = MaterialDesc { base_color: [0.76, 0.66, 0.48, 1.0], roughness: 0.9, ..MaterialDesc::default() };
    let sand = renderer.add_material(&sand).unwrap();
    world.spawn((MeshRenderer::new(plane, sand), Transform::new(Vec3::new(0.0, -6.0, 0.0), Quat::IDENTITY, Vec3::splat(200.0))));
    if boxed {
        let cube = renderer.primitive(Primitive::Cube).unwrap();
        let red = MaterialDesc { base_color: [0.9, 0.05, 0.05, 1.0], roughness: 0.8, ..MaterialDesc::default() };
        let red = renderer.add_material(&red).unwrap();
        world.spawn((MeshRenderer::new(cube, red), Transform::new(Vec3::new(0.0, 1.0, 7.0), Quat::IDENTITY, Vec3::new(6.0, 14.0, 2.0))));
    }
    let still = Ocean { weather: Weather::Custom, wind: 0.5, swell_wind: 0.2, ..Ocean::default() };
    world.spawn((still, Transform::default()));
    run(&mut renderer, &world, &mut 30.0, 10);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn from_under_the_sea_what_stands_over_it_shows_through_snells_window() {
    let (Some(open), Some(boxed)) = (window_render(false), window_render(true)) else { return };
    keep_image("window.png", &boxed);
    // The box above the water, bent down into the window, reddens the surface seen from under it.
    let redder = (0..180u32)
        .flat_map(|y| (0..640u32).map(move |x| (x, y)))
        .filter(|&at| {
            let ([r, g, _], [r0, g0, _]) = (rgb_at(&boxed, at), rgb_at(&open, at));
            (r - g) - (r0 - g0) > 12
        })
        .count();
    assert!(redder > 200, "the box through the window: {redder} pixels");
}

/// From three metres under a calm sea, looking up towards the sun, with
/// its Light Shafts on or off.
fn shafts_render(shafts: bool) -> Option<Vec<u8>> {
    use voxear_render::{Ocean, Sky, Weather};
    let mut renderer = renderer()?;
    let mut world = World::new();
    let toward = Vec3::new(0.0, 0.35, 1.0).normalize();
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, -3.0, 0.0), Quat::from_rotation_arc(Vec3::Z, toward), Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -0.7, -1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.6, ..Sky::default() });
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let sand = MaterialDesc { base_color: [0.76, 0.66, 0.48, 1.0], roughness: 0.9, ..MaterialDesc::default() };
    let sand = renderer.add_material(&sand).unwrap();
    world.spawn((MeshRenderer::new(plane, sand), Transform::new(Vec3::new(0.0, -12.0, 0.0), Quat::IDENTITY, Vec3::splat(300.0))));
    world.spawn((Ocean { weather: Weather::Calm, light_shafts: shafts, ..Ocean::default() }, Transform::default()));
    run(&mut renderer, &world, &mut 30.0, 20);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn under_the_sea_the_waves_focus_sunlight_into_shafts() {
    let (Some(plain), Some(shafts)) = (shafts_render(false), shafts_render(true)) else { return };
    keep_image("shafts.png", &shafts);
    // Below the window, streaks across each row: how much each pixel differs from the one a few to its side.
    let streaks = |pixels: &[u8]| {
        let (mut total, mut count) = (0, 0);
        for y in (200..340u32).step_by(2) {
            for x in (40..600u32).step_by(2) {
                total += (rgb_at(pixels, (x + 6, y))[1] - rgb_at(pixels, (x, y))[1]).abs();
                count += 1;
            }
        }
        total as f32 / count as f32
    };
    let (without, with) = (streaks(&plain), streaks(&shafts));
    assert!(with > without * 1.3 + 0.2, "shafts streak the water: {with:.2} against {without:.2} without them");
}

#[test]
fn coming_up_out_of_the_water_a_film_runs_down_the_lens() {
    use voxear_render::{Ocean, Sky, Weather};
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    // A metre under a still sea, looking along it at a row of posts standing out of it.
    let camera = world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, -1.0, 0.0))));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.7, 0.6).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.6, ..Sky::default() });
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let dark = renderer.add_material(&MaterialDesc { base_color: [0.05, 0.05, 0.05, 1.0], ..MaterialDesc::default() }).unwrap();
    for i in 0..16 {
        let at = Vec3::new(-7.5 + i as f32, 1.0, 8.0);
        world.spawn((MeshRenderer::new(cube, dark), Transform::new(at, Quat::IDENTITY, Vec3::new(0.3, 4.0, 0.3))));
    }
    let still = Ocean { weather: Weather::Custom, wind: 0.5, swell_wind: 0.2, ..Ocean::default() };
    world.spawn((still, Transform::default()));
    run(&mut renderer, &world, &mut 30.0, 10);
    // Up out of it, a little over the water: the posts seen through the water still on the lens, then clear of it.
    world.get_mut::<Transform>(camera).unwrap().position = Vec3::new(0.0, 0.25, 0.0);
    let mut time = 30.5;
    run(&mut renderer, &world, &mut time, 4);
    let wet = renderer.read_pixels().unwrap().2;
    keep_image("film.png", &wet);
    run(&mut renderer, &world, &mut time, 150);
    let dry = renderer.read_pixels().unwrap().2;
    // How sharp the posts are, low on the screen where the film drains last: each pixel against the next across.
    let sharp = |pixels: &[u8]| {
        let (mut total, mut count) = (0, 0);
        for y in (190..300u32).step_by(2) {
            for x in 40..600u32 {
                total += (rgb_at(pixels, (x + 1, y))[1] - rgb_at(pixels, (x, y))[1]).abs();
                count += 1;
            }
        }
        total as f32 / count as f32
    };
    let (through, clear) = (sharp(&wet), sharp(&dry));
    assert!(through < clear * 0.85, "blurred through the film just out: {through:.2}, clear later: {clear:.2}");
}

/// A still sea, seen from `eye` looking along it, with its Specks on or off.
fn specks_render(eye: Vec3, specks: bool) -> Option<Vec<u8>> {
    use voxear_render::{Ocean, Sky, Weather};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(eye)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -0.7, -1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.6, ..Sky::default() });
    let murky = Ocean { weather: Weather::Custom, wind: 0.5, swell_wind: 0.2, murk: 3.0, specks, ..Ocean::default() };
    world.spawn((murky, Transform::default()));
    run(&mut renderer, &world, &mut 30.0, 10);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn specks_drift_in_the_water_and_none_hang_in_the_air() {
    let under = Vec3::new(0.0, -2.0, 0.0);
    let (Some(clear), Some(specked)) = (specks_render(under, false), specks_render(under, true)) else { return };
    keep_image("specks.png", &specked);
    assert!(differing_pixels(&clear, &specked) > 40, "specks under the water");
    let above = Vec3::new(0.0, 2.0, 0.0);
    let (bare, aired) = (specks_render(above, false).unwrap(), specks_render(above, true).unwrap());
    assert_eq!(differing_pixels(&bare, &aired), 0, "none over it");
}

/// A wall of `shade` standing in a still sea, in the sun from behind the
/// camera, seen from three metres off, with the Ocean's Wet Edges on or off.
fn wet_edges_render(wet_edges: bool, shade: f32) -> Option<(Vec<u8>, Vec3, Quat)> {
    use voxear_render::{Ocean, Sky, Weather};
    let mut renderer = renderer()?;
    let mut world = World::new();
    let eye = Vec3::new(0.0, 0.6, -3.0);
    let look = Quat::from_rotation_arc(Vec3::Z, (Vec3::new(0.0, 0.2, 0.0) - eye).normalize());
    world.spawn((Camera::default(), Transform::new(eye, look, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.2, -0.6, 1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.6, ..Sky::default() });
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let wall = MaterialDesc { base_color: [shade, shade, shade, 1.0], roughness: 0.8, ..MaterialDesc::default() };
    let wall = renderer.add_material(&wall).unwrap();
    world.spawn((MeshRenderer::new(cube, wall), Transform::new(Vec3::new(0.0, 1.0, 0.5), Quat::IDENTITY, Vec3::new(6.0, 6.0, 1.0))));
    // Sand three metres down, so the sea is deep right up to the wall and only the wall's own line of foam shows.
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let sand = renderer.add_material(&MaterialDesc { base_color: [0.76, 0.66, 0.48, 1.0], roughness: 0.9, ..MaterialDesc::default() }).unwrap();
    world.spawn((MeshRenderer::new(plane, sand), Transform::new(Vec3::new(0.0, -3.0, 0.0), Quat::IDENTITY, Vec3::splat(60.0))));
    let still = Ocean { weather: Weather::Custom, wind: 0.5, swell_wind: 0.2, wet_edges, ..Ocean::default() };
    world.spawn((still, Transform::default()));
    run(&mut renderer, &world, &mut 30.0, 10);
    Some((renderer.read_pixels().unwrap().2, eye, look))
}

#[test]
fn where_the_water_meets_a_wall_it_foams_and_wets_it() {
    let (Some((dry, eye, look)), Some((wet, ..))) = (wet_edges_render(false, 0.8), wet_edges_render(true, 0.8)) else { return };
    keep_image("wet edges.png", &wet);
    let brightness = |pixels: &[u8], at: Vec3| patch_rgb(pixels, on_screen(eye, look, at), 2).iter().sum::<i32>();
    // On the wall a hand's breadth over the water: darker wet than dry, and a metre up, the same.
    let low = Vec3::new(0.0, 0.07, 0.0);
    assert!(brightness(&wet, low) * 10 < brightness(&dry, low) * 9, "wet over the water: {} against {}", brightness(&wet, low), brightness(&dry, low));
    let high = Vec3::new(0.0, 1.0, 0.0);
    assert!((brightness(&wet, high) - brightness(&dry, high)).abs() < 12, "dry a metre up");
    // On the water right at the foot of a black wall, which the water mirrors dark, a pale line of foam.
    let (dark, foamed) = (wet_edges_render(false, 0.02).unwrap().0, wet_edges_render(true, 0.02).unwrap().0);
    keep_image("wet edges dark.png", &dark);
    keep_image("wet edges foamed.png", &foamed);
    let (x, y) = on_screen(eye, look, Vec3::ZERO);
    let palest = |pixels: &[u8]| {
        (y.saturating_sub(1)..y + 5)
            .map(|row| (x - 40..x + 40).map(|column| rgb_at(pixels, (column, row)).iter().sum::<i32>()).sum::<i32>() / 80)
            .max()
            .unwrap()
    };
    assert!(palest(&foamed) > palest(&dark) + 40, "foam at its foot: {} against {} without", palest(&foamed), palest(&dark));
}

/// A glowing pole that bends as a plant does, standing six metres tall on
/// the bottom of a sea with no Wind Zone, its top two metres under, seen
/// from beside it at `time`.
fn surge_render(time: f32) -> Option<Vec<u8>> {
    use voxear_render::{Ocean, Sky};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, -5.0, -6.0))));
    world.insert_resource(Sky { ambient: 0.6, ..Sky::default() });
    let glowing = MaterialDesc { base_color: [0.0, 0.0, 0.0, 1.0], emissive: [8.0, 8.0, 8.0], wind_bend: 1.0, ..MaterialDesc::default() };
    let glowing = renderer.add_material(&glowing).unwrap();
    // Six cubes stacked a metre each, its origin at its foot, so it bends from there along its length as a plant's
    // mesh does, not leaning whole from its foot as one long cube would.
    let cube = voxear_render::MeshData::primitive(Primitive::Cube);
    let mut pole = voxear_render::MeshData::default();
    for segment in 0..6 {
        let first = pole.vertices.len() as u32;
        pole.vertices.extend(cube.vertices.iter().map(|vertex| {
            let mut vertex = *vertex;
            vertex.position[1] += 0.5 + segment as f32;
            vertex
        }));
        pole.indices.extend(cube.indices.iter().map(|index| first + index));
    }
    let pole = renderer.add_mesh(&pole).unwrap();
    world.spawn((MeshRenderer::new(pole, glowing), Transform::new(Vec3::new(0.0, -8.0, 0.0), Quat::IDENTITY, Vec3::new(0.15, 1.0, 0.15))));
    // The waves running across the view, so the pole sways across it.
    world.spawn((Ocean::default(), Transform::new(Vec3::ZERO, Quat::from_rotation_y(std::f32::consts::FRAC_PI_2), Vec3::ONE)));
    let mut time = time;
    run(&mut renderer, &world, &mut time, 4);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn under_the_sea_a_plant_sways_with_the_swell_without_a_wind() {
    let (Some(now), Some(later)) = (surge_render(30.0), surge_render(32.5)) else { return };
    keep_image("surge.png", &now);
    // Across a row, the middle of the pole: of the columns at least half as bright as the brightest, which are many
    // and as bright as each other where it glows whole.
    let column = |pixels: &[u8], y: u32| {
        let bright = |x: u32| rgb_at(pixels, (x, y)).iter().sum::<i32>();
        let brightest = (0..640u32).map(bright).max().unwrap();
        let lit: Vec<i32> = (0..640u32).filter(|&x| bright(x) * 2 >= brightest).map(|x| x as i32).collect();
        lit.iter().sum::<i32>() / lit.len() as i32
    };
    let (tip, root) = (on_screen(Vec3::new(0.0, -5.0, -6.0), Quat::IDENTITY, Vec3::new(0.0, -2.3, 0.0)), on_screen(Vec3::new(0.0, -5.0, -6.0), Quat::IDENTITY, Vec3::new(0.0, -7.7, 0.0)));
    let moved = (column(&now, tip.1) - column(&later, tip.1)).abs();
    assert!(moved > 4, "its tip sways: {moved} pixels in two and a half seconds");
    let (root_now, root_later) = (column(&now, root.1), column(&later, root.1));
    assert!((root_now - root_later).abs() <= 2, "its root stays: at {root_now} and then {root_later}");
}

#[test]
fn a_stormy_sea_calms_and_stops_at_the_beach() {
    use voxear_render::{Ocean, Sky, Weather};
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    let eye = Vec3::new(-6.0, 4.0, -10.0);
    let look = Quat::from_rotation_arc(Vec3::Z, (Vec3::new(0.0, 0.0, 14.0) - eye).normalize());
    world.spawn((Camera::default(), Transform::new(eye, look, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.7, 0.6).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.6, ..Sky::default() });
    // A beach rising one in ten from under the sea, the shore at z = 10.
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let sand = MaterialDesc { base_color: [0.76, 0.66, 0.48, 1.0], roughness: 0.9, ..MaterialDesc::default() };
    let sand = renderer.add_material(&sand).unwrap();
    let tilt = 0.1f32.atan();
    let beach = Transform::new(Vec3::new(0.0, -1.0, 10.0 - 10.0), Quat::from_rotation_x(-tilt), Vec3::new(200.0, 2.0, 200.0));
    world.spawn((MeshRenderer::new(cube, sand), beach));
    world.spawn((Ocean { weather: Weather::Stormy, ..Ocean::default() }, Transform::default()));
    run(&mut renderer, &world, &mut 30.0, 20);
    let pixels = renderer.read_pixels().unwrap().2;
    keep_image("beach.png", &pixels);
    // A metre up the beach, ten centimetres above the sea: sand, where a storm's waves would wash over it.
    let shore = patch_rgb(&pixels, on_screen(eye, look, Vec3::new(0.0, 0.1, 11.0)), 2);
    assert!(shore[0] > shore[2] + 8, "sand above the waterline, if wet: {shore:?}");
    let sea = patch_rgb(&pixels, on_screen(eye, look, Vec3::new(4.0, 0.0, -2.0)), 3);
    assert!(sea[2] > sea[0] || sea.iter().all(|&c| c > 150), "water out at sea: {sea:?}");
}

/// A closed room with a roof six metres up, its floor flooded 0.4 m deep by
/// a stormy sea that runs on outside its walls, lit by a lamp, at `time`;
/// or the room alone, dry.
fn flooded_room_render(sea: bool, time: f32) -> Option<Vec<u8>> {
    use voxear_render::{Ocean, Sky, Weather};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::new(ROOM_EYE, room_look(), Vec3::ONE)));
    world.spawn((Light::point(Vec3::ONE, 40.0, 30.0), Transform::from_position(Vec3::new(0.0, 4.0, 0.0))));
    world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    let (plane, cube) = (renderer.primitive(Primitive::Plane).unwrap(), renderer.primitive(Primitive::Cube).unwrap());
    let colour = |base_color: [f32; 4]| MaterialDesc { base_color, ..MaterialDesc::default() };
    let grey = renderer.add_material(&colour([0.5, 0.5, 0.5, 1.0])).unwrap();
    let red = renderer.add_material(&colour([0.8, 0.1, 0.1, 1.0])).unwrap();
    world.spawn((MeshRenderer::new(plane, grey), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(20.0))));
    let block = |at: Vec3, size: Vec3| Transform::new(at, Quat::IDENTITY, size);
    for (at, size) in [
        (Vec3::new(0.0, 3.0, 10.0), Vec3::new(20.0, 6.0, 0.5)),
        (Vec3::new(0.0, 3.0, -10.0), Vec3::new(20.0, 6.0, 0.5)),
        (Vec3::new(10.0, 3.0, 0.0), Vec3::new(0.5, 6.0, 20.0)),
        (Vec3::new(-10.0, 3.0, 0.0), Vec3::new(0.5, 6.0, 20.0)),
    ] {
        world.spawn((MeshRenderer::new(cube, red), block(at, size)));
    }
    world.spawn((MeshRenderer::new(cube, grey), block(Vec3::new(0.0, 6.25, 0.0), Vec3::new(20.5, 0.5, 20.5))));
    if sea {
        let level = Transform::from_position(Vec3::new(0.0, 0.4, 0.0));
        world.spawn((Ocean { weather: Weather::Stormy, ..Ocean::default() }, level));
    }
    let mut time = time;
    run(&mut renderer, &world, &mut time, 20);
    Some(renderer.read_pixels().unwrap().2)
}

const ROOM_EYE: Vec3 = Vec3::new(0.0, 1.6, -7.0);

fn room_look() -> Quat {
    Quat::from_rotation_arc(Vec3::Z, (Vec3::new(0.0, 0.4, 9.0) - ROOM_EYE).normalize())
}

#[test]
fn a_sea_floods_a_room_under_its_roof_and_lies_calm_inside_its_walls() {
    let (Some(dry), Some(early)) = (flooded_room_render(false, 30.0), flooded_room_render(true, 30.0)) else { return };
    let late = flooded_room_render(true, 33.3).unwrap();
    keep_image("flooded room.png", &early);
    keep_image("flooded room later.png", &late);
    // The floor halfway to the far wall, under the roof: water over it, not the ground taken for the roof.
    let floor = on_screen(ROOM_EYE, room_look(), Vec3::new(0.0, 0.4, 2.0));
    let (bare, flooded) = (patch_rgb(&dry, floor, 4), patch_rgb(&early, floor, 4));
    let apart = (0..3).map(|c| (bare[c] - flooded[c]).abs()).sum::<i32>();
    assert!(apart > 15, "water over the floor: {flooded:?} against the dry floor {bare:?}");
    // Half a metre above the still water, on the far wall: dry wall, red, as the storm outside cannot reach in.
    let wall = on_screen(ROOM_EYE, room_look(), Vec3::new(0.0, 0.9, 9.7));
    for (pixels, when) in [(&early, "early"), (&late, "later")] {
        let rgb = patch_rgb(pixels, wall, 2);
        assert!(rgb[0] > rgb[2] + 25, "the wall above the water stays dry ({when}): {rgb:?}");
    }
}

/// A calm sea at night over sand three metres down, with a lamp a metre
/// under its surface, `lamp`, or none; with the sea or without it; seen from
/// `eye`, looking at the sand under the lamp.
fn lamp_in_water_render(sea: bool, lamp: bool, eye: Vec3) -> Option<Vec<u8>> {
    use voxear_render::{Ocean, Sky, Weather};
    let mut renderer = renderer()?;
    let mut world = World::new();
    let look = Quat::from_rotation_arc(Vec3::Z, (LAMP_SAND - eye).normalize());
    world.spawn((Camera::default(), Transform::new(eye, look, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.02, ..Sky::default() });
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let sand = MaterialDesc { base_color: [0.76, 0.66, 0.48, 1.0], roughness: 0.9, ..MaterialDesc::default() };
    let sand = renderer.add_material(&sand).unwrap();
    let floor = Transform::new(Vec3::new(0.0, -3.0, 0.0), Quat::IDENTITY, Vec3::splat(60.0));
    world.spawn((MeshRenderer::new(plane, sand), floor));
    if lamp {
        let light = Transform::from_position(LAMP_SAND + Vec3::new(0.0, 2.0, 0.0));
        world.spawn((Light::point(Vec3::ONE, 30.0, 12.0), light));
    }
    if sea {
        world.spawn((Ocean { weather: Weather::Calm, ..Ocean::default() }, Transform::default()));
    }
    let mut post = steady_post();
    post.exposure = voxear_render::Exposure { compensation: 2.0, ..post.exposure };
    world.insert_resource(post);
    run(&mut renderer, &world, &mut 20.0, 20);
    Some(renderer.read_pixels().unwrap().2)
}

const LAMP_SAND: Vec3 = Vec3::new(0.0, -3.0, 6.0);

#[test]
fn a_lamp_under_water_glows_in_it_and_lights_the_sand_through_it() {
    let above = Vec3::new(0.0, 3.0, -2.0);
    let render = |sea: bool, lamp: bool| lamp_in_water_render(sea, lamp, above);
    let (Some(dry), Some(wet), Some(dark)) = (render(false, true), render(true, true), render(true, false)) else {
        return;
    };
    let under = Vec3::new(0.0, -1.5, -2.0);
    let below = lamp_in_water_render(true, true, under).unwrap();
    keep_image("lamp in air.png", &dry);
    keep_image("lamp in water.png", &wet);
    keep_image("lamp in water from under.png", &below);
    let at = |eye: Vec3, point: Vec3| {
        on_screen(eye, Quat::from_rotation_arc(Vec3::Z, (LAMP_SAND - eye).normalize()), point)
    };
    // The sand under the lamp, lit through two metres of water: dimmer, and its red taken first.
    let sand = at(above, LAMP_SAND);
    let (in_air, in_water) = (patch_rgb(&dry, sand, 4), patch_rgb(&wet, sand, 4));
    assert!(in_water[0] * 10 < in_air[0] * 7, "the water dims the lamp's light: {in_water:?} against {in_air:?}");
    assert!(in_water[1] > in_water[0], "and takes its red first: {in_water:?}");
    // Seen from under the water, the water round the lamp glows, more than further off.
    let lamp = LAMP_SAND + Vec3::new(0.0, 2.0, 0.0);
    let round = patch_rgb(&below, at(under, lamp), 3);
    let off = patch_rgb(&below, at(under, lamp + Vec3::new(6.0, 0.0, 0.0)), 3);
    let bright = |rgb: [i32; 3]| rgb.iter().sum::<i32>();
    assert!(bright(round) > bright(off) + 60, "a glow round the lamp: {round:?} against {off:?} further off");
    // From above, the water over it is brighter than with no lamp.
    let over = at(above, lamp);
    let (unlit, lit) = (patch_rgb(&dark, over, 4), patch_rgb(&wet, over, 4));
    assert!(bright(lit) > bright(unlit) + 60, "the water over it lit: {lit:?} against {unlit:?}");
}

#[test]
fn a_lamp_over_the_water_glints_on_it() {
    let above = Vec3::new(0.0, 3.0, -2.0);
    let (Some(dark), Some(lit)) = (lamp_over_water_render(false), lamp_over_water_render(true)) else { return };
    keep_image("lamp over water.png", &lit);
    let look = Quat::from_rotation_arc(Vec3::Z, (LAMP_SAND - above).normalize());
    // Where the lamp half a metre over the water shows in it: the water straight under it, seen from the camera.
    let under = on_screen(above, look, Vec3::new(0.0, 0.0, 6.0));
    let bright = |rgb: [i32; 3]| rgb.iter().sum::<i32>();
    let (before, after) = (patch_rgb(&dark, under, 6), patch_rgb(&lit, under, 6));
    assert!(bright(after) > bright(before) + 60, "the lamp lights the water under it: {after:?} against {before:?}");
}

/// The calm night sea of lamp_in_water_render, with a lamp half a metre
/// over its surface, or none.
fn lamp_over_water_render(lamp: bool) -> Option<Vec<u8>> {
    use voxear_render::{Ocean, Sky, Weather};
    let mut renderer = renderer()?;
    let mut world = World::new();
    let eye = Vec3::new(0.0, 3.0, -2.0);
    let look = Quat::from_rotation_arc(Vec3::Z, (LAMP_SAND - eye).normalize());
    world.spawn((Camera::default(), Transform::new(eye, look, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.02, ..Sky::default() });
    if lamp {
        world.spawn((Light::point(Vec3::ONE, 10.0, 12.0), Transform::from_position(Vec3::new(0.0, 0.5, 6.0))));
    }
    world.spawn((Ocean { weather: Weather::Calm, ..Ocean::default() }, Transform::default()));
    let mut post = steady_post();
    post.exposure = voxear_render::Exposure { compensation: 2.0, ..post.exposure };
    world.insert_resource(post);
    run(&mut renderer, &world, &mut 20.0, 20);
    Some(renderer.read_pixels().unwrap().2)
}

/// A Particle System, `system`, at `at`, before a grey wall standing three
/// metres along +Z, seen from six metres off, `seconds` after it started;
/// or none.
fn particles_render(system: Option<voxear_render::ParticleSystem>, at: Vec3, seconds: f32) -> Option<Vec<u8>> {
    use voxear_render::{ParticlePlayback, Sky};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -6.0))));
    world.insert_resource(Sky { ambient: 0.1, ..Sky::default() });
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let grey = MaterialDesc { base_color: [0.3, 0.3, 0.3, 1.0], ..MaterialDesc::default() };
    let grey = renderer.add_material(&grey).unwrap();
    let wall = Transform::new(Vec3::new(0.0, 2.0, 3.0), Quat::IDENTITY, Vec3::new(12.0, 6.0, 0.2));
    world.spawn((MeshRenderer::new(cube, grey), wall));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.6, 1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 1.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    let mut time = 10.0;
    if let Some(system) = system {
        let playback = ParticlePlayback { started: time - seconds, stopped: None };
        world.spawn((system, playback, Transform::from_position(at)));
    }
    world.insert_resource(steady_post());
    run(&mut renderer, &world, &mut time, 2);
    Some(renderer.read_pixels().unwrap().2)
}

/// Sparks: bright, added to what is behind them, shooting up out of a cone.
fn sparks() -> voxear_render::ParticleSystem {
    use voxear_render::{ParticleBlend, ParticleSystem};
    ParticleSystem {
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
    }
}

/// How many pixels of `pixels` are much brighter in red than in `before`.
fn brighter_pixels(pixels: &[u8], before: &[u8]) -> usize {
    let all = (0..360u32).flat_map(|y| (0..640u32).map(move |x| (x, y)));
    all.filter(|&at| rgb_at(pixels, at)[0] > rgb_at(before, at)[0] + 40).count()
}

#[test]
fn a_particle_system_sends_out_sparks_that_fall_back_and_stops_when_it_is_done() {
    use voxear_render::ParticleSystem;
    let Some(empty) = particles_render(None, Vec3::ZERO, 0.0) else { return };
    let going = particles_render(Some(sparks()), Vec3::ZERO, 2.0).unwrap();
    keep_image("particles sparks.png", &going);
    let shown = brighter_pixels(&going, &empty);
    assert!(shown > 300, "sparks over the wall: {shown} pixels");
    // A round of one second that does not loop, three seconds on: every spark has died.
    let once = ParticleSystem { looping: false, duration: 1.0, ..sparks() };
    let done = particles_render(Some(once), Vec3::ZERO, 3.0).unwrap();
    assert_eq!(brighter_pixels(&done, &empty), 0, "nothing once it is done");
    // Behind the wall, rising slowly, none show over it.
    let slow = ParticleSystem { gravity: 0.0, speed: [0.5, 1.0], ..sparks() };
    let behind = particles_render(Some(slow), Vec3::new(0.0, 0.5, 5.0), 2.0).unwrap();
    assert_eq!(brighter_pixels(&behind, &empty), 0, "hidden behind the wall");
}

#[test]
fn curves_over_life_set_a_particles_opacity_colour_and_speed() {
    use voxear_core::curve::{Curve, Gradient};
    use voxear_render::ParticleSystem;
    let Some(empty) = particles_render(None, Vec3::ZERO, 0.0) else { return };
    let render = |system: ParticleSystem| particles_render(Some(system), Vec3::ZERO, 2.0).unwrap();
    let hidden = render(ParticleSystem { opacity_curve: Curve::flat(0.0), ..sparks() });
    assert_eq!(brighter_pixels(&hidden, &empty), 0, "no opacity all their lives, none show");
    let blue = render(ParticleSystem { color_gradient: Gradient::new(&[[0.0, 0.1, 0.2, 1.0]]), ..sparks() });
    keep_image("particles blue.png", &blue);
    let bluer = (0..360u32)
        .flat_map(|y| (0..640u32).map(move |x| (x, y)))
        .filter(|&at| rgb_at(&blue, at)[2] > rgb_at(&empty, at)[2] + 40 && rgb_at(&blue, at)[0] < rgb_at(&blue, at)[2])
        .count();
    assert!(bluer > 200, "blue all their lives: {bluer} pixels");
    // Not flying at all, they only fall from where they set out: none above it.
    let still = render(ParticleSystem { speed_curve: Curve::flat(0.0), ..sparks() });
    let upper = (0..170u32).flat_map(|y| (0..640u32).map(move |x| (x, y)));
    let above = upper.filter(|&at| rgb_at(&still, at)[0] > rgb_at(&empty, at)[0] + 40).count();
    let flying = brighter_pixels(&render(sparks()), &empty);
    assert!(above == 0 && flying > 300, "none rise when they do not fly: {above} pixels up, {flying} when they do");
}

/// Sparks in thick height fog, `near` or far off, in front of a dark wall
/// sixty metres away; or none.
fn fogged_sparks_render(sparks_at: Option<Vec3>) -> Option<Vec<u8>> {
    use voxear_render::{Fog, ParticlePlayback, Sky};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -6.0))));
    world.insert_resource(Sky { ambient: 0.1, ..Sky::default() });
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let dark = MaterialDesc { base_color: [0.05, 0.05, 0.05, 1.0], ..MaterialDesc::default() };
    let dark = renderer.add_material(&dark).unwrap();
    let wall = Transform::new(Vec3::new(0.0, 5.0, 54.0), Quat::IDENTITY, Vec3::new(200.0, 30.0, 0.2));
    world.spawn((MeshRenderer::new(cube, dark), wall));
    let mut time = 10.0;
    if let Some(at) = sparks_at {
        let playback = ParticlePlayback { started: time - 2.0, stopped: None };
        world.spawn((sparks(), playback, Transform::from_position(at)));
    }
    let mut post = steady_post();
    post.fog = Fog { enabled: true, density: 0.05, height_falloff: 0.01, color: Some([0.6, 0.6, 0.6]), ..post.fog };
    world.insert_resource(post);
    run(&mut renderer, &world, &mut time, 2);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn particles_are_fogged_as_far_off_as_they_are() {
    let Some(empty) = fogged_sparks_render(None) else { return };
    let near = fogged_sparks_render(Some(Vec3::new(-1.5, 0.5, -1.0))).unwrap();
    let far = fogged_sparks_render(Some(Vec3::new(1.5, 0.5, 30.0))).unwrap();
    keep_image("particles fog near.png", &near);
    keep_image("particles fog far.png", &far);
    let (shown_near, shown_far) = (brighter_pixels(&near, &empty), brighter_pixels(&far, &empty));
    assert!(shown_near > 300, "sparks five metres off show through the fog: {shown_near} pixels");
    assert!(shown_far * 4 < shown_near, "those thirty-five off fade into it: {shown_far} against {shown_near}");
}

/// The scene `particles_render` draws, with `system` at the origin started
/// two seconds ago, after `frames` frames; `stir` adds what moves the air,
/// and `each` runs before every frame with the system's Obj.
fn simulated_render(
    system: voxear_render::ParticleSystem,
    frames: u32,
    stir: impl FnOnce(&mut World),
    mut each: impl FnMut(&mut World, voxear_ecs::Entity),
) -> Option<(Vec<u8>, RenderStats)> {
    use voxear_render::{ParticlePlayback, Sky};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -6.0))));
    world.insert_resource(Sky { ambient: 0.1, ..Sky::default() });
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let grey = MaterialDesc { base_color: [0.3, 0.3, 0.3, 1.0], ..MaterialDesc::default() };
    let grey = renderer.add_material(&grey).unwrap();
    let wall = Transform::new(Vec3::new(0.0, 2.0, 3.0), Quat::IDENTITY, Vec3::new(12.0, 6.0, 0.2));
    world.spawn((MeshRenderer::new(cube, grey), wall));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.6, 1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 1.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    let mut time = 10.0;
    let playback = ParticlePlayback { started: time - 2.0, stopped: None };
    let obj = world.spawn((system, playback, Transform::from_position(Vec3::ZERO)));
    world.insert_resource(steady_post());
    stir(&mut world);
    let mut stats = RenderStats::default();
    for _ in 0..frames {
        each(&mut world, obj);
        stats = run(&mut renderer, &world, &mut time, 0);
    }
    Some((renderer.read_pixels().unwrap().2, stats))
}

/// Where the pixels of `pixels` much brighter in red than in `before` are:
/// how many, their middle across the picture, and how far they reach from
/// their leftmost to their rightmost.
fn bright_spread(pixels: &[u8], before: &[u8]) -> (usize, f32, u32) {
    let all = (0..360u32).flat_map(|y| (0..640u32).map(move |x| (x, y)));
    let bright: Vec<u32> = all.filter(|&at| rgb_at(pixels, at)[0] > rgb_at(before, at)[0] + 40).map(|(x, _)| x).collect();
    let middle = bright.iter().sum::<u32>() as f32 / bright.len().max(1) as f32;
    let reach = bright.iter().max().unwrap_or(&0) - bright.iter().min().unwrap_or(&0);
    (bright.len(), middle, reach)
}

#[test]
fn a_simulated_system_draws_as_one_worked_out_from_age_while_nothing_stirs_it() {
    use voxear_render::{ParticleSpace, ParticleSystem};
    let Some(empty) = particles_render(None, Vec3::ZERO, 0.0) else { return };
    let from_age = particles_render(Some(sparks()), Vec3::ZERO, 2.0).unwrap();
    // In the world rather than with its Obj, so its particles are kept and stepped; nothing else differs.
    let kept = ParticleSystem { space: ParticleSpace::World, ..sparks() };
    assert!(kept.is_simulated() && !sparks().is_simulated());
    // Its first frame: every spark it would have out by now, each where its age has it.
    let (first, _) = simulated_render(kept, 1, |_| {}, |_, _| {}).unwrap();
    keep_image("particles simulated first.png", &first);
    // And a second of frames on, having been stepped all the while.
    let (later, stats) = simulated_render(kept, 60, |_| {}, |_, _| {}).unwrap();
    keep_image("particles simulated later.png", &later);
    let (by_age, _, reach_by_age) = bright_spread(&from_age, &empty);
    for (name, pixels) in [("at first", &first), ("a second on", &later)] {
        let (shown, _, reach) = bright_spread(pixels, &empty);
        assert!(shown * 10 > by_age * 7 && shown * 7 < by_age * 10, "{name}: {shown} pixels against {by_age}");
        assert!(reach.abs_diff(reach_by_age) < 40, "{name}: {reach} pixels across against {reach_by_age}");
    }
    // 200 a second living a second to a second and a half: 250 alive, give or take, in room for 300.
    let counts = stats.particles;
    assert!((200..=300).contains(&counts.alive), "alive: {}", counts.alive);
    assert_eq!((counts.awake, counts.systems, counts.reserved, counts.left_out), (1, 1, 512, 0));
}

#[test]
fn the_wind_carries_simulated_particles_downwind_and_turbulence_spreads_them() {
    use voxear_render::{ParticleSystem, WindZone};
    let Some(empty) = particles_render(None, Vec3::ZERO, 0.0) else { return };
    // Embers drifting straight up in a thin column, light enough for the air to take.
    let embers = ParticleSystem { gravity: 0.0, speed: [1.0, 1.2], angle: 0.0, radius: 0.02, lifetime: [2.0, 2.0], ..sparks() };
    let blown = |wind: f32, along: f32| {
        let stir = |world: &mut World| {
            let zone = WindZone { strength: 1.0, gusts: 0.0, turbulence: 0.0, ..WindZone::default() };
            // A Wind Zone blows along its Obj's +Z: turned to blow along the world's X, one way or the other.
            let turned = Quat::from_rotation_y(along * std::f32::consts::FRAC_PI_2);
            world.spawn((zone, Transform::new(Vec3::ZERO, turned, Vec3::ONE)));
        };
        simulated_render(ParticleSystem { wind, ..embers }, 120, stir, |_, _| {}).unwrap().0
    };
    let one_way = blown(1.0, 1.0);
    let other_way = blown(1.0, -1.0);
    keep_image("particles wind.png", &one_way);
    let ((_, one, _), (_, other, _)) = (bright_spread(&one_way, &empty), bright_spread(&other_way, &empty));
    assert!((one - other).abs() > 60.0, "blown apart by winds from either side: {one} and {other} across");
    assert!((one - 320.0) * (other - 320.0) < 0.0, "one to each side of where they rise from: {one} and {other}");
    // Turbulence alone: the column no longer rises straight, and spreads.
    let straight = simulated_render(ParticleSystem { turbulence: 0.0001, ..embers }, 120, |_| {}, |_, _| {}).unwrap().0;
    let stirred = ParticleSystem { turbulence: 1.5, turbulence_size: 0.8, ..embers };
    let stirred = simulated_render(stirred, 120, |_| {}, |_, _| {}).unwrap().0;
    keep_image("particles turbulence.png", &stirred);
    let ((_, _, narrow), (shown, _, wide)) = (bright_spread(&straight, &empty), bright_spread(&stirred, &empty));
    assert!(shown > 100 && wide > narrow + 30, "stirred, they spread: {wide} pixels across against {narrow}");
}

#[test]
fn particles_in_the_world_stay_behind_as_their_obj_moves_on() {
    use voxear_render::{ParticleSpace, ParticleSystem};
    let Some(empty) = particles_render(None, Vec3::ZERO, 0.0) else { return };
    // Hanging where they are sent out, their Obj moving three metres across in a second.
    let hanging = ParticleSystem { gravity: 0.0, speed: [0.0, 0.0], lifetime: [3.0, 3.0], wind: 0.0001, ..sparks() };
    let moving = |world: &mut World, obj| world.get_mut::<Transform>(obj).unwrap().position.x += 0.05;
    let with_obj = simulated_render(hanging, 60, |_| {}, moving).unwrap().0;
    let left = simulated_render(ParticleSystem { space: ParticleSpace::World, ..hanging }, 60, |_| {}, moving).unwrap().0;
    keep_image("particles left behind.png", &left);
    let ((_, _, together), (_, _, trail)) = (bright_spread(&with_obj, &empty), bright_spread(&left, &empty));
    assert!(together < 60, "those in their Obj's space move with it, in one clump: {together} pixels across");
    assert!(trail > 150, "those in the world are left along its way: {trail} pixels across");
}

#[test]
fn a_force_field_pulls_particles_its_way_and_a_blast_throws_them_out() {
    use voxear_render::{Blast, EmitShape, ForceField, ForceKind, ParticleBlasts, ParticleSystem};
    let Some(empty) = particles_render(None, Vec3::ZERO, 0.0) else { return };
    // A ball of sparks hanging in the air a metre and a half up, which only forces move.
    let hanging = ParticleSystem {
        shape: EmitShape::Sphere,
        radius: 0.6,
        speed: [0.0, 0.0],
        gravity: 0.0,
        lifetime: [3.0, 3.0],
        forces: 1.0,
        ..sparks()
    };
    let lifted = |world: &mut World, obj| world.get_mut::<Transform>(obj).unwrap().position.y = 1.5;
    let pulled = |side: f32| {
        let stir = |world: &mut World| {
            let field = ForceField { kind: ForceKind::Attract, strength: 6.0, radius: 8.0 };
            world.spawn((field, Transform::from_position(Vec3::new(3.0 * side, 1.5, 0.0))));
        };
        simulated_render(hanging, 90, stir, lifted).unwrap().0
    };
    let (one_way, other_way) = (pulled(1.0), pulled(-1.0));
    keep_image("particles attracted.png", &one_way);
    let ((_, one, _), (_, other, _)) = (bright_spread(&one_way, &empty), bright_spread(&other_way, &empty));
    assert!((one - other).abs() > 60.0, "pulled apart by fields to either side: {one} and {other} across");
    assert!((one - 320.0) * (other - 320.0) < 0.0, "one to each side of where they hang: {one} and {other}");
    // A blast in the ball's middle, half a second in: it is thrown wide. One that takes no forces hangs on.
    let blast = |world: &mut World| {
        let blast = Blast { at: Vec3::new(0.0, 1.5, 0.0), radius: 4.0, speed: 5.0, started: 10.5 };
        world.insert_resource(ParticleBlasts(vec![blast]));
    };
    let still = simulated_render(hanging, 75, |_| {}, lifted).unwrap().0;
    let thrown = simulated_render(hanging, 75, blast, lifted).unwrap().0;
    let deaf = ParticleSystem { forces: 0.0, wind: 0.0001, ..hanging };
    let unmoved = simulated_render(deaf, 75, blast, lifted).unwrap().0;
    keep_image("particles blast.png", &thrown);
    let ((_, _, hung), (_, _, wide), (_, _, same)) =
        (bright_spread(&still, &empty), bright_spread(&thrown, &empty), bright_spread(&unmoved, &empty));
    assert!(wide > hung + 80, "thrown out by the blast: {wide} pixels across against {hung}");
    assert!(same.abs_diff(hung) < 20, "one that takes no forces is not: {same} against {hung}");
}

/// The floor scene with `starter` played at the fountain's foot (or `height` above it), `seconds` after it
/// started, at 60 frames a second.
fn starter_render(starter: voxear_render::Starter, height: f32, seconds: f32) -> Option<(Vec<u8>, RenderStats)> {
    use voxear_render::{EffectRef, ParticlePlayback, ParticleSystem, Sky, WindZone};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -6.0))));
    world.insert_resource(Sky { ambient: 0.1, ..Sky::default() });
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let grey = MaterialDesc { base_color: [0.3, 0.3, 0.3, 1.0], ..MaterialDesc::default() };
    let grey = renderer.add_material(&grey).unwrap();
    let wall = Transform::new(Vec3::new(0.0, 2.0, 3.0), Quat::IDENTITY, Vec3::new(12.0, 6.0, 0.2));
    world.spawn((MeshRenderer::new(cube, grey), wall));
    let slab = Transform::new(Vec3::new(0.0, -0.5, 0.0), Quat::IDENTITY, Vec3::new(12.0, 1.0, 12.0));
    world.spawn((MeshRenderer::new(cube, grey), slab));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.6, 1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 1.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    // A light air across the view, for what the wind takes.
    let breeze = WindZone { strength: 0.25, gusts: 0.0, turbulence: 0.0, ..WindZone::default() };
    world.spawn((breeze, Transform::new(Vec3::ZERO, Quat::from_rotation_y(std::f32::consts::FRAC_PI_2), Vec3::ONE)));
    let mut time = 10.0;
    let system = ParticleSystem { effect: Some(EffectRef::Builtin(starter)), ..ParticleSystem::default() };
    let playback = ParticlePlayback { started: time, stopped: None };
    world.spawn((system, playback, Transform::from_position(Vec3::new(0.0, height, 0.0))));
    world.insert_resource(steady_post());
    let stats = run(&mut renderer, &world, &mut time, (seconds * 60.0) as u32);
    Some((renderer.read_pixels().unwrap().2, stats))
}

#[test]
fn every_starter_plays_its_emitters_and_shows() {
    use voxear_render::Starter;
    let Some(empty) = floor_render(None) else { return };
    // When each is at its fullest, and how high over the floor it is played from.
    for starter in Starter::ALL {
        let (height, seconds) = match starter {
            Starter::Rain | Starter::Snow => (4.0, 2.5),
            Starter::MuzzleFlash => (1.2, 0.0),
            Starter::Explosion => (0.3, 0.3),
            Starter::Fireball | Starter::Grenade | Starter::GroundBlast => (0.3, 0.3),
            Starter::Blood | Starter::Mud => (0.6, 0.35),
            Starter::Clippings => (0.4, 0.15),
            Starter::Magic => (1.2, 2.0),
            _ => (0.1, 3.0),
        };
        let (shown, stats) = starter_render(starter, height, seconds).unwrap();
        keep_image(&format!("starter {}.png", starter.name().to_lowercase()), &shown);
        let changed = differing_pixels(&shown, &empty);
        assert!(changed > 150, "{} shows: {changed} pixels", starter.name());
        let simulated = starter.effect().emitters.iter().filter(|emitter| emitter.system.is_simulated()).count() as u32;
        assert_eq!(stats.particles.systems, simulated, "{}: each simulated emitter has room of its own", starter.name());
    }
}

#[test]
fn an_emitter_waits_its_delay_and_a_texture_draws_its_pictures() {
    use voxear_render::{BuiltinTexture, ParticleSystem, ParticleTexture};
    let Some(empty) = particles_render(None, Vec3::ZERO, 0.0) else { return };
    // Three seconds' delay, two seconds in: nothing yet. Simulated or not.
    let waiting = ParticleSystem { delay: 3.0, ..sparks() };
    assert_eq!(brighter_pixels(&particles_render(Some(waiting), Vec3::ZERO, 2.0).unwrap(), &empty), 0);
    let kept = ParticleSystem { wind: 0.0001, ..waiting };
    assert_eq!(brighter_pixels(&particles_render(Some(kept), Vec3::ZERO, 2.0).unwrap(), &empty), 0);
    assert!(brighter_pixels(&particles_render(Some(kept), Vec3::ZERO, 4.5).unwrap(), &empty) > 300, "then it plays");
    // Rings rather than dots: bright round their edge, and dark in their middles.
    let big = ParticleSystem { size: [0.6, 0.6], rate: 6.0, speed: [0.5, 0.5], gravity: 0.0, angle: 60.0, ..sparks() };
    let dots = particles_render(Some(big), Vec3::ZERO, 2.0).unwrap();
    let rings = ParticleSystem { texture: ParticleTexture::Builtin(BuiltinTexture::Ring), ..big };
    let rings = particles_render(Some(rings), Vec3::ZERO, 2.0).unwrap();
    keep_image("particles rings.png", &rings);
    let (hollow, unlike) = (brighter_pixels(&rings, &empty), differing_pixels(&rings, &dots));
    assert!(hollow > 200 && unlike > 400, "rings show, and are not dots: {hollow} pixels, {unlike} unlike");
    // Stretched, sparks are streaks: the same sparks cover more.
    let fast = ParticleSystem { speed: [6.0, 8.0], ..sparks() };
    let round = brighter_pixels(&particles_render(Some(fast), Vec3::ZERO, 1.0).unwrap(), &empty);
    let streaks = particles_render(Some(ParticleSystem { stretch: 0.06, ..fast }), Vec3::ZERO, 1.0).unwrap();
    keep_image("particles streaks.png", &streaks);
    let long = brighter_pixels(&streaks, &empty);
    assert!(long * 2 > round * 3, "streaks cover more than dots: {long} against {round}");
}

/// The floor scene at night, with a lamp `lamp_x` metres to one side of a column of smoke drawn with `texture`,
/// and `system`'s own light if it casts one; or with no smoke.
fn lamp_lit_smoke(texture: Option<voxear_render::BuiltinTexture>, lamp_x: f32, light: f32) -> Option<Vec<u8>> {
    lamp_lit(texture, lamp_x, light, false)
}

/// The same, or with `one`, a single puff two metres across hanging in the column's place.
fn lamp_lit(texture: Option<voxear_render::BuiltinTexture>, lamp_x: f32, light: f32, one: bool) -> Option<Vec<u8>> {
    use voxear_render::{ParticlePlayback, ParticleSystem, ParticleTexture, Sky};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -6.0))));
    world.insert_resource(Sky { ambient: 0.02, ..Sky::default() });
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let grey = MaterialDesc { base_color: [0.3, 0.3, 0.3, 1.0], ..MaterialDesc::default() };
    let grey = renderer.add_material(&grey).unwrap();
    let wall = Transform::new(Vec3::new(0.0, 2.0, 3.0), Quat::IDENTITY, Vec3::new(12.0, 6.0, 0.2));
    world.spawn((MeshRenderer::new(cube, grey), wall));
    let slab = Transform::new(Vec3::new(0.0, -0.5, 0.0), Quat::IDENTITY, Vec3::new(12.0, 1.0, 12.0));
    world.spawn((MeshRenderer::new(cube, grey), slab));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.6, 1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 0.02), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    if lamp_x != 0.0 {
        let lamp = Light::point(Vec3::new(1.0, 0.85, 0.6), 30.0, 12.0);
        world.spawn((lamp, Transform::from_position(Vec3::new(lamp_x, 1.6, -0.5))));
    }
    let mut time = 10.0;
    if let Some(texture) = texture {
        // A slow fat column of pale smoke, three seconds old.
        let smoke = ParticleSystem {
            texture: ParticleTexture::Builtin(texture),
            rate: 14.0,
            lifetime: [3.0, 3.0],
            speed: [0.5, 0.8],
            size: [0.9, 1.2],
            size_end: 1.6,
            color: [0.8, 0.8, 0.8, 1.0],
            color_end: [0.8, 0.8, 0.8, 0.0],
            angle: 6.0,
            radius: 0.2,
            softness: 0.4,
            light,
            ..ParticleSystem::default()
        };
        let single = ParticleSystem {
            rate: 0.0,
            burst: 1,
            looping: false,
            lifetime: [60.0, 60.0],
            speed: [0.0, 0.0],
            size: [2.0, 2.0],
            size_end: 1.0,
            color_end: [0.8, 0.8, 0.8, 1.0],
            ..smoke
        };
        let playback = ParticlePlayback { started: time - 3.0, stopped: None };
        let at = Vec3::new(0.0, if one { 1.3 } else { 0.2 }, 0.0);
        world.spawn((if one { single } else { smoke }, playback, Transform::from_position(at)));
    }
    world.insert_resource(steady_post());
    run(&mut renderer, &world, &mut time, 4);
    Some(renderer.read_pixels().unwrap().2)
}

/// How bright a puff in the middle of the picture is just left and just right of its middle, where it covers what
/// is behind it: the red of its pixels, added up.
fn puff_sides(pixels: &[u8]) -> (i64, i64) {
    let lit = |columns: std::ops::Range<u32>| {
        let all = (150..215u32).flat_map(|y| columns.clone().map(move |x| (x, y)));
        all.map(|at| i64::from(rgb_at(pixels, at)[0])).sum::<i64>()
    };
    (lit(285..315), lit(325..355))
}

#[test]
fn smoke_is_lit_on_the_side_the_lamp_is_on() {
    use voxear_render::BuiltinTexture::{Flame, Puff};
    // One puff, lit from six sides by its maps: the half of it toward the lamp is the brighter.
    let Some(from_left) = lamp_lit(Some(Puff), -3.0, 0.0, true) else { return };
    let from_right = lamp_lit(Some(Puff), 3.0, 0.0, true).unwrap();
    keep_image("particles puff lamp left.png", &from_left);
    keep_image("particles puff lamp right.png", &from_right);
    let ((left, right), (mirrored_left, mirrored_right)) = (puff_sides(&from_left), puff_sides(&from_right));
    assert!(left * 10 > right * 11, "lit from the left: {left} against {right}");
    assert!(mirrored_right > mirrored_left, "and from the right: {mirrored_right} against {mirrored_left}");
    // The lamp changing sides changes which half is the brighter by a fifth at least.
    assert!(left * mirrored_right * 10 > right * mirrored_left * 12, "{left}, {right}; {mirrored_left}, {mirrored_right}");
    // And a column of them, beside one lit all over alike, to look at.
    keep_image("particles lamp left.png", &lamp_lit_smoke(Some(Puff), -3.0, 0.0).unwrap());
    keep_image("particles lamp flat.png", &lamp_lit_smoke(Some(Flame), -3.0, 0.0).unwrap());
}

#[test]
fn a_particle_systems_light_lights_the_floor_round_it() {
    use voxear_render::BuiltinTexture::Puff;
    let Some(unlit) = lamp_lit_smoke(Some(Puff), 0.0, 0.0) else { return };
    let casting = lamp_lit_smoke(Some(Puff), 0.0, 12.0).unwrap();
    keep_image("particles own light.png", &casting);
    // The floor in front of the column, which no particle covers.
    let floor = |pixels: &[u8]| (300..340u32).flat_map(|x| (300..330u32).map(move |y| rgb_at(pixels, (x, y))[0])).sum::<i32>();
    assert!(floor(&casting) > floor(&unlit) + 4000, "lit by it: {} against {}", floor(&casting), floor(&unlit));
}

/// The floor scene at night with a lamp `lamp_x` metres to one side (none at 0), and one particle two metres across
/// drawn with `texture`, `age` seconds into a life of three, as `change` makes it.
fn one_particle(
    texture: voxear_render::BuiltinTexture,
    lamp_x: f32,
    age: f32,
    change: impl FnOnce(&mut voxear_render::ParticleSystem),
) -> Option<Vec<u8>> {
    use voxear_render::{ParticlePlayback, ParticleSystem, ParticleTexture, Sky};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -6.0))));
    world.insert_resource(Sky { ambient: 0.02, ..Sky::default() });
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    // A dark wall far behind, out of the lamp's reach, so what is measured is the particle and not the lamp's
    // light on the wall through it.
    let dark = MaterialDesc { base_color: [0.02, 0.02, 0.02, 1.0], ..MaterialDesc::default() };
    let dark = renderer.add_material(&dark).unwrap();
    let wall = Transform::new(Vec3::new(0.0, 2.0, 30.0), Quat::IDENTITY, Vec3::new(90.0, 50.0, 0.2));
    world.spawn((MeshRenderer::new(cube, dark), wall));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.6, 1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 0.02), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    if lamp_x != 0.0 {
        let lamp = Light::point(Vec3::new(1.0, 0.85, 0.6), 30.0, 12.0);
        world.spawn((lamp, Transform::from_position(Vec3::new(lamp_x, 1.6, -0.5))));
    }
    let mut system = ParticleSystem {
        texture: ParticleTexture::Builtin(texture),
        rate: 0.0,
        burst: 1,
        looping: false,
        duration: 1.0,
        lifetime: [3.0, 3.0],
        speed: [0.0, 0.0],
        size: [2.0, 2.0],
        size_end: 1.0,
        color: [0.8, 0.8, 0.8, 1.0],
        color_end: [0.8, 0.8, 0.8, 1.0],
        softness: 0.4,
        ..ParticleSystem::default()
    };
    change(&mut system);
    let mut time = 10.0;
    let playback = ParticlePlayback { started: time - age, stopped: None };
    world.spawn((system, playback, Transform::from_position(Vec3::new(0.0, 1.3, 0.0))));
    world.insert_resource(steady_post());
    run(&mut renderer, &world, &mut time, 4);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn six_way_lighting_turned_off_lights_a_puff_alike_on_both_sides() {
    use voxear_render::BuiltinTexture::Puff;
    let Some(six) = one_particle(Puff, -3.0, 0.5, |_| ()) else { return };
    let flat = one_particle(Puff, -3.0, 0.5, |system| system.six_way = false).unwrap();
    keep_image("particles six way on.png", &six);
    keep_image("particles six way off.png", &flat);
    // The red of its left and right halves, the puff standing over the middle of the picture.
    let sides = |pixels: &[u8]| {
        let lit = |columns: std::ops::Range<u32>| {
            let all = (95..175u32).flat_map(|y| columns.clone().map(move |x| (x, y)));
            all.map(|at| i64::from(rgb_at(pixels, at)[0])).sum::<i64>()
        };
        (lit(280..315), lit(315..350))
    };
    let ((left, right), (flat_left, flat_right)) = (sides(&six), sides(&flat));
    assert!(left * 10 > right * 11, "lit from six sides, the lamp's side is the brighter: {left} against {right}");
    // Lit as a ball it leans toward the lamp only as its picture does: much less than from six sides.
    let (most, least) = (flat_left.max(flat_right), flat_left.min(flat_right));
    assert!(most * 100 < least * 110, "lit as a ball, nearly alike: {flat_left} against {flat_right}");
    assert!(left * flat_right > right * flat_left * 105 / 100, "six sides lean to the lamp: {left}/{right} against {flat_left}/{flat_right}");
}

/// The red, green and blue of a particle in the middle of the picture, added up.
fn middle_light(pixels: &[u8]) -> [i64; 3] {
    let all = (100..260u32).flat_map(|y| (220..420u32).map(move |x| (x, y)));
    all.fold([0; 3], |sum, at| {
        let [r, g, b] = rgb_at(pixels, at);
        [sum[0] + i64::from(r), sum[1] + i64::from(g), sum[2] + i64::from(b)]
    })
}

#[test]
fn a_fireball_flipbook_glows_by_its_temperature_and_cools() {
    use voxear_render::BuiltinTexture::Fireball;
    // No lamp: smoke lit by little more than the sky, so its glow shows as the colour it is.
    let burning = |age: f32, emission: f32| {
        one_particle(Fireball, 0.0, age, |system| {
            system.animate = true;
            system.emission = emission;
        })
    };
    // A tenth of the way through its life the fireball is grown and still burning; near its end it is smoke.
    let Some(hot) = burning(0.3, 3.0) else { return };
    let cold = burning(0.3, 0.0).unwrap();
    let cooled = burning(2.8, 3.0).unwrap();
    let cooled_cold = burning(2.8, 0.0).unwrap();
    keep_image("particles fireball hot.png", &hot);
    keep_image("particles fireball no emission.png", &cold);
    keep_image("particles fireball cooled.png", &cooled);
    // What its glow adds to the same frame without it.
    let added = |glowing: &[u8], alone: &[u8]| {
        let (glowing, alone) = (middle_light(glowing), middle_light(alone));
        [0, 1, 2].map(|k| glowing[k] - alone[k])
    };
    let [r, g, b] = added(&hot, &cold);
    assert!(r > 20_000, "its fire glows: {r}, {g}, {b} more than without");
    assert!(r > g && r > b * 2, "orange, not white: {r}, {g}, {b}");
    // Near its end it has cooled to a dull red at most: none of it burns bright.
    let bright = |glowing: &[u8], alone: &[u8]| {
        let all = (100..260u32).flat_map(|y| (220..420u32).map(move |x| (x, y)));
        all.filter(|&at| i32::from(rgb_at(glowing, at)[0]) > i32::from(rgb_at(alone, at)[0]) + 150).count()
    };
    let (burning_bright, cooled_bright) = (bright(&hot, &cold), bright(&cooled, &cooled_cold));
    assert!(burning_bright > 300 && cooled_bright * 10 < burning_bright, "cooled: {cooled_bright} pixels burn bright, after {burning_bright}");
}

#[test]
fn a_bonfires_flames_stand_upright_and_glow_orange() {
    use voxear_render::{BuiltinTexture::Blaze, ParticleSystem, Starter};
    let flames = Starter::Bonfire.effect().emitters[0].system;
    assert!(flames.upright && flames.texture.is_builtin(Blaze), "the Bonfire's first emitter is its flames");
    // One of its flames, held still in the middle of the view.
    let one = |burst: u32| {
        one_particle(Blaze, 0.0, 1.0, |system| {
            *system = ParticleSystem {
                rate: 0.0,
                burst,
                looping: false,
                lifetime: [3.0, 3.0],
                speed: [0.0, 0.0],
                size: [2.0, 2.0],
                size_end: 2.0,
                gravity: 0.0,
                radius: 0.0,
                light: 0.0,
                ..flames
            };
        })
    };
    let Some(flame) = one(1) else { return };
    let empty = one(0).unwrap();
    keep_image("particles bonfire flame.png", &flame);
    // Orange: what it adds is red and yellow, with no grey or white of a smoke's under it.
    let (glowing, alone) = (middle_light(&flame), middle_light(&empty));
    let [r, g, b] = [0, 1, 2].map(|k| glowing[k] - alone[k]);
    assert!(r > 10_000 && r > g && r > b * 3, "an orange flame: {r}, {g}, {b} more than without");
    // Upright: its glow is taller than it is wide.
    let lit: Vec<(u32, u32)> = (0..360u32)
        .flat_map(|y| (0..640u32).map(move |x| (x, y)))
        .filter(|&at| i32::from(rgb_at(&flame, at)[0]) > i32::from(rgb_at(&empty, at)[0]) + 40)
        .collect();
    let wide = lit.iter().map(|at| at.0).max().unwrap_or(0) - lit.iter().map(|at| at.0).min().unwrap_or(0);
    let tall = lit.iter().map(|at| at.1).max().unwrap_or(0) - lit.iter().map(|at| at.1).min().unwrap_or(0);
    assert!(tall * 10 > wide * 13, "a flame stands up: {tall} pixels tall, {wide} wide");
}

#[test]
fn alpha_particles_are_drawn_the_farthest_first() {
    use voxear_render::{ParticleBlend, ParticlePlayback, ParticleSystem};
    // A stream rising straight at a camera looking down on it, red when sent out and blue by the end of its life:
    // the oldest are the highest, the nearest the camera, so where they all lie on one another the blue one shows.
    let drawn = |sorting: bool| {
        let mut renderer = renderer()?;
        let mut world = World::new();
        let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 8.0, 0.0), down, Vec3::ONE)));
        let stream = ParticleSystem {
            blend: ParticleBlend::Alpha,
            lit: false,
            rate: 12.0,
            lifetime: [2.0, 2.0],
            speed: [2.5, 2.5],
            angle: 0.0,
            radius: 0.0,
            gravity: 0.0,
            size: [1.0, 1.0],
            size_end: 1.0,
            color: [1.0, 0.0, 0.0, 1.0],
            color_end: [0.0, 0.0, 1.0, 1.0],
            softness: 0.0,
            ..ParticleSystem::default()
        };
        let mut time = 10.0;
        world.spawn((stream, ParticlePlayback { started: 0.0, stopped: None }, Transform::default()));
        world.insert_resource(steady_post());
        world.insert_resource(voxear_render::ParticleSorting(sorting));
        run(&mut renderer, &world, &mut time, 4);
        Some(renderer.read_pixels().unwrap().2)
    };
    let Some(sorted) = drawn(true) else { return };
    let unsorted = drawn(false).unwrap();
    keep_image("particles sorted.png", &sorted);
    keep_image("particles unsorted.png", &unsorted);
    let [r, _, b] = rgb_at(&sorted, (320, 180));
    assert!(b > r * 2, "the nearest, oldest particle in front: red {r}, blue {b}");
    // In the order they were sent out, a younger, redder one is drawn over it.
    let [r, _, b] = rgb_at(&unsorted, (320, 180));
    assert!(r > b, "unsorted, the last sent out in front: red {r}, blue {b}");
}

/// The sorting pass's GPU time with as many sorted systems as a view sorts,
/// each as full as one sorts, its least over 60 frames. Not run with the
/// rest: `cargo test -p voxear_render --test gpu -- --ignored --nocapture
/// particle_sorting_timings`.
#[test]
#[ignore]
fn particle_sorting_timings() {
    use voxear_render::{ParticlePlayback, ParticleSystem};
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 4.0, -30.0))));
    let full = voxear_render::MOST_SORTED;
    for i in 0..voxear_render::SORTED_SYSTEMS {
        let smoke = ParticleSystem {
            rate: full as f32 / 4.0,
            lifetime: [4.0, 4.0],
            speed: [1.0, 2.0],
            size: [0.5, 1.0],
            ..ParticleSystem::default()
        };
        let at = Vec3::new((i % 8) as f32 * 4.0 - 14.0, (i / 8) as f32 * 3.0, 0.0);
        world.spawn((smoke, ParticlePlayback { started: 0.0, stopped: None }, Transform::from_position(at)));
    }
    let mut time = 10.0;
    let mut least = f32::MAX;
    for frame in 0..100 {
        time += FRAME;
        renderer.render(&world, time).expect("frame renders");
        if frame < 40 {
            continue;
        }
        let sorting = renderer.timings().iter().filter(|(name, _)| name == "Particle sorting").map(|(_, ms)| *ms);
        least = sorting.fold(least, f32::min);
    }
    println!("{} systems of {full} particles sorted: {least:.3} ms", voxear_render::SORTED_SYSTEMS);
}

/// A bank of mist in thin volumetric fog under a low sun, before a dark wall: put into the fog volume, drawn as
/// pictures, or none. What it draws, and the passes the frame ran.
fn mist_in_fog_render(fog_volume: Option<bool>) -> Option<(Vec<u8>, Vec<String>)> {
    use voxear_render::{Fog, ParticlePlayback, ParticleSystem, Sky};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -6.0))));
    world.insert_resource(Sky { ambient: 0.05, ..Sky::default() });
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let dark = MaterialDesc { base_color: [0.03, 0.03, 0.03, 1.0], ..MaterialDesc::default() };
    let dark = renderer.add_material(&dark).unwrap();
    let wall = Transform::new(Vec3::new(0.0, 5.0, 30.0), Quat::IDENTITY, Vec3::new(200.0, 30.0, 0.2));
    world.spawn((MeshRenderer::new(cube, dark), wall));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(1.0, -0.4, 0.3).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    let mut time = 10.0;
    if let Some(fog_volume) = fog_volume {
        let mist = ParticleSystem {
            fog_volume,
            rate: 40.0,
            lifetime: [4.0, 4.0],
            speed: [0.05, 0.1],
            radius: 1.5,
            gravity: 0.0,
            size: [2.0, 2.5],
            size_end: 1.0,
            color: [0.9, 0.9, 0.9, 0.7],
            color_end: [0.9, 0.9, 0.9, 0.7],
            lit: true,
            ..ParticleSystem::default()
        };
        world.spawn((
            mist,
            ParticlePlayback { started: 0.0, stopped: None },
            Transform::from_position(Vec3::new(0.0, 1.5, 4.0)),
        ));
    }
    let mut post = steady_post();
    post.fog = Fog {
        enabled: true,
        volumetric: true,
        volumetric_distance: 40.0,
        density: 0.004,
        height_falloff: 0.01,
        color: Some([0.8, 0.8, 0.8]),
        ..post.fog
    };
    world.insert_resource(post);
    run(&mut renderer, &world, &mut time, 30);
    let passes = renderer.timings().iter().map(|(name, _)| name.clone()).collect();
    Some((renderer.read_pixels().unwrap().2, passes))
}

/// What putting a bank of mist into the fog volume costs: eight systems of 2,000 particles each two to three
/// metres wide, round the camera.
#[test]
#[ignore = "a timing: run alone with --ignored --nocapture"]
fn fog_particle_timings() {
    use voxear_render::{Fog, ParticlePlayback, ParticleSystem};
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -6.0))));
    for i in 0..8 {
        let mist = ParticleSystem {
            fog_volume: true,
            rate: 500.0,
            lifetime: [4.0, 4.0],
            speed: [0.1, 0.3],
            radius: 4.0,
            gravity: 0.0,
            size: [2.0, 3.0],
            ..ParticleSystem::default()
        };
        let at = Vec3::new((i % 4) as f32 * 6.0 - 9.0, 1.0, (i / 4) as f32 * 10.0 + 4.0);
        world.spawn((mist, ParticlePlayback { started: 0.0, stopped: None }, Transform::from_position(at)));
    }
    let mut post = steady_post();
    post.fog = Fog { enabled: true, volumetric: true, volumetric_distance: 40.0, density: 0.004, ..post.fog };
    world.insert_resource(post);
    let mut time = 10.0;
    let mut least = f32::MAX;
    for frame in 0..100 {
        time += FRAME;
        renderer.render(&world, time).expect("frame renders");
        if frame < 40 {
            continue;
        }
        let into = renderer.timings().iter().filter(|(name, _)| name == "Particles into the fog").map(|(_, ms)| *ms);
        least = into.fold(least, f32::min);
    }
    println!("8 systems of 2,000 particles into the fog: {least:.3} ms");
}

#[test]
fn mist_put_into_the_fog_volume_thickens_it_in_place_of_its_pictures() {
    let Some((clear, _)) = mist_in_fog_render(None) else { return };
    let (fogged, fog_passes) = mist_in_fog_render(Some(true)).unwrap();
    let (drawn, drawn_passes) = mist_in_fog_render(Some(false)).unwrap();
    keep_image("particles mist in fog.png", &fogged);
    keep_image("particles mist drawn.png", &drawn);
    keep_image("particles mist none.png", &clear);
    let ([before, ..], [thick, ..]) = (middle_light(&clear), middle_light(&fogged));
    assert!(thick > before + before / 4, "the mist lit in the fog: {thick} against {before} without");
    let into = |passes: &[String]| passes.iter().any(|name| name == "Particles into the fog");
    assert!(into(&fog_passes) && !into(&drawn_passes), "put into the fog, not drawn: {fog_passes:?}");
}

#[test]
fn an_emission_ramp_colours_the_fire() {
    use voxear_core::curve::Gradient;
    use voxear_render::BuiltinTexture::Fireball;
    let green = Gradient::new(&[[0.0, 0.0, 0.0, 0.0], [1.0, 0.1, 1.0, 0.2]]);
    let burning = |emission: f32| {
        one_particle(Fireball, 0.0, 0.3, |system| {
            system.animate = true;
            system.emission = emission;
            system.emission_ramp = green;
        })
    };
    // Dim enough that the tonemapping keeps its colour rather than paling it toward white.
    let Some(ramped) = burning(1.0) else { return };
    let unlit = burning(0.0).unwrap();
    keep_image("particles fireball green ramp.png", &ramped);
    // What its glow adds to the frame lit alone.
    let (glowing, alone) = (middle_light(&ramped), middle_light(&unlit));
    let [r, g, b] = [0, 1, 2].map(|k| glowing[k] - alone[k]);
    assert!(g > 10_000 && g > r * 3 / 2 && g > b * 3 / 2, "green fire: {r}, {g}, {b} more than without");
}

/// How many pixels of `pixels` in rows `rows` are much brighter in red than in `before`.
fn brighter_in_rows(pixels: &[u8], before: &[u8], rows: std::ops::Range<u32>) -> usize {
    let all = rows.flat_map(|y| (0..640u32).map(move |x| (x, y)));
    all.filter(|&at| rgb_at(pixels, at)[0] > rgb_at(before, at)[0] + 40).count()
}

#[test]
fn particles_that_collide_land_on_the_floor_and_those_that_do_not_fall_through_it() {
    use voxear_render::{ParticleCollision, ParticleSystem};
    let render = floor_render;
    let Some(empty) = render(None) else { return };
    // Sparks thrown up to fall back three seconds later, long after they have landed.
    let falling = ParticleSystem { lifetime: [3.0, 3.0], wind: 0.0001, ..sparks() };
    let through = render(Some(falling)).unwrap();
    // Landing dead: no bounce, and stopped where they land.
    let landing = ParticleSystem { collision: ParticleCollision::Depth, bounce: 0.0, friction: 1.0, ..falling };
    let landed = render(Some(landing)).unwrap();
    keep_image("particles through floor.png", &through);
    keep_image("particles landed.png", &landed);
    // The floor round the fountain's foot is these rows of the picture; the sparks in flight are above them.
    let on_floor = 250..330;
    let (fell, lay) = (brighter_in_rows(&through, &empty, on_floor.clone()), brighter_in_rows(&landed, &empty, on_floor.clone()));
    assert!(lay > 150 && lay > fell * 3, "sparks lie on the floor: {lay} pixels against {fell} falling through");
    // Dying where they strike, none lie there.
    let dying = render(Some(ParticleSystem { life_lost: 1.0, ..landing })).unwrap();
    let dead = brighter_in_rows(&dying, &empty, on_floor.clone());
    assert!(dead * 3 < lay, "none lie where they died: {dead} pixels against {lay}");
    // Bouncing, they are back in the air: more of them above the floor than when they land dead.
    let bouncing = render(Some(ParticleSystem { bounce: 0.9, friction: 0.0, ..landing })).unwrap();
    keep_image("particles bouncing.png", &bouncing);
    let above = 0..250;
    let (up, down) = (brighter_in_rows(&bouncing, &empty, above.clone()), brighter_in_rows(&landed, &empty, above));
    assert!(up > down + 100, "bounced back up: {up} pixels in the air against {down}");
}

/// The scene `simulated_render` draws with a floor under it, its top at the fountain's foot, and `system` there,
/// three seconds of frames after it started.
fn floor_render(system: Option<voxear_render::ParticleSystem>) -> Option<Vec<u8>> {
    use voxear_render::{ParticlePlayback, Sky};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -6.0))));
    world.insert_resource(Sky { ambient: 0.1, ..Sky::default() });
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let grey = MaterialDesc { base_color: [0.3, 0.3, 0.3, 1.0], ..MaterialDesc::default() };
    let grey = renderer.add_material(&grey).unwrap();
    let wall = Transform::new(Vec3::new(0.0, 2.0, 3.0), Quat::IDENTITY, Vec3::new(12.0, 6.0, 0.2));
    world.spawn((MeshRenderer::new(cube, grey), wall));
    let slab = Transform::new(Vec3::new(0.0, -0.5, 0.0), Quat::IDENTITY, Vec3::new(12.0, 1.0, 12.0));
    world.spawn((MeshRenderer::new(cube, grey), slab));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.6, 1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 1.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    let mut time = 10.0;
    if let Some(system) = system {
        world.spawn((system, ParticlePlayback { started: time, stopped: None }, Transform::from_position(Vec3::ZERO)));
    }
    world.insert_resource(steady_post());
    run(&mut renderer, &world, &mut time, 180);
    Some(renderer.read_pixels().unwrap().2)
}

/// How many of the columns between the leftmost and the rightmost pixel of `pixels` much brighter than in `before`
/// have one such pixel in them, out of how many columns that is.
fn bright_columns(pixels: &[u8], before: &[u8]) -> (usize, usize) {
    let bright = |x: u32| (0..360u32).any(|y| rgb_at(pixels, (x, y))[0] > rgb_at(before, (x, y))[0] + 40);
    let columns: Vec<u32> = (0..640u32).filter(|&x| bright(x)).collect();
    let across = columns.last().map_or(0, |last| last - columns[0] + 1);
    (columns.len(), across as usize)
}

/// Fast sparks shooting up past a grey wall, drawn with TAA told where they move or not, or without TAA.
fn fast_sparks_render(taa: bool, hints: bool) -> Option<Vec<u8>> {
    use voxear_render::{AntiAliasingMode, ParticleMotionHints, ParticleSystem, PostProcess};
    let fast = ParticleSystem { rate: 40.0, speed: [12.0, 14.0], angle: 10.0, gravity: 0.0, ..sparks() };
    let stir = |world: &mut World| {
        let mut post = steady_post();
        if taa {
            post.anti_aliasing.mode = AntiAliasingMode::Taa;
        }
        world.insert_resource::<PostProcess>(post);
        world.insert_resource(ParticleMotionHints(hints));
    };
    simulated_render(fast, 40, stir, |_, _| {}).map(|(pixels, _)| pixels)
}

/// One particle halfway through a flipbook of two pictures, 64 pixels a
/// side: a round blob at 24 pixels across, then at 40. With `motion`, a
/// map of its own says the first picture moves a quarter of its width
/// right. The row through its middle.
fn flipbook_halfway_render(motion: bool) -> Option<Vec<[i32; 3]>> {
    use voxear_render::{
        MotionSource, ParticleBlend, ParticleMotionMaps, ParticlePictures, ParticlePlayback, ParticleSystem,
        ParticleTexture, Sky, TextureSource,
    };
    let mut renderer = renderer()?;
    let mut rgba = vec![0u8; 128 * 64 * 4];
    for (frame, middle) in [(0usize, 24.0f32), (1, 40.0)] {
        for y in 0..64usize {
            for x in 0..64usize {
                let d = ((x as f32 + 0.5 - middle).powi(2) + (y as f32 + 0.5 - 32.0).powi(2)).sqrt();
                let i = (y * 128 + frame * 64 + x) * 4;
                rgba[i..i + 4].copy_from_slice(&[255, 255, 255, if d < 7.0 { 255 } else { 0 }]);
            }
        }
    }
    let picture = renderer.add_texture(&TextureSource { name: "blob", width: 128, height: 64, rgba: &rgba, srgb: true });
    // A quarter right in the first picture, nothing in the last.
    let moves: Vec<u8> = (0..32 * 16).flat_map(|i| if i % 32 < 16 { [255, 128, 128, 255] } else { [128; 4] }).collect();
    let map = renderer.add_texture(&TextureSource { name: "blob motion", width: 32, height: 16, rgba: &moves, srgb: false });
    let (picture, map) = (picture.unwrap(), map.unwrap());
    let (blob, moved) = (voxear_assets::AssetGuid::new_random(), voxear_assets::AssetGuid::new_random());
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -6.0))));
    world.insert_resource(Sky { ambient: 0.1, ..Sky::default() });
    // A dark wall behind it.
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let dark = renderer.add_material(&MaterialDesc { base_color: [0.05, 0.05, 0.05, 1.0], ..MaterialDesc::default() });
    let wall = Transform::new(Vec3::new(0.0, 2.0, 3.0), Quat::IDENTITY, Vec3::new(12.0, 6.0, 0.2));
    world.spawn((MeshRenderer::new(cube, dark.unwrap()), wall));
    world.insert_resource(ParticlePictures([(blob, picture)].into()));
    world.insert_resource(ParticleMotionMaps([(MotionSource::Map(moved), map)].into()));
    world.insert_resource(steady_post());
    let system = ParticleSystem {
        rate: 0.0,
        burst: 1,
        looping: false,
        duration: 20.0,
        lifetime: [8.0, 8.0],
        speed: [0.0, 0.0],
        gravity: 0.0,
        size: [3.0, 3.0],
        softness: 0.0,
        color: [1.0, 1.0, 1.0, 1.0],
        color_end: [1.0, 1.0, 1.0, 1.0],
        blend: ParticleBlend::Alpha,
        lit: false,
        texture: ParticleTexture::Asset(blob),
        tiles: [2, 1],
        animate: true,
        upright: true,
        motion_vectors: motion,
        motion_map: ParticleTexture::Asset(moved),
        ..ParticleSystem::default()
    };
    // Two seconds of its eight: a quarter of its life, halfway from the first picture to the second.
    let mut time = 10.0 - 2.0 * FRAME;
    let playback = ParticlePlayback { started: 8.0, stopped: None };
    world.spawn((system, playback, Transform::from_position(Vec3::new(0.0, 1.5, 0.0))));
    run(&mut renderer, &world, &mut time, 0);
    let pixels = renderer.read_pixels().unwrap().2;
    keep_image(if motion { "flipbook moved.png" } else { "flipbook faded.png" }, &pixels);
    Some((0..640).map(|x| rgb_at(&pixels, (x, 180))).collect())
}

#[test]
fn a_flipbook_moved_by_its_motion_vectors_shows_its_blob_once_halfway() {
    let Some(faded) = flipbook_halfway_render(false) else { return };
    let moved = flipbook_halfway_render(true).unwrap();
    // The blobs along the row in front of the wall: runs of columns more than halfway from the wall to the
    // brightest, and how bright the brightest is over the wall.
    let blobs = |row: &[[i32; 3]]| {
        let row = &row[150..490];
        let wall = row[50][1];
        let light = row.iter().map(|rgb| rgb[1] - wall).max().unwrap_or(0);
        let lit: Vec<bool> = row.iter().map(|rgb| rgb[1] - wall > light / 2).collect();
        (lit.windows(2).filter(|pair| pair[1] && !pair[0]).count(), light)
    };
    let ((faded_runs, faded_light), (moved_runs, moved_light)) = (blobs(&faded), blobs(&moved));
    assert_eq!(faded_runs, 2, "faded, the blob shows twice");
    assert_eq!(moved_runs, 1, "moved along its motion vectors, once");
    assert!(moved_light > faded_light + 15, "whole rather than two halves: {moved_light} against {faded_light}");
}

#[test]
#[ignore = "a timing: run alone with --ignored --nocapture"]
fn particle_motion_timings() {
    use voxear_render::{AntiAliasingMode, ParticlePlayback, ParticleSystem};
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -6.0))));
    for i in 0..8 {
        let fast = ParticleSystem { rate: 2000.0, lifetime: [2.0, 2.0], speed: [12.0, 14.0], angle: 40.0, ..sparks() };
        let at = Vec3::new((i % 4) as f32 * 3.0 - 4.5, 0.0, (i / 4) as f32 * 6.0 + 2.0);
        world.spawn((fast, ParticlePlayback { started: 0.0, stopped: None }, Transform::from_position(at)));
    }
    let mut post = steady_post();
    post.anti_aliasing.mode = AntiAliasingMode::Taa;
    world.insert_resource(post);
    let mut time = 10.0;
    let mut least = [f32::MAX; 2];
    for frame in 0..100 {
        time += FRAME;
        renderer.render(&world, time).expect("frame renders");
        if frame < 40 {
            continue;
        }
        for (at, pass) in ["Particle motion", "TAA"].into_iter().enumerate() {
            let ms = renderer.timings().iter().filter(|(name, _)| name == pass).map(|(_, ms)| *ms);
            least[at] = ms.fold(least[at], f32::min);
        }
    }
    println!("8 systems of 4,000 fast sparks marked for TAA: {:.3} ms; TAA: {:.3} ms", least[0], least[1]);
}

#[test]
fn taa_told_where_sparks_move_fast_keeps_them_bright() {
    let Some(sharp) = fast_sparks_render(false, true) else { return };
    let told = fast_sparks_render(true, true).unwrap();
    let blind = fast_sparks_render(true, false).unwrap();
    keep_image("sparks sharp.png", &sharp);
    keep_image("sparks taa told.png", &told);
    keep_image("sparks taa blind.png", &blind);
    // How much orange the sparks put over the grey and blue: red over blue, summed.
    let orange = |pixels: &[u8]| -> i64 {
        pixels.chunks_exact(4).map(|pixel| (i64::from(pixel[0]) - i64::from(pixel[2])).max(0)).sum()
    };
    let (drawn, faded, kept) = (orange(&sharp), orange(&blind), orange(&told));
    assert!(faded * 2 < drawn, "TAA alone fades them, from where the scene was without them: {faded} of {drawn}");
    assert!(kept * 2 > faded * 3, "told where they move, they keep more: {kept} against {faded} of {drawn}");
}

#[test]
fn sparks_draw_tails_behind_them_and_a_ribbon_joins_a_moving_systems_particles() {
    use voxear_render::{ParticleSpace, ParticleSystem, ParticleTrails};
    let Some(empty) = particles_render(None, Vec3::ZERO, 0.0) else { return };
    // A few sparks, far enough apart to tell one from the next.
    let few = ParticleSystem { rate: 12.0, space: ParticleSpace::World, ..sparks() };
    let (bare, _) = simulated_render(few, 60, |_| {}, |_, _| {}).unwrap();
    let tailed = ParticleSystem { trails: ParticleTrails::Particles, trail_time: 0.4, trail_width: 1.0, ..few };
    assert_eq!((few.simulated_for(), ParticleSystem { space: ParticleSpace::Local, ..tailed }.simulated_for()), (vec!["Space"], vec!["Trails"]));
    let (tails, _) = simulated_render(tailed, 60, |_| {}, |_, _| {}).unwrap();
    keep_image("particles bare.png", &bare);
    keep_image("particles tails.png", &tails);
    let (dots, drawn) = (brighter_pixels(&bare, &empty), brighter_pixels(&tails, &empty));
    assert!(drawn > dots * 3, "each spark draws the way it has come behind it: {drawn} pixels against {dots}");
    // A longer tail covers more; one of no width, nothing more than the sparks.
    let (longer, _) = simulated_render(ParticleSystem { trail_time: 0.8, ..tailed }, 60, |_| {}, |_, _| {}).unwrap();
    let (thin, _) = simulated_render(ParticleSystem { trail_width: 0.0, ..tailed }, 60, |_| {}, |_, _| {}).unwrap();
    let (long, none) = (brighter_pixels(&longer, &empty), brighter_pixels(&thin, &empty));
    assert!(long * 10 > drawn * 13, "twice as long a tail: {long} pixels against {drawn}");
    assert!(none.abs_diff(dots) * 10 < dots, "tails of no width draw nothing: {none} pixels against {dots}");

    // A system carried six metres across in a second, leaving a spark behind it every forty centimetres.
    let hanging = ParticleSystem { rate: 15.0, gravity: 0.0, speed: [0.0, 0.0], lifetime: [3.0, 3.0], ..few };
    let left = ParticleSystem { shape: voxear_render::EmitShape::Point, ..hanging };
    let carried = |world: &mut World, obj| {
        let at = &mut world.get_mut::<Transform>(obj).unwrap().position;
        *at = Vec3::new(if at.y == 0.0 { -3.0 } else { at.x + 0.1 }, 1.5, 0.0);
    };
    let (apart, _) = simulated_render(left, 60, |_| {}, carried).unwrap();
    let joined = ParticleSystem { trails: ParticleTrails::Ribbon, trail_width: 1.0, ..left };
    let (ribbon, _) = simulated_render(joined, 60, |_| {}, carried).unwrap();
    keep_image("particles ribbon.png", &ribbon);
    let ((dotted, dots_across), (covered, across)) = (bright_columns(&apart, &empty), bright_columns(&ribbon, &empty));
    assert!(dots_across > 250 && dotted * 2 < dots_across, "sparks with gaps between: {dotted} columns of {dots_across}");
    assert!(across > 250 && covered * 100 >= across * 98, "one unbroken ribbon: {covered} columns of {across}");

    // The Puff laid along it: tiled, a puff a piece with the gaps between their soft ends; stretched, one puff
    // along the whole of it, unbroken.
    use voxear_render::{BuiltinTexture, ParticleTexture, RibbonPicture};
    let puffed = ParticleSystem { texture: ParticleTexture::Builtin(BuiltinTexture::Puff), ..joined };
    let tile = ParticleSystem { ribbon_picture: RibbonPicture::Tile, ..puffed };
    let stretch = ParticleSystem { ribbon_picture: RibbonPicture::Stretch, ..puffed };
    let (tiled, _) = simulated_render(tile, 60, |_| {}, carried).unwrap();
    let (stretched, _) = simulated_render(stretch, 60, |_| {}, carried).unwrap();
    keep_image("particles ribbon tiled.png", &tiled);
    keep_image("particles ribbon stretched.png", &stretched);
    let runs = |pixels: &[u8]| {
        let bright = |x: u32| (0..360u32).any(|y| rgb_at(pixels, (x, y))[0] > rgb_at(&empty, (x, y))[0] + 40);
        (1..640u32).filter(|&x| bright(x) && !bright(x - 1)).count()
    };
    let (pieces, whole) = (runs(&tiled), runs(&stretched));
    assert!(pieces >= 5, "a puff a piece along the ribbon: {pieces} runs of bright columns");
    assert!(whole <= 2, "one puff along the whole ribbon: {whole} runs of bright columns");
}

/// The scene `floor_render` draws, with `systems` at the fountain's foot, two seconds of frames after they started.
fn meshes_render(systems: &[voxear_render::ParticleSystem]) -> Option<Vec<u8>> {
    meshes_render_twice(systems, 120, 0).map(|(pixels, _)| pixels)
}

/// A great cube particle standing still over a floor under a high sun,
/// whose shadows are drawn `sun`'s way, casting them or not.
fn mesh_shadow_render(sun: voxear_render::SunShadows, casts: bool) -> Option<Vec<u8>> {
    use voxear_render::{BuiltinMesh, EmitShape, ParticleMesh, ParticlePlayback, ParticleSystem, Sky};
    let mut renderer = sun_renderer(sun)?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -6.0))));
    world.insert_resource(Sky { ambient: 0.1, ..Sky::default() });
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let grey = renderer.add_material(&MaterialDesc { base_color: [0.5, 0.5, 0.5, 1.0], ..MaterialDesc::default() });
    let slab = Transform::new(Vec3::new(0.0, -0.5, 0.0), Quat::IDENTITY, Vec3::new(12.0, 1.0, 12.0));
    world.spawn((MeshRenderer::new(cube, grey.unwrap()), slab));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.2, -1.0, 0.3).normalize());
    world.spawn((Light::directional(Vec3::ONE, 2.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    let block = ParticleSystem {
        mesh: Some(ParticleMesh::Builtin(BuiltinMesh::Cube)),
        shape: EmitShape::Point,
        rate: 0.0,
        burst: 1,
        looping: false,
        duration: 100.0,
        lifetime: [100.0, 100.0],
        speed: [0.0, 0.0],
        size: [1.5, 1.5],
        gravity: 0.0,
        spin: 0.0,
        cast_shadows: casts,
        ..ParticleSystem::default()
    };
    let mut time = 10.0;
    let at = Transform::from_position(Vec3::new(0.0, 2.5, 0.0));
    world.spawn((block, ParticlePlayback { started: time, stopped: None }, at));
    world.insert_resource(steady_post());
    run(&mut renderer, &world, &mut time, 12);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn mesh_particles_cast_the_suns_shadows_in_pages_and_cascades() {
    use voxear_render::SunShadows;
    for (sun, name) in [(SunShadows::Virtual, "virtual"), (SunShadows::Cascades, "cascades")] {
        let Some(open) = mesh_shadow_render(sun, false) else { return };
        let shaded = mesh_shadow_render(sun, true).unwrap();
        keep_image(&format!("mesh particle shadow {name}.png"), &shaded);
        // The floor under it in its shadow: much darker there than with none.
        let sum = |pixels: &[u8], i: usize| pixels[i * 4..i * 4 + 3].iter().map(|&c| i32::from(c)).sum::<i32>();
        let darker = (0..640 * 360).filter(|&i| sum(&shaded, i) + 60 < sum(&open, i)).count();
        let lighter = (0..640 * 360).filter(|&i| sum(&shaded, i) > sum(&open, i) + 60).count();
        assert!(darker > 400, "{name}: its shadow on the floor, {darker} pixels darker");
        // Under the cube, below the middle of the picture.
        let below = |i: usize| i / 640 > 200 && (i % 640).abs_diff(330) < 60;
        let under = (0..640 * 360).filter(|&i| sum(&shaded, i) + 60 < sum(&open, i) && below(i)).count();
        assert!(under * 10 > darker * 9, "{name}: the shadow lies under the cube");
        assert!(lighter < 20, "{name}: and nothing lighter, {lighter} pixels");
    }
}

/// A red puff and a blue one, the red `red_near` the camera and the blue
/// behind it or the other way round, over the sky; blended in any order if
/// `any_order`.
fn any_order_render(red_near: bool, any_order: bool) -> Option<Vec<u8>> {
    use voxear_render::{EmitShape, ParticlePlayback, ParticleSystem};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 0.0, -6.0))));
    let puff = |color: [f32; 4]| ParticleSystem {
        shape: EmitShape::Point,
        rate: 0.0,
        burst: 1,
        looping: false,
        duration: 100.0,
        lifetime: [100.0, 100.0],
        speed: [0.0, 0.0],
        size: [3.0, 3.0],
        gravity: 0.0,
        spin: 0.0,
        lit: false,
        color,
        color_end: color,
        any_order,
        ..ParticleSystem::default()
    };
    let mut time = 10.0;
    let (red_z, blue_z) = if red_near { (0.0, 2.0) } else { (2.0, 0.0) };
    for (color, z) in [([1.0, 0.05, 0.05, 0.9], red_z), ([0.05, 0.05, 1.0, 0.9], blue_z)] {
        let at = Transform::from_position(Vec3::new(0.0, 0.0, z));
        world.spawn((puff(color), ParticlePlayback { started: time, stopped: None }, at));
    }
    world.insert_resource(steady_post());
    run(&mut renderer, &world, &mut time, 6);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn alpha_particles_blended_in_any_order_show_the_nearest_most() {
    let Some(sorted) = any_order_render(true, false) else { return };
    let red_near = any_order_render(true, true).unwrap();
    let blue_near = any_order_render(false, true).unwrap();
    keep_image("any order red near.png", &red_near);
    keep_image("any order blue near.png", &blue_near);
    keep_image("any order sorted.png", &sorted);
    // The middle of the picture, where both puffs lie over each other.
    let middle = |pixels: &[u8]| {
        let at = (180 * 640 + 320) * 4;
        [pixels[at], pixels[at + 1], pixels[at + 2]].map(i32::from)
    };
    let [r, _, b] = middle(&red_near);
    assert!(r > b + 40, "the red puff in front shows most: {:?}", middle(&red_near));
    let [r, _, b] = middle(&blue_near);
    assert!(b > r + 40, "the blue puff in front shows most: {:?}", middle(&blue_near));
    // About as the same two drawn the farthest first look.
    let [sr, _, sb] = middle(&sorted);
    let [r, _, b] = middle(&red_near);
    let close = (sr - r).abs() < 70 && (sb - b).abs() < 70;
    assert!(close, "{:?} against sorted {:?}", middle(&red_near), middle(&sorted));
    // Nothing drawn round them, where the sky shows.
    assert_eq!(red_near[..640 * 4 * 10], sorted[..640 * 4 * 10], "the sky above them as it was");
}

/// The floor of `mesh_shadow_render`'s scene under a few flat smoke puffs
/// over it, with `density` their Shadow Density; with TAA if `taa`.
fn flat_shadow_render(sun: voxear_render::SunShadows, density: f32, taa: bool) -> Option<Vec<u8>> {
    use voxear_render::{EmitShape, ParticlePlayback, ParticleSystem, Sky};
    let mut renderer = sun_renderer(sun)?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -6.0))));
    world.insert_resource(Sky { ambient: 0.1, ..Sky::default() });
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let grey = renderer.add_material(&MaterialDesc { base_color: [0.5, 0.5, 0.5, 1.0], ..MaterialDesc::default() });
    let slab = Transform::new(Vec3::new(0.0, -0.5, 0.0), Quat::IDENTITY, Vec3::new(12.0, 1.0, 12.0));
    world.spawn((MeshRenderer::new(cube, grey.unwrap()), slab));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.2, -1.0, 0.3).normalize());
    world.spawn((Light::directional(Vec3::ONE, 2.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    let smoke = ParticleSystem {
        shape: EmitShape::Point,
        rate: 0.0,
        burst: 6,
        looping: false,
        duration: 100.0,
        lifetime: [100.0, 100.0],
        speed: [0.0, 0.0],
        size: [2.5, 2.5],
        gravity: 0.0,
        spin: 0.0,
        shadow_density: density,
        ..ParticleSystem::default()
    };
    let mut time = 10.0;
    let at = Transform::from_position(Vec3::new(0.0, 2.5, 0.0));
    world.spawn((smoke, ParticlePlayback { started: time, stopped: None }, at));
    world.insert_resource(if taa { voxear_render::PostProcess::neutral() } else { steady_post() });
    run(&mut renderer, &world, &mut time, if taa { 32 } else { 12 });
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn flat_particles_shade_the_floor_by_their_shadow_density() {
    use voxear_render::SunShadows;
    let sum = |pixels: &[u8], i: usize| pixels[i * 4..i * 4 + 3].iter().map(|&c| i32::from(c)).sum::<i32>();
    for (sun, name) in [(SunShadows::Virtual, "virtual"), (SunShadows::Cascades, "cascades")] {
        let Some(open) = flat_shadow_render(sun, 0.0, false) else { return };
        let half = flat_shadow_render(sun, 0.4, false).unwrap();
        let dense = flat_shadow_render(sun, 1.0, false).unwrap();
        // TAA evens the dither out into a shade.
        keep_image(&format!("flat particle half shadow {name} taa.png"), &flat_shadow_render(sun, 0.4, true).unwrap());
        keep_image(&format!("flat particle shadow {name}.png"), &dense);
        keep_image(&format!("flat particle half shadow {name}.png"), &half);
        // Darker on the floor under them, and darker still the denser they are.
        let below = |i: usize| i / 640 > 200;
        let shade = |pixels: &[u8]| {
            (0..640 * 360).filter(|&i| below(i)).map(|i| sum(&open, i) - sum(pixels, i)).sum::<i32>()
        };
        let darker = (0..640 * 360).filter(|&i| below(i) && sum(&dense, i) + 60 < sum(&open, i)).count();
        let lighter = (0..640 * 360).filter(|&i| sum(&dense, i) > sum(&open, i) + 60).count();
        assert!(darker > 400, "{name}: their shadow on the floor, {darker} pixels darker");
        let (dense_shade, half_shade) = (shade(&dense), shade(&half));
        assert!(dense_shade > half_shade * 3 / 2 && half_shade > 0, "{name}: {dense_shade} against {half_shade}");
        assert!(lighter < 20, "{name}: and nothing lighter, {lighter} pixels");
    }
}

/// A grey floor seen from above at a slant under a high sun, with `decals`
/// placed on it, each at a place along X, and `marks` left as strikes.
fn decals_render(decals: &[(f32, voxear_render::Decal)], marks: &[voxear_render::HitMark]) -> Option<Vec<u8>> {
    use voxear_render::{HitMarks, ParticleTime, Sky};
    let mut renderer = renderer()?;
    let mut world = World::new();
    let look_down = Quat::from_rotation_x(0.6);
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 4.0, -5.0), look_down, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.2, ..Sky::default() });
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let grey = renderer.add_material(&MaterialDesc { base_color: [0.6, 0.6, 0.6, 1.0], ..MaterialDesc::default() });
    let slab = Transform::new(Vec3::new(0.0, -0.5, 0.0), Quat::IDENTITY, Vec3::new(20.0, 1.0, 20.0));
    world.spawn((MeshRenderer::new(cube, grey.unwrap()), slab));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.2, -1.0, 0.3).normalize());
    world.spawn((Light::directional(Vec3::ONE, 2.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    // Laid along their Z, which points down into the floor.
    let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    for &(x, decal) in decals {
        world.spawn((decal, Transform::new(Vec3::new(x, 0.0, 0.0), down, Vec3::new(2.0, 2.0, 1.0))));
    }
    world.insert_resource(HitMarks(marks.iter().copied().collect()));
    world.insert_resource(ParticleTime(1.0));
    world.insert_resource(steady_post());
    run(&mut renderer, &world, &mut 0.0, 8);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn decals_darken_and_glow_on_what_they_lie_on_placed_or_left_by_strikes() {
    use voxear_render::{BuiltinDecal, Decal, DecalPicture, HitDecal, HitMark};
    let Some(bare) = decals_render(&[], &[]) else { return };
    let sum = |pixels: &[u8], i: usize| pixels[i * 4..i * 4 + 3].iter().map(|&c| i32::from(c)).sum::<i32>();
    let darker = |pixels: &[u8], columns: std::ops::Range<usize>| {
        (0..640 * 360).filter(|&i| columns.contains(&(i % 640)) && sum(pixels, i) + 60 < sum(&bare, i)).count()
    };
    let lighter = |pixels: &[u8]| (0..640 * 360).filter(|&i| sum(pixels, i) > sum(&bare, i) + 60).count();
    // A scorch on the left and a hole on the right darken the floor under each, and nothing else.
    let scorch = Decal { picture: DecalPicture::Builtin(BuiltinDecal::Scorch), ..Decal::default() };
    let hole = Decal { picture: DecalPicture::Builtin(BuiltinDecal::Hole), ..Decal::default() };
    let marked = decals_render(&[(-2.5, scorch), (2.5, hole)], &[]).unwrap();
    keep_image("decals.png", &marked);
    let (left, right, middle) = (darker(&marked, 0..300), darker(&marked, 340..640), darker(&marked, 300..340));
    assert!(left > 800 && right > 60, "under each: {left} and {right} pixels darker");
    assert!(middle * 50 < left, "between them the floor as it was: {middle} pixels darker");
    assert_eq!(lighter(&marked), 0, "nothing lighter");
    // In square pixels for a block world: the same scorch, in steps.
    let blocky = decals_render(&[(-2.5, Decal { pixels: 8, ..scorch })], &[]).unwrap();
    keep_image("decal in pixels.png", &blocky);
    let apart = (0..640 * 360).filter(|&i| sum(&blocky, i).abs_diff(sum(&marked, i)) > 30 && i % 640 < 300).count();
    assert!(apart > 200 && darker(&blocky, 0..300) > 1000, "{apart} pixels apart from the smooth one");
    // One that glows lights the floor in its glow's colour.
    let hot = Decal { glow: 4.0, ..scorch };
    let glowing = decals_render(&[(0.0, hot)], &[]).unwrap();
    keep_image("decal glowing.png", &glowing);
    let warm = |i: usize| glowing[i * 4] > bare[i * 4].saturating_add(60) && glowing[i * 4 + 2] < glowing[i * 4];
    let orange = (0..640 * 360).filter(|&i| warm(i)).count();
    assert!(orange > 300, "glowing orange: {orange} pixels");
    // A mark a strike left, faded by its age.
    let splat = DecalPicture::Builtin(BuiltinDecal::Splat);
    let look = HitDecal { picture: splat, size: [2.0, 2.0], life: 10.0, ..HitDecal::default() };
    let mark = HitMark { at: Vec3::ZERO, normal: Vec3::Y, size: 2.0, turn: 0.0, born: 0.0, look };
    let fresh = decals_render(&[], &[mark]).unwrap();
    let fading = decals_render(&[], &[HitMark { born: -8.5, ..mark }]).unwrap();
    let gone = decals_render(&[], &[HitMark { born: -20.0, ..mark }]).unwrap();
    keep_image("decal left by a strike.png", &fresh);
    let (whole, faded, none) = (darker(&fresh, 0..640), darker(&fading, 0..640), darker(&gone, 0..640));
    assert!(whole > 1000 && faded < whole && none == 0, "fresh {whole}, fading {faded}, gone {none} pixels darker");
}

/// The same, `frames` frames after they started, and again `more` frames later.
fn meshes_render_twice(systems: &[voxear_render::ParticleSystem], frames: u32, more: u32) -> Option<(Vec<u8>, Vec<u8>)> {
    use voxear_render::{ParticlePlayback, Sky};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -6.0))));
    world.insert_resource(Sky { ambient: 0.1, ..Sky::default() });
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let grey = MaterialDesc { base_color: [0.3, 0.3, 0.3, 1.0], ..MaterialDesc::default() };
    let grey = renderer.add_material(&grey).unwrap();
    let wall = Transform::new(Vec3::new(0.0, 2.0, 3.0), Quat::IDENTITY, Vec3::new(12.0, 6.0, 0.2));
    world.spawn((MeshRenderer::new(cube, grey), wall));
    let slab = Transform::new(Vec3::new(0.0, -0.5, 0.0), Quat::IDENTITY, Vec3::new(12.0, 1.0, 12.0));
    world.spawn((MeshRenderer::new(cube, grey), slab));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.6, 1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 1.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    let mut time = 10.0;
    for &system in systems {
        world.spawn((system, ParticlePlayback { started: time, stopped: None }, Transform::from_position(Vec3::ZERO)));
    }
    world.insert_resource(steady_post());
    run(&mut renderer, &world, &mut time, frames);
    let first = renderer.read_pixels().unwrap().2;
    run(&mut renderer, &world, &mut time, more);
    Some((first, renderer.read_pixels().unwrap().2))
}

#[test]
fn particles_drawn_as_meshes_are_solid_lit_and_hide_what_is_behind_them() {
    use voxear_render::{BuiltinMesh, EmitShape, ParticleMesh, ParticleSystem};
    let Some(empty) = meshes_render(&[]) else { return };
    // Rubble thrown up from the floor: pale lumps, tumbling, each a mesh.
    let rubble = ParticleSystem {
        mesh: Some(ParticleMesh::Builtin(BuiltinMesh::Chunk)),
        rate: 0.0,
        burst: 40,
        looping: false,
        lifetime: [6.0, 6.0],
        speed: [5.0, 7.0],
        angle: 30.0,
        size: [0.3, 0.5],
        gravity: 0.5,
        spin: 180.0,
        color: [0.9, 0.85, 0.8, 1.0],
        color_end: [0.9, 0.85, 0.8, 1.0],
        ..ParticleSystem::default()
    };
    let thrown = meshes_render(&[rubble]).unwrap();
    keep_image("particles meshes.png", &thrown);
    let changed = |pixels: &[u8]| {
        let all = (0..360u32).flat_map(|y| (0..640u32).map(move |x| (x, y)));
        all.filter(|&at| rgb_at(pixels, at).iter().zip(rgb_at(&empty, at)).any(|(a, b)| (a - b).abs() > 12)).collect::<Vec<_>>()
    };
    let lumps = changed(&thrown);
    assert!(lumps.len() > 1500, "forty lumps in the air: {} pixels", lumps.len());
    // How many of the pixels at `places` of `pixels` are about as red as the middle one of them is.
    let alike = |pixels: &[u8], places: &[(u32, u32)]| {
        let mut shades: Vec<i32> = places.iter().map(|&at| rgb_at(pixels, at)[0]).collect();
        shades.sort_unstable();
        let middle = shades[shades.len() / 2];
        shades.iter().filter(|&&red| (red - middle).abs() < 15).count()
    };
    // Lit as surfaces are: their sunlit faces bright and their others in shade, not one flat colour.
    let same = alike(&thrown, &lumps);
    assert!(same * 10 < lumps.len() * 7, "faces in sun and in shade: {same} of {} pixels alike", lumps.len());
    // And one that glows is the same colour all over.
    // (Without their shadows on the floor, which are no colour of theirs.)
    let glowing = meshes_render(&[ParticleSystem { lit: false, cast_shadows: false, ..rubble }]).unwrap();
    let shown = changed(&glowing);
    let same = alike(&glowing, &shown);
    assert!(same * 10 > shown.len() * 9, "unlit, they show their colour as it is: {same} of {} pixels alike", shown.len());

    // One great cube standing still in front of a fountain of sparks hides the sparks behind it.
    let block = ParticleSystem {
        mesh: Some(ParticleMesh::Builtin(BuiltinMesh::Cube)),
        shape: EmitShape::Point,
        burst: 1,
        speed: [0.0, 0.0],
        size: [3.0, 3.0],
        gravity: 0.0,
        spin: 0.0,
        ..rubble
    };
    let fountain = ParticleSystem { lifetime: [1.0, 1.0], ..sparks() };
    let open = meshes_render(&[fountain]).unwrap();
    let hidden = meshes_render(&[fountain, block]).unwrap();
    keep_image("particles behind a mesh.png", &hidden);
    // The middle of the cube, as the camera sees it, where the fountain's foot is.
    let near_foot = |pixels: &[u8]| {
        let all = (290..350u32).flat_map(|x| (180..260u32).map(move |y| (x, y)));
        all.filter(|&at| rgb_at(pixels, at)[0] > rgb_at(&empty, at)[0] + 40 && rgb_at(pixels, at)[2] < 120).count()
    };
    let (seen, behind) = (near_foot(&open), near_foot(&hidden));
    assert!(seen > 100 && behind * 20 < seen, "sparks at its foot: {seen} pixels in the open, {behind} behind the cube");

    // Rubble that lands and stops lies still, though its Spin would have it tumbling: it turns as fast as it goes.
    let landing = ParticleSystem {
        speed: [2.0, 3.0],
        gravity: 1.0,
        collision: voxear_render::ParticleCollision::Depth,
        bounce: 0.0,
        friction: 1.0,
        ..rubble
    };
    let (in_flight, a_moment_on) = meshes_render_twice(&[landing], 12, 6).unwrap();
    let (landed, later) = meshes_render_twice(&[landing], 200, 20).unwrap();
    keep_image("particles meshes landed.png", &landed);
    let (flying, resting) = (differing_pixels(&in_flight, &a_moment_on), differing_pixels(&landed, &later));
    assert!(changed(&landed).len() > 300, "the rubble lies on the floor: {} pixels", changed(&landed).len());
    assert!(flying > 500 && resting * 8 < flying, "tumbling in the air, still on the floor: {flying} pixels change, then {resting}");
}

#[test]
fn sparks_with_hit_events_tell_where_they_struck_the_floor_and_others_tell_nothing() {
    use voxear_render::{ParticleCollision, ParticlePlayback, ParticleSystem, Sky};
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -6.0))));
    world.insert_resource(Sky { ambient: 0.1, ..Sky::default() });
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let grey = renderer.add_material(&MaterialDesc::default()).unwrap();
    let slab = Transform::new(Vec3::new(0.0, -0.5, 0.0), Quat::IDENTITY, Vec3::new(12.0, 1.0, 12.0));
    world.spawn((MeshRenderer::new(cube, grey), slab));
    let mut time = 10.0;
    let falling = ParticleSystem { lifetime: [3.0, 3.0], collision: ParticleCollision::Depth, bounce: 0.2, ..sparks() };
    let telling = world.spawn((ParticleSystem { hit_events: true, ..falling }, ParticlePlayback { started: time, stopped: None }, Transform::from_position(Vec3::new(-1.5, 0.0, 0.0))));
    world.spawn((falling, ParticlePlayback { started: time, stopped: None }, Transform::from_position(Vec3::new(1.5, 0.0, 0.0))));
    world.insert_resource(steady_post());
    let mut hits = Vec::new();
    for _ in 0..120 {
        run(&mut renderer, &world, &mut time, 0);
        hits.extend(renderer.take_particle_hits());
    }
    assert!(hits.len() > 50, "the sparks landing: {} strikes", hits.len());
    assert!(hits.iter().all(|hit| hit.entity == telling && hit.emitter == 0), "only the system that tells");
    // On the floor's top, round the fountain's foot, the floor facing up, struck going down fast.
    let on_floor = hits.iter().filter(|hit| hit.position.y.abs() < 0.15 && hit.normal.y > 0.9).count();
    assert!(on_floor * 10 > hits.len() * 9, "{on_floor} of {} on the floor facing up", hits.len());
    let round_foot = hits.iter().filter(|hit| (hit.position.x + 1.5).abs() < 4.0 && hit.position.z.abs() < 4.0).count();
    assert!(round_foot * 10 > hits.len() * 9, "round the fountain's foot: {round_foot} of {}", hits.len());
    assert!(hits.iter().all(|hit| hit.speed > 0.0) && hits.iter().any(|hit| hit.speed > 3.0), "some hard");
    assert!(renderer.take_particle_hits().len() < hits.len(), "taken once");
}

/// The strikes sparks with `collision` make over two seconds, falling from 3 m over each of: a heightmap Terrain
/// 1 m high, a world of blocks whose top is 2 m high, a box collider listed for them whose top is 1.5 m high, and a
/// grey slab drawn with no collider whose top is 0.5 m high; all of it behind the camera, out of its view.
fn strikes_out_of_view(collision: voxear_render::ParticleCollision) -> Option<Vec<voxear_render::ParticleHit>> {
    use voxear_render::{
        ParticleCollider, ParticleColliderShape, ParticleColliders, ParticlePlayback, ParticleSystem, Sky, TerrainLook,
    };
    use voxear_terrain::blocks::{BlockFaces, BlockMap, BlockWorld};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, 30.0))));
    world.insert_resource(Sky { ambient: 0.1, ..Sky::default() });
    let grey = renderer.add_material(&MaterialDesc::default()).unwrap();
    // A terrain under the first, from x -40 to 0.
    let heights = voxear_terrain::Heightmap::flat(1, 1, 40.0 / 256.0, 1.0);
    let terrain = voxear_terrain::Terrain::new(heights);
    world.spawn((terrain, TerrainLook::new(grey, 4.0), Transform::from_position(Vec3::new(-40.0, 0.0, -20.0))));
    // Blocks under the second, round x 10.
    let mut blocks = BlockMap::default();
    for x in 6..14 {
        for z in -4..4 {
            blocks.set([x, 1, z], 1);
        }
    }
    world.spawn((BlockWorld::new(blocks, &[BlockFaces::new(0, 0, 0); 2], 1.0), Transform::default()));
    // A box collider under the third, round x 20.
    let crate_top = ParticleCollider {
        shape: ParticleColliderShape::Box,
        centre: Vec3::new(20.0, 0.75, 0.0),
        turn: Quat::IDENTITY,
        half: Vec3::new(3.0, 0.75, 3.0),
    };
    world.insert_resource(ParticleColliders(vec![crate_top]));
    // A slab drawn under the fourth, round x 30.
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let slab = Transform::new(Vec3::new(30.0, 0.0, 0.0), Quat::IDENTITY, Vec3::new(6.0, 1.0, 6.0));
    world.spawn((MeshRenderer::new(cube, grey), slab));
    let mut time = 10.0;
    let falling = ParticleSystem {
        rate: 100.0,
        speed: [0.2, 0.5],
        angle: 90.0,
        lifetime: [2.0, 2.0],
        collision,
        bounce: 0.1,
        hit_events: true,
        // Out of view, where a stream would sleep.
        off_screen: voxear_render::OffScreen::Keep,
        ..sparks()
    };
    for x in [-10.0, 10.0, 20.0, 30.0] {
        let playback = ParticlePlayback { started: time, stopped: None };
        world.spawn((falling, playback, Transform::from_position(Vec3::new(x, 3.0, 0.0))));
    }
    world.insert_resource(steady_post());
    let mut hits = Vec::new();
    for _ in 0..120 {
        run(&mut renderer, &world, &mut time, 0);
        hits.extend(renderer.take_particle_hits());
    }
    Some(hits)
}

#[test]
fn particles_meet_the_ground_and_colliders_out_of_view_and_rays_meet_what_is_drawn() {
    use voxear_render::ParticleCollision;
    let Some(depth) = strikes_out_of_view(ParticleCollision::Depth) else { return };
    assert!(depth.is_empty(), "by the depth, nothing out of view stops them: {} strikes", depth.len());
    // Over each, the strikes of the sparks set out over it, and how many are on its top, facing up.
    let over = |hits: &[voxear_render::ParticleHit], x: f32, top: f32| {
        let near: Vec<_> = hits.iter().filter(|hit| (hit.position.x - x).abs() < 4.0).collect();
        let on = near.iter().filter(|hit| (hit.position.y - top).abs() < 0.2 && hit.normal.y > 0.9).count();
        (near.len(), on)
    };
    let ground = strikes_out_of_view(ParticleCollision::Ground).unwrap();
    for (what, x, top) in [("terrain", -10.0, 1.0), ("blocks", 10.0, 2.0), ("collider", 20.0, 1.5)] {
        let (struck, on) = over(&ground, x, top);
        assert!(struck > 20 && on * 10 >= struck * 9, "on the {what}'s top: {on} of {struck}");
    }
    assert_eq!(over(&ground, 30.0, 0.5).0, 0, "a slab with no collider is not ground");
    let rays = strikes_out_of_view(ParticleCollision::Rays).unwrap();
    for (what, x, top) in [("terrain", -10.0, 1.0), ("slab", 30.0, 0.5)] {
        let (struck, on) = over(&rays, x, top);
        assert!(struck > 20 && on * 10 >= struck * 9, "rays meet the {what}'s top: {on} of {struck}");
    }
    assert_eq!(over(&rays, 20.0, 1.5).0, 0, "a collider drawn as nothing is not met by rays");
}

/// A fat column of smoke, `smoke` puffs a second, with a post standing in front of it, its soft particles drawn at
/// half size or not; or with none, the post alone. With the picture, the least of sixty frames' time drawing
/// particles, in milliseconds, and which of the half-size passes ran.
fn half_size_render(smoke: f32, half: bool) -> Option<(Vec<u8>, f32, bool)> {
    use voxear_render::{BuiltinTexture, ParticleHalfSize, ParticlePlayback, ParticleSystem, ParticleTexture, Sky};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -6.0))));
    world.insert_resource(Sky { ambient: 0.1, ..Sky::default() });
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let grey = MaterialDesc { base_color: [0.3, 0.3, 0.3, 1.0], ..MaterialDesc::default() };
    let grey = renderer.add_material(&grey).unwrap();
    let wall = Transform::new(Vec3::new(0.0, 2.0, 3.0), Quat::IDENTITY, Vec3::new(12.0, 6.0, 0.2));
    world.spawn((MeshRenderer::new(cube, grey), wall));
    let slab = Transform::new(Vec3::new(0.0, -0.5, 0.0), Quat::IDENTITY, Vec3::new(12.0, 1.0, 12.0));
    world.spawn((MeshRenderer::new(cube, grey), slab));
    // The post, two metres nearer the camera than the smoke, a little to one side so its edges fall between pixels.
    let red = renderer.add_material(&MaterialDesc { base_color: [0.8, 0.1, 0.1, 1.0], ..MaterialDesc::default() }).unwrap();
    let post = Transform::new(Vec3::new(0.33, 1.5, -2.0), Quat::IDENTITY, Vec3::new(0.25, 3.0, 0.25));
    world.spawn((MeshRenderer::new(cube, red), post));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.6, 1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 1.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    let mut time = 10.0;
    if smoke > 0.0 {
        let column = ParticleSystem {
            texture: ParticleTexture::Builtin(BuiltinTexture::Puff),
            rate: smoke,
            lifetime: [3.0, 3.0],
            speed: [0.5, 0.8],
            size: [1.2, 1.6],
            size_end: 1.8,
            color: [0.8, 0.8, 0.8, 0.8],
            color_end: [0.8, 0.8, 0.8, 0.0],
            angle: 8.0,
            radius: 0.3,
            softness: 0.4,
            ..ParticleSystem::default()
        };
        world.spawn((column, ParticlePlayback { started: time - 3.0, stopped: None }, Transform::from_position(Vec3::new(0.0, 0.2, 0.0))));
    }
    world.insert_resource(ParticleHalfSize(half));
    world.insert_resource(steady_post());
    // The same moment each way, so the same particles in the same places.
    run(&mut renderer, &world, &mut time, 4);
    let pixels = renderer.read_pixels().unwrap().2;
    let (mut least, mut halved) = (f32::INFINITY, false);
    for _ in 0..60 {
        renderer.render(&world, time).expect("frame renders");
        let timings = renderer.timings();
        let drawing = |(name, _): &&(String, f32)| name.starts_with("Particles");
        least = least.min(timings.iter().filter(drawing).map(|(_, ms)| *ms).sum());
        halved |= timings.iter().any(|(name, _)| name == "Particles (half size)");
    }
    Some((pixels, least, halved))
}

#[test]
fn smoke_drawn_at_half_size_looks_as_it_does_at_full_and_keeps_off_what_stands_before_it() {
    let Some((bare, _, _)) = half_size_render(0.0, true) else { return };
    let (full, _, at_full) = half_size_render(40.0, false).unwrap();
    let (half, _, at_half) = half_size_render(40.0, true).unwrap();
    keep_image("particles full size.png", &full);
    keep_image("particles half size.png", &half);
    assert!(at_half && !at_full, "large soft particles go through the half-size passes, unless told not to");
    // The smoke covers a good part of the picture, and is the same smoke either way.
    let smoky = differing_pixels(&full, &bare);
    assert!(smoky > 12_000, "the column shows: {smoky} pixels");
    let apart: i64 = full.iter().zip(&half).map(|(a, b)| i64::from(a.abs_diff(*b))).sum();
    let mean = apart as f32 / (smoky as f32 * 3.0);
    assert!(mean < 3.0, "half size and full differ by {mean} levels a pixel of smoke, on average");
    let far_off = full.chunks_exact(4).zip(half.chunks_exact(4)).filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 24)).count();
    assert!(far_off * 50 < smoky, "few pixels differ much: {far_off} of {smoky}");
    // The post in front of it stays the post: no smoke drawn over it, nor a rim left round it.
    let post: Vec<(u32, u32)> = (0..360u32).flat_map(|y| (0..640u32).map(move |x| (x, y))).filter(|&at| rgb_at(&bare, at)[0] > rgb_at(&bare, at)[1] + 60).collect();
    assert!(post.len() > 2_000, "the red post: {} pixels", post.len());
    let smeared = |pixels: &[u8]| post.iter().filter(|&&at| rgb_at(pixels, at).iter().zip(rgb_at(&bare, at)).any(|(a, b)| (a - b).abs() > 16)).count();
    let (on_full, on_half) = (smeared(&full), smeared(&half));
    assert!(on_half * 20 < post.len(), "smoke over the post at half size: {on_half} of {} pixels ({on_full} at full)", post.len());
    // And the drawing costs less where it counts: thick smoke, the same pixels covered thousands of times over.
    let (_, full_ms, _) = half_size_render(2000.0, false).unwrap();
    let (_, half_ms, _) = half_size_render(2000.0, true).unwrap();
    println!("6,000 puffs drawn in {full_ms:.3} ms at full size, {half_ms:.3} ms at half");
    assert!(half_ms < full_ms * 0.5, "half size is cheaper: {half_ms} ms against {full_ms} ms");
}

#[test]
fn a_system_with_no_room_in_the_budget_is_left_out_and_counted() {
    use voxear_render::{ParticleSpace, ParticleSystem};
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.insert_resource(voxear_render::ParticleBudget(256));
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -6.0))));
    world.insert_resource(steady_post());
    // Room for 300 is more than the 256 the budget allows; room for 200 fits.
    let big = ParticleSystem { space: ParticleSpace::World, ..sparks() };
    let obj = world.spawn((big, Transform::from_position(Vec3::ZERO)));
    let counts = run(&mut renderer, &world, &mut 10.0, 4).particles;
    assert_eq!((counts.left_out, counts.systems, counts.alive, counts.budget), (1, 0, 0, 256));
    world.get_mut::<ParticleSystem>(obj).unwrap().lifetime = [1.0, 1.0];
    let counts = run(&mut renderer, &world, &mut 10.2, 4).particles;
    assert_eq!((counts.left_out, counts.systems, counts.reserved), (0, 1, 256));
    assert!(counts.alive > 100, "alive: {}", counts.alive);
}

#[test]
fn a_million_simulated_particles_are_stepped_and_drawn_in_a_millisecond_or_two() {
    use voxear_render::{ParticleSpace, ParticleSystem, WindZone};
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.insert_resource(voxear_render::ParticleBudget(1_048_576));
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 4.0, -30.0))));
    world.insert_resource(steady_post());
    world.spawn((WindZone::default(), Transform::default()));
    // Four fountains of fine sparks, a quarter of a million each, stirred and blown.
    for i in 0..4 {
        let fountain = ParticleSystem {
            rate: 65536.0,
            lifetime: [4.0, 4.0],
            speed: [6.0, 12.0],
            size: [0.02, 0.03],
            angle: 30.0,
            gravity: 0.6,
            drag: 0.3,
            wind: 0.5,
            turbulence: 1.0,
            turbulence_size: 3.0,
            space: ParticleSpace::World,
            seed: i,
            ..sparks()
        };
        world.spawn((fountain, Transform::from_position(Vec3::new(-15.0 + 10.0 * i as f32, 0.0, 0.0))));
    }
    let mut time = 10.0;
    let stats = run(&mut renderer, &world, &mut time, 30);
    keep_image("particles million.png", &renderer.read_pixels().unwrap().2);
    let counts = stats.particles;
    assert_eq!((counts.awake, counts.reserved, counts.left_out), (4, 1_048_576, 0));
    assert!(counts.alive > 1_000_000, "alive: {}", counts.alive);
    // The least of sixty frames each, as other programs' work on the GPU lands in some.
    let mut timed = |renderer: &mut Renderer, world: &World| {
        let mut least = (f32::INFINITY, f32::INFINITY, f32::INFINITY);
        for _ in 0..60 {
            run(renderer, world, &mut time, 0);
            let timings = renderer.timings();
            let ms = |pass: &str| timings.iter().find(|(name, _)| name == pass).map_or(f32::NAN, |(_, ms)| *ms);
            let frame = least.2.min(renderer.gpu_frame_ms());
            least = (least.0.min(ms("Particle simulation")), least.1.min(ms("Particles")), frame);
        }
        least
    };
    let (step, draw, frame) = timed(&mut renderer, &world);
    let alive = counts.alive;
    eprintln!("{alive} particles, blown and stirred: stepped in {step:.2} ms, drawn in {draw:.2} ms, {frame:.2} ms a frame");
    assert!(step < 4.0, "stepping a million particles took {step} ms");
    // And what each costs: with the wind alone, then with neither, only falling.
    let fountains: Vec<_> = world.query_ref::<(voxear_ecs::Entity, &ParticleSystem)>().into_iter().map(|(e, _)| e).collect();
    for (name, turbulence, wind) in [("blown", 0.0, 0.5), ("only falling", 0.0, 0.0)] {
        for &fountain in &fountains {
            let system = world.get_mut::<ParticleSystem>(fountain).unwrap();
            (system.turbulence, system.wind) = (turbulence, wind);
        }
        let (step, draw, frame) = timed(&mut renderer, &world);
        eprintln!("{name}: stepped in {step:.2} ms, drawn in {draw:.2} ms, {frame:.2} ms a frame");
    }
}

#[test]
fn smoke_rises_spreading_and_greys_what_is_behind_it() {
    use voxear_render::ParticleSystem;
    let Some(empty) = particles_render(None, Vec3::ZERO, 0.0) else { return };
    let smoke = ParticleSystem {
        rate: 30.0,
        lifetime: [3.0, 4.0],
        speed: [0.6, 0.9],
        size: [0.4, 0.6],
        size_end: 3.0,
        angle: 15.0,
        gravity: -0.05,
        drag: 0.3,
        spin: 30.0,
        color: [0.8, 0.8, 0.8, 0.6],
        color_end: [0.6, 0.6, 0.6, 0.0],
        ..ParticleSystem::default()
    };
    let rising = particles_render(Some(smoke), Vec3::ZERO, 5.0).unwrap();
    keep_image("particles smoke.png", &rising);
    // Over the wall above the source, the smoke paler than the dark wall.
    let (wall, smoky) = (patch_rgb(&empty, (320, 200), 6), patch_rgb(&rising, (320, 200), 6));
    assert!(smoky[0] > wall[0] + 15, "smoke over the wall: {smoky:?} against {wall:?}");
}

/// A ball of smoke `seconds` after it started, its cells filled by hand
/// as the engine would in the open, two metres up and six off, before a
/// dark wall, with a thin pale post in front of it; or none.
fn smoke_render(seconds: Option<f32>) -> Option<Vec<u8>> {
    smoke_shot_render(seconds, false, false)
}

/// The smoke of smoke_render, lasting two seconds and dispersing over
/// four, `seconds` after it started.
fn smoke_ending_render(seconds: f32) -> Option<Vec<u8>> {
    smoke_with_render(Some(seconds), false, false, |smoke| voxear_render::Smoke { lasts: 2.0, fade: 4.0, ..smoke })
}

/// The smoke of smoke_render, and with `shot`, a shot from the camera
/// through it a moment before, as a player's own; with `lamp`, a red lamp
/// in it.
fn smoke_shot_render(seconds: Option<f32>, shot: bool, lamp: bool) -> Option<Vec<u8>> {
    smoke_with_render(seconds, shot, lamp, |smoke| smoke)
}

/// The smoke of smoke_shot_render, its settings changed by `set`.
fn smoke_with_render(
    seconds: Option<f32>,
    shot: bool,
    lamp: bool,
    set: impl Fn(voxear_render::Smoke) -> voxear_render::Smoke,
) -> Option<Vec<u8>> {
    use std::sync::Arc;
    use voxear_render::{SMOKE_GRID, Sky, Smoke, SmokeFill, smoke_origin};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 2.0, -6.0))));
    world.insert_resource(Sky { ambient: 0.4, ..Sky::default() });
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let dark = MaterialDesc { base_color: [0.05, 0.05, 0.05, 1.0], ..MaterialDesc::default() };
    let dark = renderer.add_material(&dark).unwrap();
    let pale = MaterialDesc { base_color: [0.9, 0.5, 0.2, 1.0], ..MaterialDesc::default() };
    let pale = renderer.add_material(&pale).unwrap();
    let wall = Transform::new(Vec3::new(0.0, 4.0, 8.0), Quat::IDENTITY, Vec3::new(30.0, 10.0, 0.2));
    world.spawn((MeshRenderer::new(cube, dark), wall));
    let post = Transform::new(Vec3::new(0.0, 2.0, -4.5), Quat::IDENTITY, Vec3::new(0.05, 6.0, 0.05));
    world.spawn((MeshRenderer::new(cube, pale), post));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.6, 1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    if lamp {
        let red = Light::point(Vec3::new(1.0, 0.1, 0.05), 5.0, 4.0);
        world.spawn((red, Transform::from_position(Vec3::new(-1.0, 2.0, -1.0))));
    }
    let mut time = 10.0;
    if let Some(seconds) = seconds {
        let smoke = set(Smoke { cell: 0.4, spread: 2.0, ..Smoke::default() });
        let middle = Vec3::new(0.0, 2.0, 0.0);
        let n = SMOKE_GRID as i32;
        let out = |i: i32| Vec3::new((i % n) as f32, ((i / n) % n) as f32, (i / (n * n)) as f32) - (n / 2) as f32;
        // How far out, in half cells, as the engine counts, and how deep inside, against the deepest.
        let cells: Vec<u8> = (0..n * n * n)
            .map(|i| if out(i).length() <= 8.0 { (out(i).length() * 2.0).round() as u8 + 1 } else { 0 })
            .collect();
        let inside: Vec<u8> = (0..n * n * n)
            .map(|i| if out(i).length() <= 8.0 { 1 + (254.0 * (1.0 - out(i).length() / 8.0)).round() as u8 } else { 0 })
            .collect();
        let fill = SmokeFill {
            cells: Arc::from(cells),
            inside: Arc::from(inside),
            steps: 16,
            origin: smoke_origin(middle, 0.4),
            filled_for: (smoke, middle),
            started: time - seconds,
            ends: None,
            drift: Vec3::ZERO,
        };
        let mut holes = voxear_render::SmokeHoles::default();
        if shot {
            holes.shoot(Vec3::new(0.0, 2.0, -6.0), Vec3::new(1.2, 2.0, 8.0), time - 0.05);
        }
        world.spawn((smoke, fill, holes, Transform::from_position(middle)));
    }
    world.insert_resource(steady_post());
    run(&mut renderer, &world, &mut time, 16);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn smoke_fills_its_cells_greys_the_scene_and_keeps_its_edge_on_what_stands_before_it() {
    let Some(clear) = smoke_render(None) else { return };
    let smoky = smoke_render(Some(4.0)).unwrap();
    let early = smoke_render(Some(0.2)).unwrap();
    keep_image("smoke.png", &smoky);
    keep_image("smoke early.png", &early);
    let middle = on_screen(Vec3::new(0.0, 2.0, -6.0), Quat::IDENTITY, Vec3::new(0.6, 2.0, 0.0));
    let (before, after) = (patch_rgb(&clear, middle, 3), patch_rgb(&smoky, middle, 3));
    let greyer = after.iter().sum::<i32>() > before.iter().sum::<i32>() + 90;
    assert!(greyer, "the smoke over the dark wall: {after:?} against {before:?}");
    // The post in front, seen sharp: its pixels as without the smoke, though those beside it are smoky.
    let post = on_screen(Vec3::new(0.0, 2.0, -6.0), Quat::IDENTITY, Vec3::new(0.0, 2.0, -4.5));
    let (bare, through) = (rgb_at(&clear, post), rgb_at(&smoky, post));
    let apart = (0..3).map(|c| (bare[c] - through[c]).abs()).max().unwrap();
    assert!(apart < 25, "the post before the smoke stays as it was: {through:?} against {bare:?}");
    let changed = |pixels: &[u8]| {
        (0..360u32).flat_map(|y| (0..640u32).map(move |x| (x, y))).filter(|&at| {
            (0..3).map(|c| (rgb_at(pixels, at)[c] - rgb_at(&clear, at)[c]).abs()).max().unwrap() > 20
        }).count()
    };
    let (small, full) = (changed(&early), changed(&smoky));
    assert!(small * 2 < full, "spreading out from its middle: {small} pixels early, {full} once spread");
}

#[test]
fn smoke_disperses_into_wisps_and_is_gone_at_its_end() {
    let Some(clear) = smoke_render(None) else { return };
    let whole = smoke_ending_render(2.0).unwrap();
    let going = smoke_ending_render(4.5).unwrap();
    let gone = smoke_ending_render(6.5).unwrap();
    keep_image("smoke dispersing.png", &going);
    let changed = |pixels: &[u8]| {
        let all = (0..360u32).flat_map(|y| (0..640u32).map(move |x| (x, y)));
        let apart = |at: (u32, u32)| (0..3).map(|c| (rgb_at(pixels, at)[c] - rgb_at(&clear, at)[c]).abs()).max().unwrap();
        all.filter(|&at| apart(at) > 20).count()
    };
    let (a, b, c) = (changed(&whole), changed(&going), changed(&gone));
    assert!(b * 10 < a * 9 && b > a / 10, "breaking up: {b} pixels of smoke, from {a}");
    assert_eq!(c, 0, "gone at the end");
}

#[test]
fn a_lamp_in_smoke_lights_it_round_itself() {
    // Grey smoke, so the white of sunlit smoke does not wash the lamp's red out.
    let grey = |smoke| voxear_render::Smoke { color: [0.3; 3], ..smoke };
    let Some(plain) = smoke_with_render(Some(4.0), false, false, grey) else { return };
    let lit = smoke_with_render(Some(4.0), false, true, grey).unwrap();
    keep_image("smoke lamp.png", &lit);
    let near = on_screen(Vec3::new(0.0, 2.0, -6.0), Quat::IDENTITY, Vec3::new(-1.0, 2.0, -1.0));
    let (before, after) = (patch_rgb(&plain, near, 3), patch_rgb(&lit, near, 3));
    assert!(after[0] > before[0] + 30 && after[0] > after[2] + 30, "red round the lamp: {after:?} against {before:?}");
}

#[test]
fn a_shot_cuts_a_tunnel_through_smoke() {
    let Some(clear) = smoke_shot_render(None, false, false) else { return };
    let shot = smoke_shot_render(Some(4.0), true, false).unwrap();
    keep_image("smoke shot.png", &shot);
    let eye = Vec3::new(0.0, 2.0, -6.0);
    // Down the shot's tunnel, the dark wall behind shows again; half a metre above it, the smoke stays.
    let on = on_screen(eye, Quat::IDENTITY, Vec3::new(1.2, 2.0, 8.0));
    let above = on_screen(eye, Quat::IDENTITY, Vec3::new(1.2, 3.0, 8.0));
    let bright = |rgb: [i32; 3]| rgb.iter().sum::<i32>();
    let (tunnel, smoke, wall) = (patch_rgb(&shot, on, 1), patch_rgb(&shot, above, 1), patch_rgb(&clear, on, 1));
    assert!(bright(tunnel) + 60 < bright(smoke), "darker along the tunnel: {tunnel:?} against {smoke:?} above it");
    assert!(bright(tunnel) < bright(wall) + 150, "the wall shows through: {tunnel:?} against {wall:?}");
}

/// Where `point` is on screen in a 640×360 picture from a camera at `eye`
/// looking along `look`, as the default camera's 60° projection puts it.
fn on_screen(eye: Vec3, look: Quat, point: Vec3) -> (u32, u32) {
    use voxear_core::math::{Mat4, camera::lh::proj::vulkan};
    let view = Mat4::from_rotation_translation(look, eye).inverse();
    let clip = vulkan::perspective_infinite_reverse(60f32.to_radians(), 640.0 / 360.0, 0.1) * view * point.extend(1.0);
    (((clip.x / clip.w * 0.5 + 0.5) * 640.0) as u32, ((clip.y / clip.w * 0.5 + 0.5) * 360.0) as u32)
}

#[test]
fn a_dry_area_keeps_the_sea_out_and_a_pool_holds_water_above_it() {
    use voxear_render::{DryArea, Ocean, Pool, Sky, Weather};
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    let (eye, look) = (Vec3::new(0.0, 6.0, -8.0), Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -0.35, 1.0).normalize()));
    world.spawn((Camera::default(), Transform::new(eye, look, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.4, -0.6, 0.6).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.6, ..Sky::default() });
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let sand = MaterialDesc { base_color: [0.76, 0.66, 0.48, 1.0], roughness: 0.9, ..MaterialDesc::default() };
    let sand = renderer.add_material(&sand).unwrap();
    world.spawn((MeshRenderer::new(plane, sand), Transform::new(Vec3::new(0.0, -3.0, 0.0), Quat::IDENTITY, Vec3::splat(200.0))));
    world.spawn((Ocean { weather: Weather::Calm, ..Ocean::default() }, Transform::default()));
    // Down past the floor, so the hole is dry to the sand.
    let hole = Vec3::new(-4.0, 0.0, 6.0);
    world.spawn((DryArea { size: [3.0, 8.0, 7.0], ..DryArea::default() }, Transform::from_position(hole)));
    // A block of water raised over the sea, three metres deep, standing on nothing.
    let pond = Vec3::new(5.0, 4.0, 8.0);
    world.spawn((Pool { size: [6.0, 6.0], depth: 3.0, ..Pool::default() }, Transform::from_position(pond)));
    run(&mut renderer, &world, &mut 10.0, 20);
    let pixels = renderer.read_pixels().unwrap().2;
    keep_image("water bodies.png", &pixels);
    // The sand three metres down at the hole's far end, seen past its open top, warm where the sea is blue.
    let floor = patch_rgb(&pixels, on_screen(eye, look, Vec3::new(-4.0, -3.0, 9.0)), 2);
    assert!(floor[0] > floor[2] + 8, "the sand at the bottom of the dry hole: {floor:?}");
    // Its far face a wall of water, the sea standing beyond it.
    let wall = patch_rgb(&pixels, on_screen(eye, look, Vec3::new(-4.0, -1.0, 9.5)), 2);
    assert!(wall[1] > wall[0] + 15, "a wall of water at the hole's far end: {wall:?}");
    let sea = patch_rgb(&pixels, on_screen(eye, look, hole + Vec3::new(4.0, 0.0, -1.0)), 3);
    assert!(sea[2] > sea[0], "the sea beside it: {sea:?}");
    // The pool's water, raised over the sea, and its side seen down to its bottom, against the sky behind.
    let water = patch_rgb(&pixels, on_screen(eye, look, pond), 3);
    assert!(water[1] > water[0] + 10, "the pool's water: {water:?}");
    let side = patch_rgb(&pixels, on_screen(eye, look, pond + Vec3::new(0.0, -2.0, -3.0)), 2);
    assert!(side[1] > side[0] + 10, "the pool's side, a wall of water: {side:?}");
}

#[test]
fn a_dry_area_with_a_bilge_holds_level_water_inside_it() {
    use voxear_render::{DryArea, Ocean, Sky, Weather};
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    let (eye, look) = (Vec3::new(0.0, 6.0, -8.0), Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -0.35, 1.0).normalize()));
    world.spawn((Camera::default(), Transform::new(eye, look, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.4, -0.6, 0.6).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.6, ..Sky::default() });
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let sand = MaterialDesc { base_color: [0.76, 0.66, 0.48, 1.0], roughness: 0.9, ..MaterialDesc::default() };
    let sand = renderer.add_material(&sand).unwrap();
    world.spawn((MeshRenderer::new(plane, sand), Transform::new(Vec3::new(0.0, -3.0, 0.0), Quat::IDENTITY, Vec3::splat(200.0))));
    world.spawn((Ocean { weather: Weather::Calm, ..Ocean::default() }, Transform::default()));
    // Two dry holes down past the sand, the right one rolled a little and holding water a metre and a half over the
    // sand: its bilge two and a half metres up from its middle's bottom.
    let (dry, wet) = (Vec3::new(-4.0, 0.0, 6.0), Vec3::new(4.0, 0.0, 6.0));
    let hole = DryArea { size: [3.0, 8.0, 7.0], ..DryArea::default() };
    world.spawn((hole, Transform::from_position(dry)));
    let roll = Quat::from_rotation_z(0.15);
    world.spawn((DryArea { bilge: 2.5, ..hole }, Transform::new(wet, roll, Vec3::ONE)));
    run(&mut renderer, &world, &mut 10.0, 20);
    let pixels = renderer.read_pixels().unwrap().2;
    keep_image("bilge.png", &pixels);
    let bare = patch_rgb(&pixels, on_screen(eye, look, dry + Vec3::new(0.0, -3.0, 3.0)), 2);
    assert!(bare[0] > bare[2] + 8, "the sand at the bottom of the dry hole: {bare:?}");
    // The same sand under the bilge's water, the red taken from it.
    let under = patch_rgb(&pixels, on_screen(eye, look, wet + Vec3::new(0.0, -1.5, 2.0)), 2);
    assert!(under[1] > under[0], "the sand under the bilge: {under:?} beside {bare:?}");
    let sea = patch_rgb(&pixels, on_screen(eye, look, wet + Vec3::new(4.0, 0.0, -1.0)), 3);
    assert!(sea[2] > sea[0], "the sea beside it: {sea:?}");
}

#[test]
fn a_mesh_dry_area_keeps_the_sea_out_of_its_inside() {
    use voxear_render::{DryArea, DryShape, Ocean, Sky, Weather};
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    let (eye, look) = (Vec3::new(0.0, 6.0, -8.0), Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -0.35, 1.0).normalize()));
    world.spawn((Camera::default(), Transform::new(eye, look, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.4, -0.6, 0.6).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.6, ..Sky::default() });
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let sand = MaterialDesc { base_color: [0.76, 0.66, 0.48, 1.0], roughness: 0.9, ..MaterialDesc::default() };
    let sand = renderer.add_material(&sand).unwrap();
    world.spawn((MeshRenderer::new(plane, sand), Transform::new(Vec3::new(0.0, -3.0, 0.0), Quat::IDENTITY, Vec3::splat(200.0))));
    world.spawn((Ocean { weather: Weather::Calm, ..Ocean::default() }, Transform::default()));
    // A ball ten metres across at the sea's level, kept dry by its mesh alone, which is not drawn.
    let sphere = renderer.primitive(Primitive::Sphere).unwrap();
    let hull = Vec3::new(-4.0, 0.0, 5.0);
    let dry = DryArea { shape: DryShape::Mesh, mesh: Some(sphere), ..DryArea::default() };
    world.spawn((dry, Transform::new(hull, Quat::IDENTITY, Vec3::splat(10.0))));
    run(&mut renderer, &world, &mut 10.0, 20);
    let pixels = renderer.read_pixels().unwrap().2;
    keep_image("mesh dry area.png", &pixels);
    // The sand three metres down inside it, seen with no water over it, warm where the sea is blue.
    let floor = patch_rgb(&pixels, on_screen(eye, look, Vec3::new(-4.0, -3.0, 6.0)), 2);
    assert!(floor[0] > floor[2] + 8, "the sand in the dry ball: {floor:?}");
    let sea = patch_rgb(&pixels, on_screen(eye, look, Vec3::new(5.0, 0.0, 4.0)), 3);
    assert!(sea[2] > sea[0], "the sea beside it: {sea:?}");
}

/// A hull of wooden walls standing in a calm sea, kept dry by a box mesh round its outside, seen from inside it
/// above the water looking down at its far wall, with a hole through that wall under the water or none.
fn holed_hull_render(holed: bool) -> Option<Vec<u8>> {
    use voxear_render::{DryArea, DryShape, Ocean, Sky, Weather};
    let mut renderer = renderer()?;
    let mut world = World::new();
    let (eye, look) = holed_hull_eye();
    world.spawn((Camera::default(), Transform::new(eye, look, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.4, -0.6, 0.6).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.6, ..Sky::default() });
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let sand = MaterialDesc { base_color: [0.76, 0.66, 0.48, 1.0], roughness: 0.9, ..MaterialDesc::default() };
    let sand = renderer.add_material(&sand).unwrap();
    world.spawn((
        MeshRenderer::new(plane, sand),
        Transform::new(Vec3::new(0.0, -6.0, 0.0), Quat::IDENTITY, Vec3::splat(200.0)),
    ));
    world.spawn((Ocean { weather: Weather::Calm, ..Ocean::default() }, Transform::default()));
    // The hull: a floor and four walls a fifth of a metre thick, just inside its dry box, 8 m across and 6 m tall.
    let wood = MaterialDesc { base_color: [0.55, 0.3, 0.12, 1.0], roughness: 0.8, ..MaterialDesc::default() };
    let wood = renderer.add_material(&wood).unwrap();
    let mut plank = |at: Vec3, size: Vec3| {
        world.spawn((MeshRenderer::new(cube, wood), Transform::new(at, Quat::IDENTITY, size)));
    };
    plank(Vec3::new(0.0, -2.8, 6.0), Vec3::new(7.8, 0.2, 7.8));
    plank(Vec3::new(-3.8, 0.0, 6.0), Vec3::new(0.2, 5.8, 7.8));
    plank(Vec3::new(3.8, 0.0, 6.0), Vec3::new(0.2, 5.8, 7.8));
    plank(Vec3::new(0.0, 0.0, 2.2), Vec3::new(7.8, 5.8, 0.2));
    // The far wall, with a hole two metres wide from half a metre to two under the water.
    let far = 9.8;
    match holed {
        false => plank(Vec3::new(0.0, 0.0, far), Vec3::new(7.8, 5.8, 0.2)),
        true => {
            plank(Vec3::new(-2.45, 0.0, far), Vec3::new(2.9, 5.8, 0.2));
            plank(Vec3::new(2.45, 0.0, far), Vec3::new(2.9, 5.8, 0.2));
            plank(Vec3::new(0.0, 1.2, far), Vec3::new(2.0, 3.4, 0.2));
            plank(Vec3::new(0.0, -2.45, far), Vec3::new(2.0, 1.1, 0.2));
        }
    }
    let dry = DryArea { shape: DryShape::Mesh, mesh: Some(cube), ..DryArea::default() };
    world.spawn((dry, Transform::new(Vec3::new(0.0, 0.0, 6.0), Quat::IDENTITY, Vec3::new(8.0, 6.0, 8.0))));
    run(&mut renderer, &world, &mut 10.0, 20);
    Some(renderer.read_pixels().unwrap().2)
}

fn holed_hull_eye() -> (Vec3, Quat) {
    (Vec3::new(0.0, 1.5, 3.5), Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -0.4, 1.0).normalize()))
}

#[test]
fn a_hole_in_a_hull_kept_dry_by_a_mesh_shows_a_wall_of_water_where_it_opens_onto_the_sea() {
    let Some(whole) = holed_hull_render(false) else { return };
    let holed = holed_hull_render(true).unwrap();
    keep_image("holed hull.png", &holed);
    let (eye, look) = holed_hull_eye();
    // Through the hole, the sea standing in it: water, not the sand six metres down past it.
    let hole = patch_rgb(&holed, on_screen(eye, look, Vec3::new(0.0, -1.25, 9.9)), 3);
    // Deep water, darker than the floor seen through the hole with none: about 220 against 370 all told.
    let deep = hole.iter().sum::<i32>() < 300;
    assert!(deep && hole[1] > hole[0] + 10 && hole[2] > hole[0], "a wall of water in the hole: {hole:?}");
    // The wall round it as it is with no hole, under the water and over it: the water shows only in the hole.
    for at in [Vec3::new(-2.0, -1.25, 9.7), Vec3::new(0.0, -2.4, 9.7), Vec3::new(0.0, 0.6, 9.7)] {
        let (wall, was) =
            (patch_rgb(&holed, on_screen(eye, look, at), 2), patch_rgb(&whole, on_screen(eye, look, at), 2));
        let apart = (0..3).map(|c| (wall[c] - was[c]).abs()).max().unwrap();
        assert!(apart < 12 && wall[0] > wall[2], "the wall at {at:?}: {wall:?} against {was:?}");
    }
}

#[test]
fn under_the_sea_the_water_tints_all_and_caustics_light_the_sand() {
    use voxear_render::{Ocean, Sky, Weather};
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    let look = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.0, -0.5, 1.0).normalize());
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, -2.0, 0.0), look, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.2, -0.8, 0.5).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.8, ..Sky::default() });
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let sand = MaterialDesc { base_color: [0.8, 0.72, 0.55, 1.0], roughness: 0.9, ..MaterialDesc::default() };
    let sand = renderer.add_material(&sand).unwrap();
    world.spawn((MeshRenderer::new(plane, sand), Transform::new(Vec3::new(0.0, -5.0, 0.0), Quat::IDENTITY, Vec3::splat(300.0))));
    world.spawn((Ocean { weather: Weather::Calm, ..Ocean::default() }, Transform::default()));
    run(&mut renderer, &world, &mut 20.0, 20);
    let pixels = renderer.read_pixels().unwrap().2;
    keep_image("under the sea.png", &pixels);
    // The sand three metres under the camera, tinted: more green than red, though sand is redder than green.
    let floor = patch_rgb(&pixels, (320, 260), 4);
    assert!(floor[1] > floor[0], "the sand seen through the water: {floor:?}");
    // Caustics: bright lines and darker gaps across the sand.
    let lights: Vec<i32> = (200..340u32).step_by(4).flat_map(|y| (160..480u32).step_by(4).map(move |x| (x, y)))
        .map(|at| rgb_at(&pixels, at)[1]).collect();
    let (low, high) = (lights.iter().min().unwrap(), lights.iter().max().unwrap());
    assert!(high - low > 25, "caustics light the sand unevenly: from {low} to {high}");
}

/// The corner scene in the sun with a box standing in the open, its parent
/// hidden or not, or with no box at all.
fn hidden_render(box_hidden: Option<bool>) -> Option<Vec<u8>> {
    let mut renderer = renderer()?;
    let mut world = corner_scene(&mut renderer, voxear_render::AmbientOcclusion::default());
    let sun = Quat::from_rotation_y(0.6) * Quat::from_rotation_x(0.9);
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    if let Some(hidden) = box_hidden {
        let parent = world.spawn((Transform::from_position(Vec3::new(1.0, 0.0, 0.5)),));
        if hidden {
            world.insert(parent, voxear_scene::Hidden);
        }
        let cube = renderer.primitive(Primitive::Cube).unwrap();
        let material = renderer.add_material(&MaterialDesc::default()).unwrap();
        let place = Transform::from_position(Vec3::new(0.0, 0.5, 0.0));
        world.spawn((MeshRenderer::new(cube, material), place, voxear_scene::Parent(parent)));
        voxear_scene::propagate_transforms(&mut world);
    }
    run(&mut renderer, &world, &mut 0.0, 6);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn a_hidden_obj_and_those_under_it_leave_no_pixels_and_no_shadow() {
    let renders = (hidden_render(None), hidden_render(Some(false)), hidden_render(Some(true)));
    let (Some(none), Some(shown), Some(hidden)) = renders else { return };
    keep_image("hidden_shown.png", &shown);
    assert!(differing_pixels(&none, &shown) > 2000, "the box shows, and its shadow");
    assert_eq!(differing_pixels(&none, &hidden), 0, "hidden, nothing of it");
}

/// Where each point of the test mist's trail is: an arc across the view,
/// six metres off, from its oldest, made 1.2 seconds ago, to its newest.
fn mist_point(i: usize) -> (Vec3, f32) {
    let t = i as f32 / 15.0;
    let at = Vec3::new(-4.0 + 7.0 * t, 1.5 + 0.6 * (t * 3.0).sin(), 2.0 - t);
    (at, 1.2 * (1.0 - t))
}

/// The smoke scene with the test mist in it, or none, seen from `eye`
/// looking along `facing`.
fn mist_render(mist: bool, eye: Vec3, facing: Quat) -> Option<Vec<u8>> {
    use voxear_render::{Mist, MistTrail, Sky};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::new(eye, facing, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.4, ..Sky::default() });
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let dark = MaterialDesc { base_color: [0.05, 0.05, 0.05, 1.0], ..MaterialDesc::default() };
    let dark = renderer.add_material(&dark).unwrap();
    let wall = Transform::new(Vec3::new(0.0, 4.0, 8.0), Quat::IDENTITY, Vec3::new(30.0, 10.0, 0.2));
    world.spawn((MeshRenderer::new(cube, dark), wall));
    let floor = Transform::new(Vec3::new(0.0, -0.1, 0.0), Quat::IDENTITY, Vec3::new(30.0, 0.2, 30.0));
    world.spawn((MeshRenderer::new(cube, dark), floor));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.6, 1.0).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    let mut time = 10.0;
    if mist {
        let points = (0..=15).map(mist_point).map(|(at, age)| (at, time - age)).collect();
        world.spawn((Mist { emitting: false, ..Mist::default() }, MistTrail { points }, Transform::default()));
    }
    world.insert_resource(steady_post());
    run(&mut renderer, &world, &mut time, 16);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn a_mist_trail_shows_along_its_path_thickest_where_it_was_left_last() {
    let (eye, ahead) = (Vec3::new(0.0, 2.0, -6.0), Quat::IDENTITY);
    let Some(clear) = mist_render(false, eye, ahead) else { return };
    let misty = mist_render(true, eye, ahead).unwrap();
    keep_image("mist.png", &misty);
    let change = |world: Vec3| {
        let at = on_screen(eye, ahead, world);
        let (before, after) = (patch_rgb(&clear, at, 3), patch_rgb(&misty, at, 3));
        (0..3).map(|c| after[c] - before[c]).sum::<i32>()
    };
    let (head, _) = mist_point(14);
    let (tail, _) = mist_point(1);
    let (newest, oldest) = (change(head), change(tail + Vec3::Y * 0.4 * 1.1));
    assert!(newest > 60, "the mist where it was left last: {newest}");
    assert!(oldest < newest / 2, "thinner where it is older: {oldest} against {newest}");
    assert!(change(Vec3::new(0.0, 4.5, 1.5)).abs() < 10, "none well above it");
    // From inside its newest end, looking back along it.
    let back = Quat::from_rotation_arc(Vec3::Z, (mist_point(0).0 - head).normalize());
    let inside = mist_render(true, head, back).unwrap();
    keep_image("mist inside.png", &inside);
}

/// A height map of round bumps, `bumps` to a side, as a displaced
/// material's.
fn bumps_texture(renderer: &mut Renderer, bumps: f32) -> voxear_render::TextureId {
    let size = 256u32;
    let rgba: Vec<u8> = (0..size * size)
        .flat_map(|i| {
            let (u, v) = ((i % size) as f32 / size as f32, (i / size) as f32 / size as f32);
            let h = 0.5 + 0.5 * (u * std::f32::consts::TAU * bumps).sin() * (v * std::f32::consts::TAU * bumps).sin();
            let h = (h * 255.0).round() as u8;
            [h, h, h, 255]
        })
        .collect();
    let source = voxear_render::TextureSource { name: "bumps", width: size, height: size, rgba: &rgba, srgb: false };
    renderer.add_texture(&source).unwrap()
}

/// A grid lying flat, facing up, its lines along X at `xs` and along Z at
/// the same, from -1 to 1, so its squares are as uneven as the spacing.
fn ground_grid(xs: &[f32]) -> voxear_render::MeshData {
    let mut mesh = voxear_render::MeshData::default();
    let n = xs.len() as u32;
    for &z in xs {
        for &x in xs {
            mesh.vertices.push(voxear_render::Vertex {
                position: [x, 0.0, z],
                normal: [0.0, 1.0, 0.0],
                uv: [(x + 1.0) * 0.5, (z + 1.0) * 0.5],
                tangent: [1.0, 0.0, 0.0, 1.0],
                ..voxear_render::Vertex::default()
            });
        }
    }
    let at = |x: u32, z: u32| z * n + x;
    for z in 0..n - 1 {
        for x in 0..n - 1 {
            mesh.indices.extend([at(x, z), at(x, z + 1), at(x + 1, z), at(x, z + 1), at(x + 1, z + 1), at(x + 1, z)]);
        }
    }
    mesh
}

/// A ground of `xs`, `scale` metres across, its material displaced by
/// `displacement` metres of bumps, seen from `eye` looking along `facing`,
/// over a bright floor two metres under it; and the frame's stats.
fn displaced_render(xs: &[f32], scale: f32, displacement: f32, eye: Vec3, facing: Quat) -> Option<(Vec<u8>, RenderStats)> {
    displaced_render_with(xs, scale, displacement, (eye, facing), false)
}

/// As displaced_render, with ambient occlusion on when `occluded`, so the
/// pieces are drawn as depth first and shaded over it.
fn displaced_render_with(
    xs: &[f32],
    scale: f32,
    displacement: f32,
    (eye, facing): (Vec3, Quat),
    occluded: bool,
) -> Option<(Vec<u8>, RenderStats)> {
    use voxear_render::Sky;
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::new(eye, facing, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.5, ..Sky::default() });
    let height = bumps_texture(&mut renderer, 6.0);
    let ground = renderer.add_mesh(&ground_grid(xs)).unwrap();
    let mud = MaterialDesc {
        base_color: [0.25, 0.18, 0.12, 1.0],
        height_texture: Some(height),
        displacement,
        detail: 4.0,
        ..MaterialDesc::default()
    };
    let mud = renderer.add_material(&mud).unwrap();
    world.spawn((MeshRenderer::new(ground, mud), Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(scale))));
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let bright = MaterialDesc { base_color: [0.0, 0.0, 0.0, 1.0], emissive: [0.0, 40.0, 0.0], ..MaterialDesc::default() };
    let bright = renderer.add_material(&bright).unwrap();
    let floor = Transform::new(Vec3::new(0.0, -2.0, 0.0), Quat::IDENTITY, Vec3::splat(scale * 4.0));
    world.spawn((MeshRenderer::new(plane, bright), floor));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.4, -0.6, 0.7).normalize());
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    let ambient_occlusion = voxear_render::AmbientOcclusion { enabled: occluded, ..voxear_render::AmbientOcclusion::default() };
    world.insert_resource(voxear_render::PostProcess { ambient_occlusion, ..steady_post() });
    let stats = run(&mut renderer, &world, &mut 0.0, 4);
    Some((renderer.read_pixels().unwrap().2, stats))
}

#[test]
fn a_displaced_ground_is_diced_and_shows_its_bumps_against_the_sky() {
    let xs: Vec<f32> = (0..=8).map(|i| i as f32 / 4.0 - 1.0).collect();
    let (eye, ahead) = (Vec3::new(0.0, 0.5, -9.0), Quat::from_rotation_x(0.04));
    let Some((flat, flat_stats)) = displaced_render(&xs, 10.0, 0.0, eye, ahead) else { return };
    let (bumpy, stats) = displaced_render(&xs, 10.0, 0.8, eye, ahead).unwrap();
    keep_image("displaced.png", &bumpy);
    keep_image("displaced flat.png", &flat);
    assert_eq!(flat_stats.diced_patches, 0, "with no displacement, drawn as it is");
    assert!(stats.diced_patches > 0 && stats.dice_overflow == 0, "{stats:?}");
    assert!(differing_pixels(&flat, &bumpy) > 20_000, "the bumps change the ground");
    // Its far edge against the sky rises and falls with the bumps: the first ground row from the top, by column.
    let sky = rgb_at(&bumpy, (320, 5));
    let edge = |x: u32| (0..360u32).find(|&y| (0..3).map(|c| (rgb_at(&bumpy, (x, y))[c] - sky[c]).abs()).max().unwrap() > 25);
    let rows: Vec<u32> = (40..600).step_by(4).filter_map(edge).collect();
    let (top, bottom) = (rows.iter().min().unwrap(), rows.iter().max().unwrap());
    assert!(bottom - top >= 4, "a bumpy horizon: rows {top} to {bottom}");
}

#[test]
fn uneven_triangles_diced_side_by_side_leave_no_crack() {
    // Squares growing fast across the ground, so each triangle is split and cut differently from its neighbours.
    let xs: Vec<f32> = (0..=10).map(|i| (i as f32 / 10.0).powi(3) * 2.0 - 1.0).collect();
    let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2 * 0.999);
    for (height, displacement) in [(3.0, 0.6), (8.0, 1.2)] {
        let Some((pixels, stats)) = displaced_render(&xs, 4.0, displacement, Vec3::new(0.0, height, 0.0), down) else {
            return;
        };
        keep_image(&format!("displaced cracks {height}.png"), &pixels);
        assert!(stats.diced_patches > 0);
        // The bright floor under it shows through nowhere within the ground.
        let seen = (60..300u32).flat_map(|y| (180..460u32).map(move |x| (x, y)));
        let through: Vec<(u32, u32)> = seen.filter(|&at| rgb_at(&pixels, at)[1] > 200).collect();
        assert!(through.is_empty(), "the floor shows through at {} pixels, first {:?}", through.len(), through.first());
    }
}

#[test]
fn displaced_ground_drawn_as_depth_first_looks_the_same() {
    let xs: Vec<f32> = (0..=8).map(|i| i as f32 / 4.0 - 1.0).collect();
    let view = (Vec3::new(0.0, 0.5, -9.0), Quat::from_rotation_x(0.04));
    let Some((plain, _)) = displaced_render_with(&xs, 10.0, 0.8, view, false) else { return };
    let (deep, stats) = displaced_render_with(&xs, 10.0, 0.8, view, true).unwrap();
    keep_image("displaced depth first.png", &deep);
    assert!(stats.diced_patches > 0);
    // Ambient occlusion darkens the dips a little; the ground is all there, nowhere the sky or floor instead.
    let changed = differing_pixels_by(&plain, &deep, 60);
    assert!(changed < 640 * 360 / 50, "{changed} pixels far apart");
}

/// How many pixels differ in some channel by more than `by`.
fn differing_pixels_by(a: &[u8], b: &[u8], by: u8) -> usize {
    a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > by)).count()
}

/// The bent bar (two bones, a skin and a clip) from its glTF, uploaded, and
/// drawn bright before a dark wall: at rest, or with its tip's bone turned
/// a quarter about Z, and a cooked copy too.
fn bent_bar() -> Vec<u8> {
    bent_bar_weighed(false)
}

/// [`bent_bar`], with its tip's corners, where `weighed`, bound three
/// quarters to the tip's bone and a quarter to the root's, so it is skinned.
fn bent_bar_weighed(weighed: bool) -> Vec<u8> {
    let mut buffer = Vec::new();
    let mut put = |values: &[f32]| values.iter().for_each(|v| buffer.extend_from_slice(&v.to_le_bytes()));
    put(&[-0.1, 0.0, 0.0, 0.1, 0.0, 0.0, 0.1, 2.0, 0.0, -0.1, 2.0, 0.0]);
    let mut rest = Vec::new();
    for index in [0u16, 1, 2, 0, 2, 3] {
        rest.extend_from_slice(&index.to_le_bytes());
    }
    for joints in [[0u16, 0, 0, 0], [0, 0, 0, 0], [1, 0, 0, 0], [1, 0, 0, 0]] {
        joints.iter().for_each(|j| rest.extend_from_slice(&j.to_le_bytes()));
    }
    buffer.extend(rest);
    let mut put = |values: &[f32]| values.iter().for_each(|v| buffer.extend_from_slice(&v.to_le_bytes()));
    match weighed {
        true => put(&[1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.75, 0.25, 0.0, 0.0, 0.75, 0.25, 0.0, 0.0]),
        false => put(&[1.0, 0.0, 0.0, 0.0].repeat(4)),
    }
    put(&[1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
    put(&[1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 1.0]);
    put(&[0.0, 1.0]);
    let half = std::f32::consts::FRAC_PI_4;
    put(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, half.sin(), half.cos()]);
    let data = format!("data:application/octet-stream;base64,{}", base64::encode(&buffer));
    format!(
        r#"{{
          "asset": {{ "version": "2.0" }},
          "buffers": [{{ "uri": "{data}", "byteLength": {} }}],
          "bufferViews": [
            {{ "buffer": 0, "byteOffset": 0, "byteLength": 48 }},
            {{ "buffer": 0, "byteOffset": 48, "byteLength": 12 }},
            {{ "buffer": 0, "byteOffset": 60, "byteLength": 32 }},
            {{ "buffer": 0, "byteOffset": 92, "byteLength": 64 }},
            {{ "buffer": 0, "byteOffset": 156, "byteLength": 128 }},
            {{ "buffer": 0, "byteOffset": 284, "byteLength": 8 }},
            {{ "buffer": 0, "byteOffset": 292, "byteLength": 32 }}
          ],
          "accessors": [
            {{ "bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [-0.1, 0, 0], "max": [0.1, 2, 0] }},
            {{ "bufferView": 1, "componentType": 5123, "count": 6, "type": "SCALAR" }},
            {{ "bufferView": 2, "componentType": 5123, "count": 4, "type": "VEC4" }},
            {{ "bufferView": 3, "componentType": 5126, "count": 4, "type": "VEC4" }},
            {{ "bufferView": 4, "componentType": 5126, "count": 2, "type": "MAT4" }},
            {{ "bufferView": 5, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [1] }},
            {{ "bufferView": 6, "componentType": 5126, "count": 2, "type": "VEC4" }}
          ],
          "meshes": [{{ "primitives": [{{ "attributes": {{ "POSITION": 0, "JOINTS_0": 2, "WEIGHTS_0": 3 }}, "indices": 1 }}] }}],
          "skins": [{{ "joints": [0, 1], "inverseBindMatrices": 4 }}],
          "animations": [{{ "name": "Bend",
            "samplers": [{{ "input": 5, "output": 6 }}],
            "channels": [{{ "sampler": 0, "target": {{ "node": 1, "path": "rotation" }} }}] }}],
          "nodes": [
            {{ "name": "Root", "children": [1] }},
            {{ "name": "Tip", "translation": [0, 1, 0] }},
            {{ "name": "Bar", "mesh": 0, "skin": 0, "translation": [5, 0, 0] }}
          ],
          "scenes": [{{ "nodes": [0, 2] }}]
        }}"#,
        buffer.len()
    )
    .into_bytes()
}


fn bar_render(cooked: bool, bent: bool) -> Option<Vec<u8>> {
    bar_render_hiding(cooked, bent, false)
}

/// A glTF of the bent bar with a blend shape, "Lean", moving its top
/// corners a metre along the file's X, and a second clip, "Leaning", that
/// wears it from none to all over a second: a second buffer of its own.
fn with_lean(gltf: &[u8]) -> Vec<u8> {
    let mut file: serde_json::Value = serde_json::from_slice(gltf).unwrap();
    let mut bytes = Vec::new();
    let moves = [0.0f32, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    moves.iter().chain(&[0.0f32, 1.0]).for_each(|v| bytes.extend_from_slice(&v.to_le_bytes()));
    let data = format!("data:application/octet-stream;base64,{}", base64::encode(&bytes));
    let push = |file: &mut serde_json::Value, list: &str, item: serde_json::Value| {
        let list = file[list].as_array_mut().unwrap();
        list.push(item);
        list.len() - 1
    };
    let buffer = push(&mut file, "buffers", serde_json::json!({ "uri": data, "byteLength": bytes.len() }));
    let moved = push(&mut file, "bufferViews", serde_json::json!({ "buffer": buffer, "byteLength": 48 }));
    let worn = push(&mut file, "bufferViews", serde_json::json!({ "buffer": buffer, "byteOffset": 48, "byteLength": 8 }));
    let moved = serde_json::json!({ "bufferView": moved, "componentType": 5126, "count": 4, "type": "VEC3",
        "min": [0, 0, 0], "max": [1, 0, 0] });
    let moved = push(&mut file, "accessors", moved);
    let worn = push(&mut file, "accessors", serde_json::json!({ "bufferView": worn, "componentType": 5126, "count": 2,
        "type": "SCALAR" }));
    file["meshes"][0]["primitives"][0]["targets"] = serde_json::json!([{ "POSITION": moved }]);
    file["meshes"][0]["extras"] = serde_json::json!({ "targetNames": ["Lean"] });
    let times = file["animations"][0]["samplers"][0]["input"].clone();
    let leaning = serde_json::json!({ "name": "Leaning", "samplers": [{ "input": times, "output": worn }],
        "channels": [{ "sampler": 0, "target": { "node": 2, "path": "weights" } }] });
    push(&mut file, "animations", leaning);
    serde_json::to_vec(&file).unwrap()
}

/// The bar drawn at rest wearing `lean` of its blend shape, from its glTF or
/// cooked.
fn leaning_bar_render(cooked: bool, lean: f32) -> Option<Vec<u8>> {
    leaning_bar_render_in(cooked, lean, voxear_render::DEFAULT_POSED_VERTICES)
}

/// [`leaning_bar_render`] with a pool of `room` posed vertices: none has the
/// bar posed where it is drawn.
fn leaning_bar_render_in(cooked: bool, lean: f32, room: u32) -> Option<Vec<u8>> {
    use voxear_render::{ModelPart, ModelRenderer, Pose, Sky};
    let mut renderer = renderer()?;
    let gltf = with_lean(&bent_bar());
    let model = voxear_render::prepare_model("Bar.gltf", &mut |_| Ok(gltf.clone())).unwrap();
    let imported = match cooked {
        true => {
            let bytes = model.cook().unwrap().to_bytes();
            renderer.upload_cooked(&CookedModel::from_bytes("Bar.gltf", &bytes).unwrap()).unwrap()
        }
        false => renderer.upload_model(&model).unwrap(),
    };
    let mut world = World::new();
    world.insert_resource(voxear_render::PosedVertexRoom(room));
    let turned = Quat::from_rotation_y(std::f32::consts::PI);
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 1.0, 4.0), turned, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 1.0, ..Sky::default() });
    let bright = renderer.add_material(&MaterialDesc { emissive: [4.0, 4.0, 4.0], ..MaterialDesc::default() }).unwrap();
    let parts = imported
        .nodes
        .iter()
        .map(|node| ModelPart {
            mesh: node.mesh,
            material: bright,
            transform: voxear_core::math::Mat4::IDENTITY,
            node: 0,
            skin: node.skin.map(|s| s as u32),
        })
        .collect();
    let animation = imported.animation.clone().unwrap();
    let bones = animation.skeleton.model_matrices(&animation.skeleton.rest()).into();
    let drawn = ModelRenderer { animation: Some(animation), ..ModelRenderer::new(parts) };
    let bar = world.spawn((drawn, Pose { bones }, Transform::default()));
    let mut worn = voxear_render::BlendShapes::default();
    worn.set("Lean", lean);
    world.insert(bar, worn);
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let dark = renderer.add_material(&MaterialDesc { base_color: [0.02, 0.02, 0.02, 1.0], ..MaterialDesc::default() }).unwrap();
    world.spawn((MeshRenderer::new(cube, dark), Transform::new(Vec3::new(0.0, 1.0, -3.0), Quat::IDENTITY, Vec3::new(20.0, 20.0, 0.2))));
    world.insert_resource(steady_post());
    run(&mut renderer, &world, &mut 0.0, 4);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn a_blend_shape_worn_moves_the_vertices_it_moves_by_its_weight() {
    let Some(none) = leaning_bar_render(false, 0.0) else { return };
    let rest = bar_render(false, false).unwrap();
    let full = leaning_bar_render(false, 1.0).unwrap();
    let cooked = leaning_bar_render(true, 1.0).unwrap();
    keep_image("bar leaning.png", &full);
    assert_eq!(differing_pixels(&none, &rest), 0, "worn at none, as without the shape");
    let (eye, ahead) = (Vec3::new(0.0, 1.0, 4.0), Quat::from_rotation_y(std::f32::consts::PI));
    let lit = |pixels: &[u8], at: Vec3| rgb_at(pixels, on_screen(eye, ahead, at))[0] > 150;
    // Its top corners lean a metre to one side, its foot stays: the bar slants from its foot to there.
    assert!(lit(&full, Vec3::new(0.0, 0.05, 0.0)), "its foot stays");
    assert!(!lit(&full, Vec3::new(0.0, 1.9, 0.0)), "its top has moved");
    let top = [-1.0f32, 1.0].map(|x| lit(&full, Vec3::new(x, 1.9, 0.0)));
    assert!(top[0] ^ top[1], "its top a metre to one side: {top:?}");
    let half = leaning_bar_render(false, 0.5).unwrap();
    let halfway = [-0.5f32, 0.5].map(|x| lit(&half, Vec3::new(x, 1.9, 0.0)));
    assert_eq!(halfway, top, "half worn, half as far");
    assert_eq!(differing_pixels(&full, &cooked), 0, "cooked, the same");
    // With no room for posed vertices, posed by its bones where it is drawn, it wears its shape all the same.
    let at_none = leaning_bar_render_in(false, 0.0, 0).unwrap();
    assert_eq!(differing_pixels(&at_none, &none), 0, "posed where it is drawn, worn at none");
    for (lean, skinned) in [(0.5, &half), (1.0, &full)] {
        let drawn = leaning_bar_render_in(false, lean, 0).unwrap();
        let differing = differing_pixels(&drawn, skinned);
        assert!(differing < 40, "posed where it is drawn, {lean} of it: {differing} pixels are otherwise");
    }
}

/// The bar drawn, and with `hide_tip`, its tip's bone hidden from the camera.
fn bar_render_hiding(cooked: bool, bent: bool, hide_tip: bool) -> Option<Vec<u8>> {
    bar_render_with(cooked, bent, hide_tip, false)
}

/// The bar drawn as [`bar_render_hiding`] draws it, and with `fill_skins`, a
/// mesh of more skinned vertices than the pool first holds uploaded after
/// it, so the pool grows under the bar's skin.
fn bar_render_with(cooked: bool, bent: bool, hide_tip: bool, fill_skins: bool) -> Option<Vec<u8>> {
    use std::sync::Arc;
    use voxear_render::{ModelPart, ModelRenderer, Pose, Sky};
    let mut renderer = renderer()?;
    let gltf = bent_bar();
    let model = voxear_render::prepare_model("Bar.gltf", &mut |_| Ok(gltf.clone())).unwrap();
    let imported = match cooked {
        true => {
            let bytes = model.cook().unwrap().to_bytes();
            renderer.upload_cooked(&CookedModel::from_bytes("Bar.gltf", &bytes).unwrap()).unwrap()
        }
        false => renderer.upload_model(&model).unwrap(),
    };
    if fill_skins {
        let (first, _) = renderer.skin_space();
        let count = first as usize + 100_000;
        let bound = voxear_render::SkinVertex { joints: [0, 1, 0, 0], weights: [32768, 32767, 0, 0] };
        let filler = voxear_render::MeshData {
            vertices: vec![voxear_render::Vertex::default(); count],
            indices: vec![0, 1, 2],
            skin: vec![bound; count],
            ..Default::default()
        };
        renderer.add_mesh(&filler).unwrap();
        let (grown, used) = renderer.skin_space();
        assert!(grown >= first * 2 && used > first, "the pool grew from {first} to {grown}, {used} used");
    }
    let mut world = World::new();
    // From the side the bar faces.
    let turned = Quat::from_rotation_y(std::f32::consts::PI);
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 1.0, 4.0), turned, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 1.0, ..Sky::default() });
    let bright = renderer.add_material(&MaterialDesc { emissive: [4.0, 4.0, 4.0], ..MaterialDesc::default() }).unwrap();
    let parts = imported
        .nodes
        .iter()
        .map(|node| ModelPart {
            mesh: node.mesh,
            material: bright,
            transform: voxear_core::math::Mat4::IDENTITY,
            node: 0,
            skin: node.skin.map(|s| s as u32),
        })
        .collect();
    let animation = imported.animation.clone().unwrap();
    let mut pose = animation.skeleton.rest();
    if bent {
        pose[1].rotation = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    }
    let bones: Arc<[voxear_core::math::Mat4]> = animation.skeleton.model_matrices(&pose).into();
    let drawn = ModelRenderer { animation: Some(animation), ..ModelRenderer::new(parts) };
    let bar = world.spawn((drawn, Pose { bones }, Transform::default()));
    if hide_tip {
        world.insert(bar, voxear_render::HiddenBones { bones: vec![false, true] });
    }
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let dark = renderer.add_material(&MaterialDesc { base_color: [0.02, 0.02, 0.02, 1.0], ..MaterialDesc::default() }).unwrap();
    world.spawn((MeshRenderer::new(cube, dark), Transform::new(Vec3::new(0.0, 1.0, -3.0), Quat::IDENTITY, Vec3::new(20.0, 20.0, 0.2))));
    world.insert_resource(steady_post());
    run(&mut renderer, &world, &mut 0.0, 4);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn a_skinned_bar_bends_where_its_bone_turns() {
    let Some(rest) = bar_render(false, false) else { return };
    let bent = bar_render(false, true).unwrap();
    let cooked = bar_render(true, true).unwrap();
    keep_image("bar rest.png", &rest);
    keep_image("bar bent.png", &bent);
    let (eye, ahead) = (Vec3::new(0.0, 1.0, 4.0), Quat::from_rotation_y(std::f32::consts::PI));
    let lit = |pixels: &[u8], at: Vec3| rgb_at(pixels, on_screen(eye, ahead, at))[0] > 150;
    // At rest the bar stands straight up. Bent, its top corners, bound to the tip's bone, swing a quarter turn
    // about the joint a metre up, to a metre out to one side; its four corners make it lean from its foot to
    // there.
    assert!(lit(&rest, Vec3::new(0.0, 1.7, 0.0)) && lit(&rest, Vec3::new(0.0, 0.5, 0.0)));
    assert!(lit(&bent, Vec3::new(0.0, 0.05, 0.0)), "its foot stays");
    assert!(!lit(&bent, Vec3::new(0.0, 1.7, 0.0)), "its top no longer stands up");
    let leaning = [-0.5f32, 0.5].map(|x| lit(&bent, Vec3::new(x, 0.5, 0.0)));
    assert!(leaning[0] ^ leaning[1], "it leans to one side: {leaning:?}");
    assert_eq!(differing_pixels(&bent, &cooked), 0, "cooked, the same");
}

#[test]
fn the_skinned_vertices_pool_grows_and_keeps_the_skins_it_had() {
    let Some(bent) = bar_render(false, true) else { return };
    // The bar's skin was in the pool before it grew, and is drawn bent just the same from the larger one.
    let grown = bar_render_with(false, true, false, true).unwrap();
    assert_eq!(differing_pixels(&bent, &grown), 0, "the same after the pool grew");
}

#[test]
fn skin_bound_to_a_hidden_bone_is_left_out_where_the_camera_sees() {
    // The bar's top corners are bound to its tip's bone, its foot's to the root, so how much it is bound to the tip
    // rises along it: hidden, the tip leaves out all of the bar from where it is a quarter bound to the tip, half a
    // metre up, and moves nothing.
    let Some(hidden) = bar_render_hiding(false, false, true) else { return };
    keep_image("bar hidden.png", &hidden);
    let (eye, ahead) = (Vec3::new(0.0, 1.0, 4.0), Quat::from_rotation_y(std::f32::consts::PI));
    let lit = |at: Vec3| rgb_at(&hidden, on_screen(eye, ahead, at))[0] > 150;
    assert!(lit(Vec3::new(0.0, 0.15, 0.0)) && lit(Vec3::new(0.0, 0.38, 0.0)), "the foot stays");
    assert!(!lit(Vec3::new(0.0, 0.65, 0.0)) && !lit(Vec3::new(0.0, 1.5, 0.0)), "the rest is left out");
}

/// A UI Panel in the world shows its UI's colours exactly as designed, being
/// drawn after post-processing; a box in front of it hides it; a fine
/// pattern on it, far smaller on screen than in its texture, comes out as
/// its average rather than as pixels picked from it; and the renderer says
/// how large it showed.
#[test]
fn a_ui_panel_shows_its_colours_in_the_world_hidden_behind_what_is_in_front() {
    use voxear_core::math::{Mat4, Vec4};
    use voxear_render::{UiPanel, UiPanelFrame};
    use voxear_ui::{Color, Style, Ui};

    let Some(mut renderer) = renderer() else { return };
    let (width, height) = (640u32, 360u32);
    let mut world = World::new();
    let lens = Camera::default();
    world.spawn((lens, Transform::IDENTITY));
    // A 2 by 1 metre panel four metres ahead: red on its left half, one-pixel black and white stripes on its right.
    let panel = world.spawn((
        Transform::from_position(Vec3::new(0.0, 0.0, 4.0)),
        UiPanel { size: [2.0, 1.0], ..UiPanel::default() },
    ));
    let mut ui = Ui::new();
    let root = ui.root();
    ui.panel(root, Style::default().at(0.0, 0.0).width(500.0).height(500.0).background(Color::hex(0xff0000)));
    ui.panel(root, Style::default().at(500.0, 0.0).width(500.0).height(500.0).background(Color::hex(0x000000)));
    for stripe in (500..1000).step_by(2) {
        let white = Style::default().at(stripe as f32, 0.0).width(1.0).height(500.0).background(Color::hex(0xffffff));
        ui.panel(root, white);
    }
    let frame = ui.frame(1000, 500, 1.0);
    let shown = UiPanelFrame { entity: panel, frame: &frame, size: [1000, 500], drawn: [1000.0, 500.0] };
    renderer.set_ui_panels(&[shown]).unwrap();
    // A small box two metres ahead, in front of the panel's red half's top.
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let grey = renderer.add_material(&MaterialDesc::default()).unwrap();
    world.spawn((
        MeshRenderer::new(cube, grey),
        Transform::new(Vec3::new(-0.25, 0.125, 2.0), Quat::IDENTITY, Vec3::splat(0.15)),
    ));
    run(&mut renderer, &world, &mut 0.0, 1);

    // Where a point in the world shows, as the renderer draws it.
    let aspect = width as f32 / height as f32;
    let projection = voxear_core::math::camera::lh::proj::vulkan::perspective_infinite_reverse(
        lens.fov_y_degrees.to_radians(),
        aspect,
        lens.near,
    );
    let pixel = |point: Vec3| {
        let clip: Vec4 = projection * Mat4::IDENTITY * point.extend(1.0);
        let (x, y) = (clip.x / clip.w, clip.y / clip.w);
        (((x + 1.0) * 0.5 * width as f32) as u32, ((y + 1.0) * 0.5 * height as f32) as u32)
    };
    let (_, _, pixels) = renderer.read_pixels().unwrap();
    let at = |point: Vec3| {
        let (x, y) = pixel(point);
        let i = ((y * width + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    assert_eq!(at(Vec3::new(-0.5, -0.25, 4.0)), [255, 0, 0], "its red, exactly, untouched by exposure and tone");
    assert_ne!(at(Vec3::new(-0.5, 0.25, 4.0)), [255, 0, 0], "hidden behind the box");
    let striped = at(Vec3::new(0.5, 0.0, 4.0));
    // Half white and half black, averaged in linear light, is about 188 in sRGB.
    assert!(striped.iter().all(|&c| (170..=205).contains(&c)), "averaged by its mips: {striped:?}");
    let shown = renderer.ui_panel_sizes().get(&panel).copied().expect("it showed");
    let (left, _) = pixel(Vec3::new(-1.0, 0.0, 4.0));
    let (right, _) = pixel(Vec3::new(1.0, 0.0, 4.0));
    assert!((shown[0] - (right - left) as f32).abs() < 3.0, "as wide as it showed: {shown:?}, {}", right - left);

    renderer.set_ui_panels(&[]).unwrap();
    run(&mut renderer, &world, &mut 0.0, 1);
    let (_, _, pixels) = renderer.read_pixels().unwrap();
    let (x, y) = pixel(Vec3::new(-0.5, -0.25, 4.0));
    let i = ((y * width + x) * 4) as usize;
    assert_ne!(pixels[i..i + 3], [255, 0, 0], "a panel not handed over is gone");
}

/// A two-sided UI Panel seen from behind reads the right way round there:
/// its page's left half is on the viewer's left. One-sided, it shows nothing.
#[test]
fn a_two_sided_ui_panel_reads_the_right_way_round_from_behind() {
    use voxear_render::{UiPanel, UiPanelFrame};
    use voxear_ui::{Color, Style, Ui};

    let Some(mut renderer) = renderer() else { return };
    let (width, height) = (640u32, 360u32);
    let mut world = World::new();
    // Four metres behind the panel, looking back at it along -Z.
    let turned = Quat::from_rotation_y(std::f32::consts::PI);
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 0.0, 8.0), turned, Vec3::ONE)));
    let panel = world.spawn((
        Transform::from_position(Vec3::new(0.0, 0.0, 4.0)),
        UiPanel { size: [2.0, 1.0], ..UiPanel::default() },
    ));
    let mut ui = Ui::new();
    let root = ui.root();
    ui.panel(root, Style::default().at(0.0, 0.0).width(500.0).height(500.0).background(Color::hex(0xff0000)));
    ui.panel(root, Style::default().at(500.0, 0.0).width(500.0).height(500.0).background(Color::hex(0x0000ff)));
    let frame = ui.frame(1000, 500, 1.0);
    let shown = UiPanelFrame { entity: panel, frame: &frame, size: [1000, 500], drawn: [1000.0, 500.0] };
    renderer.set_ui_panels(&[shown]).unwrap();
    run(&mut renderer, &world, &mut 0.0, 1);
    let (_, _, pixels) = renderer.read_pixels().unwrap();
    let at = |x: u32| {
        let i = (((height / 2) * width + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    // The panel spans the middle of the view; a quarter of its width either side of the middle is well inside it.
    let quarter = 30;
    assert_eq!(at(width / 2 - quarter), [255, 0, 0], "the page's left, red, on the viewer's left");
    assert_eq!(at(width / 2 + quarter), [0, 0, 255], "and its right, blue, on the right");

    world.get_mut::<UiPanel>(panel).unwrap().two_sided = false;
    run(&mut renderer, &world, &mut 0.0, 1);
    let (_, _, pixels) = renderer.read_pixels().unwrap();
    let i = (((height / 2) * width + width / 2 - quarter) * 4) as usize;
    assert_ne!(pixels[i..i + 3], [255, 0, 0], "one-sided, nothing from behind");
}

/// Several UI Panels at different distances each show their own page where
/// they stand, the nearest as well as the farthest.
#[test]
fn several_ui_panels_each_show_their_own_page() {
    use voxear_render::{UiPanel, UiPanelFrame};
    use voxear_ui::{Color, Style, Ui};

    let Some(mut renderer) = renderer() else { return };
    let (width, height) = (640u32, 360u32);
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::IDENTITY));
    // Red to the left and near, green low in the middle, blue to the right and far.
    let pages = [
        (Vec3::new(-1.2, 0.0, 4.0), 0xff0000),
        (Vec3::new(0.0, -0.8, 5.5), 0x00ff00),
        (Vec3::new(1.2, 0.0, 7.0), 0x0000ff),
    ];
    let mut uis: Vec<(voxear_ecs::Entity, voxear_ui::UiFrame)> = Vec::new();
    for (at, color) in pages {
        let panel = world.spawn((Transform::from_position(at), UiPanel { size: [1.0, 0.6], ..UiPanel::default() }));
        let mut ui = Ui::new();
        let root = ui.root();
        ui.panel(root, Style::default().at(0.0, 0.0).width(500.0).height(300.0).background(Color::hex(color)));
        uis.push((panel, ui.frame(500, 300, 1.0)));
    }
    let frames: Vec<UiPanelFrame> = uis
        .iter()
        .map(|(entity, frame)| UiPanelFrame { entity: *entity, frame, size: [500, 300], drawn: [500.0, 300.0] })
        .collect();
    renderer.set_ui_panels(&frames).unwrap();
    run(&mut renderer, &world, &mut 0.0, 1);
    let (_, _, pixels) = renderer.read_pixels().unwrap();
    // Where each panel's middle shows, through a camera 60 degrees high.
    let half = (30f32).to_radians().tan();
    for (at, color) in pages {
        let x = (width as f32 / 2.0 * (1.0 + at.x / at.z / (half * width as f32 / height as f32))) as u32;
        let y = (height as f32 / 2.0 * (1.0 - at.y / at.z / half)) as u32;
        let i = ((y * width + x) * 4) as usize;
        let want = [(color >> 16) as u8, (color >> 8) as u8, color as u8];
        assert_eq!(pixels[i..i + 3], want, "the panel {at} away shows its own page at ({x}, {y})");
    }
}

/// A UI Panel seen nearly edge on keeps what runs across its short side
/// sharp: fine stripes up it, as fine as text, still stand apart, not
/// blurred grey by the way the panel is squeezed the other way.
#[test]
fn a_ui_panel_seen_from_the_side_stays_sharp() {
    use voxear_render::{UiPanel, UiPanelFrame};
    use voxear_ui::{Color, Style, Ui};

    let Some(mut renderer) = renderer() else { return };
    let (width, height) = (640u32, 360u32);
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::IDENTITY));
    // Two metres ahead, turned nearly edge on.
    let turned = Quat::from_rotation_y(80f32.to_radians());
    let panel = world.spawn((
        Transform::new(Vec3::new(0.0, 0.0, 2.0), turned, Vec3::ONE),
        UiPanel { size: [1.6, 0.9], ..UiPanel::default() },
    ));
    let mut ui = Ui::new();
    let root = ui.root();
    ui.panel(root, Style::default().at(0.0, 0.0).width(800.0).height(450.0).background(Color::hex(0x000000)));
    for band in (0..450).step_by(16) {
        let white = Style::default().at(0.0, band as f32).width(800.0).height(8.0).background(Color::hex(0xffffff));
        ui.panel(root, white);
    }
    let frame = ui.frame(800, 450, 1.0);
    let shown = UiPanelFrame { entity: panel, frame: &frame, size: [800, 450], drawn: [800.0, 450.0] };
    renderer.set_ui_panels(&[shown]).unwrap();
    run(&mut renderer, &world, &mut 0.0, 3);
    let (_, _, pixels) = renderer.read_pixels().unwrap();
    let red = |x: u32, y: u32| pixels[((y * width + x) * 4) as usize];
    // The panel's middle is straight ahead, in the middle of the view; down that column the stripes still swing
    // from dark to light.
    let x = width / 2;
    let column: Vec<u8> = (height / 2 - 30..height / 2 + 30).map(|y| red(x, y)).collect();
    let (low, high) = (column.iter().min().unwrap(), column.iter().max().unwrap());
    assert!(high - low > 150, "the stripes blurred together at column {x}: {low} to {high}");
}

/// A UI Panel's texture is a whole number of pixels, which may reach past
/// the UI drawn in it: the panel shows its UI at its own shape, and the
/// texture as far past it, rather than its UI stretched to fill the panel.
#[test]
fn a_ui_panel_shows_its_ui_unstretched_when_its_texture_reaches_past_it() {
    use voxear_render::{UiPanel, UiPanelFrame};
    use voxear_ui::{Color, Style, Ui};

    let Some(mut renderer) = renderer() else { return };
    let (width, height) = (640u32, 360u32);
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::IDENTITY));
    // Four metres ahead, its middle in the middle of the view, laid out 1000 by 250.
    let ahead = Transform::from_position(Vec3::new(0.0, 0.0, 4.0));
    let panel = world.spawn((ahead, UiPanel { size: [2.0, 0.5], ..UiPanel::default() }));
    let mut ui = Ui::new();
    let root = ui.root();
    ui.set_layout_size(Some([1000.0, 250.0]));
    ui.panel(root, Style::default().at(0.0, 0.0).width(1000.0).height(250.0).background(Color::hex(0xff0000)));
    // Far past it, to be plain: a texture twice as tall as the UI in it.
    let frame = ui.frame(1000, 500, 1.0);
    let shown = UiPanelFrame { entity: panel, frame: &frame, size: [1000, 500], drawn: [1000.0, 250.0] };
    renderer.set_ui_panels(&[shown]).unwrap();
    run(&mut renderer, &world, &mut 0.0, 1);
    let (_, _, pixels) = renderer.read_pixels().unwrap();
    let red = |y: u32| {
        let i = ((y * width + width / 2) * 4) as usize;
        pixels[i] > 200 && pixels[i + 1] < 60 && pixels[i + 2] < 60
    };
    let rows: Vec<u32> = (0..height).filter(|&y| red(y)).collect();
    let (top, bottom) = (rows[0], rows[rows.len() - 1]);
    assert!(bottom - top > 10, "the panel shows: rows {top} to {bottom}");
    // Stretched, the red would fill only the panel's top half, ending at the middle of the view.
    let (above, below) = (height / 2 - top, bottom + 1 - height / 2);
    assert!(above.abs_diff(below) <= 2, "red from row {top} to {bottom}, not about the middle at {}", height / 2);
}

/// How many pixels each edge along `row` of an image `width` wide takes to
/// go from dark to light or back, in its red, between `columns`: the runs of
/// pixels between a fifth and four fifths of the way.
fn edge_widths(pixels: &[u8], width: u32, row: u32, columns: std::ops::Range<u32>) -> Vec<u32> {
    let red = |x: u32| pixels[((row * width + x) * 4) as usize];
    let (mut widths, mut run) = (Vec::new(), 0);
    for x in columns {
        match red(x) {
            51..=204 => run += 1,
            _ if run > 0 => {
                widths.push(run);
                run = 0;
            }
            _ => {}
        }
    }
    widths
}

/// A UI Panel's text drawn from distance fields is sharp however much
/// larger the panel shows than its texture was drawn: its edges a pixel or
/// so wide on screen, where the same text drawn into the texture blurs over
/// several.
#[test]
fn a_ui_panels_text_stays_sharp_shown_larger_than_its_texture() {
    use voxear_render::{UiPanel, UiPanelFrame};
    use voxear_ui::{Color, Style, TextStyle, Ui};

    let Some(mut renderer) = renderer() else { return };
    let (width, height) = (640u32, 360u32);
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::IDENTITY));
    // Two metres wide, just over a metre ahead: about 520 pixels wide, four times the texture's 125.
    let ahead = Transform::from_position(Vec3::new(0.0, 0.0, 1.2));
    let panel = world.spawn((ahead, UiPanel { size: [2.0, 1.0], ..UiPanel::default() }));
    let text = |scalable: bool| {
        let mut ui = Ui::new();
        ui.set_scalable(scalable);
        ui.set_layout_size(Some([1000.0, 500.0]));
        let root = ui.root();
        ui.panel(root, Style::default().at(0.0, 0.0).width(1000.0).height(500.0).background(Color::hex(0x000000)));
        let words = ui.panel(root, Style::default().at(100.0, 120.0));
        ui.label(words, "HIH", TextStyle { size: 220.0, color: Color::hex(0xffffff), ..TextStyle::default() });
        ui.frame(125, 63, 0.125)
    };
    // Along the row through the panel, which is about 270 pixels high round the middle, crossing the most
    // edges: through the letters' stems, not the H's bars.
    let mut drawn = |frame: &voxear_ui::UiFrame| {
        let shown = UiPanelFrame { entity: panel, frame, size: [125, 63], drawn: [125.0, 62.5] };
        renderer.set_ui_panels(&[shown]).unwrap();
        run(&mut renderer, &world, &mut 0.0, 1);
        let (_, _, pixels) = renderer.read_pixels().unwrap();
        let across = width / 2 - 240..width / 2 + 240;
        let rows = (height / 2 - 100..height / 2 + 100).map(|row| edge_widths(&pixels, width, row, across.clone()));
        rows.max_by_key(|widths| widths.len()).unwrap_or_default()
    };
    let sharp = drawn(&text(true));
    assert!(sharp.len() >= 6, "the H, I and H's stems: {sharp:?}");
    assert!(sharp.iter().all(|&w| w <= 2), "edges a pixel or two wide: {sharp:?}");
    let blurred = drawn(&text(false));
    assert!(blurred.iter().any(|&w| w >= 3), "drawn into the texture, they blur: {blurred:?}");
}

/// A UI Panel's text that something drawn after it covers stays under it,
/// as an open menu over a label: drawn into the panel's texture, not over
/// it with the rest of its text.
#[test]
fn a_ui_panels_text_stays_under_what_is_drawn_over_it() {
    use voxear_render::{UiPanel, UiPanelFrame};
    use voxear_ui::{Color, Style, TextStyle, Ui};

    let Some(mut renderer) = renderer() else { return };
    let (width, height) = (640u32, 360u32);
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::IDENTITY));
    let ahead = Transform::from_position(Vec3::new(0.0, 0.0, 1.2));
    let panel = world.spawn((ahead, UiPanel { size: [2.0, 1.0], ..UiPanel::default() }));
    let mut ui = Ui::new();
    ui.set_scalable(true);
    ui.set_layout_size(Some([1000.0, 500.0]));
    let root = ui.root();
    ui.panel(root, Style::default().at(0.0, 0.0).width(1000.0).height(500.0).background(Color::hex(0x000000)));
    // White words across the middle, their right half under a red box drawn after them.
    let words = ui.panel(root, Style::default().at(100.0, 150.0));
    ui.label(words, "HHHHHH", TextStyle { size: 200.0, color: Color::hex(0xffffff), ..TextStyle::default() });
    ui.panel(root, Style::default().at(500.0, 0.0).width(500.0).height(500.0).background(Color::hex(0xff0000)));
    let frame = ui.frame(1000, 500, 1.0);
    let shown = UiPanelFrame { entity: panel, frame: &frame, size: [1000, 500], drawn: [1000.0, 500.0] };
    renderer.set_ui_panels(&[shown]).unwrap();
    run(&mut renderer, &world, &mut 0.0, 1);
    let (_, _, pixels) = renderer.read_pixels().unwrap();
    let at = |x: u32| {
        let i = (((height / 2) * width + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    // The panel is about 520 pixels wide round the middle; its left half from 60 pixels in, its right after.
    let left: Vec<[u8; 3]> = (width / 2 - 200..width / 2 - 20).map(at).collect();
    assert!(left.iter().any(|p| p[1] > 200), "the uncovered words show, white: {left:?}");
    let right: Vec<[u8; 3]> = (width / 2 + 20..width / 2 + 200).map(at).collect();
    assert!(right.iter().all(|p| p[0] > 200 && p[1] < 40), "under the red box, only red: {right:?}");
}

/// A UI whose element's background is striped by a built-in effect, `stripes`
/// white on black, `left` pixels from the left of its area.
fn striped_ui(left: f32) -> voxear_ui::Ui {
    use voxear_ui::{Style, StyleSheet, Ui};
    let mut ui = Ui::new();
    let root = ui.root();
    let sheet = format!(
        ".striped {{ position: absolute; left: {left}px; top: 40px; width: 200px; height: 200px; background-color: #000000; \
         shader: stripes; --stripe: #ffffff; --spacing: 20; --speed: 0; --angle: 0; }}"
    );
    ui.add_sheet(root, StyleSheet::parse("Striped.vss", &sheet));
    let panel = ui.panel(root, Style::default());
    ui.add_class(panel, "striped");
    ui
}

/// How many times a row of pixels from `from` to `to` goes from dark to light
/// or back.
fn swings(pixels: &[u8], width: u32, y: u32, (from, to): (u32, u32)) -> usize {
    let light = |x: u32| pixels[((y * width + x) * 4) as usize] > 128;
    (from..to - 1).filter(|&x| light(x) != light(x + 1)).count()
}

/// A built-in effect draws an element's background the same in the window's
/// UI, as the editor's, and in the game's: stripes, 20 pixels apart.
#[test]
fn ui_backgrounds_draw_with_built_in_effects_in_the_window_and_the_game() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::IDENTITY));
    let (mut window, mut game) = (striped_ui(20.0), striped_ui(0.0));
    renderer.set_ui(&window.frame(640, 360, 1.0)).unwrap();
    renderer.set_game_ui(&game.frame(300, 300, 1.0), [360, 0]).unwrap();
    run(&mut renderer, &world, &mut 0.0, 1);
    let (width, _, pixels) = renderer.read_pixels().unwrap();
    // Ten stripes and ten gaps across 200 pixels: about twenty swings.
    let window_swings = swings(&pixels, width, 140, (24, 216));
    let game_swings = swings(&pixels, width, 140, (364, 556));
    assert!((17..=21).contains(&window_swings), "the window's UI striped: {window_swings}");
    assert!((17..=21).contains(&game_swings), "the game's UI striped alike: {game_swings}");
}

/// A project's look shader, compiled into the post-processing's shader: the
/// finished picture as the level left it until it compiles and while no
/// pack names it, and its negative, tinted by its property, once one does.
#[test]
fn a_look_packs_shader_has_the_last_word_on_the_picture() {
    use voxear_render::{CustomCode, CustomShaderState, LOOK_VALUES, LookShader, Sky, WaterLook, WornLook};
    const LOOK_SHADERS: &str = r#"
namespace look_shader_7
{
struct Negative { float3 tint; };
float3 look(Negative negative, LookInput input) { return (1.0 - input.color) * negative.tint; }
}
look_shader_7::Negative look_shader_7_properties()
{
    float4 values[LOOK_VALUES] = push.frame->post.lookValues;
    look_shader_7::Negative properties;
    properties.tint = values[0].xyz;
    return properties;
}
float3 customLook(uint shader, LookInput input)
{
    switch (shader)
    {
    case 7:
        return look_shader_7::look(look_shader_7_properties(), input);
    default:
        return input.color;
    }
}
"#;
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.0, -5.0))));
    let sky = Sky::default();
    world.insert_resource(sky);
    world.insert_resource(steady_post());
    run(&mut renderer, &world, &mut 0.0, 3);
    let own = renderer.read_pixels().unwrap().2;
    let at = |pixels: &[u8]| rgb_at(pixels, (320, 60));
    let sky_blue = at(&own);
    assert!(sky_blue[2] > sky_blue[0] + 10, "a blue sky to begin with: {sky_blue:?}");
    // A pack names shader 7 before it is compiled: the picture is as it was.
    let mut values = [[0.0; 4]; LOOK_VALUES];
    values[0] = [1.0, 1.0, 0.0, 1.0];
    let worn = WornLook {
        sky,
        sun: None,
        post: steady_post(),
        voxels: None,
        water: WaterLook::default(),
        shader: Some(LookShader { number: 7, values }),
    };
    world.insert_resource(worn);
    run(&mut renderer, &world, &mut 0.0, 3);
    assert_eq!(at(&renderer.read_pixels().unwrap().2), sky_blue, "no shader 7 yet");
    renderer.set_custom_shaders(CustomCode {
        materials: CUSTOM_SHADERS.to_string(),
        ui: String::new(),
        look: LOOK_SHADERS.to_string(),
        particles: String::new(),
    });
    for _ in 0..600 {
        run(&mut renderer, &world, &mut 0.0, 1);
        match renderer.custom_shaders() {
            CustomShaderState::Ready => break,
            CustomShaderState::Failed(error) => panic!("the look shader did not compile: {error}"),
            _ => std::thread::sleep(std::time::Duration::from_millis(50)),
        }
    }
    assert_eq!(*renderer.custom_shaders(), CustomShaderState::Ready);
    run(&mut renderer, &world, &mut 0.0, 3);
    let negative = renderer.read_pixels().unwrap().2;
    keep_image("look shader negative.png", &negative);
    let seen = at(&negative);
    // The sky's negative, with no blue left by the tint: most red where it was least red.
    assert!(seen[2] <= 2, "its property takes the blue out: {seen:?}");
    assert!(seen[0] > seen[1] && seen[1] > 100, "the negative of a sky bluer than it is red: {seen:?} of {sky_blue:?}");
    // Taken off, the picture is the level's own again, within a level or two: how many frames were drawn while the
    // shaders compiled moves the sky by about that.
    world.remove_resource::<WornLook>();
    run(&mut renderer, &world, &mut 0.0, 3);
    let back = at(&renderer.read_pixels().unwrap().2);
    assert!(back.iter().zip(sky_blue).all(|(a, b)| a.abs_diff(b) <= 2), "{back:?} against {sky_blue:?}");
}

/// A project's UI shader, compiled into the UI's shader as material shaders
/// are into the scene's: a background it colours green, drawn as its own red
/// background until it compiles.
#[test]
fn a_projects_ui_shader_compiles_into_the_ui() {
    use voxear_render::{CustomCode, CustomShaderState};
    use voxear_ui::{Style, StyleSheet, Ui, UiShader, UiShaderProperty, UiShaderValue, UiShaders};
    const UI_SHADERS: &str = r#"
namespace ui_shader_9
{
struct Tint { float4 color; };
float4 ui(Tint tint, UiInput input) { return tint.color; }
}
ui_shader_9::Tint ui_shader_9_properties(uint first)
{
    float4* values = buffers()->uiValues + first;
    ui_shader_9::Tint properties;
    properties.color = values[0];
    return properties;
}
float4 customUi(uint shader, uint first, UiInput input)
{
    switch (shader)
    {
    case 9:
        return ui_shader_9::ui(ui_shader_9_properties(first), input);
    default:
        return input.background;
    }
}
"#;
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::IDENTITY));
    let mut ui = Ui::new();
    let root = ui.root();
    let sheet = ".tinted { position: absolute; left: 100px; top: 100px; width: 80px; height: 80px; \
                 background-color: #ff0000; shader: url(\"Shaders/Tint.shader\"); --color: #00ff00; }";
    ui.add_sheet(root, StyleSheet::parse("Tinted.vss", sheet));
    let panel = ui.panel(root, Style::default());
    ui.add_class(panel, "tinted");
    let color = UiShaderProperty { name: "color".into(), value: UiShaderValue::Color, default: [0.0; 4] };
    let mut shaders = UiShaders::default();
    shaders.insert("Shaders/Tint.shader", UiShader { number: 9, properties: vec![color] });
    ui.set_shaders(std::rc::Rc::new(shaders));
    renderer.set_ui(&ui.frame(640, 360, 1.0)).unwrap();
    let at = |pixels: &[u8]| {
        let i = ((140 * 640 + 140) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    run(&mut renderer, &world, &mut 0.0, 1);
    assert_eq!(at(&renderer.read_pixels().unwrap().2), [255, 0, 0], "its own background until the shader compiles");

    renderer.set_custom_shaders(CustomCode { materials: CUSTOM_SHADERS.to_string(), ui: UI_SHADERS.to_string(), ..Default::default() });
    for _ in 0..600 {
        run(&mut renderer, &world, &mut 0.0, 1);
        match renderer.custom_shaders() {
            CustomShaderState::Compiling => std::thread::sleep(std::time::Duration::from_millis(50)),
            CustomShaderState::Failed(error) => panic!("{error}"),
            _ => break,
        }
    }
    assert_eq!(*renderer.custom_shaders(), CustomShaderState::Ready);
    run(&mut renderer, &world, &mut 0.0, 1);
    assert_eq!(at(&renderer.read_pixels().unwrap().2), [0, 255, 0], "the shader's green");
}

/// A box model of a body with a head on it, each a block across, their
/// fronts four pixels of the sheet: red and green over blue and white.
fn four_pixel_figure() -> voxear_render::BoxModel {
    use voxear_render::{BoxModel, BoxSkin, Face, Sheet};
    let mut sheet = Sheet::filled(2, 2, [255; 4]);
    sheet.set(0, 0, [255, 0, 0, 255]);
    sheet.set(1, 0, [0, 255, 0, 255]);
    sheet.set(0, 1, [0, 0, 255, 255]);
    let mut model = BoxModel { pixels_per_block: 2.0, sheet, ..BoxModel::default() };
    let mut faces = [None; 6];
    faces[Face::Front.index()] = Some([0.0, 0.0, 2.0, 2.0]);
    let body = model.add_bone("Body", None, Vec3::ZERO);
    model.add_box(body, Vec3::new(-1.0, 0.0, -1.0), [2, 2, 2], [0, 0]).skin = BoxSkin::Faces(faces);
    let head = model.add_bone("Head", Some(body), Vec3::new(0.0, 2.0, 0.0));
    model.add_box(head, Vec3::new(-1.0, 0.0, -1.0), [2, 2, 2], [0, 0]).skin = BoxSkin::Faces(faces);
    model
}

/// The figure seen from in front, read from its file's text or cooked
/// first, at rest or with its head turned a quarter over onto its side.
fn figure_render(cooked: bool, turned_head: bool) -> Option<Vec<u8>> {
    figure_render_with(cooked, turned_head, false)
}

/// The figure, its head switched off or not.
fn figure_render_with(cooked: bool, turned_head: bool, head_off: bool) -> Option<Vec<u8>> {
    use std::sync::Arc;
    use voxear_render::{BonesOff, ModelPart, ModelRenderer, Pose, Sky};
    let mut renderer = renderer()?;
    let text = four_pixel_figure().to_text();
    let model = voxear_render::prepare_model("Figure.boxmodel", &mut |file| match file {
        "Figure.boxmodel" => Ok(text.clone().into_bytes()),
        other => anyhow::bail!("no {other}"),
    })
    .unwrap();
    let imported = match cooked {
        true => {
            let bytes = model.cook().unwrap().to_bytes();
            renderer.upload_cooked(&CookedModel::from_bytes("Figure.boxmodel", &bytes).unwrap()).unwrap()
        }
        false => renderer.upload_model(&model).unwrap(),
    };
    let mut world = World::new();
    let toward = Quat::from_rotation_y(std::f32::consts::PI);
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 1.0, 4.0), toward, Vec3::ONE)));
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, toward, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 1.0, ..Sky::default() });
    let parts = imported
        .nodes
        .iter()
        .map(|node| ModelPart {
            mesh: node.mesh,
            material: node.material,
            transform: voxear_core::math::Mat4::IDENTITY,
            node: 0,
            skin: node.skin.map(|s| s as u32),
        })
        .collect();
    let animation = imported.animation.clone().unwrap();
    let mut pose = animation.skeleton.rest();
    if turned_head {
        pose[1].rotation = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    }
    let bones: Arc<[voxear_core::math::Mat4]> = animation.skeleton.model_matrices(&pose).into();
    let figure = world.spawn((
        ModelRenderer { animation: Some(animation), ..ModelRenderer::new(parts) },
        Pose { bones },
        Transform::default(),
    ));
    if head_off {
        world.insert(figure, BonesOff { off: vec![false, true] });
    }
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let dark = renderer.add_material(&MaterialDesc { base_color: [0.02, 0.02, 0.02, 1.0], ..MaterialDesc::default() }).unwrap();
    world.spawn((MeshRenderer::new(cube, dark), Transform::new(Vec3::new(0.0, 1.0, -3.0), Quat::IDENTITY, Vec3::new(20.0, 20.0, 0.2))));
    world.insert_resource(steady_post());
    run(&mut renderer, &world, &mut 0.0, 4);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn a_box_model_draws_its_pixels_sharp_and_its_boxes_follow_their_bones() {
    let Some(rest) = figure_render(false, false) else { return };
    let turned = figure_render(false, true).unwrap();
    let cooked = figure_render(true, false).unwrap();
    keep_image("box model rest.png", &rest);
    keep_image("box model head turned.png", &turned);
    let (eye, ahead) = (Vec3::new(0.0, 1.0, 4.0), Quat::from_rotation_y(std::f32::consts::PI));
    let at = |pixels: &[u8], x: f32, y: f32| rgb_at(pixels, on_screen(eye, ahead, Vec3::new(x, y, 0.5)));
    let red = |[r, g, b]: [i32; 3]| r > g.max(b) + 80;
    let green = |[r, g, b]: [i32; 3]| g > r.max(b) + 80;
    let blue = |[r, g, b]: [i32; 3]| b > r.max(g) + 80;
    let grey = |[r, g, b]: [i32; 3]| r.max(g).max(b) - r.min(g).min(b) < 20;
    let white = |colour: [i32; 3]| grey(colour) && colour[0] > 170;
    // The dark wall behind, which the exposure lifts to a middle grey.
    let wall = |colour: [i32; 3]| grey(colour) && colour[0] < 150;

    for pixels in [&rest, &cooked] {
        // The body's front: the sheet's upper left pixel at the model's right, which is the left as it is faced.
        assert!(red(at(pixels, 0.25, 0.75)), "{:?}", at(pixels, 0.25, 0.75));
        assert!(green(at(pixels, -0.25, 0.75)), "{:?}", at(pixels, -0.25, 0.75));
        assert!(blue(at(pixels, 0.25, 0.25)), "{:?}", at(pixels, 0.25, 0.25));
        assert!(white(at(pixels, -0.25, 0.25)), "{:?}", at(pixels, -0.25, 0.25));
        // Each pixel is one colour right up to the next: nothing of the green a twentieth of a pixel from it.
        let (edge, middle) = (at(pixels, 0.025, 0.75), at(pixels, 0.25, 0.75));
        assert!(red(edge) && (0..3).all(|c| (edge[c] - middle[c]).abs() < 12), "{edge:?} beside {middle:?}");
        let (edge, middle) = (at(pixels, -0.025, 0.75), at(pixels, -0.25, 0.75));
        assert!(green(edge) && (0..3).all(|c| (edge[c] - middle[c]).abs() < 12), "{edge:?} beside {middle:?}");
        // The head stands on the body.
        assert!(red(at(pixels, 0.25, 1.75)) && wall(at(pixels, -0.75, 1.25)));
    }
    // Turned a quarter about where it meets the body, the head lies out to one side, its pixels turned with it.
    assert!(wall(at(&turned, 0.25, 1.75)), "{:?}", at(&turned, 0.25, 1.75));
    assert!(red(at(&turned, -0.75, 1.25)), "{:?}", at(&turned, -0.75, 1.25));
    assert!(green(at(&turned, -0.75, 0.75)), "{:?}", at(&turned, -0.75, 0.75));
    assert!(red(at(&turned, 0.25, 0.75)), "the body stays");
}

/// A box model a block across at 8 pixels a block, standing at the middle:
/// a white front with a hole at its upper left and a red patch at its lower
/// right, its top raised a pixel by a yellow layer, and beside it, on the
/// left as it is faced, a box of grey cubes.
fn tint_figure() -> voxear_render::BoxModel {
    use voxear_render::{BoxLayer, BoxModel, BoxSkin, Face, Sheet, Voxels};
    let mut sheet = Sheet::filled(16, 16, [255; 4]);
    sheet.set(0, 0, [0; 4]);
    for (x, y) in (4..8).flat_map(|x| (4..8).map(move |y| (x, y))) {
        sheet.set(x, y, [200, 40, 40, 255]);
    }
    for (x, y) in (8..16).flat_map(|x| (8..12).map(move |y| (x, y))) {
        sheet.set(x, y, [230, 200, 40, 255]);
    }
    let mut model = BoxModel { pixels_per_block: 8.0, sheet, palette: vec![[160, 160, 160, 255]], ..BoxModel::default() };
    let mut faces = [None; 6];
    faces[Face::Front.index()] = Some([0.0, 0.0, 8.0, 8.0]);
    faces[Face::Top.index()] = Some([0.0, 8.0, 8.0, 12.0]);
    let mut raised = [None; 6];
    raised[Face::Top.index()] = Some([8.0, 8.0, 16.0, 12.0]);
    let body = model.add_bone("Body", None, Vec3::ZERO);
    let front = model.add_box(body, Vec3::new(-4.0, 0.0, -2.0), [8, 8, 4], [0, 0]);
    front.skin = BoxSkin::Faces(faces);
    front.layer = Some(BoxLayer { skin: BoxSkin::Faces(raised), height: 1.0 });
    model.add_box(body, Vec3::new(4.0, 0.0, -2.0), [4, 4, 4], [0, 0]).voxels = Some(Voxels::filled([4, 4, 4], 1));
    model
}

/// The tint figure seen from in front, `distance` metres off, tinted or
/// not, its LOD bias at `lod_bias`; or the wall behind it alone.
fn tint_render(tint: Option<[f32; 3]>, lod_bias: f32, distance: f32, figure: bool) -> Option<Vec<u8>> {
    use voxear_render::NO_TINT;
    let tints = [tint.unwrap_or(NO_TINT), NO_TINT, NO_TINT];
    box_figure_render(&tint_figure(), tints, lod_bias, distance, figure)
}

/// A box model seen from in front as `tint_render` sees it, with three tints.
fn box_figure_render(
    model: &voxear_render::BoxModel,
    tints: [[f32; 3]; 3],
    lod_bias: f32,
    distance: f32,
    figure: bool,
) -> Option<Vec<u8>> {
    box_figure_glowing(model, tints, lod_bias, distance, figure, 1.0)
}

/// As `box_figure_render`, its Model Renderer glowing `glow` times as made.
fn box_figure_glowing(
    model: &voxear_render::BoxModel,
    tints: [[f32; 3]; 3],
    lod_bias: f32,
    distance: f32,
    figure: bool,
    glow: f32,
) -> Option<Vec<u8>> {
    use std::sync::Arc;
    use voxear_render::{ModelPart, ModelRenderer, Pose, Sky};
    let mut renderer = renderer()?;
    let text = model.to_text();
    let model = voxear_render::prepare_model("Figure.boxmodel", &mut |file| match file {
        "Figure.boxmodel" => Ok(text.clone().into_bytes()),
        other => anyhow::bail!("no {other}"),
    })
    .unwrap();
    let imported = renderer.upload_model(&model).unwrap();
    let mut world = World::new();
    let toward = Quat::from_rotation_y(std::f32::consts::PI);
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 0.75, distance), toward, Vec3::ONE)));
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, toward, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 1.0, ..Sky::default() });
    if figure {
        let parts = imported
            .nodes
            .iter()
            .map(|node| ModelPart {
                mesh: node.mesh,
                material: node.material,
                transform: voxear_core::math::Mat4::IDENTITY,
                node: 0,
                skin: node.skin.map(|s| s as u32),
            })
            .collect();
        let animation = imported.animation.clone().unwrap();
        let bones: Arc<[voxear_core::math::Mat4]> =
            animation.skeleton.model_matrices(&animation.skeleton.rest()).into();
        let drawn = ModelRenderer { animation: Some(animation), tints, lod_bias, glow, ..ModelRenderer::new(parts) };
        world.spawn((drawn, Pose { bones }, Transform::default()));
    }
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let dark = renderer
        .add_material(&MaterialDesc { base_color: [0.02, 0.02, 0.02, 1.0], ..MaterialDesc::default() })
        .unwrap();
    let wall = Transform::new(Vec3::new(0.0, 1.0, -3.0), Quat::IDENTITY, Vec3::new(400.0, 400.0, 0.2));
    world.spawn((MeshRenderer::new(cube, dark), wall));
    world.insert_resource(steady_post());
    run(&mut renderer, &world, &mut 0.0, 4);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn a_tint_colours_a_box_models_pixels_and_cubes_and_keeps_its_holes_and_sharp_pixels_near_and_far() {
    let tint = [1.0, 0.5, 0.25];
    let Some(near) = tint_render(None, 0.0, 4.0, true) else { return };
    let near_tinted = tint_render(Some(tint), 0.0, 4.0, true).unwrap();
    // A bias that has the layers lie flat this near, as they do far off.
    let flat = tint_render(None, 4.0, 4.0, true).unwrap();
    let flat_tinted = tint_render(Some(tint), 4.0, 4.0, true).unwrap();
    let wall = tint_render(None, 0.0, 4.0, false).unwrap();
    let distant = tint_render(None, 0.0, 60.0, true).unwrap();
    let distant_tinted = tint_render(Some(tint), 0.0, 60.0, true).unwrap();
    let distant_wall = tint_render(None, 0.0, 60.0, false).unwrap();
    for (name, pixels) in [
        ("tint near.png", &near),
        ("tint near tinted.png", &near_tinted),
        ("tint flat.png", &flat),
        ("tint flat tinted.png", &flat_tinted),
        ("tint distant.png", &distant),
        ("tint distant tinted.png", &distant_tinted),
    ] {
        keep_image(name, pixels);
    }
    let (eye, ahead) = (Vec3::new(0.0, 0.75, 4.0), Quat::from_rotation_y(std::f32::consts::PI));
    let at = |pixels: &[u8], x: f32, y: f32| rgb_at(pixels, on_screen(eye, ahead, Vec3::new(x, y, 0.25)));
    let grey = |[r, g, b]: [i32; 3]| r.max(g).max(b) - r.min(g).min(b) < 20;
    let orange = |[r, g, b]: [i32; 3]| r > g + 30 && g > b + 15;
    // Within the sheet's pixels: white at its third pixel across and down, red at its seventh.
    let (white, red, hole, cubes) = ((0.1875, 0.6875), (-0.3125, 0.1875), (0.4375, 0.9375), (0.75, 0.25));
    for (plain, tinted, view) in [(&near, &near_tinted, "near"), (&flat, &flat_tinted, "with its layers flat")] {
        let (was, now) = (at(plain, white.0, white.1), at(tinted, white.0, white.1));
        assert!(grey(was) && was[0] > 170, "{view}: the white pixel as made, {was:?}");
        assert!(orange(now) && (now[0] - was[0]).abs() < 16, "{view}: the white pixel takes the tint, {now:?}");
        let (was, now) = (at(plain, red.0, red.1), at(tinted, red.0, red.1));
        assert!(now[0] > now[1] + 80 && (now[0] - was[0]).abs() < 16, "{view}: red stays red, {was:?} to {now:?}");
        let (was, now) = (at(plain, cubes.0, cubes.1), at(tinted, cubes.0, cubes.1));
        assert!(grey(was) && orange(now), "{view}: the grey cubes take the tint, {was:?} to {now:?}");
        // The hole is a hole either way: the wall behind shows through it.
        let behind = at(&wall, hole.0, hole.1);
        for pixels in [plain, tinted] {
            let seen = at(pixels, hole.0, hole.1);
            assert!((0..3).all(|c| (seen[c] - behind[c]).abs() < 6), "{view}: the hole shows {seen:?}, not {behind:?}");
        }
        // Each pixel is one colour right up to the next, tinted as untinted: a twentieth of a pixel from the red.
        let (edge, middle) = (at(tinted, 0.00625, 0.1875), at(tinted, 0.1875, 0.1875));
        assert!((0..3).all(|c| (edge[c] - middle[c]).abs() < 12), "{view}: {edge:?} beside {middle:?}");
        // The tint changes no pixel's being there: the same pixels differ from the wall alone.
        assert_eq!(coverage_unlike(plain, tinted, &wall), 0, "{view}: the cut-out is the same");
    }
    // Near, the top's layer stands a pixel up over the box; flat, it does not, so the flat pictures are the far
    // drawing.
    let bump = |pixels: &[u8]| at(pixels, 0.0, 1.06);
    let behind = at(&wall, 0.0, 1.06);
    let unlike = |a: [i32; 3], b: [i32; 3]| (0..3).any(|c| (a[c] - b[c]).abs() > 12);
    assert!(unlike(bump(&near), behind) && unlike(bump(&near_tinted), behind), "the raised layer near");
    assert!(!unlike(bump(&flat), behind) && !unlike(bump(&flat_tinted), behind), "the layer lying flat");
    // Sixty metres off, a few pixels across, it is still tinted, and covers what it did.
    assert_eq!(coverage_unlike(&distant, &distant_tinted, &distant_wall), 0, "the far cut-out is the same");
    let average = |pixels: &[u8]| {
        let mut sum = [0i64; 3];
        let mut count = 0;
        for (seen, alone) in pixels.chunks_exact(4).zip(distant_wall.chunks_exact(4)) {
            if (0..3).any(|c| seen[c].abs_diff(alone[c]) > 10) {
                (0..3).for_each(|c| sum[c] += i64::from(seen[c]));
                count += 1;
            }
        }
        assert!(count > 4, "the figure shows far off");
        sum.map(|channel| (channel / count) as i32)
    };
    let (was, now) = (average(&distant), average(&distant_tinted));
    assert!(now[1] < was[1] - 20 && now[2] < now[1], "far off, the tint holds: {was:?} to {now:?}");
}

#[test]
fn a_box_models_colours_take_the_second_tint_or_keep_their_own() {
    use voxear_render::{NO_TINT, TintSlot};
    let mut model = tint_figure();
    model.set_tint_of([200, 40, 40, 255], None);
    model.set_tint_of([160, 160, 160, 255], Some(TintSlot::Second));
    let Some(plain) = box_figure_render(&model, [NO_TINT; 3], 0.0, 4.0, true) else { return };
    let tinted = box_figure_render(&model, [[1.0, 0.5, 0.25], [0.25, 0.5, 1.0], NO_TINT], 0.0, 4.0, true).unwrap();
    let far = box_figure_render(&model, [[1.0, 0.5, 0.25], [0.25, 0.5, 1.0], NO_TINT], 4.0, 4.0, true).unwrap();
    keep_image("tint slots.png", &tinted);
    let (eye, ahead) = (Vec3::new(0.0, 0.75, 4.0), Quat::from_rotation_y(std::f32::consts::PI));
    let at = |pixels: &[u8], x: f32, y: f32| rgb_at(pixels, on_screen(eye, ahead, Vec3::new(x, y, 0.25)));
    for (pixels, view) in [(&tinted, "near"), (&far, "with its layers flat")] {
        // White takes the first tint, orange.
        let white = at(pixels, 0.1875, 0.6875);
        assert!(white[0] > white[1] + 30 && white[1] > white[2] + 15, "{view}: {white:?}");
        // The red keeps its own colour, as untinted.
        let (was, now) = (at(&plain, -0.3125, 0.1875), at(pixels, -0.3125, 0.1875));
        assert!((0..3).all(|c| (now[c] - was[c]).abs() < 6), "{view}: the red kept, {was:?} to {now:?}");
        // The grey cubes take the second, blue.
        let cubes = at(pixels, 0.75, 0.25);
        assert!(cubes[2] > cubes[0] + 30 && cubes[2] > cubes[1] + 10, "{view}: the cubes take blue, {cubes:?}");
        // A mask's tints keep the edges sharp: a twentieth of a pixel from the red, the white is all white.
        let (edge, middle) = (at(pixels, 0.00625, 0.1875), at(pixels, 0.1875, 0.1875));
        assert!((0..3).all(|c| (edge[c] - middle[c]).abs() < 12), "{view}: {edge:?} beside {middle:?}");
    }
}

/// A slab of dark red cubes a block across and two cubes deep at 8 cubes a
/// block, standing at the middle, its back a checker and its middle four
/// cubes across a dim orange.
fn glow_figure() -> voxear_render::BoxModel {
    use voxear_render::{BoxModel, Sheet, Voxels};
    let palette = vec![[90, 30, 30, 255], [110, 60, 20, 255]];
    let mut model =
        BoxModel { pixels_per_block: 8.0, sheet: Sheet::filled(8, 8, [0; 4]), palette, ..BoxModel::default() };
    let mut cubes = Voxels::filled([8, 8, 2], 1);
    // A checker of cubes behind, so halving them saves triangles and it has coarser LODs.
    for (x, y) in (0..8).flat_map(|x| (0..8).map(move |y| (x, y))).filter(|(x, y)| (x + y) % 2 == 0) {
        cubes.set([8, 8, 2], [x, y, 0], 0);
    }
    for (x, y, z) in (3..5).flat_map(|x| (3..5).flat_map(move |y| (0..2).map(move |z| (x, y, z)))) {
        cubes.set([8, 8, 2], [x, y, z], 2);
    }
    let body = model.add_bone("Body", None, Vec3::ZERO);
    model.add_box(body, Vec3::new(-4.0, 0.0, -1.0), [8, 8, 2], [0, 0]).voxels = Some(cubes);
    model
}

#[test]
fn a_box_models_glowing_colour_shows_brighter_than_lit_near_and_at_a_far_lod_and_its_obj_dims_it() {
    use voxear_render::{BoxGlow, NO_TINT};
    let plain = glow_figure();
    let mut glowing = glow_figure();
    glowing.set_glow_of([110, 60, 20, 255], Some(BoxGlow::steady(4.0)));
    // Its cubes halved at coarser LODs, which a bias of 4 draws this near (see `box_model::glow`'s tests).
    let Some(lit) = box_figure_render(&plain, [NO_TINT; 3], 0.0, 4.0, true) else { return };
    let shining = box_figure_render(&glowing, [NO_TINT; 3], 0.0, 4.0, true).unwrap();
    let far_lit = box_figure_render(&plain, [NO_TINT; 3], 4.0, 4.0, true).unwrap();
    let far_shining = box_figure_render(&glowing, [NO_TINT; 3], 4.0, 4.0, true).unwrap();
    let dimmed = box_figure_glowing(&glowing, [NO_TINT; 3], 0.0, 4.0, true, 0.0).unwrap();
    let flashed = box_figure_glowing(&glowing, [NO_TINT; 3], 0.0, 4.0, true, 3.0).unwrap();
    for (name, pixels) in [("glow lit.png", &lit), ("glow near.png", &shining), ("glow far.png", &far_shining)] {
        keep_image(name, pixels);
    }
    let (eye, ahead) = (Vec3::new(0.0, 0.75, 4.0), Quat::from_rotation_y(std::f32::consts::PI));
    let at = |pixels: &[u8], x: f32, y: f32| rgb_at(pixels, on_screen(eye, ahead, Vec3::new(x, y, 0.125)));
    let sum = |[r, g, b]: [i32; 3]| r + g + b;
    let (middle, edge) = ((0.0, 0.5), (-0.375, 0.875));
    for (was, now, view) in [(&lit, &shining, "near"), (&far_lit, &far_shining, "at a far LOD")] {
        let (before, after) = (at(was, middle.0, middle.1), at(now, middle.0, middle.1));
        assert!(sum(after) > sum(before) + 60, "{view}: the orange glows above its lit value, {before:?} to {after:?}");
        assert!(after[0] > after[2] + 40, "{view}: in its own colour, {after:?}");
    }
    let (before, after) = (at(&lit, edge.0, edge.1), at(&shining, edge.0, edge.1));
    assert!((0..3).all(|c| (after[c] - before[c]).abs() < 8), "the plain red does not glow, {before:?} to {after:?}");
    let (before, after) = (at(&lit, middle.0, middle.1), at(&dimmed, middle.0, middle.1));
    assert!((0..3).all(|c| (after[c] - before[c]).abs() < 8), "its Obj's glow of 0 puts it out, {after:?}");
    let (once, thrice) = (at(&shining, middle.0, middle.1), at(&flashed, middle.0, middle.1));
    assert!(sum(thrice) > sum(once) + 20, "a glow of 3 flashes it brighter, {once:?} to {thrice:?}");
}

/// How many pixels differ from `alone` in one picture but not the other.
fn coverage_unlike(a: &[u8], b: &[u8], alone: &[u8]) -> usize {
    let covered = |seen: &[u8], wall: &[u8]| (0..3).any(|c| seen[c].abs_diff(wall[c]) > 10);
    let pixels = a.chunks_exact(4).zip(b.chunks_exact(4)).zip(alone.chunks_exact(4));
    pixels.filter(|((a, b), wall)| covered(a, wall) != covered(b, wall)).count()
}

#[test]
fn a_bone_switched_off_takes_its_boxes_and_their_shadow_with_it() {
    let Some(shown) = figure_render_with(false, false, false) else { return };
    let off = figure_render_with(false, false, true).unwrap();
    keep_image("box model head off.png", &off);
    let (eye, ahead) = (Vec3::new(0.0, 1.0, 4.0), Quat::from_rotation_y(std::f32::consts::PI));
    let at = |pixels: &[u8], x: f32, y: f32| rgb_at(pixels, on_screen(eye, ahead, Vec3::new(x, y, 0.5)));
    let red = |[r, g, b]: [i32; 3]| r > g.max(b) + 80;
    assert!(red(at(&shown, 0.25, 1.75)), "the head shown");
    assert!(red(at(&off, 0.25, 0.75)), "the body stays");
    // Where the head was, the wall, and no darker than the wall beside it, which the sun lights: no head, and no
    // head's shadow, which would take the sun's light from it. The middle of the picture is a little brighter.
    let wall = |x: f32, y: f32| rgb_at(&off, on_screen(eye, ahead, Vec3::new(x, y, -2.9)));
    let (behind, beside) = (wall(0.0, 1.5), wall(-1.5, 1.5));
    assert!((0..3).all(|c| behind[c] >= beside[c] - 4), "{behind:?} where the head was, {beside:?} beside it");
    assert!(!red(behind) && (0..3).all(|c| (behind[c] - behind[0]).abs() < 8), "grey wall, {behind:?}");
}

/// The rotation of a camera looking along `direction`, level from side to side.
fn looking_along(direction: Vec3) -> Quat {
    let direction = direction.normalize();
    Quat::from_rotation_y(direction.x.atan2(direction.z)) * Quat::from_rotation_x(-direction.y.asin())
}

/// A sky's worth of settings for the cloud tests: a sun `elevation` degrees up, straight ahead along +Z.
#[derive(Clone)]
struct CloudView {
    clouds: voxear_render::Clouds,
    elevation: f32,
    looking: Vec3,
    /// How high the camera is.
    from: f32,
    /// Whether a wide ground lies under it.
    ground: bool,
    /// How many seconds pass before the picture is taken.
    wait: f32,
    size: (u32, u32),
    /// A sky of its own colours rather than the atmosphere.
    gradient: bool,
    /// The moon for a light, and a camera that gets used to the dark.
    moon: bool,
    /// The weather laid over it all.
    weather: voxear_render::weather::Weather,
    /// A ground as dark as soil rather than a pale one.
    soil: bool,
    /// Weather over parts of the level, as storms.
    places: Vec<voxear_render::weather::WeatherPlace>,
}

impl CloudView {
    fn of(clouds: voxear_render::Clouds) -> Self {
        Self {
            clouds,
            elevation: 50.0,
            looking: bearing(40.0, 60.0),
            from: 1.7,
            ground: false,
            wait: 0.0,
            size: (640, 360),
            gradient: false,
            moon: false,
            weather: voxear_render::weather::Weather::default(),
            soil: false,
            places: Vec::new(),
        }
    }
}

/// The view's picture, and the least the passes named "Cloud…" took together over sixty frames, in milliseconds:
/// with weather over places, the Sky and Fog passes too, which draw what falls from it.
fn cloud_render(view: &CloudView) -> Option<(Vec<u8>, f32)> {
    use voxear_render::{AntiAliasing, AntiAliasingMode, PostProcess, Sky, SkyMode};
    let Ok(mut renderer) = Renderer::new_offscreen(view.size.0, view.size.1, &RendererSettings::default()) else {
        eprintln!("skipping: no usable GPU");
        return None;
    };
    let mut world = World::new();
    let eye = Transform::new(Vec3::new(0.0, view.from, 0.0), looking_along(view.looking), Vec3::ONE);
    world.spawn((Camera::default(), eye));
    let sun = looking_along(-bearing(view.elevation, 0.0));
    let light = match view.moon {
        true => Light { body: voxear_render::SkyBody::Moon, ..Light::directional(Vec3::new(0.6, 0.7, 1.0), 0.15) },
        false => Light::directional(Vec3::ONE, 1.0),
    };
    world.spawn((light, Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    if view.ground {
        let plane = renderer.primitive(Primitive::Plane).unwrap();
        let color = if view.soil { [0.22, 0.17, 0.12, 1.0] } else { MaterialDesc::default().base_color };
        let desc = MaterialDesc { roughness: 1.0, base_color: color, ..MaterialDesc::default() };
        let material = renderer.add_material(&desc).unwrap();
        let wide = Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(30000.0));
        world.spawn((MeshRenderer::new(plane, material), wide));
    }
    let mode = if view.gradient { SkyMode::Gradient } else { SkyMode::Atmosphere };
    world.insert_resource(Sky { mode, clouds: view.clouds, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    let post = if view.moon { PostProcess::default() } else { PostProcess::neutral() };
    world.insert_resource(PostProcess { anti_aliasing, ..post });
    world.insert_resource(view.weather);
    if !view.places.is_empty() {
        world.insert_resource(voxear_render::weather::WeatherPlaces(view.places.clone()));
    }
    let mut time = 0.0;
    run(&mut renderer, &world, &mut time, 2);
    // A frame is never taken for longer than a quarter of a second.
    for _ in 0..(view.wait * 4.0) as u32 {
        time += 0.25;
        renderer.render(&world, time).expect("frame renders");
    }
    // Long enough for the clouds' picture to settle from its first frame's.
    let mut least = f32::INFINITY;
    for _ in 0..60 {
        time += FRAME;
        renderer.render(&world, time).expect("frame renders");
        let falls = !view.places.is_empty();
        let cloud =
            |(name, _): &&(String, f32)| name.starts_with("Cloud") || (falls && (name == "Sky" || name == "Fog"));
        let spent: f32 = renderer.timings().iter().filter(cloud).map(|(_, ms)| *ms).sum();
        if spent > 0.0 {
            least = least.min(spent);
        }
    }
    Some((renderer.read_pixels().unwrap().2, least))
}

/// Keeps an image `size` across as `name` when `VOXEAR_TEST_OUTPUT` names a folder.
fn keep_sized(name: &str, pixels: &[u8], size: (u32, u32)) {
    if let Ok(dir) = std::env::var("VOXEAR_TEST_OUTPUT") {
        let file = std::fs::File::create(std::path::Path::new(&dir).join(name)).unwrap();
        let mut encoder = png::Encoder::new(file, size.0, size.1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header().unwrap().write_image_data(pixels).unwrap();
    }
}

/// How much of a sky is cloud: the share of its pixels unlike the same sky's with none.
fn cloud_share(pixels: &[u8], clear: &[u8]) -> f32 {
    let unlike = |(a, b): &(&[u8], &[u8])| (0..3).any(|c| a[c].abs_diff(b[c]) > 24);
    pixels.chunks_exact(4).zip(clear.chunks_exact(4)).filter(unlike).count() as f32 / (pixels.len() / 4) as f32
}

#[test]
fn clouds_fill_as_much_of_the_sky_as_their_cover() {
    use voxear_render::Clouds;
    let Some((clear, _)) = cloud_render(&CloudView::of(Clouds::default())) else { return };
    let (some, _) = cloud_render(&CloudView::of(Clouds::covering(0.5))).unwrap();
    let (overcast, _) = cloud_render(&CloudView::of(Clouds::covering(1.0))).unwrap();
    keep_image("clouds none.png", &clear);
    keep_image("clouds half.png", &some);
    keep_image("clouds overcast.png", &overcast);
    let shares = [&some, &overcast].map(|pixels| cloud_share(pixels, &clear));
    assert!(shares[0] > 0.15 && shares[0] < 0.85, "half cover leaves blue between the clouds: {shares:?}");
    assert!(shares[1] > 0.95, "full cover leaves none: {shares:?}");
    // Lit by the sun, a cloud is brighter than the sky behind it.
    let brightness = |pixels: &[u8]| pixels.chunks_exact(4).map(|p| u64::from(p[0]) + u64::from(p[1])).sum::<u64>();
    assert!(brightness(&some) > brightness(&clear), "clouds are bright against the sky");
    // The same clouds each run.
    let (again, _) = cloud_render(&CloudView::of(Clouds::covering(0.5))).unwrap();
    assert!(some == again, "the same sky twice");
}

#[test]
fn clouds_show_in_a_sky_of_its_own_colours_and_under_the_moon() {
    use voxear_render::Clouds;
    let gradient =
        |clouds: Clouds| cloud_render(&CloudView { gradient: true, ..CloudView::of(clouds) }).map(|(p, _)| p);
    let Some(clear) = gradient(Clouds::default()) else { return };
    let cloudy = gradient(Clouds::covering(0.5)).unwrap();
    keep_image("clouds gradient sky.png", &cloudy);
    // A pale sky is nearly as bright as the clouds in it, so a smaller difference counts here.
    let unlike = |(a, b): &(&[u8], &[u8])| (0..3).any(|c| a[c].abs_diff(b[c]) > 8);
    let share = cloudy.chunks_exact(4).zip(clear.chunks_exact(4)).filter(unlike).count() as f32 / (640.0 * 360.0);
    assert!(share > 0.15 && share < 0.85, "half cover in a sky of its own colours: {share}");
    // By night the moon lights them: paler than the dark sky between them, and not day-bright.
    let night = |clouds: Clouds| cloud_render(&CloudView { moon: true, ..CloudView::of(clouds) }).map(|(p, _)| p);
    let (dark, moonlit) = (night(Clouds::default()).unwrap(), night(Clouds::covering(0.5)).unwrap());
    keep_image("clouds under the moon.png", &moonlit);
    let brightness = |pixels: &[u8]| pixels.chunks_exact(4).map(|p| u64::from(p[1])).sum::<u64>() / (640 * 360);
    let (without, with) = (brightness(&dark), brightness(&moonlit));
    assert!(with > without + 4, "moonlit clouds stand out from the night sky: {with} against {without}");
    assert!(with < 140, "and stay a night's: {with}");
}

#[test]
fn clouds_take_a_low_suns_colour_their_own_and_the_weathers_grey_and_go_dark_at_night() {
    use voxear_render::{
        Clouds,
        weather::{Weather, WeatherKind},
    };
    // The mean colour of the pixels a sky's clouds cover, against the same sky with none.
    let tone = |view: CloudView| {
        let clear = cloud_render(&CloudView { clouds: Clouds::default(), ..view.clone() })?.0;
        let cloudy = cloud_render(&view)?.0;
        let mut sum = [0.0f64; 3];
        let mut count = 0.0f64;
        for (a, b) in cloudy.chunks_exact(4).zip(clear.chunks_exact(4)) {
            if (0..3).any(|c| a[c].abs_diff(b[c]) > 8) {
                (0..3).for_each(|c| sum[c] += f64::from(a[c]));
                count += 1.0;
            }
        }
        Some((sum.map(|c| c / count.max(1.0)), count / (640.0 * 360.0), cloudy))
    };
    let fair = Clouds::covering(0.5);
    let gradient = |elevation: f32, clouds: Clouds| CloudView { gradient: true, elevation, ..CloudView::of(clouds) };
    let Some((noon, _, noon_picture)) = tone(gradient(50.0, fair)) else { return };
    // A gradient sky's sun keeps the light's colour, but low it lights the clouds warm.
    let (low, _, low_picture) = tone(gradient(4.0, fair)).unwrap();
    keep_image("clouds noon gradient.png", &noon_picture);
    keep_image("clouds low sun gradient.png", &low_picture);
    let warmth = |c: [f64; 3]| c[0] / c[2].max(1.0);
    assert!(warmth(low) > warmth(noon) + 0.15, "warmer as the sun sinks: {low:?} against {noon:?}");
    // A colour of their own tints them.
    let (pink, _, pink_picture) = tone(gradient(50.0, Clouds { color: [1.0, 0.6, 0.6], ..fair })).unwrap();
    keep_image("clouds pink.png", &pink_picture);
    assert!(warmth(pink) > warmth(noon) + 0.15 && pink[1] < noon[1], "tinted: {pink:?} against {noon:?}");
    // Overcast weather makes the same full cover greyer and darker.
    let full = Clouds::covering(1.0);
    let overcast = Weather::of(WeatherKind::Overcast);
    let (grey, _, grey_picture) = tone(CloudView { weather: overcast, ..gradient(50.0, full) }).unwrap();
    let (white, _, _) = tone(gradient(50.0, full)).unwrap();
    keep_image("clouds overcast weather.png", &grey_picture);
    let bright = |c: [f64; 3]| c.iter().sum::<f64>();
    assert!(bright(grey) + 30.0 < bright(white), "darker under overcast: {grey:?} against {white:?}");
    // With the sun well under the horizon and no moon, the clouds are dark, not lit by a sun the Earth hides.
    let (night, _, night_picture) = tone(CloudView { elevation: -15.0, ..CloudView::of(fair) }).unwrap();
    keep_image("clouds after dark.png", &night_picture);
    assert!(bright(night) < 60.0, "dark after sunset: {night:?}");
}

#[test]
fn weather_fills_the_sky_dims_the_day_and_hides_the_distance_in_fog() {
    use voxear_render::{
        Clouds,
        weather::{Weather, WeatherKind},
    };
    // Over a wide ground, looking a little above the horizon, under a few clouds.
    let under = |weather: WeatherKind| {
        let (looking, weather) = (bearing(12.0, 60.0), Weather::of(weather));
        let view = CloudView { looking, ground: true, weather, ..CloudView::of(Clouds::covering(0.25)) };
        cloud_render(&view).map(|(pixels, _)| pixels)
    };
    let Some(clear) = under(WeatherKind::Clear) else { return };
    let (overcast, storm, fog) =
        (under(WeatherKind::Overcast).unwrap(), under(WeatherKind::Storm).unwrap(), under(WeatherKind::Fog).unwrap());
    keep_image("weather clear.png", &clear);
    keep_image("weather overcast.png", &overcast);
    keep_image("weather storm.png", &storm);
    keep_image("weather fog.png", &fog);
    // The sky is the picture's top half; blue shows where a pixel is far bluer than it is red.
    let blue = |pixels: &[u8]| {
        let sky = &pixels[..640 * 150 * 4];
        sky.chunks_exact(4).filter(|p| u32::from(p[2]) > u32::from(p[0]) * 3 / 2 + 8).count() as f32 / (640.0 * 150.0)
    };
    assert!(blue(&clear) > 0.3, "blue sky between a few clouds: {}", blue(&clear));
    assert!(blue(&overcast) < 0.03, "none under overcast: {}", blue(&overcast));
    // The ground is its bottom rows: lit by the sun when clear, dull under overcast, darker still in a storm.
    let ground = |pixels: &[u8]| {
        let rows = &pixels[640 * 320 * 4..];
        rows.chunks_exact(4).map(|p| u64::from(p[1])).sum::<u64>() / (640 * 40)
    };
    let lit = [&clear, &overcast, &storm].map(|pixels| ground(pixels));
    assert!(lit[0] > lit[1] + 15 && lit[1] > lit[2] + 10, "dimmer with the weather: {lit:?}");
    // Fog takes the line between ground and sky: the rows either side of the horizon are nearly alike.
    let step = |pixels: &[u8]| {
        let row = |y: usize| (0..640).map(|x| i64::from(pixels[(y * 640 + x) * 4 + 1])).sum::<i64>() / 640;
        (150..300).map(|y| (row(y) - row(y + 6)).abs()).max().unwrap()
    };
    assert!(step(&clear) > step(&fog) * 2, "the horizon is lost in fog: {} against {}", step(&clear), step(&fog));
}

#[test]
fn rain_darkens_the_ground_snow_whitens_it_and_lightning_lights_it() {
    use voxear_render::{
        Clouds,
        weather::{Weather, WeatherAmounts, WeatherGround, WeatherKind},
    };
    // Looking down at soil under a half-clouded sky, the same every time but for what has fallen. The soil is in the
    // sun wherever the clouds gather, as their shadows are off, and it is seen with the sun behind and steeply enough
    // that what wet soil mirrors of the bright clouds and the sun's glare is a sheen, not most of its light.
    let dull = WeatherAmounts { cloud: 0.5, ..WeatherAmounts::default() };
    let on = |weather: Weather| {
        let looking = bearing(-50.0, 180.0);
        let clouds = Clouds { shadows: 0.0, ..Clouds::covering(0.25) };
        let view = CloudView { looking, ground: true, soil: true, weather, ..CloudView::of(clouds) };
        cloud_render(&view).map(|(pixels, _)| pixels)
    };
    let ground = |pixels: &[u8]| pixels.chunks_exact(4).map(|p| u64::from(p[1])).sum::<u64>() / (640 * 360);
    let Some(dry) = on(Weather::custom(dull)) else { return };
    // Rain that has been falling: the ground is soaked.
    let rained = Weather::custom(WeatherAmounts { rain: 0.6, ..dull });
    assert_eq!(rained.ground(), WeatherGround { wet: 1.0, snow: 0.0 });
    let wet = on(rained).unwrap();
    // Snow that has been falling: it lies, in patches when it has only begun.
    let snowed = Weather::custom(WeatherAmounts { snow: 0.8, ..dull });
    let mut beginning = Weather::custom(dull);
    beginning.set_amounts(WeatherAmounts { snow: 0.8, ..dull }, 0.0);
    beginning.advance(35.0);
    let (white, patchy) = (on(snowed).unwrap(), on(beginning).unwrap());
    keep_image("weather ground dry.png", &dry);
    keep_image("weather ground wet.png", &wet);
    keep_image("weather ground snow.png", &white);
    keep_image("weather ground first snow.png", &patchy);
    let lit = [&dry, &wet, &white, &patchy].map(|pixels| ground(pixels));
    assert!(lit[1] + 4 < lit[0], "wet soil is darker: {lit:?}");
    assert!(lit[2] > lit[0] * 2, "snow lies white on it: {lit:?}");
    assert!(lit[3] > lit[0] + 4 && lit[3] + 8 < lit[2], "less of it when it has only begun: {lit:?}");
    // First snow is in patches: far more of its picture is neither soil nor snow than is of either.
    let spread = |pixels: &[u8]| {
        let mut green: Vec<u8> = pixels.chunks_exact(4).map(|p| p[1]).collect();
        green.sort_unstable();
        i32::from(green[green.len() * 9 / 10]) - i32::from(green[green.len() / 10])
    };
    assert!(spread(&patchy) > spread(&white) + 10, "patches: {} against {}", spread(&patchy), spread(&white));

    // A storm, at a moment its lightning is bright and at one it is dark.
    let mut storm = Weather::of(WeatherKind::Storm);
    while storm.flash() < 0.8 {
        storm.advance(1.0 / 240.0);
    }
    let struck = on(storm).unwrap();
    while storm.flash() > 0.0 {
        storm.advance(1.0 / 240.0);
    }
    let dark = on(storm).unwrap();
    keep_image("weather lightning.png", &struck);
    assert!(ground(&struck) > ground(&dark) * 2, "lightning lights it: {} against {}", ground(&struck), ground(&dark));
}

#[test]
fn clouds_drift_and_their_shadows_cross_the_ground() {
    use voxear_render::Clouds;
    // Looking down on the ground from high up, under the clouds.
    let down = |clouds: Clouds, wait: f32| {
        let looking = bearing(-60.0, 60.0);
        let view = CloudView { looking, from: 800.0, ground: true, wait, ..CloudView::of(clouds) };
        cloud_render(&view).map(|(pixels, _)| pixels)
    };
    let Some(open) = down(Clouds::default(), 0.0) else { return };
    let shaded = down(Clouds::covering(0.5), 0.0).unwrap();
    let unshaded = down(Clouds { shadows: 0.0, ..Clouds::covering(0.5) }, 0.0).unwrap();
    let later = down(Clouds { drift: 40.0, ..Clouds::covering(0.5) }, 20.0).unwrap();
    keep_image("cloud shadows none.png", &open);
    keep_image("cloud shadows.png", &shaded);
    keep_image("cloud shadows later.png", &later);
    // How far apart the ground's darkest and brightest are, but for a fiftieth of it at each end.
    let spread = |pixels: &[u8]| {
        let mut green: Vec<u8> = pixels.chunks_exact(4).map(|p| p[1]).collect();
        green.sort_unstable();
        i32::from(green[green.len() * 49 / 50]) - i32::from(green[green.len() / 50])
    };
    let spreads = [&open, &shaded, &unshaded].map(|pixels| spread(pixels));
    assert!(spreads[1] > spreads[0] + 40, "clouds put the ground in light and shade: {spreads:?}");
    assert!(spreads[2] < spreads[0] + 12, "none with their shadows off: {spreads:?}");
    let moved = shaded.chunks_exact(4).zip(later.chunks_exact(4)).filter(|(a, b)| a[1].abs_diff(b[1]) > 30).count();
    assert!(moved * 20 > shaded.len() / 4, "the shadows have moved on: {moved} pixels");
}

#[test]
fn cloud_shadows_glide_over_the_ground_and_do_not_jump() {
    use voxear_render::Clouds;
    // The ground from high up under drifting clouds built of cubes, whose edges are sharp, at moments a quarter of
    // a second apart: ten metres of drift each, a fifth of one of the shadow map's texels.
    let down = |wait: f32| {
        let clouds = Clouds { drift: 40.0, ..Clouds::blocks(0.5) };
        let looking = bearing(-60.0, 60.0);
        let view = CloudView { looking, from: 800.0, ground: true, wait, ..CloudView::of(clouds) };
        cloud_render(&view).map(|(pixels, _)| pixels)
    };
    let Some(first) = down(10.0) else { return };
    let mut moments = vec![first];
    moments.extend((1..9).map(|step| down(10.0 + step as f32 * 0.25).unwrap()));
    // Where a shadow's edge passed, a pixel went from light to dark or back. Gliding, it took several moments over
    // it, a part of the way in each; jumping, it went most of the way in one.
    let green = |pixels: &[u8], i: usize| i32::from(pixels[i * 4 + 1]);
    let (mut crossed, mut at_once) = (0u32, 0.0f32);
    for i in 0..640 * 360 {
        let seen: Vec<i32> = moments.iter().map(|pixels| green(pixels, i)).collect();
        let range = seen.iter().max().unwrap() - seen.iter().min().unwrap();
        if range < 40 {
            continue;
        }
        let largest = seen.windows(2).map(|pair| (pair[1] - pair[0]).abs()).max().unwrap();
        crossed += 1;
        at_once += largest as f32 / range as f32;
    }
    let share = at_once / crossed.max(1) as f32;
    eprintln!("cloud shadows: {crossed} pixels crossed, {share} of the way in their largest step");
    assert!(crossed > 2000, "the shadows move: {crossed} pixels crossed");
    assert!(share < 0.45, "and glide: {share} of the way in one step");
}

#[test]
fn clouds_glide_past_a_camera_going_by_and_do_not_step() {
    use voxear_render::{Clouds, PostProcess, Sky, SkyMode};
    // Fair-weather clouds looked up at from a camera going sideways, against the wind, with TAA on as in a game:
    // they slide across the picture as anything a few kilometres off does, and evenly. Kept from frame to frame as
    // though only the camera's turning moved them, they were held back and let go every few frames, which showed as
    // the clouds shaking while the player walked.
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    let turned = looking_along(bearing(35.0, 0.0));
    let eye = world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 1.7, 0.0), turned, Vec3::ONE)));
    let sun = looking_along(-bearing(50.0, 30.0));
    world.spawn((Light::directional(Vec3::ONE, 1.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { mode: SkyMode::Atmosphere, clouds: Clouds::covering(0.4), ..Sky::default() });
    world.insert_resource(PostProcess::neutral());
    let mut time = 0.0;
    run(&mut renderer, &world, &mut time, 60);
    // The picture's sky, grey, a little blurred so the march's grain does not count as movement.
    let sky = |renderer: &mut Renderer| -> Vec<f32> {
        let (_, _, pixels) = renderer.read_pixels().unwrap();
        let grey: Vec<f32> =
            pixels.chunks_exact(4).map(|p| f32::from(p[0]) + f32::from(p[1]) + f32::from(p[2])).collect();
        (0..640 * 360)
            .map(|i| {
                let (x, y) = ((i % 640) as i32, (i / 640) as i32);
                let at = |dx: i32, dy: i32| grey[((y + dy).clamp(0, 359) * 640 + (x + dx).clamp(0, 639)) as usize];
                (at(0, 0) * 4.0 + at(-1, 0) + at(1, 0) + at(0, -1) + at(0, 1)) / 8.0
            })
            .collect()
    };
    // How far the sky moved along x from one picture to the next, in pixels: by its brightness's change against
    // its slope, which holds for moves well under a pixel.
    let moved = |before: &[f32], after: &[f32]| {
        let (mut along, mut slope) = (0.0f64, 0.0f64);
        for y in 20..340 {
            for x in 20..620 {
                let i = y * 640 + x;
                let gx = f64::from((before[i + 1] + after[i + 1] - before[i - 1] - after[i - 1]) * 0.25);
                along += gx * f64::from(after[i] - before[i]);
                slope += gx * gx;
            }
        }
        -(along / slope.max(1e-9)) as f32
    };
    let mut pictures = vec![sky(&mut renderer)];
    for _ in 0..48 {
        // 0.6 m a frame, a fast car's pace, along -x against the wind, which blows along +x.
        world.get_mut::<Transform>(eye).unwrap().position.x -= 0.6;
        time += FRAME;
        renderer.render(&world, time).expect("frame renders");
        pictures.push(sky(&mut renderer));
    }
    keep_image("clouds going by.png", &renderer.read_pixels().unwrap().2);
    // From the sixteenth frame on, once what is kept from frame to frame has caught up with the camera's pace.
    let steps: Vec<f32> = pictures[16..].windows(2).map(|pair| moved(&pair[0], &pair[1])).collect();
    // Where they were, frame by frame, against where moving evenly would have put them.
    let mean = steps.iter().sum::<f32>() / steps.len() as f32;
    let mut at = 0.0;
    let mut off = 0.0f32;
    for (k, step) in steps.iter().enumerate() {
        at += step;
        off = off.max((at - mean * (k + 1) as f32).abs());
    }
    let largest = steps.iter().fold(0.0f32, |most, step| most.max(*step));
    eprintln!("clouds going by: {mean:.3} px a frame, at most {off:.3} px off moving evenly; steps {steps:.2?}");
    assert!(mean > 0.03, "the clouds slide across the picture: {mean} px a frame");
    // Held back and let go, they were 0.1 px off and went 0.2 px in one frame of every eight, 0.02 in the rest.
    assert!(off < 0.05 && largest < mean * 2.0, "and evenly: {off} px off, {largest} px in one frame");
}

#[test]
fn clouds_keep_their_shape_wherever_the_viewer_stands_by_a_storm() {
    use voxear_render::{
        Clouds, PostProcess, Sky, SkyMode,
        weather::{Weather, WeatherAmounts},
    };
    // Fair-weather clouds looked up at while the weather where the viewer stands changes, as it does walking under a
    // storm's edge. A storm's cloud is drawn where it lies; what it adds where the viewer stands filled in every cloud
    // in the sky as well, so the whole sky changed shape as the player walked, and in a Scene view whenever the player
    // walked at all. The level's own weather still fills them in.
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    world.spawn((
        Camera::default(),
        Transform::new(Vec3::new(0.0, 1.7, 0.0), looking_along(bearing(35.0, 0.0)), Vec3::ONE),
    ));
    let sun = looking_along(-bearing(50.0, 30.0));
    world.spawn((Light::directional(Vec3::ONE, 1.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { mode: SkyMode::Atmosphere, clouds: Clouds::covering(0.4), ..Sky::default() });
    world.insert_resource(PostProcess::neutral());
    let mut time = 0.0;
    let mut picture = |renderer: &mut Renderer, world: &World| -> Vec<f32> {
        run(renderer, world, &mut time, 60);
        let (_, _, pixels) = renderer.read_pixels().unwrap();
        pixels.chunks_exact(4).map(|p| f32::from(p[0]) + f32::from(p[1]) + f32::from(p[2])).collect()
    };
    let apart = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum::<f32>() / a.len() as f32;
    let clear = picture(&mut renderer, &world);
    // A second apart, the clouds drift on the wind: how much the sky changes by itself.
    let later = picture(&mut renderer, &world);
    let mut weather = Weather::default();
    weather.set_here(WeatherAmounts { cloud: 1.0, ..WeatherAmounts::default() });
    world.insert_resource(weather);
    let under = picture(&mut renderer, &world);
    keep_image("clouds by a storm.png", &renderer.read_pixels().unwrap().2);
    world.insert_resource(Weather::custom(WeatherAmounts { cloud: 1.0, ..WeatherAmounts::default() }));
    let cloudy = picture(&mut renderer, &world);
    let (drift, stood, level) = (apart(&clear, &later), apart(&later, &under), apart(&under, &cloudy));
    eprintln!(
        "the sky changed by {drift:.2} drifting, {stood:.2} by a storm where the viewer stands, {level:.2} by the level's weather"
    );
    // Filled in to overcast, the sky changed by 180 grey levels a pixel.
    assert!(
        stood < drift * 1.5 + 2.0,
        "a storm where the viewer stands leaves the clouds as they are: {stood} against {drift} drifting"
    );
    assert!(level > 20.0, "the level's own weather fills in the clouds: {level}");
}

#[test]
fn clouds_built_of_cubes_have_flat_faces_and_square_shadows() {
    use voxear_render::Clouds;
    let Some((clear, _)) = cloud_render(&CloudView::of(Clouds::default())) else { return };
    let (soft, _) = cloud_render(&CloudView::of(Clouds::covering(0.5))).unwrap();
    let (cubes, _) = cloud_render(&CloudView::of(Clouds::blocks(0.5))).unwrap();
    keep_image("clouds of cubes.png", &cubes);
    let share = cloud_share(&cubes, &clear);
    // Clouds gather in banks with clear sky between, so one view of a half-covered sky may be mostly cloud.
    assert!(share > 0.15 && share < 0.9, "half cover of cubes leaves blue between them: {share}");
    // A soft cloud shades from one pixel to the next all over; a cube's face is one colour, with a step at its
    // edges. So more of the neighbouring pixels within the cubes' clouds are alike.
    let flat = |pixels: &[u8]| {
        let cloud = |i: usize| (0..3).any(|c| pixels[i * 4 + c].abs_diff(clear[i * 4 + c]) > 24);
        let pairs = (0..640 * 360 - 1).filter(|&i| i % 640 != 639 && cloud(i) && cloud(i + 1));
        let (mut alike, mut all) = (0.0, 0.0);
        for i in pairs {
            all += 1.0;
            alike += f32::from(u8::from(pixels[i * 4 + 1].abs_diff(pixels[i * 4 + 5]) <= 1));
        }
        alike / all
    };
    // Soft clouds' broad shaded bodies are smooth too, so the cubes are only somewhat flatter than they are.
    let (in_soft, in_cubes) = (flat(&soft), flat(&cubes));
    assert!(in_cubes > 0.62 && in_cubes > in_soft + 0.03, "flat faces: {in_cubes} of cubes' pixels, {in_soft} of soft");
    // Soft cubes are mist the sky shows through: far more of the picture is part sky and part cloud than solid
    // cubes' edges alone. Red clouds give back no blue light, and a sky of its own colours hazes nothing this near,
    // so the blue of a pixel within them is the sky's showing through, its share of the clear sky's how much does.
    let red = |softness: f32| CloudView {
        gradient: true,
        ..CloudView::of(Clouds { softness, color: [1.0, 0.0, 0.0], ..Clouds::blocks(0.5) })
    };
    let (sky, _) = cloud_render(&CloudView { gradient: true, ..CloudView::of(Clouds::default()) }).unwrap();
    let (solid, _) = cloud_render(&red(0.0)).unwrap();
    let (misty, _) = cloud_render(&red(1.0)).unwrap();
    keep_image("clouds of soft cubes.png", &misty);
    let between = |pixels: &[u8]| {
        let shows = |(a, b): (&[u8], &[u8])| f32::from(a[2]) / f32::from(b[2]).max(1.0);
        pixels.chunks_exact(4).zip(sky.chunks_exact(4)).filter(|&pair| (0.15..0.85).contains(&shows(pair))).count()
    };
    let (in_solid, in_misty) = (between(&solid), between(&misty));
    assert!(cloud_share(&misty, &sky) > 0.15, "soft cubes are still clouds");
    assert!(in_misty * 10 > in_solid * 12, "the sky shows through soft cubes: {in_misty} pixels against {in_solid}");
    // Their shadows on the ground are cubes' too.
    let looking = bearing(-60.0, 60.0);
    let view = CloudView { looking, from: 800.0, ground: true, ..CloudView::of(Clouds::blocks(0.5)) };
    let (shadows, _) = cloud_render(&view).unwrap();
    keep_image("cloud shadows of cubes.png", &shadows);
    let mut green: Vec<u8> = shadows.chunks_exact(4).map(|p| p[1]).collect();
    green.sort_unstable();
    let spread = i32::from(green[green.len() * 49 / 50]) - i32::from(green[green.len() / 50]);
    assert!(spread > 40, "cubes shade the ground: {spread}");
}

#[test]
fn clouds_cost_little_at_full_hd() {
    use voxear_render::Clouds;
    let size = (1920, 1080);
    let soft_cubes = |cover: f32| Clouds { softness: 0.7, ..Clouds::blocks(cover) };
    for (name, clouds, elevation, looking) in [
        ("clouds fair.png", Clouds::covering(0.45), 50.0, bearing(18.0, 70.0)),
        ("clouds towards the sun.png", Clouds::covering(0.55), 25.0, bearing(20.0, 10.0)),
        ("clouds sunset.png", Clouds::covering(0.5), 4.0, bearing(14.0, 25.0)),
        ("clouds heavy.png", Clouds::covering(0.9), 50.0, bearing(25.0, 120.0)),
        ("clouds of cubes fair.png", Clouds::blocks(0.45), 50.0, bearing(18.0, 70.0)),
        ("clouds of cubes low.png", Clouds::blocks(0.3), 30.0, bearing(6.0, 200.0)),
        ("clouds of soft cubes low.png", soft_cubes(0.3), 30.0, bearing(6.0, 200.0)),
        ("clouds of soft cubes fair.png", soft_cubes(0.45), 50.0, bearing(18.0, 70.0)),
    ] {
        let view = CloudView { elevation, looking, ground: true, size, ..CloudView::of(clouds) };
        let Some((pixels, least)) = cloud_render(&view) else { return };
        keep_sized(name, &pixels, size);
        eprintln!("{name}: the cloud passes took {least:.2} ms at 1920x1080");
        // Twice the 1.5 ms they are meant to stay within, for a GPU other tests are sharing.
        assert!(least < 3.0, "{name}: {least} ms");
    }
}

/// A storm 2.5 km off, `across` degrees round from the sun, raining hard.
fn storm_off(across: f32) -> voxear_render::weather::WeatherPlace {
    let at = bearing(0.0, across) * 2500.0;
    voxear_render::weather::WeatherPlace {
        middle: voxear_core::math::Vec2::new(at.x, at.z),
        radius: 900.0,
        amounts: voxear_render::weather::WeatherKind::Storm.amounts(),
        ..Default::default()
    }
}

#[test]
fn a_storm_stands_in_cloud_that_thins_out_round_it_and_costs_little_at_full_hd() {
    use voxear_render::Clouds;
    let size = (1920, 1080);
    let looking = bearing(14.0, 70.0);
    let view = |places| CloudView { looking, ground: true, size, places, ..CloudView::of(Clouds::default()) };
    let Some((clear, _)) = cloud_render(&view(Vec::new())) else { return };
    let (stormy, least) = cloud_render(&view(vec![storm_off(70.0)])).unwrap();
    keep_sized("storm in its cloud.png", &stormy, size);
    eprintln!("a storm: the cloud, sky and fog passes took {least:.2} ms at 1920x1080");
    assert!(least < 3.0, "{least} ms");
    // Cloud over the storm, and round it, out to either side, in a sky with none of its own; less of it further off.
    let share = |x0: u32, x1: u32| {
        let rows = |pixels: &[u8]| -> Vec<u8> {
            (300..560)
                .flat_map(|y| pixels[((y * size.0 + x0) * 4) as usize..((y * size.0 + x1) * 4) as usize].to_vec())
                .collect()
        };
        cloud_share(&rows(&stormy), &rows(&clear))
    };
    let (over, beside, far) = (share(860, 1060), share(420, 620), share(0, 200));
    assert!(over > 0.8, "over the storm: {over}");
    assert!(beside > 0.3, "beside it: {beside}");
    assert!(far < beside, "further off, less: {far} and {beside}");
}

/// The infinite-world template's player, a box model, drawn with its arms and legs swung, posed by its bones where
/// it is drawn (`posed`) or as the same pose made into a mesh on the CPU and drawn still.
fn box_player_render(posed: bool) -> Option<(Vec<u8>, u64)> {
    use std::sync::Arc;
    use voxear_render::{BoxModel, ModelPart, ModelRenderer, Pose, Sky};
    let mut renderer = renderer()?;
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../templates/infinite-world/Characters/Player.boxmodel");
    let model = BoxModel::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
    let imported = renderer.upload_model(&model.prepared("Player.boxmodel")).unwrap();
    let skeleton = model.skeleton();
    let mut pose = skeleton.rest();
    for (index, bone) in pose.iter_mut().enumerate().skip(1) {
        bone.rotation *= Quat::from_rotation_x(if index % 2 == 0 { 0.6 } else { -0.5 });
    }
    let bones = skeleton.model_matrices(&pose);
    let mut world = World::new();
    let turned = Quat::from_rotation_y(std::f32::consts::PI);
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.6, 1.0, 3.0), turned, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 1.0, ..Sky::default() });
    world.insert_resource(steady_post());
    let material = imported.nodes[0].material;
    if posed {
        let parts = imported
            .nodes
            .iter()
            .map(|node| ModelPart {
                mesh: node.mesh,
                material: node.material,
                transform: voxear_core::math::Mat4::IDENTITY,
                node: 0,
                skin: node.skin.map(|s| s as u32),
            })
            .collect();
        let drawn = ModelRenderer { animation: imported.animation.clone(), ..ModelRenderer::new(parts) };
        let bones: Arc<[voxear_core::math::Mat4]> = bones.into();
        world.spawn((drawn, Pose { bones }, Transform::default()));
    } else {
        let mesh = renderer.add_mesh(&model.mesh_posed(&bones)).unwrap();
        world.spawn((MeshRenderer::new(mesh, material), Transform::default()));
    }
    let stats = run(&mut renderer, &world, &mut 0.0, 4);
    assert!(stats.drawn_early + stats.drawn_late >= 1, "drawn: {stats:?}");
    if posed {
        let counts = voxear_render::PosedCounts { by_bones: 1, ..Default::default() };
        assert_eq!(stats.posed, counts, "posed by its bones, not skinned");
    }
    Some((renderer.read_pixels().unwrap().2, stats.mesh_pool.model_vertices))
}

#[test]
fn a_box_model_posed_by_its_bones_where_it_is_drawn_looks_as_posed_on_the_cpu() {
    let Some((posed, posed_room)) = box_player_render(true) else { return };
    let (still, still_room) = box_player_render(false).unwrap();
    // Posed by its bones, it keeps no posed vertices: fewer than the still one's two meshes, where three runs of
    // posed vertices would have been three meshes more.
    assert!(posed_room < still_room, "no room taken for posed vertices: {posed_room} and {still_room}");
    keep_image("box player posed.png", &posed);
    keep_image("box player still.png", &still);
    let lit = posed.chunks_exact(4).filter(|p| p[0] > 40 || p[1] > 40 || p[2] > 40).count();
    assert!(lit > 2000, "the player shows: {lit} pixels");
    let differing = differing_pixels(&posed, &still);
    assert!(differing < 20, "{differing} pixels differ");
}

/// Weighed bars, bent, drawn bright before a dark wall from a camera at
/// (0, 1, 4) looking along -Z, one at each of `at`; with `room` posed
/// vertices (none for the project's), and each Obj its own pose or, with
/// `one_pose`, all of them one. The picture, and what was posed how.
fn weighed_bars(room: Option<u32>, at: &[Vec3], one_pose: bool) -> Option<(Vec<u8>, voxear_render::PosedCounts)> {
    use std::sync::Arc;
    use voxear_render::{ModelPart, ModelRenderer, Pose, PosedVertexRoom, Sky};
    let mut renderer = renderer()?;
    let gltf = bent_bar_weighed(true);
    let model = voxear_render::prepare_model("Bar.gltf", &mut |_| Ok(gltf.clone())).unwrap();
    let imported = renderer.upload_model(&model).unwrap();
    let mut world = World::new();
    let turned = Quat::from_rotation_y(std::f32::consts::PI);
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 1.0, 4.0), turned, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 1.0, ..Sky::default() });
    world.insert_resource(steady_post());
    if let Some(room) = room {
        world.insert_resource(PosedVertexRoom(room));
    }
    let bright = renderer.add_material(&MaterialDesc { emissive: [4.0, 4.0, 4.0], ..MaterialDesc::default() }).unwrap();
    let parts: Vec<ModelPart> = imported
        .nodes
        .iter()
        .map(|node| ModelPart {
            mesh: node.mesh,
            material: bright,
            transform: voxear_core::math::Mat4::IDENTITY,
            node: 0,
            skin: node.skin.map(|s| s as u32),
        })
        .collect();
    let animation = imported.animation.clone().unwrap();
    let bent = |turn: f32| -> Arc<[voxear_core::math::Mat4]> {
        let mut pose = animation.skeleton.rest();
        pose[1].rotation = Quat::from_rotation_z(turn);
        animation.skeleton.model_matrices(&pose).into()
    };
    let shared = bent(std::f32::consts::FRAC_PI_2);
    for (k, place) in at.iter().enumerate() {
        let bones = if one_pose { shared.clone() } else { bent(std::f32::consts::FRAC_PI_2 + k as f32 * 1e-4) };
        let drawn = ModelRenderer { animation: Some(animation.clone()), ..ModelRenderer::new(parts.clone()) };
        world.spawn((drawn, Pose { bones }, Transform::from_position(*place)));
    }
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let dark = renderer.add_material(&MaterialDesc { base_color: [0.02, 0.02, 0.02, 1.0], ..MaterialDesc::default() }).unwrap();
    world.spawn((MeshRenderer::new(cube, dark), Transform::new(Vec3::new(0.0, 1.0, -3.0), Quat::IDENTITY, Vec3::new(20.0, 20.0, 0.2))));
    let stats = run(&mut renderer, &world, &mut 0.0, 4);
    Some((renderer.read_pixels().unwrap().2, stats.posed))
}

#[test]
fn a_weighed_skin_posed_where_it_is_drawn_looks_as_skinned() {
    let Some((skinned, counts)) = weighed_bars(None, &[Vec3::ZERO], false) else { return };
    assert_eq!((counts.skinned, counts.weighted, counts.by_bones), (1, 0, 0), "skinned: {counts:?}");
    let (drawn, counts) = weighed_bars(Some(0), &[Vec3::ZERO], false).unwrap();
    assert_eq!((counts.skinned, counts.weighted), (0, 1), "with no room, posed where drawn: {counts:?}");
    keep_image("weighed bar skinned.png", &skinned);
    keep_image("weighed bar where drawn.png", &drawn);
    let (eye, ahead) = (Vec3::new(0.0, 1.0, 4.0), Quat::from_rotation_y(std::f32::consts::PI));
    let lit = |pixels: &[u8], at: Vec3| rgb_at(pixels, on_screen(eye, ahead, at))[0] > 150;
    assert!(lit(&skinned, Vec3::new(0.0, 0.05, 0.0)) && !lit(&skinned, Vec3::new(0.0, 1.8, 0.0)), "it bends");
    let differing = differing_pixels(&skinned, &drawn);
    assert!(differing < 20, "{differing} pixels differ");
}

#[test]
fn objs_sharing_a_pose_are_skinned_once_and_what_no_camera_sees_is_not_skinned_again() {
    let row = [Vec3::new(-1.0, 0.0, 0.0), Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0)];
    let Some((pixels, counts)) = weighed_bars(None, &row, true) else { return };
    assert_eq!((counts.skinned, counts.shared), (1, 2), "one skinned for three: {counts:?}");
    let (eye, ahead) = (Vec3::new(0.0, 1.0, 4.0), Quat::from_rotation_y(std::f32::consts::PI));
    for place in row {
        assert!(rgb_at(&pixels, on_screen(eye, ahead, place + Vec3::new(0.0, 0.05, 0.0)))[0] > 150, "{place} drawn");
    }
    // Far behind the camera, skinned the first frame and not again.
    let (_, counts) = weighed_bars(None, &[Vec3::ZERO, Vec3::new(0.0, 0.0, 60.0)], false).unwrap();
    assert_eq!((counts.skinned, counts.unseen), (1, 1), "the one behind is left as it was: {counts:?}");
}

/// The bent bar playing its Bend clip `time` seconds in: on the GPU from
/// its baked frames, or, with `on_the_cpu`, sampled and posed here.
fn bar_played(time: f32, on_the_cpu: bool) -> Option<(Vec<u8>, voxear_render::PosedCounts)> {
    use std::sync::Arc;
    use voxear_render::{ModelPart, ModelRenderer, PlayedClip, Pose, Sky};
    let mut renderer = renderer()?;
    let gltf = bent_bar();
    let model = voxear_render::prepare_model("Bar.gltf", &mut |_| Ok(gltf.clone())).unwrap();
    let imported = renderer.upload_model(&model).unwrap();
    let mut world = World::new();
    let turned = Quat::from_rotation_y(std::f32::consts::PI);
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 1.0, 4.0), turned, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 1.0, ..Sky::default() });
    let bright = renderer.add_material(&MaterialDesc { emissive: [4.0, 4.0, 4.0], ..MaterialDesc::default() }).unwrap();
    let parts = imported
        .nodes
        .iter()
        .map(|node| ModelPart {
            mesh: node.mesh,
            material: bright,
            transform: voxear_core::math::Mat4::IDENTITY,
            node: 0,
            skin: node.skin.map(|s| s as u32),
        })
        .collect();
    let animation = imported.animation.clone().unwrap();
    let clip = Arc::new(animation.clips.iter().find(|clip| clip.name == "Bend").unwrap().clone());
    let drawn = ModelRenderer { animation: Some(animation.clone()), ..ModelRenderer::new(parts) };
    let bar = world.spawn((drawn, Transform::default()));
    if on_the_cpu {
        let mut pose = animation.skeleton.rest();
        clip.sample(time, false, &mut pose);
        world.insert(bar, Pose { bones: animation.skeleton.model_matrices(&pose).into() });
    } else {
        world.insert(bar, PlayedClip { clip, time, looping: false });
    }
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let dark = renderer.add_material(&MaterialDesc { base_color: [0.02, 0.02, 0.02, 1.0], ..MaterialDesc::default() }).unwrap();
    world.spawn((MeshRenderer::new(cube, dark), Transform::new(Vec3::new(0.0, 1.0, -3.0), Quat::IDENTITY, Vec3::new(20.0, 20.0, 0.2))));
    world.insert_resource(steady_post());
    let stats = run(&mut renderer, &world, &mut 0.0, 4);
    Some((renderer.read_pixels().unwrap().2, stats.posed))
}

#[test]
fn a_clip_played_from_its_baked_frames_poses_as_the_clip_does() {
    let Some((played, counts)) = bar_played(1.0, false) else { return };
    assert_eq!(counts, voxear_render::PosedCounts { baked: 1, ..Default::default() }, "played baked: {counts:?}");
    let (sampled, _) = bar_played(1.0, true).unwrap();
    keep_image("bar played.png", &played);
    keep_image("bar sampled.png", &sampled);
    let differing = differing_pixels(&played, &sampled);
    assert!(differing < 20, "at the clip's end, as sampled: {differing} pixels differ");
    // Half way, between baked frames' times as the CPU samples them, and still the same.
    let (half, _) = bar_played(0.5, false).unwrap();
    let (half_sampled, _) = bar_played(0.5, true).unwrap();
    assert!(differing_pixels(&half, &half_sampled) < 20, "half way, as sampled");
    assert!(differing_pixels(&half, &played) > 200, "half way is not the end");
}

/// How the flag's bone stands in [`flag_render`].
#[derive(Clone, Copy, PartialEq)]
enum Flown {
    /// No pose at all.
    Unposed,
    /// The Bend clip's end, posed here, the flag's part moved up by so much.
    Posed(f32),
    /// The same, from the clip's baked frames.
    Baked,
}

/// The bent bar with a flag of no skin under its tip's bone, over its top.
fn flag_render(flown: Flown) -> Option<Vec<u8>> {
    use std::sync::Arc;
    use voxear_core::math::Mat4;
    use voxear_render::{ModelPart, ModelRenderer, PlayedClip, Pose, Sky};
    let mut renderer = renderer()?;
    let mut file: serde_json::Value = serde_json::from_slice(&bent_bar()).unwrap();
    let cloth = serde_json::json!({ "primitives": [{ "attributes": { "POSITION": 0 }, "indices": 1 }] });
    file["meshes"].as_array_mut().unwrap().push(cloth);
    let flag = serde_json::json!({ "name": "Flag", "mesh": 1, "translation": [0, 1.2, 0], "scale": [1.5, 0.1, 1] });
    file["nodes"].as_array_mut().unwrap().push(flag);
    file["nodes"][1]["children"] = serde_json::json!([3]);
    let gltf = serde_json::to_vec(&file).unwrap();
    let model = voxear_render::prepare_model("Flag.gltf", &mut |_| Ok(gltf.clone())).unwrap();
    let imported = renderer.upload_model(&model).unwrap();
    let mut world = World::new();
    let turned = Quat::from_rotation_y(std::f32::consts::PI);
    world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 1.0, 4.0), turned, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 1.0, ..Sky::default() });
    let bright = renderer.add_material(&MaterialDesc { emissive: [4.0, 4.0, 4.0], ..MaterialDesc::default() }).unwrap();
    let up = if let Flown::Posed(up) = flown { up } else { 0.0 };
    let part = |(index, node): (usize, &voxear_render::ImportedNode)| {
        let up = if node.name == "Flag" { Vec3::Y * up } else { Vec3::ZERO };
        ModelPart {
            mesh: node.mesh,
            material: bright,
            transform: Mat4::from_scale_rotation_translation(node.scale, node.rotation, node.position + up),
            node: index as u32,
            skin: node.skin.map(|skin| skin as u32),
        }
    };
    let parts = imported.nodes.iter().enumerate().map(part).collect();
    let animation = imported.animation.clone().unwrap();
    let clip = Arc::new(animation.clips[0].clone());
    let drawn = ModelRenderer { animation: Some(animation.clone()), ..ModelRenderer::new(parts) };
    let bar = world.spawn((drawn, Transform::default()));
    match flown {
        Flown::Unposed => {}
        Flown::Posed(_) => {
            let mut pose = animation.skeleton.rest();
            clip.sample(1.0, false, &mut pose);
            world.insert(bar, Pose { bones: animation.skeleton.model_matrices(&pose).into() });
        }
        Flown::Baked => {
            world.insert(bar, PlayedClip { clip, time: 1.0, looping: false });
        }
    }
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let dark = renderer.add_material(&MaterialDesc { base_color: [0.02, 0.02, 0.02, 1.0], ..MaterialDesc::default() }).unwrap();
    world.spawn((MeshRenderer::new(cube, dark), Transform::new(Vec3::new(0.0, 1.0, -3.0), Quat::IDENTITY, Vec3::new(20.0, 20.0, 0.2))));
    world.insert_resource(steady_post());
    run(&mut renderer, &world, &mut 0.0, 4);
    Some(renderer.read_pixels().unwrap().2)
}

#[test]
fn a_mesh_with_no_skin_is_drawn_with_the_bone_it_is_under() {
    let Some(unposed) = flag_render(Flown::Unposed) else { return };
    let [bent, raised, baked] =
        [Flown::Posed(0.0), Flown::Posed(0.3), Flown::Baked].map(|flown| flag_render(flown).unwrap());
    keep_image("flag unposed.png", &unposed);
    keep_image("flag bent.png", &bent);
    keep_image("flag raised.png", &raised);
    let (eye, ahead) = (Vec3::new(0.0, 1.0, 4.0), Quat::from_rotation_y(std::f32::consts::PI));
    let lit = |pixels: &[u8], x: f32, y: f32| rgb_at(pixels, on_screen(eye, ahead, Vec3::new(x, y, 0.0)))[0] > 150;
    // The flag's middle is 1.3 m above the tip's joint, itself a metre up; a quarter turn lays it out to one side.
    assert!(lit(&unposed, 0.0, 2.3), "with no pose, where the model has it");
    assert!(!lit(&bent, 0.0, 2.3), "gone from there as the bar bends");
    let sides = [-1.3, 1.3].map(|x| lit(&bent, x, 1.0));
    assert!(sides[0] ^ sides[1], "out to one side with its bone: {sides:?}");
    let side = if sides[0] { -1.0 } else { 1.0 };
    assert!(lit(&raised, side * 1.6, 1.0) && !lit(&raised, side * 1.3, 1.0), "a part moved up is that much further out");
    let differing = differing_pixels(&bent, &baked);
    assert!(differing < 20, "from the clip's baked frames, the same: {differing} pixels differ");
}

/// A firework played as an effect: four rockets sent up from just over a floor, living half a second, and the green
/// sparks the rockets' sub-emitter sends out on `on`, ten each time, which drift slowly and live three seconds. For
/// Hit the rockets instead fall onto the floor from a metre up, meeting it by the depth, and live three seconds.
/// How many particles are alive after `frames` frames, and the picture.
fn sub_emitted(on: voxear_render::ParticleEvent, frames: u32) -> Option<(u32, Vec<u8>)> {
    use voxear_render::{
        EffectRef, Emitter, ParticleCollision, ParticleEffect, ParticleEffects, ParticleEvent, ParticlePlayback,
        ParticleSpace, ParticleSystem, Sky, SubEmitter,
    };
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -6.0))));
    world.insert_resource(Sky { ambient: 0.1, ..Sky::default() });
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let grey = MaterialDesc { base_color: [0.3, 0.3, 0.3, 1.0], ..MaterialDesc::default() };
    let grey = renderer.add_material(&grey).unwrap();
    let floor = Transform::new(Vec3::new(0.0, -0.5, 0.0), Quat::IDENTITY, Vec3::new(12.0, 1.0, 12.0));
    world.spawn((MeshRenderer::new(cube, grey), floor));
    let wall = Transform::new(Vec3::new(0.0, 2.0, 3.0), Quat::IDENTITY, Vec3::new(12.0, 6.0, 0.2));
    world.spawn((MeshRenderer::new(cube, grey), wall));
    let hit = on == ParticleEvent::Hit;
    let rocket = ParticleSystem {
        rate: 0.0,
        burst: 4,
        looping: false,
        duration: 5.0,
        lifetime: if hit { [3.0, 3.0] } else { [0.5, 0.5] },
        speed: if hit { [0.0, 0.0] } else { [2.0, 2.0] },
        gravity: if hit { 1.0 } else { 0.0 },
        space: ParticleSpace::World,
        collision: if hit { ParticleCollision::Depth } else { ParticleCollision::Off },
        bounce: 0.3,
        sub_emitter: SubEmitter { on, emitter: 1, count: 10, inherit: 0.0 },
        ..sparks()
    };
    let spark = ParticleSystem {
        rate: 0.0,
        burst: 0,
        looping: false,
        duration: 5.0,
        lifetime: [3.0, 3.0],
        speed: [0.3, 0.6],
        angle: 180.0,
        gravity: 0.0,
        space: ParticleSpace::World,
        color: [0.2, 1.0, 0.3, 1.0],
        color_end: [0.2, 1.0, 0.3, 1.0],
        ..sparks()
    };
    let emitters = vec![
        Emitter { name: "Rockets".into(), system: rocket },
        Emitter { name: "Sparks".into(), system: spark },
    ];
    let guid = voxear_assets::AssetGuid::new_random();
    let effect = std::sync::Arc::new(ParticleEffect { emitters });
    world.insert_resource(ParticleEffects(std::collections::HashMap::from([(guid, effect)])));
    let mut time = 10.0;
    let player = ParticleSystem { effect: Some(EffectRef::Asset(guid)), ..ParticleSystem::default() };
    let playback = ParticlePlayback { started: time, stopped: None };
    let at = Vec3::new(0.0, if hit { 1.0 } else { 0.5 }, 0.0);
    world.spawn((player, playback, Transform::from_position(at)));
    world.insert_resource(steady_post());
    let stats = run(&mut renderer, &world, &mut time, frames);
    Some((stats.particles.alive, renderer.read_pixels().unwrap().2))
}

/// How many of `pixels` are much greener than red, and the middle row of them.
fn green_spread(pixels: &[u8]) -> (usize, f32) {
    let all = (0..360u32).flat_map(|y| (0..640u32).map(move |x| (x, y)));
    let green: Vec<u32> = all.filter(|&at| rgb_at(pixels, at)[1] > rgb_at(pixels, at)[0] + 60).map(|(_, y)| y).collect();
    (green.len(), green.iter().sum::<u32>() as f32 / green.len().max(1) as f32)
}

#[test]
fn sub_emitters_send_out_their_emitter_where_particles_are_born_die_or_strike() {
    use voxear_render::ParticleEvent;
    let Some((off, quiet)) = sub_emitted(ParticleEvent::Off, 60) else { return };
    assert_eq!((off, green_spread(&quiet).0), (0, 0), "without a sub-emitter the sparks send out nothing");
    // Born: ten sparks for each of the four rockets, as they set out from just over the floor.
    let (born, at_birth) = sub_emitted(ParticleEvent::Birth, 10).unwrap();
    keep_image("particles sub-emitter birth.png", &at_birth);
    assert_eq!(born, 4 + 40, "four rockets and forty sparks");
    // Dying: the rockets gone, and forty sparks where they died, a metre higher up.
    let (died, at_death) = sub_emitted(ParticleEvent::Death, 60).unwrap();
    keep_image("particles sub-emitter death.png", &at_death);
    assert_eq!(died, 40, "forty sparks, the rockets gone");
    let ((shown_birth, row_birth), (shown_death, row_death)) = (green_spread(&at_birth), green_spread(&at_death));
    assert!(shown_birth > 20 && shown_death > 20, "the sparks are drawn: {shown_birth}, {shown_death}");
    assert!(row_death + 20.0 < row_birth, "where the rockets died, over where they set out: {row_death} against {row_birth}");
    // Striking the floor: ten sparks each time a rocket strikes it, which a bouncing one does more than once.
    let (struck, on_floor) = sub_emitted(ParticleEvent::Hit, 50).unwrap();
    keep_image("particles sub-emitter hit.png", &on_floor);
    let sparks = struck - 4;
    assert!((40..=160).contains(&sparks) && sparks % 10 == 0, "ten for each strike: {sparks}");
}

/// A playing system that sends out nothing of its own, green, with room for particles sent out at a place; and,
/// after two frames, twenty sent out two metres to the right of it and fifteen two metres to the left, thrown up.
/// How many are alive `frames` frames later, and the picture.
fn emitted_at_places(frames: u32) -> Option<(u32, Vec<u8>)> {
    use voxear_render::{ParticleEmit, ParticleEmits, ParticlePlayback, ParticleSpace, ParticleSystem, Sky};
    let mut renderer = renderer()?;
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -6.0))));
    world.insert_resource(Sky { ambient: 0.1, ..Sky::default() });
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let grey = MaterialDesc { base_color: [0.3, 0.3, 0.3, 1.0], ..MaterialDesc::default() };
    let grey = renderer.add_material(&grey).unwrap();
    let wall = Transform::new(Vec3::new(0.0, 2.0, 3.0), Quat::IDENTITY, Vec3::new(12.0, 6.0, 0.2));
    world.spawn((MeshRenderer::new(cube, grey), wall));
    let quiet = ParticleSystem {
        rate: 0.0,
        burst: 0,
        emit_room: 64,
        lifetime: [3.0, 3.0],
        speed: [0.2, 0.4],
        angle: 180.0,
        gravity: 0.0,
        space: ParticleSpace::World,
        color: [0.2, 1.0, 0.3, 1.0],
        color_end: [0.2, 1.0, 0.3, 1.0],
        ..sparks()
    };
    let mut time = 10.0;
    let playback = ParticlePlayback { started: time, stopped: None };
    let entity = world.spawn((quiet, playback, Transform::from_position(Vec3::new(0.0, 1.0, 0.0))));
    world.insert_resource(steady_post());
    run(&mut renderer, &world, &mut time, 0);
    let at = |x: f32, count: u32, velocity: Vec3| {
        ParticleEmit { entity, emitter: 0, count, position: Vec3::new(x, 1.0, 0.0), velocity }
    };
    world.insert_resource(ParticleEmits { frame: 1, list: vec![at(2.0, 20, Vec3::ZERO), at(-2.0, 15, Vec3::Y)] });
    let stats = run(&mut renderer, &world, &mut time, frames);
    Some((stats.particles.alive, renderer.read_pixels().unwrap().2))
}

#[test]
fn a_playing_system_sends_out_particles_at_a_place_once_each_time_it_is_asked() {
    let Some((alive, pixels)) = emitted_at_places(20) else { return };
    keep_image("particles emitted at places.png", &pixels);
    assert_eq!(alive, 35, "twenty and fifteen, sent out once though the list stays");
    // Green on both sides, none in the middle where the system itself is.
    let all = (0..360u32).flat_map(|y| (0..640u32).map(move |x| (x, y)));
    let green: Vec<(u32, u32)> = all.filter(|&at| rgb_at(&pixels, at)[1] > rgb_at(&pixels, at)[0] + 60).collect();
    let (left, middle, right) = (
        green.iter().filter(|(x, _)| *x < 240).count(),
        green.iter().filter(|(x, _)| (290..350).contains(x)).count(),
        green.iter().filter(|(x, _)| *x > 400).count(),
    );
    assert!(left > 10 && right > 10 && middle == 0, "left {left}, middle {middle}, right {right}");
    // Those thrown up have gone higher than those that were not.
    let rows = |pick: &dyn Fn(u32) -> bool| {
        let rows: Vec<u32> = green.iter().filter(|(x, _)| pick(*x)).map(|(_, y)| *y).collect();
        rows.iter().sum::<u32>() as f32 / rows.len().max(1) as f32
    };
    let (one, other) = (rows(&|x| x < 240), rows(&|x| x > 400));
    assert!((one - other).abs() > 15.0, "one side thrown up: rows {one} and {other}");
}

#[test]
fn particle_systems_sleep_unseen_and_too_far_thin_far_off_and_the_debugger_tells_each() {
    use voxear_render::{OffScreen, ParticleSystem, ParticleSystemState as State, Sky};
    let Some(mut renderer) = renderer() else { return };
    let mut world = World::new();
    let camera = world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -6.0))));
    world.insert_resource(Sky { ambient: 0.1, ..Sky::default() });
    world.insert_resource(steady_post());
    // Simulated, as they have room for particles sent out at a place; green, but for the one too far, red.
    let (green_color, red_color) = ([0.2, 1.0, 0.3, 1.0], [1.0, 0.05, 0.05, 1.0]);
    let green = ParticleSystem { emit_room: 16, color: green_color, color_end: green_color, ..sparks() };
    let red = ParticleSystem { color: red_color, color_end: red_color, ..green };
    let mut at = |system: ParticleSystem, x: f32, z: f32| {
        world.spawn((system, Transform::from_position(Vec3::new(x, 0.0, z))))
    };
    let seen = at(green, 0.0, 4.0);
    let behind = at(green, 0.0, -30.0);
    let kept_going = at(ParticleSystem { off_screen: OffScreen::Keep, ..green }, 3.0, -30.0);
    let far = at(ParticleSystem { lod_distance: 10.0, ..green }, 0.0, 74.0);
    let too_far = at(ParticleSystem { max_distance: 30.0, ..red }, -4.0, 60.0);
    let mut time = 10.0;
    for entity in [seen, behind, kept_going, far, too_far] {
        world.insert(entity, voxear_render::ParticlePlayback { started: time, stopped: None });
    }
    run(&mut renderer, &world, &mut time, 40);
    let pixels = renderer.read_pixels().unwrap().2;
    keep_image("particles asleep and far.png", &pixels);
    let report = renderer.particle_report().to_vec();
    let of = |entity| *report.iter().find(|system| system.entity == entity).expect("in the debugger's list");
    let named = |entity| {
        let system = of(entity);
        format!("{:?} {} of {} at {:.0} m", system.state, system.alive, system.room, system.distance)
    };
    println!(
        "seen {}; behind {}; kept going {}; far {}; too far {}",
        named(seen),
        named(behind),
        named(kept_going),
        named(far),
        named(too_far)
    );
    assert_eq!(of(seen).state, State::Stepped);
    assert_eq!(of(behind).state, State::Asleep, "unseen, it sleeps");
    assert_eq!(of(kept_going).state, State::Stepped, "set to keep going");
    assert_eq!(of(far).state, State::Thinned(0.25), "eight times its LOD Distance off");
    assert_eq!(of(too_far).state, State::Asleep, "past its Max Distance");
    // Two thirds of a second at 200 a second.
    assert!(of(seen).alive > 100 && of(seen).alive <= of(seen).room, "{}", named(seen));
    assert!(of(far).alive * 2 < of(seen).alive, "far off, fewer: {} against {}", named(far), named(seen));
    assert!(of(behind).alive > 0, "what it had when it fell asleep, kept still");
    // Nothing drawn of the one too far: no red where it would be.
    let reds = (0..360u32).flat_map(|y| (0..640u32).map(move |x| (x, y))).filter(|&p| {
        let [r, g, _] = rgb_at(&pixels, p);
        r > g + 60
    });
    assert_eq!(reds.count(), 0, "the one past its Max Distance is not drawn");
    // Turned round, the camera sees the one behind, which wakes.
    world.get_mut::<Transform>(camera).unwrap().rotation = Quat::from_rotation_y(std::f32::consts::PI);
    run(&mut renderer, &world, &mut time, 4);
    let woken = renderer.particle_report().iter().find(|system| system.entity == behind).copied().unwrap();
    assert_eq!(woken.state, State::Stepped, "seen again, it carries on");
}

/// The least GPU time of sixty frames with forty systems of 5,000 small
/// particles each behind the camera, all of them set to `off_screen`.
fn unseen_systems_timed(renderer: &mut Renderer, off_screen: voxear_render::OffScreen) -> f32 {
    use voxear_render::{ParticlePlayback, ParticleSystem};
    let mut world = World::new();
    world.spawn((Camera::default(), Transform::from_position(Vec3::new(0.0, 1.5, -6.0))));
    world.insert_resource(steady_post());
    let system = ParticleSystem {
        rate: 5_000.0,
        lifetime: [1.0, 1.0],
        speed: [0.5, 1.0],
        size: [0.01, 0.02],
        forces: 1.0,
        off_screen,
        ..sparks()
    };
    let mut time = 10.0;
    for n in 0..40 {
        let at = Transform::from_position(Vec3::new((n % 8) as f32 * 3.0 - 10.0, 0.0, -40.0 - (n / 8) as f32 * 3.0));
        world.spawn((system, ParticlePlayback { started: time, stopped: None }, at));
    }
    let mut least = f32::INFINITY;
    for frame in 0..150 {
        renderer.render(&world, time).unwrap();
        time += FRAME;
        if frame >= 90 {
            least = least.min(renderer.gpu_frame_ms());
        }
    }
    least
}

#[test]
fn systems_asleep_unseen_cost_the_gpu_less_than_those_kept_going() {
    use voxear_render::OffScreen;
    let Some(mut renderer) = renderer() else { return };
    let (mut kept, mut asleep) = (f32::INFINITY, f32::INFINITY);
    for _ in 0..2 {
        kept = kept.min(unseen_systems_timed(&mut renderer, OffScreen::Keep));
        asleep = asleep.min(unseen_systems_timed(&mut renderer, OffScreen::Sleep));
    }
    println!("200,000 particles behind the camera: {kept:.3} ms kept going, {asleep:.3} ms asleep");
    assert!(asleep < kept, "{asleep} ms against {kept} ms");
}

#[test]
fn a_camera_climbing_through_cube_clouds_in_dusty_fog_never_sees_one_flat_dark_colour() {
    use voxear_render::weather::{Weather, WeatherAmounts};
    use voxear_render::{CloudKind, Clouds, Look, LookName, Sky};
    // A heavy layer of soft cubes from 900 to 1800 metres in the dust of a sand-buried city, whose height fog thins
    // out fast going up. From about 1450 metres up the fog's density at the camera was too small for a float and
    // the whole picture went one dark brown, for good.
    let Ok(mut renderer) = Renderer::new_offscreen(640, 360, &RendererSettings::default()) else {
        eprintln!("skipping: no usable GPU");
        return;
    };
    let look = Look::of(LookName::SandBuriedCity);
    let clouds = Clouds {
        kind: CloudKind::Blocks,
        softness: 0.35,
        height: 900.0,
        thickness: 900.0,
        density: 2.6,
        color: [0.86, 0.78, 0.66],
        ..Clouds::covering(0.72)
    };
    let mut world = World::new();
    let plane = renderer.primitive(Primitive::Plane).unwrap();
    let desc = MaterialDesc { roughness: 1.0, base_color: [0.5, 0.4, 0.3, 1.0], ..MaterialDesc::default() };
    let material = renderer.add_material(&desc).unwrap();
    let wide = Transform::new(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(30000.0));
    world.spawn((MeshRenderer::new(plane, material), wide));
    let sun = looking_along(-bearing(24.0, -40.0));
    world.spawn((Light::directional(Vec3::new(1.0, 0.95, 0.88), 3.2), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    let down = looking_along(bearing(-20.0, 90.0));
    let camera = world.spawn((Camera::default(), Transform::new(Vec3::new(0.0, 600.0, 0.0), down, Vec3::ONE)));
    world.insert_resource(Sky { clouds, ..look.sky });
    world.insert_resource(look.post);
    let amounts = WeatherAmounts { cloud: 0.35, darkness: 0.18, fog: 0.2, dust: 0.3, ..WeatherAmounts::default() };
    world.insert_resource(Weather::custom(amounts));
    let mut time = 0.0;
    let mut seen = Vec::new();
    for height in (600..=2700).step_by(150) {
        // Off the cubes' grid, so no cube's wall runs through the camera.
        let at = Vec3::new(37.0, height as f32, 61.0);
        *world.get_mut::<Transform>(camera).unwrap() = Transform::new(at, down, Vec3::ONE);
        run(&mut renderer, &world, &mut time, 1);
        let pixels = renderer.read_pixels().unwrap().2;
        let mut light: Vec<u8> =
            pixels.chunks_exact(4).map(|p| ((u16::from(p[0]) + u16::from(p[1]) + u16::from(p[2])) / 3) as u8).collect();
        let mean = light.iter().map(|&l| u32::from(l)).sum::<u32>() / light.len() as u32;
        light.sort_unstable();
        // How far apart the darkest and the lightest of the picture are, leaving out a hundredth at either end.
        let spread = light[light.len() * 99 / 100] - light[light.len() / 100];
        keep_image(&format!("climb through clouds {height} m.png"), &pixels);
        seen.push((height, mean, spread));
    }
    eprintln!("height, mean, spread: {seen:?}");
    for (height, mean, spread) in seen {
        assert!(
            mean > 50 && spread > 4,
            "at {height} m the picture is one flat dark colour: mean {mean}, spread {spread}"
        );
    }
}
